//! Showcase of `g1::store`: mirrored storage, KV with typed helpers, ORM queries, vector and
//! full-text recall, snapshots, online backup, and scrubbing.

#![allow(clippy::print_stdout)]

use g1::store::{
    BackupOptions, Error, Filter, Metric, Model, Order, Redundancy, Store, StoreOptions,
};

#[derive(Model, Debug)]
#[store(table = "users")]
struct User {
    #[store(id)]
    id: u64,
    #[store(unique)]
    email: String,
    #[store(index)]
    age: u32,
    active: bool,
    bio: Option<String>,
}

fn main() -> Result<(), Error> {
    let dir = std::env::temp_dir().join(format!("g1_store_example_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);

    let store = Store::open(
        &dir,
        StoreOptions {
            redundancy: Redundancy::Mirror,
            ..Default::default()
        },
    )?;

    let kv = store.kv()?;
    kv.set("app", b"g1-demo")?;
    kv.set_typed("schema_rev", &1u64)?;
    println!(
        "kv app = {:?}, rev = {:?}",
        kv.get("app")?,
        kv.get_typed::<u64>("schema_rev")?
    );

    let users = store.table::<User>()?;
    users.insert(User {
        id: 0,
        email: "alice@example.com".into(),
        age: 31,
        active: true,
        bio: Some("systems programmer".into()),
    })?;
    users.insert(User {
        id: 0,
        email: "bob@example.com".into(),
        age: 19,
        active: false,
        bio: None,
    })?;
    users.insert(User {
        id: 0,
        email: "carol@example.com".into(),
        age: 44,
        active: true,
        bio: Some("database builder".into()),
    })?;

    let results = users
        .query()
        .filter(User::AGE.ge(20))
        .filter(Filter::or([User::ACTIVE.eq(true), User::BIO.is_not_null()]))
        .order_by(User::AGE, Order::Desc)
        .limit(5)
        .all()?;
    for user in &results {
        println!("user #{}: {} (age {})", user.id, user.email, user.age);
    }

    store.write(|tx| {
        tx.vectors("bios").set(1, &[0.9, 0.1, 0.0])?;
        tx.vectors("bios").set(3, &[0.2, 0.9, 0.1])?;
        tx.text("bios").set(1, "systems programmer")?;
        tx.text("bios").set(3, "database builder")?;
        Ok(())
    })?;
    for hit in store
        .vectors("bios")
        .search(&[0.1, 1.0, 0.0], 2, Metric::Cosine)?
    {
        println!(
            "vector match: user #{} at distance {:.3}",
            hit.id, hit.distance
        );
    }
    for hit in store.text("bios").search("database", 5)? {
        println!("text match: user #{} with score {:.3}", hit.id, hit.score);
    }

    let snapshot = store.snapshot();
    kv.set("app", b"g1-demo-v2")?;
    let before = snapshot.read(|tx| tx.kv()?.get("app"))?.unwrap_or_default();
    let now = kv.get("app")?.unwrap_or_default();
    println!(
        "snapshot sees app = {}, live store sees {}",
        String::from_utf8_lossy(&before),
        String::from_utf8_lossy(&now)
    );

    let backup_path = dir.with_extension("backup.g1s");
    let _ = std::fs::remove_file(&backup_path);
    let backup = snapshot.backup(&backup_path, BackupOptions::default())?;
    println!(
        "backup of generation {}: {} entries in {}",
        backup.generation,
        backup.entries,
        backup_path.display()
    );
    drop(snapshot);

    let report = store.scrub()?;
    println!(
        "scrub: checked={} repaired={} unrecoverable={}",
        report.pages_checked, report.repaired, report.unrecoverable
    );

    drop(store);
    let _ = std::fs::remove_dir_all(&dir);
    let _ = std::fs::remove_file(&backup_path);
    Ok(())
}
