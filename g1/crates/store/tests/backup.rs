//! Integration tests for `g1-store` snapshots and online backups.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use g1_store::{BackupOptions, Error, Metric, Model, Redundancy, Store, StoreMode, StoreOptions};

static NEXT_ID: AtomicU64 = AtomicU64::new(1);

struct TempPath(PathBuf);

impl TempPath {
    fn new(label: &str) -> Self {
        let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
        let pid = std::process::id();
        let path = std::env::temp_dir().join(format!("g1_store_backup_{pid}_{id}_{label}"));
        remove(&path);
        Self(path)
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempPath {
    fn drop(&mut self) {
        remove(&self.0);
    }
}

fn remove(path: &Path) {
    let _ = std::fs::remove_file(path);
    let _ = std::fs::remove_dir_all(path);
}

#[derive(Model, Debug, Clone, PartialEq)]
#[store(table = "notes", crate = g1_store)]
struct Note {
    #[store(id)]
    id: u64,
    #[store(index)]
    topic: String,
    body: String,
}

fn value(round: u32, key: u32) -> Vec<u8> {
    format!("round {round} key {key} {}", "x".repeat(600)).into_bytes()
}

#[test]
fn snapshot_keeps_its_view_while_writes_free_and_reuse_pages() -> Result<(), Error> {
    let store = Store::in_memory(StoreOptions::default())?;
    let kv = store.kv()?;
    store.write(|tx| {
        let mut kv = tx.kv()?;
        for key in 0..300 {
            kv.set(key.to_string(), value(0, key))?;
        }
        Ok(())
    })?;
    let snapshot = store.snapshot();
    let generation = snapshot.generation();

    for round in 1..6 {
        store.write(|tx| {
            let mut kv = tx.kv()?;
            for key in 0..300 {
                if key % 3 == 0 {
                    kv.remove(key.to_string())?;
                } else {
                    kv.set(key.to_string(), value(round, key))?;
                }
            }
            Ok(())
        })?;
    }
    assert_eq!(store.generation(), generation + 5);
    assert_eq!(kv.get("3")?, None);

    snapshot.read(|tx| {
        let mut kv = tx.kv()?;
        for key in 0..300 {
            assert_eq!(kv.get(key.to_string())?, Some(value(0, key)));
        }
        Ok(())
    })?;
    assert_eq!(snapshot.generation(), generation);
    Ok(())
}

#[test]
fn snapshot_sees_vectors_and_text_as_of_its_commit() -> Result<(), Error> {
    let store = Store::in_memory(StoreOptions::default())?;
    store.vectors("v").set(1, &[1.0, 0.0])?;
    store.text("t").set(1, "old words")?;
    let snapshot = store.snapshot();
    store.vectors("v").set(2, &[1.0, 0.1])?;
    store.text("t").set(1, "new words")?;

    snapshot.read(|tx| {
        let hits = tx.vectors("v").search(&[1.0, 0.0], 10, Metric::Cosine)?;
        assert_eq!(hits.len(), 1);
        assert_eq!(tx.text("t").search("old", 10)?.len(), 1);
        assert!(tx.text("t").search("new", 10)?.is_empty());
        Ok(())
    })?;
    Ok(())
}

#[test]
fn backup_copies_every_kind_of_data() -> Result<(), Error> {
    let src_path = TempPath::new("src.g1s");
    let dst_path = TempPath::new("dst.g1s");
    let store = Store::open(src_path.path(), StoreOptions::default())?;
    store.kv()?.set("theme", "dark")?;
    store.bucket("cache")?.set("k", "v")?;
    let notes = store.table::<Note>()?;
    let id = notes.insert(Note {
        id: 0,
        topic: "rust".into(),
        body: "borrow checker".into(),
    })?;
    store.vectors("emb").set(id, &[0.5, 0.5])?;
    store.text("notes").set(id, "borrow checker")?;

    let report = store.backup(dst_path.path(), BackupOptions::default())?;
    assert_eq!(report.generation, store.generation());
    assert!(report.entries > 0);
    drop(store);

    let copy = Store::open(dst_path.path(), StoreOptions::default())?;
    assert_eq!(copy.kv()?.get("theme")?.as_deref(), Some(&b"dark"[..]));
    assert_eq!(copy.bucket("cache")?.get("k")?.as_deref(), Some(&b"v"[..]));
    let found = copy
        .table::<Note>()?
        .query()
        .filter(Note::TOPIC.eq("rust"))
        .all()?;
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].body, "borrow checker");
    assert_eq!(copy.vectors("emb").get(id)?, Some(vec![0.5, 0.5]));
    assert_eq!(copy.text("notes").search("checker", 5)?[0].id, id);
    assert_eq!(copy.scrub()?.unrecoverable, 0);
    Ok(())
}

