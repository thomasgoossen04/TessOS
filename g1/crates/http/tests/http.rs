//! Integration tests for `g1-http` (HTTP/1.1, HTTP/2, route macros, state, and JSON).

use std::io::{Read, Write};
use std::net::TcpStream;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use g1_http::{
    Client, ClientOptions, DeJson, Query, Request, Response, Router, SerJson, Server, ServerHandle,
    ServerOptions, State, Status, Version, delete, get, post, routes,
};

#[cfg(feature = "json")]
use g1_http::Json;

#[derive(Debug, Clone, PartialEq, Eq, SerJson, DeJson)]
#[nserde(crate = "g1_http::nanoserde")]
struct User {
    id: u64,
    name: String,
}

struct Counter {
    hits: AtomicUsize,
}

#[get("/", crate = g1_http)]
fn index() -> &'static str {
    "hello from g1-http"
}

#[get("/users/<id>", crate = g1_http)]
fn get_user(id: u64, counter: State<Counter>) -> Option<Json<User>> {
    counter.hits.fetch_add(1, Ordering::Relaxed);
    if id == 999 {
        return None;
    }
    Some(Json(User {
        id,
        name: format!("user-{id}"),
    }))
}

#[post("/users", crate = g1_http)]
fn create_user(user: Json<User>) -> (Status, Json<User>) {
    (Status::CREATED, user)
}

#[delete("/users/<id>", crate = g1_http)]
fn delete_user(id: u64) -> String {
    format!("deleted {id}")
}

#[get("/search", crate = g1_http)]
fn search(query: Query) -> String {
    query.get("q").unwrap_or("empty").to_string()
}

#[get("/files/<path..>", crate = g1_http)]
fn files(path: String) -> String {
    path
}

#[get("/old", crate = g1_http)]
fn old_route() -> Response {
    Response::new(Status::FOUND).header("location", "/search?q=redirected")
}

#[post("/echo", crate = g1_http)]
fn echo(body: Vec<u8>) -> Vec<u8> {
    body
}

mod nested {
    use g1_http::get;

    #[get("/ping", crate = g1_http)]
    pub(crate) fn ping() -> &'static str {
        "pong"
    }
}

fn start_server() -> (ServerHandle, String) {
    let mut router = Router::new();
    router.manage(Counter {
        hits: AtomicUsize::new(0),
    });
    router.routes(routes![
        index,
        get_user,
        create_user,
        delete_user,
        search,
        files,
        old_route,
        echo,
        nested::ping,
    ]);
    router.get("/plain/<name>", |req, _| {
        Response::text(
            Status::OK,
            format!("hi {}", req.param("name").unwrap_or("")),
        )
    });
    let server = Server::new(
        router,
        ServerOptions {
            addr: "127.0.0.1:0".into(),
            ..Default::default()
        },
    );
    let handle = server.spawn().expect("spawn server");
    let base = format!("http://{}", handle.addr());
    (handle, base)
}

fn exercise_client(version: Version) {
    let (handle, base) = start_server();
    let client = Client::new(ClientOptions {
        version,
        ..Default::default()
    });

    let resp = client.get(&format!("{base}/")).expect("GET /");
    assert_eq!(resp.status, Status::OK);
    assert_eq!(resp.version, version);
    assert_eq!(resp.body_text().expect("utf8"), "hello from g1-http");

    let resp = client.get(&format!("{base}/ping")).expect("GET /ping");
    assert_eq!(resp.body_text().expect("utf8"), "pong");

    let resp = client
        .get(&format!("{base}/plain/alice"))
        .expect("GET /plain");
    assert_eq!(resp.body_text().expect("utf8"), "hi alice");

    let resp = client
        .get(&format!("{base}/users/42"))
        .expect("GET /users/42");
    assert_eq!(resp.status, Status::OK);
    let user: User = resp.body_json().expect("json");
    assert_eq!(
        user,
        User {
            id: 42,
            name: "user-42".into(),
        }
    );

    let missing = client
        .get(&format!("{base}/users/999"))
        .expect("GET missing");
    assert_eq!(missing.status, Status::NOT_FOUND);

    let bad = client
        .get(&format!("{base}/users/not-a-number"))
        .expect("GET bad param");
    assert_eq!(bad.status, Status::BAD_REQUEST);

    let created = client
        .post_json(
            &format!("{base}/users"),
            &User {
                id: 7,
                name: "ada".into(),
            },
        )
        .expect("POST /users");
    assert_eq!(created.status, Status::CREATED);
    assert_eq!(
        created.body_json::<User>().expect("json"),
        User {
            id: 7,
            name: "ada".into(),
        }
    );

    let deleted = client
        .delete(&format!("{base}/users/7"))
        .expect("DELETE /users/7");
    assert_eq!(deleted.body_text().expect("utf8"), "deleted 7");

    let searched = client
        .get(&format!("{base}/search?q=rust+http"))
        .expect("GET /search");
    assert_eq!(searched.body_text().expect("utf8"), "rust http");

    let file = client
        .get(&format!("{base}/files/dir/sub/file.txt"))
        .expect("GET /files");
    assert_eq!(file.body_text().expect("utf8"), "dir/sub/file.txt");

    let redirected = client.get(&format!("{base}/old")).expect("GET /old");
    assert_eq!(redirected.body_text().expect("utf8"), "redirected");

    let payload = vec![0x5au8; 40_000];
    let echoed = client
        .post(&format!("{base}/echo"), payload.clone())
        .expect("POST /echo");
    assert_eq!(echoed.status, Status::OK);
    assert_eq!(echoed.body, payload);

    handle.shutdown();
}

#[test]
fn http11_roundtrip() {
    exercise_client(Version::Http11);
}

#[test]
fn http2_roundtrip() {
    exercise_client(Version::Http2);
}

#[test]
fn http11_keep_alive_serves_multiple_requests() {
    let (handle, _) = start_server();
    let mut stream = TcpStream::connect(handle.addr()).expect("connect");
    stream
        .write_all(b"GET /ping HTTP/1.1\r\nHost: localhost\r\nConnection: keep-alive\r\n\r\n")
        .expect("write 1");
    stream
        .write_all(b"GET /plain/bob HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n")
        .expect("write 2");
    let mut buf = String::new();
    stream.read_to_string(&mut buf).expect("read all");
    assert!(buf.contains("pong"));
    assert!(buf.contains("hi bob"));
    handle.shutdown();
}

#[test]
fn a_request_may_come_long_after_the_connection() {
    let (handle, _) = start_server();
    let mut stream = TcpStream::connect(handle.addr()).expect("connect");
    std::thread::sleep(Duration::from_millis(100));
    stream
        .write_all(b"GET /ping HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n")
        .expect("write");
    let mut buf = String::new();
    stream.read_to_string(&mut buf).expect("read all");
    assert!(buf.contains("pong"));
    handle.shutdown();
}

#[test]
fn http11_custom_header_and_head() {
    let (handle, base) = start_server();
    let client = Client::default();
    let req = Request::new(g1_http::Method::Get, "/").header("x-test", "1");
    let resp = client.send_request(&format!("{base}/"), req).expect("send");
    assert_eq!(resp.status, Status::OK);

    let head = client.head(&format!("{base}/")).expect("head");
    assert_eq!(head.status, Status::METHOD_NOT_ALLOWED);
    handle.shutdown();
}
