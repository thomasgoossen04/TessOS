//! Integration tests for `g1-store` vector and full-text indexes.

use g1_store::{Error, Metric, Store, StoreMode, StoreOptions};

fn store() -> Store {
    Store::in_memory(StoreOptions::default()).expect("in-memory store")
}

fn ids(hits: &[g1_store::Neighbor]) -> Vec<u64> {
    hits.iter().map(|n| n.id).collect()
}

#[test]
fn vector_search_orders_by_cosine_distance() -> Result<(), Error> {
    let store = store();
    let vectors = store.vectors("memories");
    vectors.set(1, &[1.0, 0.0, 0.0])?;
    vectors.set(2, &[0.7, 0.7, 0.0])?;
    vectors.set(3, &[0.0, 0.0, 5.0])?;
    vectors.set(4, &[-1.0, 0.0, 0.0])?;

    let hits = vectors.search(&[2.0, 0.1, 0.0], 3, Metric::Cosine)?;
    assert_eq!(ids(&hits), [1, 2, 3]);
    assert!(hits[0].distance < hits[1].distance);
    assert!((hits[2].distance - 1.0).abs() < 1e-6);
    Ok(())
}

#[test]
fn vector_search_supports_dot_and_l2() -> Result<(), Error> {
    let store = store();
    let vectors = store.vectors("v");
    vectors.set(1, &[1.0, 0.0])?;
    vectors.set(2, &[10.0, 0.0])?;
    vectors.set(3, &[0.0, 1.0])?;

    let dot = vectors.search(&[1.0, 0.0], 3, Metric::Dot)?;
    assert_eq!(ids(&dot), [2, 1, 3]);
    assert_eq!(dot[0].distance, -10.0);

    let l2 = vectors.search(&[0.9, 0.1], 3, Metric::L2)?;
    assert_eq!(ids(&l2), [1, 3, 2]);
    assert!((l2[0].distance - (0.02f32).sqrt()).abs() < 1e-6);
    Ok(())
}

#[test]
fn vector_index_rejects_wrong_dimensions_and_non_finite_values() -> Result<(), Error> {
    let store = store();
    let vectors = store.vectors("v");
    vectors.set(1, &[1.0, 2.0])?;
    assert!(matches!(
        vectors.set(2, &[1.0, 2.0, 3.0]),
        Err(Error::InvalidVector { .. })
    ));
    assert!(matches!(
        vectors.set(2, &[f32::NAN, 1.0]),
        Err(Error::InvalidVector { .. })
    ));
    assert!(matches!(
        vectors.set(2, &[]),
        Err(Error::InvalidVector { .. })
    ));
    assert!(matches!(
        vectors.search(&[1.0], 1, Metric::Cosine),
        Err(Error::InvalidVector { .. })
    ));
    Ok(())
}

#[test]
fn vector_set_replaces_and_remove_hides_from_search() -> Result<(), Error> {
    let store = store();
    let vectors = store.vectors("v");
    vectors.set(1, &[1.0, 0.0])?;
    vectors.set(2, &[0.0, 1.0])?;
    vectors.set(1, &[0.0, -1.0])?;
    assert_eq!(vectors.get(1)?, Some(vec![0.0, -1.0]));

    let hits = vectors.search(&[0.0, 1.0], 1, Metric::Cosine)?;
    assert_eq!(ids(&hits), [2]);

    assert!(vectors.remove(2)?);
    assert!(!vectors.remove(2)?);
    assert_eq!(vectors.get(2)?, None);
    let hits = vectors.search(&[0.0, 1.0], 5, Metric::Cosine)?;
    assert_eq!(ids(&hits), [1]);
    Ok(())
}

#[test]
fn vector_search_on_missing_index_or_zero_k_is_empty() -> Result<(), Error> {
    let store = store();
    let vectors = store.vectors("none");
    assert!(vectors.search(&[1.0], 3, Metric::Cosine)?.is_empty());
    vectors.set(1, &[1.0])?;
    assert!(vectors.search(&[1.0], 0, Metric::Cosine)?.is_empty());
    Ok(())
}