#[test]
fn backup_holds_the_snapshot_while_a_writer_keeps_committing() -> Result<(), Error> {
    let dst = TempPath::new("online.g1s");
    let store = Store::in_memory(StoreOptions::default())?;
    store.write(|tx| {
        let mut kv = tx.kv()?;
        for key in 0..5000u32 {
            kv.set(format!("{key:05}"), key.to_le_bytes())?;
        }
        Ok(())
    })?;
    let snapshot = store.snapshot();
    let report = std::thread::scope(|s| {
        s.spawn(|| {
            for round in 1..40u32 {
                std::thread::yield_now();
                store
                    .write(|tx| {
                        let mut kv = tx.kv()?;
                        for key in (0..5000u32).step_by(50) {
                            kv.set(format!("{key:05}"), (key + round * 10_000).to_le_bytes())?;
                        }
                        kv.remove(format!("{:05}", round % 5000))?;
                        Ok(())
                    })
                    .expect("concurrent write");
            }
        });
        snapshot.backup(dst.path(), BackupOptions::default())
    })?;
    assert_eq!(report.entries, 5000);

    let copy = Store::open(dst.path(), StoreOptions::default())?;
    let all = copy.kv()?.scan_prefix("")?;
    assert_eq!(all.len(), 5000);
    for (i, (key, val)) in all.iter().enumerate() {
        assert_eq!(key, format!("{i:05}").as_bytes());
        assert_eq!(val, &(i as u32).to_le_bytes());
    }
    Ok(())
}

#[test]
fn backup_can_change_redundancy_and_keeps_mode() -> Result<(), Error> {
    let dst = TempPath::new("mirror");
    let store = Store::in_memory(StoreOptions {
        mode: StoreMode::Kv,
        ..Default::default()
    })?;
    store.kv()?.set("a", "1")?;
    store.backup(
        dst.path(),
        BackupOptions {
            redundancy: Some(Redundancy::Mirror),
        },
    )?;
    assert!(dst.path().is_dir());
    let copy = Store::open(dst.path(), StoreOptions::default())?;
    assert_eq!(copy.redundancy(), Redundancy::Mirror);
    assert_eq!(copy.mode(), StoreMode::Kv);
    assert_eq!(copy.kv()?.get("a")?.as_deref(), Some(&b"1"[..]));
    Ok(())
}

#[test]
fn backup_refuses_an_existing_destination() -> Result<(), Error> {
    let dst = TempPath::new("exists.g1s");
    std::fs::write(dst.path(), b"keep me")?;
    let store = Store::in_memory(StoreOptions::default())?;
    let err = store.backup(dst.path(), BackupOptions::default());
    assert!(matches!(err, Err(Error::InvalidOption { .. })));
    assert_eq!(std::fs::read(dst.path())?, b"keep me");
    Ok(())
}

#[test]
fn removed_text_and_vectors_leave_no_entries_behind() -> Result<(), Error> {
    let dst = TempPath::new("empty.g1s");
    let store = Store::in_memory(StoreOptions::default())?;
    store.text("t").set(1, "alpha beta beta")?;
    store.text("t").set(2, "beta gamma")?;
    store.vectors("v").set(1, &[1.0])?;
    store.text("t").remove(1)?;
    store.text("t").remove(2)?;
    store.vectors("v").remove(1)?;
    let report = store.backup(dst.path(), BackupOptions::default())?;
    assert_eq!(
        report.entries, 1,
        "only the vector index's dimension record remains"
    );
    Ok(())
}

#[test]
fn file_stops_growing_once_snapshots_are_dropped() -> Result<(), Error> {
    let path = TempPath::new("growth.g1s");
    let store = Store::open(path.path(), StoreOptions::default())?;
    let churn = |round: u32| {
        store
            .write(|tx| {
                let mut kv = tx.kv()?;
                for key in 0..200 {
                    kv.set(key.to_string(), value(round, key))?;
                }
                Ok(())
            })
            .expect("churn write");
    };
    let size = || std::fs::metadata(path.path()).expect("store file").len();

    churn(0);
    let snapshot = store.snapshot();
    let pinned_start = size();
    for round in 1..4 {
        churn(round);
    }
    assert!(size() > pinned_start);
    drop(snapshot);

    for round in 4..8 {
        churn(round);
    }
    let settled = size();
    for round in 8..16 {
        churn(round);
    }
    assert_eq!(size(), settled);
    Ok(())
}

#[test]
fn a_large_transaction_under_a_snapshot_reuses_its_own_pages() -> Result<(), Error> {
    let path = TempPath::new("own-pages.g1s");
    let store = Store::open(path.path(), StoreOptions::default())?;
    store.kv()?.set("seed", "1")?;
    let snapshot = store.snapshot();
    let before = std::fs::metadata(path.path())?.len();
    store.write(|tx| {
        let mut kv = tx.kv()?;
        for round in 0..200u32 {
            for key in 0..50u32 {
                kv.set(key.to_string(), round.to_le_bytes())?;
            }
        }
        Ok(())
    })?;
    let grown = std::fs::metadata(path.path())?.len() - before;
    assert!(grown < 64 * 4096, "file grew by {grown} bytes");
    assert_eq!(snapshot.read(|tx| tx.kv()?.get("0"))?, None);
    Ok(())
}
