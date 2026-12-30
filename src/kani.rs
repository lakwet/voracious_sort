//! Proofs for the Kani model checker (`cargo kani --lib --features kani_proofs`): each harness
//! states a property of a piece of the sort for every input up to a small
//! size, which Kani checks exhaustively (bounded model checking), together
//! with the absence of panics, overflows and out-of-bounds accesses. Built
//! only under `cfg(kani)` and this feature: no cost for the library.

use crate::engines::counting::fill_run;

/// `fill_run` writes the runs of a counting sort with blocks of 16 copies
/// that may spill past a run's end, the next runs overwriting the spill:
/// for 4 runs of any lengths filling 40 keys, the result is every run in
/// order, and no write leaves the slice.
#[kani::proof]
#[kani::unwind(42)]
fn fill_run_writes_every_run_in_order() {
    const N: usize = 40;
    let counts: [u8; 4] = kani::any();
    let total: usize = counts.iter().map(|&c| c as usize).sum();
    kani::assume(total == N);
    let mut keys = [0u8; N];
    let mut start = 0;
    for (i, &c) in counts.iter().enumerate() {
        fill_run(&mut keys, start, c as usize, i as u8 + 1);
        start += c as usize;
    }
    let mut p = 0;
    for (i, &c) in counts.iter().enumerate() {
        for _ in 0..c {
            assert!(keys[p] == i as u8 + 1);
            p += 1;
        }
    }
}

/// `write_short_runs` writes 8 keys per run without looking at its length, the next runs
/// overwriting the surplus: for 4 runs of any lengths filling 40 keys, every run in order, and
/// no write leaves the slice (the lengths split in any way between the two tables).
#[kani::proof]
#[kani::unwind(42)]
fn write_short_runs_writes_every_run_in_order() {
    use crate::pipelines::devour::chain32::cu32::write_short_runs;
    const N: usize = 40;
    let counts: [[u8; 4]; 2] = kani::any();
    let run = |i: usize| counts[0][i] as usize + counts[1][i] as usize;
    kani::assume((0..4).map(run).sum::<usize>() == N);
    let [a, b] = counts.map(|t| t.map(|c| c as u32));
    let mut keys = [0u32; N];
    write_short_runs(&mut keys, 7, 4, &a, &b);
    let mut p = 0;
    for i in 0..4 {
        for _ in 0..run(i) {
            assert!(keys[p] == 7 + i as u32);
            p += 1;
        }
    }
}

/// The DLSD's digit layout (`Layout::new`, 64-bit keys; the 32-bit modules
/// run the same code) for every key width `top`, prefix and size: digits of
/// 1 to 12 bits that cover the top bit, the lowest digit inside the key
/// (the histograms and the passes take the same digit with one shift: the
/// passes' unchecked writes rely on it), exact when its base is 0, and from
/// `WHOLE_KEY_MIN` keys never a prefix as many passes long as the whole key
/// and still inexact.
#[kani::proof]
fn dlsd_layout_covers_the_key() {
    use crate::engines::dlsd::du64::Layout;
    use crate::engines::dlsd::{MAX_DIGIT_BITS, SMALL, WHOLE_KEY_DIGIT, WHOLE_KEY_MIN};
    let top: u32 = kani::any();
    let prefix: u32 = kani::any();
    let n: usize = kani::any();
    kani::assume(1 <= top && top <= 64 && 1 <= prefix && prefix <= top && n > SMALL);
    let l = Layout::new(prefix, top, n);
    assert!(1 <= l.width && l.width <= MAX_DIGIT_BITS);
    assert!(l.digits >= 1 && l.buckets == 1 << l.width);
    assert!(l.base + l.digits as u32 * l.width >= top);
    assert!(l.base + (l.digits as u32 - 1) * l.width < top);
    assert!(l.exact == (l.base == 0));
    if n >= WHOLE_KEY_MIN && l.digits == top.div_ceil(WHOLE_KEY_DIGIT) as usize {
        assert!(l.exact);
    }
}