#[test]
fn vector_indexes_with_prefix_names_stay_separate() -> Result<(), Error> {
    let store = store();
    store.vectors("a").set(1, &[1.0, 0.0])?;
    store.vectors("ab").set(2, &[1.0, 0.0, 0.0])?;
    let a = store.vectors("a").search(&[1.0, 0.0], 10, Metric::L2)?;
    assert_eq!(ids(&a), [1]);
    let ab = store
        .vectors("ab")
        .search(&[1.0, 0.0, 0.0], 10, Metric::L2)?;
    assert_eq!(ids(&ab), [2]);
    Ok(())
}

#[test]
fn vector_search_matches_brute_force_across_many_chunks() -> Result<(), Error> {
    let store = store();
    let dims = 48;
    let make = |id: u64| -> Vec<f32> {
        (0..dims)
            .map(|d| (((id * 31 + d as u64 * 17) % 97) as f32 / 97.0) - 0.5)
            .collect()
    };
    store.write(|tx| {
        let mut v = tx.vectors("big");
        for id in 0..1500 {
            v.set(id, &make(id))?;
        }
        Ok(())
    })?;
    let query = make(9999);
    let mut expected: Vec<(f32, u64)> = (0..1500)
        .map(|id| {
            let v = make(id);
            let d: f32 = query.iter().zip(&v).map(|(a, b)| (a - b) * (a - b)).sum();
            (d.sqrt(), id)
        })
        .collect();
    expected.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
    let hits = store.vectors("big").search(&query, 10, Metric::L2)?;
    let want: Vec<u64> = expected[..10].iter().map(|e| e.1).collect();
    assert_eq!(ids(&hits), want);
    Ok(())
}

#[test]
fn vector_writes_roll_back_with_their_transaction() -> Result<(), Error> {
    let store = store();
    let result: Result<(), Error> = store.write(|tx| {
        tx.vectors("v").set(1, &[1.0])?;
        Err(Error::Aborted {
            detail: "no".into(),
        })
    });
    assert!(result.is_err());
    assert_eq!(store.vectors("v").get(1)?, None);
    Ok(())
}

#[test]
fn vector_and_text_indexes_work_in_every_mode() -> Result<(), Error> {
    for mode in [StoreMode::Both, StoreMode::Kv, StoreMode::Orm] {
        let store = Store::in_memory(StoreOptions {
            mode,
            ..Default::default()
        })?;
        store.vectors("v").set(1, &[1.0])?;
        store.text("t").set(1, "hello")?;
        store.read(|tx| {
            assert_eq!(tx.vectors("v").get(1)?, Some(vec![1.0]));
            assert_eq!(tx.text("t").search("hello", 1)?.len(), 1);
            Ok(())
        })?;
    }
    Ok(())
}

#[test]
fn text_search_ranks_by_bm25() -> Result<(), Error> {
    let store = store();
    let text = store.text("notes");
    text.set(1, "The cat sat on the mat")?;
    text.set(2, "A dog chased the cat, and the cat ran")?;
    text.set(3, "Stock prices fell on Monday")?;
    text.set(4, "The dog slept")?;

    let hits = text.search("cat", 10)?;
    let ids: Vec<u64> = hits.iter().map(|h| h.id).collect();
    assert_eq!(ids, [2, 1]);

    let hits = text.search("dog mat", 10)?;
    assert_eq!(hits.len(), 3);
    assert!(hits.iter().all(|h| h.score > 0.0));
    assert!(hits.windows(2).all(|w| w[0].score >= w[1].score));

    assert!(text.search("zebra", 10)?.is_empty());
    assert!(text.search("  ,, ", 10)?.is_empty());
    Ok(())
}

