//! Unit tests of the two-ended merge kernels with a key function that
//! changes the record it reads (through a `RefCell`): each chain must read
//! only records still in place, never a copy another chain has moved out
//! (rebuilding the stale copy's `String` freed the live copy's buffer). Named
//! `miri_`: the CI's Miri runs take them (small arrays).

use std::cell::RefCell;

use super::*;
use crate::v2::testing::Rng;

/// A record owning heap memory, its key and its first position.
struct Rec {
    key: u64,
    pos: u32,
    s: RefCell<String>,
}

/// The key function: rebuilds the record's `String` at every call.
fn enc(r: &Rec) -> u128 {
    *r.s.borrow_mut() = format!("{}", r.pos);
    r.key as u128
}

/// Two sorted runs of `l` and `r` records with keys of `values` values
/// (ties across the runs, so stability shows).
fn two_runs(l: usize, r: usize, values: u64, seed: u64) -> Vec<Rec> {
    let mut g = Rng(seed);
    let mut run = |n: usize, from: u32| {
        let mut k: Vec<u64> = (0..n).map(|_| g.next() % values).collect();
        k.sort_unstable();
        k.into_iter()
            .zip(from..)
            .map(|(key, pos)| Rec { key, pos, s: RefCell::new(String::new()) })
            .collect::<Vec<Rec>>()
    };
    let mut a = run(l, 0);
    a.extend(run(r, l as u32));
    a
}

/// `merged` is the stable merge of `input`'s runs, every record whole.
fn check(what: &str, input: &[(u64, u32)], merged: &[Rec]) {
    let mut want = input.to_vec();
    want.sort_by_key(|x| x.0);
    assert_eq!(merged.len(), want.len(), "{}", what);
    for (r, &(key, pos)) in merged.iter().zip(&want) {
        assert!(r.key == key && r.pos == pos, "{}: order", what);
        let s = r.s.borrow();
        assert!(s.is_empty() || *s == format!("{}", pos), "{}: record {} damaged", what, pos);
    }
}

/// Runs `kernel` from a source vector into a destination vector (the
/// records moved bitwise: the source then holds none of them).
fn run(what: &str, a: Vec<Rec>, kernel: impl FnOnce(*const Rec, *mut Rec)) {
    let input: Vec<(u64, u32)> = a.iter().map(|r| (r.key, r.pos)).collect();
    let n = a.len();
    let mut src = std::mem::ManuallyDrop::new(a);
    let mut dst: Vec<Rec> = Vec::with_capacity(n);
    kernel(src.as_mut_ptr(), dst.as_mut_ptr());
    // SAFETY: the kernel moved the n records into `dst[..n]`; the source's
    // allocation is freed without dropping them.
    unsafe {
        dst.set_len(n);
        src.set_len(0);
        std::mem::ManuallyDrop::drop(&mut src);
    }
    check(what, &input, &dst);
}

const SHAPES: [(usize, usize, u64); 8] = [
    (1, 1, 2),
    (2, 3, 2),
    (7, 9, 4),
    (16, 16, 3),
    (40, 3, 8),
    (3, 40, 8),
    (100, 101, 1000),
    (257, 255, 5),
];

#[test]
fn miri_merge_into_b_reads_only_records_in_place() {
    for (i, &(l, r, v)) in SHAPES.iter().enumerate() {
        let a = two_runs(l, r, v, 73 + i as u64);
        // SAFETY: two runs [0, l) and [l, l + r) of `src`; `dst` holds l + r.
        run("merge_into_b", a, |s, d| unsafe { merge_into_b(s, d, 0, l, l + r, &enc) });
    }
}

#[test]
fn miri_merge_into_p4_reads_only_records_in_place() {
    for (i, &(l, r, v)) in SHAPES.iter().enumerate() {
        let a = two_runs(l, r, v, 79 + i as u64);
        // SAFETY: as above.
        run("merge_into_p4", a, |s, d| unsafe { merge_into_p4(s, d, 0, l, l + r, &enc) });
    }
}

#[test]
fn miri_merge_ext4_reads_only_records_in_place() {
    for (i, &(l, r, v)) in SHAPES.iter().enumerate() {
        let a = two_runs(l, r, v, 83 + i as u64);
        // SAFETY: the left run at `s`, the right one at `s + l`, `dst` apart.
        run("merge_ext4", a, |s, d| unsafe { merge_ext4(s, l, s.add(l), r, d, &enc) });
    }
}

#[test]
fn miri_merge2r_reads_only_records_in_place() {
    for (i, &(l, r, v)) in SHAPES.iter().enumerate() {
        let a = two_runs(l, r, v, 89 + i as u64);
        // SAFETY: as above, written from 0.
        run("merge2r", a, |s, d| unsafe { merge2r(s, d, (0, l), (l, l + r), 0, &enc) });
    }
}
