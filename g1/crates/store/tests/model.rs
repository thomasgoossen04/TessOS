//! Randomized test: a file-backed store matches an in-memory `BTreeMap` through sets of inline and
//! overflow values, removals, rollbacks and reopens.

use std::collections::BTreeMap;
use std::path::PathBuf;

use g1_store::{Error, Store, StoreOptions};

struct TempFile(PathBuf);

impl Drop for TempFile {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

struct XorShift(u64);

impl XorShift {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }

    fn below(&mut self, n: u64) -> u64 {
        self.next() % n
    }
}

fn check(store: &Store, model: &BTreeMap<Vec<u8>, Vec<u8>>) -> Result<(), Error> {
    let all = store.kv()?.scan_prefix("")?;
    let expected: Vec<(Vec<u8>, Vec<u8>)> =
        model.iter().map(|(k, v)| (k.clone(), v.clone())).collect();
    assert_eq!(all.len(), expected.len());
    assert!(all == expected, "store contents differ from the model");
    store.read(|tx| {
        let mut kv = tx.kv()?;
        for (key, value) in model.iter().step_by(17) {
            assert_eq!(kv.get(key)?.as_ref(), Some(value));
        }
        Ok(())
    })
}

#[test]
fn store_matches_a_btreemap_through_random_changes() -> Result<(), Error> {
    let path = std::env::temp_dir().join(format!("g1_store_model_{}.g1s", std::process::id()));
    let _ = std::fs::remove_file(&path);
    let _guard = TempFile(path.clone());
    let mut rng = XorShift(0x2545_F491_4F6C_DD1D);
    let mut model: BTreeMap<Vec<u8>, Vec<u8>> = BTreeMap::new();
    let mut store = Store::open(&path, StoreOptions::default())?;

    for round in 0..60 {
        let commit = rng.below(5) != 0;
        let mut pending = model.clone();
        let result: Result<(), Error> = store.write(|tx| {
            let mut kv = tx.kv()?;
            for _ in 0..rng.below(120) + 1 {
                let key = format!("key{:05}", rng.below(800)).into_bytes();
                if rng.below(4) == 0 {
                    let removed = kv.remove(&key)?;
                    assert_eq!(removed, pending.remove(&key).is_some());
                } else {
                    let len = match rng.below(10) {
                        0 => 600 + rng.below(1400) as usize,
                        _ => rng.below(64) as usize,
                    };
                    let value: Vec<u8> = (0..len).map(|i| (i as u64 ^ rng.next()) as u8).collect();
                    kv.set(&key, &value)?;
                    pending.insert(key, value);
                }
            }
            if commit {
                Ok(())
            } else {
                Err(Error::Aborted {
                    detail: "rollback".into(),
                })
            }
        });
        if commit {
            result?;
            model = pending;
        } else {
            assert!(result.is_err());
        }
        if round % 10 == 9 {
            drop(store);
            store = Store::open(&path, StoreOptions::default())?;
        }
        check(&store, &model)?;
    }
    assert_eq!(store.scrub()?.unrecoverable, 0);
    Ok(())
}