#[test]
fn text_search_is_case_insensitive_and_respects_limit() -> Result<(), Error> {
    let store = store();
    let text = store.text("t");
    for id in 0..5 {
        text.set(id, "Rust STORE")?;
    }
    let hits = text.search("rust", 3)?;
    assert_eq!(hits.len(), 3);
    let hits = text.search("STORE", 10)?;
    assert_eq!(hits.len(), 5);
    Ok(())
}

#[test]
fn text_set_replaces_terms_and_remove_drops_document() -> Result<(), Error> {
    let store = store();
    let text = store.text("t");
    text.set(1, "apple banana")?;
    text.set(2, "banana")?;
    text.set(1, "cherry")?;
    assert!(text.search("apple", 10)?.is_empty());
    assert_eq!(text.search("cherry", 10)?[0].id, 1);
    assert_eq!(text.search("banana", 10)?.len(), 1);

    assert!(text.remove(1)?);
    assert!(!text.remove(1)?);
    assert!(text.search("cherry", 10)?.is_empty());
    assert!(text.remove(2)?);
    assert!(text.search("banana", 10)?.is_empty());
    Ok(())
}

#[test]
fn text_search_reads_postings_across_many_chunks() -> Result<(), Error> {
    let store = store();
    store.write(|tx| {
        let mut t = tx.text("t");
        for id in 0..1000 {
            let body = if id == 777 {
                "needle needle hay"
            } else {
                "needle hay hay hay"
            };
            t.set(id, body)?;
        }
        Ok(())
    })?;
    let hits = store.text("t").search("needle", 2000)?;
    assert_eq!(hits.len(), 1000);
    assert_eq!(hits[0].id, 777);
    Ok(())
}

#[test]
fn text_search_inside_write_sees_uncommitted_documents() -> Result<(), Error> {
    let store = store();
    store.write(|tx| {
        let mut t = tx.text("t");
        t.set(1, "fresh words")?;
        assert_eq!(t.search("fresh", 5)?.len(), 1);
        Ok(())
    })?;
    Ok(())
}

#[test]
fn warm_search_sees_vectors_set_and_removed_after_it() -> Result<(), Error> {
    let store = store();
    let vectors = store.vectors("v");
    vectors.set(1, &[1.0, 0.0])?;
    vectors.set(2, &[0.0, 1.0])?;
    assert_eq!(ids(&vectors.search(&[1.0, 0.1], 1, Metric::Cosine)?), [1]);

    vectors.set(3, &[1.0, 0.1])?;
    assert_eq!(ids(&vectors.search(&[1.0, 0.1], 1, Metric::Cosine)?), [3]);

    vectors.set(3, &[-1.0, 0.0])?;
    assert_eq!(
        ids(&vectors.search(&[1.0, 0.1], 3, Metric::Cosine)?),
        [1, 2, 3]
    );

    vectors.remove(1)?;
    assert_eq!(
        ids(&vectors.search(&[1.0, 0.1], 3, Metric::Cosine)?),
        [2, 3]
    );
    Ok(())
}

#[test]
fn rolled_back_vector_writes_never_reach_a_warm_search() -> Result<(), Error> {
    let store = store();
    store.vectors("v").set(1, &[0.0, 1.0])?;
    assert_eq!(
        store.vectors("v").search(&[1.0, 0.0], 5, Metric::L2)?.len(),
        1
    );

    let result: Result<(), Error> = store.write(|tx| {
        let mut v = tx.vectors("v");
        v.set(2, &[1.0, 0.0])?;
        assert_eq!(ids(&v.search(&[1.0, 0.0], 5, Metric::L2)?), [2, 1]);
        Err(Error::Aborted {
            detail: "no".into(),
        })
    });
    assert!(result.is_err());
    assert_eq!(
        ids(&store.vectors("v").search(&[1.0, 0.0], 5, Metric::L2)?),
        [1]
    );

    store.vectors("v").set(5, &[0.5, 0.5])?;
    assert_eq!(
        ids(&store.vectors("v").search(&[1.0, 0.0], 5, Metric::L2)?),
        [5, 1]
    );
    Ok(())
}

