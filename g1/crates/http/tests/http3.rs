//! End-to-end HTTP/3 (QUIC v1 + TLS 1.3 + QPACK) integration tests.

#![cfg(all(feature = "http3", feature = "json"))]

use g1_http::{
    Client, ClientOptions, DeJson, Json, Query, Router, SerJson, Server, ServerOptions, Status,
    TlsClientConfig, TlsServerConfig, Version, get, post, routes,
};

const TEST_CA_PEM: &str = "\
-----BEGIN CERTIFICATE-----
MIIBXzCCAQagAwIBAgIULztnH+P+9Q2hHGDyBuFPShySaR8wCgYIKoZIzj0EAwIw
FTETMBEGA1UEAwwKZzEtdGVzdC1jYTAgFw0yNjEyMTcyMDAwMDZaGA8yMTI2MTEy
MzIwMDAwNlowFTETMBEGA1UEAwwKZzEtdGVzdC1jYTBZMBMGByqGSM49AgEGCCqG
SM49AwEHA0IABNOT7rEUWxOKtgeij5N4MWodX5olT4PCRsKFLEu5vLdh59gXbtuz
6uS/eZONokXY8SUqqs05ZR3NgC5rOil5s1mjMjAwMB0GA1UdDgQWBBQ4D17pMmYF
nHGcr7VxAmgNeCrI6zAPBgNVHRMBAf8EBTADAQH/MAoGCCqGSM49BAMCA0cAMEQC
IGEB7DAMdrLNn0skt87OeCryJeNQTpc1Odpl2VrDlmXJAiAiFLoQtN6o8D+N6Bm1
IdW6V5b/WPoqQrHl+ReNTjxX1Q==
-----END CERTIFICATE-----";

const TEST_CERT_PEM: &str = "\
-----BEGIN CERTIFICATE-----
MIIBbjCCARSgAwIBAgIUBMLd++G2xyeKqHGyUHqbuZNO/CIwCgYIKoZIzj0EAwIw
FTETMBEGA1UEAwwKZzEtdGVzdC1jYTAgFw0yNjEyMTcyMDAwMDZaGA8yMTI2MTEy
MzIwMDAwNlowFDESMBAGA1UEAwwJbG9jYWxob3N0MFkwEwYHKoZIzj0CAQYIKoZI
zj0DAQcDQgAEaq+nf8TZNW29qHGCmNxRNFPiTvuJCn6w5krpOiaQT3cUyvSuvP8r
f7d6PfEQevL/UQsVf3G+eapbVS8ciIvINKNBMD8wDAYDVR0TAQH/BAIwADAaBgNV
HREEEzARgglsb2NhbGhvc3SHBH8AAAEwEwYDVR0lBAwwCgYIKwYBBQUHAwEwCgYI
KoZIzj0EAwIDSAAwRQIgMnO632NQ9MWFAE+zCv322UC4KLyzNC6W0btBty1Q0c0C
IQDrrOBjtOiq20SxSnLnvG5HDdM3xboN9J3DWU5Ly3paKw==
-----END CERTIFICATE-----";

const TEST_KEY_PEM: &str = "\
-----BEGIN PRIVATE KEY-----
MIGHAgEAMBMGByqGSM49AgEGCCqGSM49AwEHBG0wawIBAQQglaTxsXOExGwcYRpe
uyWducLCSocVQLcJ3weLMC+B9WehRANCAARqr6d/xNk1bb2ocYKY3FE0U+JO+4kK
frDmSuk6JpBPdxTK9K68/yt/t3o98RB68v9RCxV/cb55qltVLxyIi8g0
-----END PRIVATE KEY-----";

#[derive(Debug, Clone, PartialEq, Eq, SerJson, DeJson)]
#[nserde(crate = "g1_http::nanoserde")]
struct Note {
    id: u64,
    text: String,
}

#[get("/hello/<name>", crate = g1_http)]
fn hello(name: String, query: Query) -> String {
    let bang = if query.get("loud").is_some() { "!" } else { "" };
    format!("hello {name}{bang}")
}

#[post("/notes", crate = g1_http)]
fn create_note(note: Json<Note>) -> (Status, Json<Note>) {
    (Status::CREATED, note)
}

#[post("/echo", crate = g1_http)]
fn echo(body: Vec<u8>) -> Vec<u8> {
    body
}

#[test]
fn http3_roundtrip_with_verified_tls() {
    let mut router = Router::new();
    router.routes(routes![hello, create_note, echo]);
    let server_tls = TlsServerConfig::from_pem(TEST_CERT_PEM, TEST_KEY_PEM).expect("server tls");
    let handle = Server::new(
        router,
        ServerOptions {
            addr: "127.0.0.1:0".into(),
            ..Default::default()
        },
    )
    .spawn_http3(server_tls)
    .expect("spawn http3 server");
    let port = handle.addr().port();

    let client_tls = TlsClientConfig::new()
        .with_root_cert_pem(TEST_CA_PEM)
        .expect("root cert");
    let client = Client::with_tls(
        ClientOptions {
            version: Version::Http3,
            ..Default::default()
        },
        client_tls,
    );

    let resp = client
        .get(&format!("https://127.0.0.1:{port}/hello/quic?loud=1"))
        .expect("GET /hello");
    assert_eq!(resp.status, Status::OK);
    assert_eq!(resp.version, Version::Http3);
    assert_eq!(resp.body_text().expect("utf8"), "hello quic!");

    let created = client
        .post_json(
            &format!("https://127.0.0.1:{port}/notes"),
            &Note {
                id: 3,
                text: "over udp".into(),
            },
        )
        .expect("POST /notes");
    assert_eq!(created.status, Status::CREATED);
    assert_eq!(
        created.body_json::<Note>().expect("json"),
        Note {
            id: 3,
            text: "over udp".into(),
        }
    );

    let missing = client
        .get(&format!("https://127.0.0.1:{port}/missing"))
        .expect("GET missing");
    assert_eq!(missing.status, Status::NOT_FOUND);

    let payload = vec![0xabu8; 32_768];
    let echoed = client
        .post(&format!("https://127.0.0.1:{port}/echo"), payload.clone())
        .expect("POST /echo");
    assert_eq!(echoed.status, Status::OK);
    assert_eq!(echoed.body, payload);

    handle.shutdown();
}
