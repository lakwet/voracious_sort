use super::{locally_sorted, Sample};

/// `Sample::first` of no key: empty, nothing read (the first key asked is
/// `k - 1`); of three keys: three.
#[test]
fn sample_first_of_none() {
    let arr: Vec<u64> = (0..100).collect();
    let enc = |x: &u64| *x as u128;
    let s = Sample::new();
    assert!(s.first(&arr, &enc, 0).is_empty());
    assert_eq!(s.first(&arr, &enc, 3).len(), 3);
}

/// `locally_sorted` reads its 32 pairs inside the array at every length from
/// 2 keys (pair `j, j + 1`, `j` spread over `0..n - 1`): true on ascending
/// keys, false on descending ones.
#[test]
fn locally_sorted_every_small_length() {
    let enc = |x: &u32| *x as u128;
    for n in 2..=200u32 {
        let up: Vec<u32> = (0..n).collect();
        assert!(locally_sorted(&up, &enc), "{}", n);
        let down: Vec<u32> = (0..n).rev().collect();
        assert!(!locally_sorted(&down, &enc), "{}", n);
    }
}