#[test]
fn snapshot_search_ignores_a_newer_warm_index() -> Result<(), Error> {
    let store = store();
    store.vectors("v").set(1, &[1.0, 0.0])?;
    let snapshot = store.snapshot();
    store.vectors("v").set(2, &[1.0, 0.0])?;
    assert_eq!(
        ids(&store.vectors("v").search(&[1.0, 0.0], 5, Metric::L2)?),
        [1, 2]
    );

    let old = snapshot.read(|tx| tx.vectors("v").search(&[1.0, 0.0], 5, Metric::L2))?;
    assert_eq!(ids(&old), [1]);

    store.vectors("v").set(3, &[1.0, 0.0])?;
    assert_eq!(
        ids(&store.vectors("v").search(&[1.0, 0.0], 5, Metric::L2)?),
        [1, 2, 3]
    );
    Ok(())
}

#[test]
fn warm_index_matches_brute_force_through_random_changes() -> Result<(), Error> {
    let store = store();
    let mut model: std::collections::BTreeMap<u64, Vec<f32>> = std::collections::BTreeMap::new();
    let mut seed = 0x9E37_79B9_7F4A_7C15u64;
    let mut next = move || {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        seed
    };
    for step in 0..600 {
        let id = next() % 60;
        if next() % 4 == 0 {
            let removed = store.vectors("v").remove(id)?;
            assert_eq!(removed, model.remove(&id).is_some());
        } else {
            let vector: Vec<f32> = (0..12)
                .map(|_| (next() % 1000) as f32 / 500.0 - 1.0)
                .collect();
            store.vectors("v").set(id, &vector)?;
            model.insert(id, vector);
        }
        if step % 7 == 0 {
            let query: Vec<f32> = (0..12)
                .map(|_| (next() % 1000) as f32 / 500.0 - 1.0)
                .collect();
            let got = store.vectors("v").search(&query, 5, Metric::L2)?;
            let mut want: Vec<(f32, u64)> = model
                .iter()
                .map(|(&id, v)| {
                    let d: f32 = query.iter().zip(v).map(|(a, b)| (a - b) * (a - b)).sum();
                    (d.sqrt(), id)
                })
                .collect();
            want.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
            assert_eq!(got.len(), want.len().min(5));
            for (hit, (distance, _)) in got.iter().zip(&want) {
                assert!((hit.distance - distance).abs() < 1e-4, "step {step}");
            }
        }
    }
    Ok(())
}

#[test]
fn large_warm_index_search_runs_in_parallel_and_stays_exact() -> Result<(), Error> {
    let store = store();
    let dims = 64;
    let make = |id: u64| -> Vec<f32> {
        (0..dims)
            .map(|d| (((id * 13 + d as u64 * 7) % 89) as f32 / 89.0) - 0.5)
            .collect()
    };
    store.write(|tx| {
        let mut v = tx.vectors("big");
        for id in 0..3000 {
            v.set(id, &make(id))?;
        }
        Ok(())
    })?;
    let query = make(12345);
    let cold = store.vectors("big").search(&query, 20, Metric::Cosine)?;
    let warm = store.vectors("big").search(&query, 20, Metric::Cosine)?;
    assert_eq!(cold, warm);
    let qn = query.iter().map(|x| x * x).sum::<f32>().sqrt();
    let mut want: Vec<(f32, u64)> = (0..3000)
        .map(|id| {
            let v = make(id);
            let vn = v.iter().map(|x| x * x).sum::<f32>().sqrt();
            let dot: f32 = query.iter().zip(&v).map(|(a, b)| a * b).sum();
            (1.0 - dot / (qn * vn), id)
        })
        .collect();
    want.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
    for (hit, (distance, _)) in warm.iter().zip(&want) {
        assert!((hit.distance - distance).abs() < 1e-5);
    }
    Ok(())
}
