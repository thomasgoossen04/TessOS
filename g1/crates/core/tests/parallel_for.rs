//! Usage tests for `parallel_for!`: every source form, the index binding and each reduction.

use g1_core::parallel_for;

#[test]
fn range_runs_every_iteration() {
    let mut sum = 0usize;
    parallel_for!(i in 0..1000 reduce(+: sum) {
        sum += i;
    });
    assert_eq!(sum, 499_500);
}

#[test]
fn mutable_slice_updates_every_item() {
    let mut items = vec![1u32; 5000];
    parallel_for!(x in &mut items {
        *x += 1;
    });
    assert!(items.iter().all(|&x| x == 2));
}

#[test]
fn index_binding_matches_the_position() {
    let mut items = vec![0usize; 3000];
    parallel_for!(i, x in &mut items {
        *x = i;
    });
    assert!(items.iter().enumerate().all(|(i, &x)| i == x));

    let mut mismatches = 0u32;
    parallel_for!(i, x in &items reduce(+: mismatches) {
        if *x != i {
            mismatches += 1;
        }
    });
    assert_eq!(mismatches, 0);
}

#[test]
fn shared_slice_with_min_and_max() {
    let items: Vec<i64> = (-500..500).map(|x| x * 3).collect();
    let mut low = i64::MAX;
    let mut high = i64::MIN;
    parallel_for!(x in &items reduce(min: low, max: high) {
        if *x < low { low = *x; }
        if *x > high { high = *x; }
    });
    assert_eq!((low, high), (-1500, 1497));
}

#[test]
fn product_and_bitwise_reductions() {
    let mut product = 1u64;
    let mut ones = 0u32;
    let mut all = u32::MAX;
    let mut xor = 0u32;
    parallel_for!(i in 1..21 reduce(*: product, |: ones, &: all, ^: xor) {
        product *= i as u64;
        ones |= 1 << i;
        all &= !(1 << i);
        xor ^= i as u32;
    });
    assert_eq!(product, (1..21u64).product::<u64>());
    assert_eq!(ones, (1..21).fold(0, |a, i| a | 1 << i));
    assert_eq!(all, (1..21).fold(u32::MAX, |a, i| a & !(1 << i)));
    assert_eq!(xor, (1..21).fold(0, |a, i| a ^ i));
}

#[test]
fn bool_reductions() {
    let items: Vec<u32> = (0..100).collect();
    let mut any_big = false;
    let mut all_small = true;
    parallel_for!(x in &items reduce(||: any_big, &&: all_small) {
        any_big = any_big || *x > 98;
        all_small = all_small && *x < 50;
    });
    assert!(any_big);
    assert!(!all_small);
}

#[test]
fn reduction_adds_to_the_starting_value() {
    let mut total = 100u64;
    parallel_for!(_i in 0..10 reduce(+: total) {
        total += 1;
    });
    assert_eq!(total, 110);
}

#[test]
fn continue_skips_an_item_and_inner_loops_may_break() {
    let mut count = 0u32;
    parallel_for!(i in 0..100 reduce(+: count) {
        if i % 2 == 0 {
            continue;
        }
        for j in 0..10 {
            if j == 3 {
                break;
            }
            count += 1;
        }
    });
    assert_eq!(count, 150);
}

#[test]
fn closures_in_the_body_may_return() {
    let mut total = 0u32;
    parallel_for!(i in 0..10 reduce(+: total) {
        let half = |n: u32| { if n == 0 { return 0; } n / 2 };
        total += half(i as u32);
    });
    assert_eq!(total, 20);
}

#[test]
fn patterns_destructure_items() {
    let pairs: Vec<(u32, u32)> = (0..100).map(|i| (i, i * 2)).collect();
    let mut sum = 0u32;
    parallel_for!(&(a, b) in &pairs reduce(+: sum) {
        sum += a + b;
    });
    assert_eq!(sum, 3 * 4950);
}

#[test]
fn slice_parameters_work_without_an_extra_borrow() {
    fn total(items: &[u32]) -> u32 {
        let mut sum = 0;
        parallel_for!(x in items reduce(+: sum) { sum += x; });
        sum
    }
    fn double(items: &mut [u32]) {
        parallel_for!(x in &mut *items { *x *= 2; });
    }
    let mut items = vec![1, 2, 3];
    double(&mut items);
    assert_eq!(total(&items), 12);
}
