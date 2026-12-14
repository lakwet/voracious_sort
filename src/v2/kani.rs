//! Proofs for the Kani model checker (`cargo kani --lib`): each harness
//! states a property of a piece of the sort for every input up to a small
//! size, which Kani checks exhaustively (bounded model checking), together
//! with the absence of panics, overflows and out-of-bounds accesses. Built
//! only under `cfg(kani)`: no cost for the library.

use crate::v2::engines::counting::fill_run;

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

/// The DLSD's digit layout (`Layout::new`, 64-bit keys; the 32-bit modules
/// run the same code) for every key width `top`, prefix and size: digits of
/// 1 to 12 bits that cover the top bit, the lowest digit inside the key
/// (the histograms and the passes take the same digit with one shift: the
/// passes' unchecked writes rely on it), exact when its base is 0, and from
/// `WHOLE_KEY_MIN` keys never a prefix as many passes long as the whole key
/// and still inexact.
#[kani::proof]
fn dlsd_layout_covers_the_key() {
    use crate::v2::engines::dlsd::du64::Layout;
    let top: u32 = kani::any();
    let prefix: u32 = kani::any();
    let n: usize = kani::any();
    kani::assume(1 <= top && top <= 64 && 1 <= prefix && prefix <= top && n >= 65);
    let l = Layout::new(prefix, top, n);
    assert!(1 <= l.width && l.width <= 12);
    assert!(l.digits >= 1 && l.buckets == 1 << l.width);
    assert!(l.base + l.digits as u32 * l.width >= top);
    assert!(l.base + (l.digits as u32 - 1) * l.width < top);
    assert!(l.exact == (l.base == 0));
    if n >= 4 << 11 && l.digits == top.div_ceil(11) as usize {
        assert!(l.exact);
    }
}
