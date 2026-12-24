//! Showcase of `g1-core` primitives accessed through the `g1` umbrella crate.

#![allow(clippy::print_stdout)]

g1::bitflags! {
    struct Flags: u8 {
        const ACTIVE = 1 << 0;
        const VISIBLE = 1 << 1;
        const SOLID = 1 << 2;
    }
}

g1::error! {
    enum AppError {
        MissingEntity { id: u32 } => "entity {id} not found",
    }
}

#[derive(Debug)]
struct Entity {
    name: &'static str,
    flags: Flags,
}

fn find_entity(pool: &g1::Pool<Entity>, handle: g1::Handle<Entity>) -> Result<&Entity, AppError> {
    pool.get(handle).ok_or(AppError::MissingEntity {
        id: handle.index() as u32,
    })
}

fn main() {
    let watch = g1::Stopwatch::start();

    let mut rng = g1::Rng::new(42);
    let mut values: Vec<f64> = (0..10_000).map(|_| rng.f64()).collect();
    let mut sum = 0.0;
    g1::time!("parallel_for", {
        g1::parallel_for!(v in &mut values reduce(+: sum) {
            *v *= 2.0;
            sum += *v;
        });
    });
    println!("parallel sum of {} scaled values: {sum:.2}", values.len());

    let (left, right) = g1::join(|| (1..=100u64).sum::<u64>(), || (101..=200u64).sum::<u64>());
    println!("join result: {left} + {right} = {}", left + right);

    let mut pool = g1::Pool::new();
    let player = pool.insert(Entity {
        name: "hero",
        flags: Flags::ACTIVE | Flags::VISIBLE | Flags::SOLID,
    });
    let crate_id = pool.insert(Entity {
        name: "crate",
        flags: Flags::VISIBLE | Flags::SOLID,
    });
    if let Ok(entity) = find_entity(&pool, player) {
        println!("pool lookup: {} ({:?})", entity.name, entity.flags);
    }
    pool.remove(crate_id);
    if let Err(err) = find_entity(&pool, crate_id) {
        println!("stale handle rejected: {err}");
    }

    let mut arena = g1::Arena::new();
    let label = arena.alloc_str("frame-0");
    let scratch = arena.alloc_slice_copy(&[4, 2, 9, 1]);
    scratch.sort();
    println!("arena {label}: sorted scratch = {scratch:?}");
    arena.reset();

    let mut scores: g1::HashMap<&str, u32> = g1::HashMap::default();
    scores.insert("alice", 10);
    scores.insert("bob", 25);
    println!(
        "scores: alice={:?}, bob={:?}",
        scores.get("alice"),
        scores.get("bob")
    );

    let counter = g1::Mutex::new(0u32);
    *counter.lock() += 1;
    println!("unpoisoned mutex value: {}", *counter.lock());

    println!("finished in {:.2} ms", watch.elapsed_ms());
}