/// `dlsd_layout_covers_the_key` for 32-bit keys (`du32`): the same
/// properties for every key width up to 32 bits.
#[kani::proof]
fn dlsd_layout_covers_the_key_32() {
    use crate::engines::dlsd::du32::Layout;
    use crate::engines::dlsd::{MAX_DIGIT_BITS, SMALL, WHOLE_KEY_DIGIT, WHOLE_KEY_MIN};
    let top: u32 = kani::any();
    let prefix: u32 = kani::any();
    let n: usize = kani::any();
    kani::assume(1 <= top && top <= 32 && 1 <= prefix && prefix <= top && n > SMALL);
    let l = Layout::new(prefix, top, n);
    assert!(1 <= l.width && l.width <= MAX_DIGIT_BITS);
    assert!(l.digits >= 1 && l.buckets == 1 << l.width);
    assert!(l.base + l.digits as u32 * l.width >= top);
    assert!(l.base + (l.digits as u32 - 1) * l.width < top);
    assert!(l.exact == (l.base == 0));
    if n >= WHOLE_KEY_MIN && l.digits == top.div_ceil(WHOLE_KEY_DIGIT) as usize {
        assert!(l.exact);
    }
}

/// The reduced-buffer LSD (a 2 + 2-bit instance of the same code): no
/// access leaves its tables, its buffer or the keys whatever the keys and
/// `min` (a key outside the span is masked, sorted wrong but in bounds), and
/// keys within the span come out sorted.
#[kani::proof]
#[kani::unwind(10)]
fn reduced_lsd_stays_in_bounds() {
    let mut keys: [u32; 5] = kani::any();
    let min: u32 = kani::any();
    let in_span = keys.iter().all(|&k| k.wrapping_sub(min) < 16);
    let before = keys;
    crate::engines::lsd::reduced::kani_lsd_2_2(&mut keys, min);
    if in_span {
        assert!(keys.windows(2).all(|w| w[0].wrapping_sub(min) <= w[1].wrapping_sub(min)));
        // A permutation: each key as many times as in the input.
        for &k in before.iter() {
            let a = before.iter().filter(|&&x| x == k).count();
            let b = keys.iter().filter(|&&x| x == k).count();
            assert!(a == b);
        }
    }
}

/// The bounds of the short arrays (`short_scan` then `short_bounds`, u32
/// and i32): when they are given, every key lies within them, for arrays of
/// any length. The scan folds each key into ORs and a maximum, so the scan
/// of `[e0, e]` with arbitrary bits ORed in and an arbitrary maximum stands
/// for every array holding `e0` first and `e` anywhere (the other keys only
/// add bits or raise the maximum). The count paths and the short radix
/// index their tables by these bounds; a key 2^31 or more above the first
/// one fell outside them in 2.1.9 and 2.1.10.
#[kani::proof]
#[kani::unwind(3)]
fn short_bounds_hold_every_key() {
    use crate::pipelines::devour::chain32::{ci32, cu32};
    let pair: [u32; 2] = kani::any();
    let (more_up, more_down, more_below, more_max): (u32, u32, bool, u32) = kani::any();
    // A key's share of `up` (a distance below 2^31) and of `down` (the
    // complement of a distance of 2^31 or more) never has the top bit.
    kani::assume(more_up >> 31 == 0 && more_down >> 31 == 0);
    let (up, down, e0, below, max) = cu32::short_scan(&pair);
    let (up, down, below, max) =
        (up | more_up, down | more_down, below | more_below, max.max(more_max));
    if let Some((lo, hi)) = cu32::short_bounds(up, down, e0, below, max) {
        assert!(lo <= pair[1] && pair[1] <= hi);
    }
    let (up, down, e0, below, max) = ci32::short_scan(&pair);
    let (up, down, below, max) =
        (up | more_up, down | more_down, below | more_below, max.max(more_max));
    if let Some((lo, hi)) = ci32::short_bounds(up, down, e0, below, max) {
        let e = pair[1] ^ 0x8000_0000;
        assert!(lo <= e && e <= hi);
    }
}

/// `flip_negatives` (f64 raw bits on ARM with 4 KiB pages): for every two
/// bit patterns (NaNs of both signs, signed zeros, infinities, subnormals),
/// the flipped keys compare as `i64` exactly as the floats do by
/// `f64::total_cmp`, so the chain sorts them in the float order.
#[kani::proof]
fn f64_flip_gives_the_total_order() {
    use crate::pipelines::ravenous::f64::flip_negatives;
    let (a, b): (u64, u64) = (kani::any(), kani::any());
    let mut k = [a as i64, b as i64];
    flip_negatives(&mut k);
    assert!(k[0].cmp(&k[1]) == f64::from_bits(a).total_cmp(&f64::from_bits(b)));
    // Its own inverse: flipped twice, the raw bits back.
    flip_negatives(&mut k);
    assert!(k == [a as i64, b as i64]);
}
