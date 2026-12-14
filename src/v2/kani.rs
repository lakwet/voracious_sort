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
