//! Integration tests for `g1-store` covering KV, transactions, bitrot protection, and ORM.

use std::fs::OpenOptions;
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use g1_store::{
    Durability, Error, Filter, Model, Order, Redundancy, Store, StoreMode, StoreOptions,
};

static NEXT_ID: AtomicU64 = AtomicU64::new(1);

struct TempPath(PathBuf);

impl TempPath {
    fn new(label: &str) -> Self {
        let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
        let pid = std::process::id();
        let path = std::env::temp_dir().join(format!("g1_store_test_{pid}_{id}_{label}"));
        let _ = std::fs::remove_file(&path);
        let _ = std::fs::remove_dir_all(&path);
        Self(path)
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempPath {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn flip_byte(path: &Path, offset: u64) {
    let mut file = OpenOptions::new()
        .read(true)
        .write(true)
        .open(path)
        .expect("open file to corrupt");
    file.seek(SeekFrom::Start(offset)).expect("seek");
    let mut byte = [0u8; 1];
    file.read_exact(&mut byte).expect("read byte");
    byte[0] ^= 0xFF;
    file.seek(SeekFrom::Start(offset)).expect("seek back");
    file.write_all(&byte).expect("write byte");
    file.sync_all().expect("sync");
}

#[derive(Model, Debug, Clone, PartialEq)]
#[store(table = "users", crate = g1_store)]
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

#[derive(Model, Debug, Clone, PartialEq)]
#[store(table = "tags", crate = g1_store)]
struct Tag {
    #[store(id)]
    slug: String,
    #[store(index)]
    label: String,
}

#[derive(Model, Debug, Clone, PartialEq)]
#[store(table = "items", crate = g1_store)]
struct ItemV1 {
    #[store(id)]
    id: u64,
    name: String,
}

#[derive(Model, Debug, Clone, PartialEq)]
#[store(table = "items", crate = g1_store)]
struct ItemV2 {
    #[store(id)]
    id: u64,
    #[store(index)]
    name: String,
    note: Option<String>,
    #[store(default)]
    count: u32,
}

#[derive(Model, Debug, Clone, PartialEq)]
#[store(table = "items", crate = g1_store)]
struct ItemBadType {
    #[store(id)]
    id: u64,
    name: u64,
}

#[test]
fn kv_crud_overflow_and_reopen() {
    let tmp = TempPath::new("kv.g1s");
    let big = vec![0xABu8; 18_000];
    {
        let store = Store::open(tmp.path(), StoreOptions::default()).expect("open");
        assert!(tmp.path().is_file());
        let kv = store.kv().expect("kv");
        assert_eq!(kv.get("missing").expect("get"), None);

        kv.set("greeting", b"hello").expect("set");
        kv.set("big", &big).expect("set big");
        assert_eq!(
            kv.get("greeting").expect("get").as_deref(),
            Some(&b"hello"[..])
        );
        assert_eq!(
            kv.get("big").expect("get big").as_deref(),
            Some(big.as_slice())
        );

        kv.set("greeting", b"updated").expect("overwrite");
        assert!(kv.remove("big").expect("remove"));
        assert!(!kv.remove("big").expect("remove missing"));
        kv.set("big2", &big).expect("set big2");
    }

    let store = Store::open(tmp.path(), StoreOptions::default()).expect("reopen");
    let kv = store.kv().expect("kv");
    assert_eq!(
        kv.get("greeting").expect("get").as_deref(),
        Some(&b"updated"[..])
    );
    assert_eq!(kv.get("big").expect("get"), None);
    assert_eq!(
        kv.get("big2").expect("get").as_deref(),
        Some(big.as_slice())
    );
}

#[test]
fn kv_buckets_scans_and_typed_helpers() {
    let store = Store::in_memory(StoreOptions::default()).expect("in memory");
    let kv = store.kv().expect("kv");
    let cache = store.bucket("cache").expect("bucket");

    kv.set("a:1", b"one").expect("set");
    kv.set("a:2", b"two").expect("set");
    kv.set("b:1", b"three").expect("set");
    cache.set("a:1", b"cached").expect("set cache");

    let prefix = kv.scan_prefix("a:").expect("prefix");
    assert_eq!(
        prefix,
        vec![
            (b"a:1".to_vec(), b"one".to_vec()),
            (b"a:2".to_vec(), b"two".to_vec())
        ]
    );
    let range = kv.scan_range("a:2".."c").expect("range");
    assert_eq!(
        range,
        vec![
            (b"a:2".to_vec(), b"two".to_vec()),
            (b"b:1".to_vec(), b"three".to_vec())
        ]
    );
    assert_eq!(
        cache.get("a:1").expect("get").as_deref(),
        Some(&b"cached"[..])
    );

    kv.set_typed("count", &42u64).expect("set u64");
    kv.set_typed("name", &String::from("g1"))
        .expect("set string");
    kv.set_typed("maybe", &Some(-7i32)).expect("set opt");
    let user = User {
        id: 9,
        email: "u@example.com".into(),
        age: 28,
        active: true,
        bio: Some("hi".into()),
    };
    kv.set_typed("user:9", &user).expect("set model");

    assert_eq!(kv.get_typed::<u64>("count").expect("get"), Some(42));
    assert_eq!(
        kv.get_typed::<String>("name").expect("get").as_deref(),
        Some("g1")
    );
    assert_eq!(
        kv.get_typed::<Option<i32>>("maybe").expect("get"),
        Some(Some(-7))
    );
    assert_eq!(kv.get_typed::<User>("user:9").expect("get"), Some(user));
}

#[test]
fn btree_many_keys_splits_and_deletes() {
    let tmp = TempPath::new("many.g1s");
    let opts = StoreOptions {
        durability: Durability::Relaxed,
        ..Default::default()
    };
    {
        let store = Store::open(tmp.path(), opts).expect("open");
        let kv = store.kv().expect("kv");
        for i in 0..600u32 {
            let key = format!("key-{i:04}");
            let val = format!("value-{i:04}-payload-padding-for-splits");
            kv.set(&key, val.as_bytes()).expect("set");
        }
        store.sync().expect("sync");
    }

    let store = Store::open(tmp.path(), opts).expect("reopen");
    let kv = store.kv().expect("kv");
    for i in 0..600u32 {
        let key = format!("key-{i:04}");
        let expected = format!("value-{i:04}-payload-padding-for-splits");
        assert_eq!(
            kv.get(&key).expect("get").as_deref(),
            Some(expected.as_bytes())
        );
    }
    for i in 0..550u32 {
        let key = format!("key-{i:04}");
        assert!(kv.remove(&key).expect("remove"));
    }
    let remaining = kv.scan_prefix("key-").expect("scan");
    assert_eq!(remaining.len(), 50);
    let report = store.scrub().expect("scrub");
    assert_eq!(report.unrecoverable, 0);
}

#[test]
fn transactions_commit_rollback_and_read_own_writes() {
    let store = Store::in_memory(StoreOptions::default()).expect("open");
    let kv = store.kv().expect("kv");
    kv.set("k", b"v0").expect("set");

    let err = store
        .write(|tx| {
            let mut tkv = tx.kv()?;
            tkv.set("k", b"v1")?;
            assert_eq!(tkv.get("k")?.as_deref(), Some(&b"v1"[..]));
            Err::<(), _>(Error::Aborted {
                detail: "nope".into(),
            })
        })
        .expect_err("should abort");
    assert!(matches!(err, Error::Aborted { .. }));
    assert_eq!(kv.get("k").expect("get").as_deref(), Some(&b"v0"[..]));

    store
        .write(|tx| {
            let mut tkv = tx.kv()?;
            tkv.set("k", b"v2")?;
            tkv.set("other", b"ok")?;
            Ok(())
        })
        .expect("commit");
    assert_eq!(kv.get("k").expect("get").as_deref(), Some(&b"v2"[..]));
    assert_eq!(kv.get("other").expect("get").as_deref(), Some(&b"ok"[..]));
}

#[test]
fn store_modes_and_locking() {
    let tmp = TempPath::new("lock.g1s");
    let store = Store::open(
        tmp.path(),
        StoreOptions {
            mode: StoreMode::Kv,
            ..Default::default()
        },
    )
    .expect("open");
    assert!(matches!(
        store.table::<User>(),
        Err(Error::ModeDisabled { mode: "orm" })
    ));
    assert!(matches!(
        Store::open(tmp.path(), StoreOptions::default()),
        Err(Error::Locked)
    ));
    drop(store);

    let orm_only = Store::in_memory(StoreOptions {
        mode: StoreMode::Orm,
        ..Default::default()
    })
    .expect("open");
    assert!(matches!(
        orm_only.kv(),
        Err(Error::ModeDisabled { mode: "kv" })
    ));
    assert!(matches!(
        Store::in_memory(StoreOptions {
            redundancy: Redundancy::Parity { stripe: 1 },
            ..Default::default()
        }),
        Err(Error::InvalidOption { .. })
    ));
}

#[test]
fn bitrot_detect_only_and_superblock_fallback() {
    let tmp = TempPath::new("detect.g1s");
    {
        let store = Store::open(tmp.path(), StoreOptions::default()).expect("open");
        store
            .write(|tx| {
                let mut kv = tx.kv()?;
                kv.set("alpha", b"first")?;
                kv.set("beta", b"second")?;
                Ok(())
            })
            .expect("write");
    }

    flip_byte(tmp.path(), 4096 * 2 + 128);
    {
        let store = Store::open(tmp.path(), StoreOptions::default()).expect("reopen");
        assert!(matches!(
            store.kv().expect("kv").get("alpha"),
            Err(Error::Corrupt { .. })
        ));
        let report = store.scrub().expect("scrub");
        assert_eq!(report.unrecoverable, 1);
    }

    let tmp_sb = TempPath::new("sb.g1s");
    {
        let store = Store::open(tmp_sb.path(), StoreOptions::default()).expect("open");
        let kv = store.kv().expect("kv");
        kv.set("step", b"1").expect("set 1");
        kv.set("step", b"2").expect("set 2");
    }
    flip_byte(tmp_sb.path(), 4096 + 40);
    let store = Store::open(tmp_sb.path(), StoreOptions::default()).expect("reopen fallback");
    assert_eq!(
        store.kv().expect("kv").get("step").expect("get").as_deref(),
        Some(&b"1"[..])
    );
}

#[test]
fn bitrot_mirror_heals_data_and_mirror() {
    let tmp = TempPath::new("mirror_store");
    {
        let store = Store::open(
            tmp.path(),
            StoreOptions {
                redundancy: Redundancy::Mirror,
                ..Default::default()
            },
        )
        .expect("open mirror");
        assert!(tmp.path().is_dir());
        let kv = store.kv().expect("kv");
        kv.set("secret", b"precious").expect("set");
    }

    let data_file = tmp.path().join("data.g1s");
    let mirror_file = tmp.path().join("mirror.g1s");
    flip_byte(&data_file, 4096 * 2 + 32);

    {
        let store = Store::open(tmp.path(), StoreOptions::default()).expect("auto detect mirror");
        assert_eq!(store.redundancy(), Redundancy::Mirror);
        assert_eq!(
            store
                .kv()
                .expect("kv")
                .get("secret")
                .expect("healed read")
                .as_deref(),
            Some(&b"precious"[..])
        );
    }

    flip_byte(&mirror_file, 4096 * 2 + 32);
    {
        let store = Store::open(tmp.path(), StoreOptions::default()).expect("reopen");
        let report = store.scrub().expect("scrub");
        assert_eq!(report.unrecoverable, 0);
        assert!(report.repaired >= 1);
    }

    flip_byte(&data_file, 4096 * 2 + 32);
    flip_byte(&mirror_file, 4096 * 2 + 32);
    {
        let store = Store::open(tmp.path(), StoreOptions::default()).expect("reopen corrupt");
        assert!(matches!(
            store.kv().expect("kv").get("secret"),
            Err(Error::Corrupt { .. })
        ));
    }
}

#[test]
fn bitrot_parity_heals_single_page_and_detects_double() {
    let tmp = TempPath::new("parity_store");
    let opts = StoreOptions {
        redundancy: Redundancy::Parity { stripe: 4 },
        durability: Durability::Relaxed,
        ..Default::default()
    };
    {
        let store = Store::open(tmp.path(), opts).expect("open parity");
        assert!(tmp.path().is_dir());
        let kv = store.kv().expect("kv");
        for i in 0..80u32 {
            kv.set(format!("k{i:03}"), vec![i as u8; 200]).expect("set");
        }
        store.sync().expect("sync");
    }

    let data_file = tmp.path().join("data.g1s");
    let parity_file = tmp.path().join("parity.g1s");
    let len = std::fs::metadata(&data_file).expect("meta").len();
    let total_pages = len / 4096;
    assert!(total_pages >= 6);

    flip_byte(&data_file, 4096 * (total_pages - 1) + 64);
    {
        let store = Store::open(tmp.path(), StoreOptions::default()).expect("reopen parity");
        assert_eq!(store.redundancy(), Redundancy::Parity { stripe: 4 });
        let report = store.scrub().expect("scrub heals data");
        assert_eq!(report.unrecoverable, 0);
        assert!(report.repaired >= 1);
        let kv = store.kv().expect("kv");
        for i in 0..80u32 {
            assert_eq!(
                kv.get(format!("k{i:03}")).expect("get"),
                Some(vec![i as u8; 200])
            );
        }
    }

    flip_byte(&parity_file, 4096 * 2 + 16);
    {
        let store = Store::open(tmp.path(), StoreOptions::default()).expect("reopen");
        let report = store.scrub().expect("scrub heals parity");
        assert_eq!(report.unrecoverable, 0);
        assert!(report.repaired >= 1);
    }

    for page in 2..total_pages {
        flip_byte(&data_file, 4096 * page + 40);
    }
    let store = Store::open(tmp.path(), StoreOptions::default()).expect("reopen double");
    let report = store.scrub().expect("scrub");
    assert!(report.unrecoverable >= 1);
}

#[test]
fn orm_crud_queries_indexes_and_unique() {
    let store = Store::in_memory(StoreOptions::default()).expect("open");
    let users = store.table::<User>().expect("users");

    let alice_id = users
        .insert(User {
            id: 0,
            email: "alice@example.com".into(),
            age: 30,
            active: true,
            bio: Some("rust dev".into()),
        })
        .expect("insert alice");
    let bob_id = users
        .insert(User {
            id: 0,
            email: "bob@example.com".into(),
            age: 17,
            active: true,
            bio: None,
        })
        .expect("insert bob");
    let carol_id = users
        .insert(User {
            id: 0,
            email: "carol@example.com".into(),
            age: 42,
            active: false,
            bio: Some("architect".into()),
        })
        .expect("insert carol");
    assert_eq!((alice_id, bob_id, carol_id), (1, 2, 3));

    assert!(matches!(
        users.insert(User {
            id: 0,
            email: "alice@example.com".into(),
            age: 20,
            active: true,
            bio: None,
        }),
        Err(Error::UniqueViolation { field, .. }) if field == "email"
    ));

    let adults = users
        .query()
        .filter(User::AGE.ge(18))
        .order_by(User::AGE, Order::Desc)
        .all()
        .expect("adults");
    assert_eq!(adults.iter().map(|u| u.id).collect::<Vec<_>>(), vec![3, 1]);

    let active_adults = users
        .query()
        .filter(User::AGE.ge(18))
        .filter(User::ACTIVE.eq(true))
        .first()
        .expect("active adult");
    assert_eq!(
        active_adults.map(|u| u.email).as_deref(),
        Some("alice@example.com")
    );

    let no_bio = users
        .query()
        .filter(User::BIO.is_null())
        .count()
        .expect("no bio");
    assert_eq!(no_bio, 1);

    let or_match = users
        .query()
        .filter(Filter::or([
            User::EMAIL.starts_with("al"),
            User::AGE.lt(18),
        ]))
        .order_by(User::ID, Order::Asc)
        .all()
        .expect("or");
    assert_eq!(or_match.len(), 2);

    let paged = users
        .query()
        .order_by(User::ID, Order::Asc)
        .offset(1)
        .limit(1)
        .all()
        .expect("paged");
    assert_eq!(paged[0].id, 2);

    let mut alice = users.get(alice_id).expect("get").expect("some");
    alice.email = "alice2@example.com".into();
    users.update(&alice).expect("update");
    assert!(
        users
            .query()
            .filter(User::EMAIL.eq("alice@example.com"))
            .first()
            .expect("q")
            .is_none()
    );
    assert!(
        users
            .query()
            .filter(User::EMAIL.eq("alice2@example.com"))
            .exists()
            .expect("q")
    );

    let deleted = users
        .query()
        .filter(User::ACTIVE.eq(false))
        .delete()
        .expect("delete");
    assert_eq!(deleted, 1);
    assert_eq!(users.count().expect("count"), 2);

    let tags = store.table::<Tag>().expect("tags");
    tags.insert(Tag {
        slug: "rust".into(),
        label: "Rust".into(),
    })
    .expect("insert tag");
    assert_eq!(
        tags.get("rust".into())
            .expect("get")
            .map(|t| t.label)
            .as_deref(),
        Some("Rust")
    );
}

#[test]
fn orm_schema_evolution_and_mismatch() {
    let store = Store::in_memory(StoreOptions::default()).expect("open");
    {
        let items = store.table::<ItemV1>().expect("v1");
        items
            .insert(ItemV1 {
                id: 1,
                name: "wrench".into(),
            })
            .expect("insert v1");
    }
    {
        let items = store.table::<ItemV2>().expect("v2");
        let item = items.get(1).expect("get").expect("some");
        assert_eq!(item.name, "wrench");
        assert_eq!(item.note, None);
        assert_eq!(item.count, 0);

        items
            .insert(ItemV2 {
                id: 2,
                name: "hammer".into(),
                note: Some("heavy".into()),
                count: 3,
            })
            .expect("insert v2");
        let found = items
            .query()
            .filter(ItemV2::NAME.eq("wrench"))
            .first()
            .expect("indexed");
        assert_eq!(found.map(|i| i.id), Some(1));
    }
    assert!(matches!(
        store.table::<ItemBadType>().expect("bad").get(1),
        Err(Error::SchemaMismatch { .. })
    ));
}

#[test]
fn concurrent_reads_and_writes() {
    let store = Arc::new(Store::in_memory(StoreOptions::default()).expect("open"));
    let mut handles = Vec::new();
    for t in 0..4u32 {
        let s = Arc::clone(&store);
        handles.push(std::thread::spawn(move || {
            let kv = s.kv().expect("kv");
            for i in 0..25u32 {
                kv.set_typed(format!("t{t}:{i}"), &i).expect("set");
                assert_eq!(
                    kv.get_typed::<u32>(format!("t{t}:{i}")).expect("get"),
                    Some(i)
                );
            }
        }));
    }
    for h in handles {
        h.join().expect("join");
    }
    assert_eq!(
        store
            .kv()
            .expect("kv")
            .scan_prefix("t")
            .expect("scan")
            .len(),
        100
    );
}

#[test]
fn repeated_overwrites_reuse_free_pages() {
    let tmp = TempPath::new("reuse.g1s");
    {
        let store = Store::open(
            tmp.path(),
            StoreOptions {
                durability: Durability::Relaxed,
                ..Default::default()
            },
        )
        .expect("open");
        let kv = store.kv().expect("kv");
        for i in 0..200u32 {
            kv.set_typed("counter", &i).expect("set");
        }
        store.sync().expect("sync");
    }
    let pages = std::fs::metadata(tmp.path()).expect("meta").len() / 4096;
    assert!(pages <= 8, "expected bounded page count, got {pages}");
}
