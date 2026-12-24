//! Verifies `g1::http` re-exports and default `::g1::http` route attribute paths.

#![cfg(feature = "http")]

use g1::http::{DeJson, Json, Method, Request, Router, SerJson, Status, get, routes};

#[derive(SerJson, DeJson)]
#[nserde(crate = "g1::http::nanoserde")]
struct Ping {
    ok: bool,
}

#[get("/ping")]
fn ping() -> Json<Ping> {
    Json(Ping { ok: true })
}

#[test]
fn umbrella_route_attribute_uses_default_crate_path() {
    let mut router = Router::new();
    router.routes(routes![ping]);
    let resp = router.dispatch(Request::new(Method::Get, "/ping"));
    assert_eq!(resp.status, Status::OK);
    let body: Ping = resp.body_json().expect("json");
    assert!(body.ok);
}
