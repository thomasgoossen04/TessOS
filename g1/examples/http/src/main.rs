//! Showcase of `g1-http` server, client, route macros, shared state, and JSON.

#![allow(clippy::print_stdout)]

use g1::Mutex;
use g1::http::{
    Client, ClientOptions, DeJson, Json, Query, Router, SerJson, Server, ServerOptions, State,
    Status, Version, delete, get, post, routes,
};

#[derive(Debug, Clone, SerJson, DeJson)]
#[nserde(crate = "g1::http::nanoserde")]
struct Item {
    id: u64,
    name: String,
}

#[derive(Debug, Clone, SerJson, DeJson)]
#[nserde(crate = "g1::http::nanoserde")]
struct NewItem {
    name: String,
}

#[derive(Default)]
struct Store {
    next_id: u64,
    items: Vec<Item>,
}

#[get("/items")]
fn list_items(query: Query, store: State<Mutex<Store>>) -> Json<Vec<Item>> {
    let filter = query.get("q").unwrap_or("").to_ascii_lowercase();
    let guard = store.lock();
    let matched: Vec<Item> = guard
        .items
        .iter()
        .filter(|item| filter.is_empty() || item.name.to_ascii_lowercase().contains(&filter))
        .cloned()
        .collect();
    Json(matched)
}

#[get("/items/<id>")]
fn get_item(id: u64, store: State<Mutex<Store>>) -> Option<Json<Item>> {
    store
        .lock()
        .items
        .iter()
        .find(|item| item.id == id)
        .cloned()
        .map(Json)
}

#[post("/items")]
fn create_item(input: Json<NewItem>, store: State<Mutex<Store>>) -> (Status, Json<Item>) {
    let mut guard = store.lock();
    guard.next_id += 1;
    let item = Item {
        id: guard.next_id,
        name: input.into_inner().name,
    };
    guard.items.push(item.clone());
    (Status::CREATED, Json(item))
}

#[delete("/items/<id>")]
fn delete_item(id: u64, store: State<Mutex<Store>>) -> Status {
    let mut guard = store.lock();
    let before = guard.items.len();
    guard.items.retain(|item| item.id != id);
    if guard.items.len() < before {
        Status::NO_CONTENT
    } else {
        Status::NOT_FOUND
    }
}

fn main() -> Result<(), g1::http::Error> {
    let mut router = Router::new();
    router.manage(Mutex::new(Store::default()));
    router.routes(routes![list_items, get_item, create_item, delete_item]);

    let handle = Server::new(
        router,
        ServerOptions {
            addr: "127.0.0.1:0".into(),
            ..Default::default()
        },
    )
    .spawn()?;
    let base = format!("http://{}", handle.addr());
    println!("listening on {base}");

    let h1 = Client::default();
    let created = h1.post_json(
        &format!("{base}/items"),
        &NewItem {
            name: "wrench".into(),
        },
    )?;
    let wrench: Item = created.body_json()?;
    println!("HTTP/1.1 POST /items -> {} {wrench:?}", created.status);

    h1.post_json(
        &format!("{base}/items"),
        &NewItem {
            name: "hammer".into(),
        },
    )?;

    let h2 = Client::new(ClientOptions {
        version: Version::Http2,
        ..Default::default()
    });
    let filtered = h2.get(&format!("{base}/items?q=wren"))?;
    let items: Vec<Item> = filtered.body_json()?;
    println!(
        "{:?} GET /items?q=wren -> {} {items:?}",
        filtered.version, filtered.status
    );

    let missing = h2.get(&format!("{base}/items/999"))?;
    println!("{:?} GET /items/999 -> {}", missing.version, missing.status);

    let removed = h2.delete(&format!("{base}/items/{}", wrench.id))?;
    println!(
        "{:?} DELETE /items/{} -> {}",
        removed.version, wrench.id, removed.status
    );

    handle.shutdown();
    Ok(())
}
