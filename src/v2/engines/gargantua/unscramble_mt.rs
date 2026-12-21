//! The un-scramble by copies on T threads. The moves of `unscramble` split
//! into disjoint paths: chains (from a free array slot to an auxiliary
//! slot) and pure cycles. Each phase (the chains, then the cycles, once
//! every auxiliary slot is free) cuts its paths into segments of about
//! (copies / T) copies per thread, in order.
//!
//! A segment moves slots `dst[0..m]`: dst[i] gets the slice of dst[i + 1],
//! dst[m - 1] the one of `last`. Where a path is cut, the next segment
//! first saves its own first slot into a temporary slot (all saves before a
//! barrier), and the previous segment's last copy reads that temporary: so
//! a thread writes only its own segments' slots and reads only those, its
//! temporaries and an auxiliary chain end. A cycle left whole is rotated
//! through the thread's private temporary, as in `unscramble`.

use std::sync::Barrier;

use super::slots::{Slots, Space};
use super::unscramble::sources;

/// A path of moves: its destinations in order, and what the last one reads
/// (`Some`: an auxiliary chain end; `None`: a cycle, back to dst[0]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Path {
    pub(super) dst: Vec<u32>,
    pub(super) end: Option<u32>,
}

/// One thread's share of a path.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Segment {
    pub(super) dst: Vec<u32>,
    /// Before the barrier: dst[0]'s slice saved into this temporary.
    pub(super) save: Option<u32>,
    /// What the last destination reads; `None`: a whole cycle, through the
    /// thread's private temporary.
    pub(super) last: Option<u32>,
}

/// The paths of `src` (one slot per output slice of the array's full
/// slots): the chains, then the cycles (a slice already home is no path).
pub(super) fn paths(src: &[u32]) -> (Vec<Path>, Vec<Path>) {
    let full = src.len();
    let used = sources(src);
    let mut seen = vec![false; full];
    let mut chains = Vec::new();
    for p in (0..full).filter(|&p| !used[p]) {
        let mut dst = vec![p as u32];
        seen[p] = true;
        let mut s = src[p] as usize;
        while s < full {
            seen[s] = true;
            dst.push(s as u32);
            s = src[s] as usize;
        }
        chains.push(Path { dst, end: Some(s as u32) });
    }
    let mut cycles = Vec::new();
    for j in 0..full {
        if seen[j] || src[j] as usize == j {
            continue;
        }
        let mut dst = vec![j as u32];
        seen[j] = true;
        let mut s = src[j] as usize;
        while s != j {
            seen[s] = true;
            dst.push(s as u32);
            s = src[s] as usize;
        }
        cycles.push(Path { dst, end: None });
    }
    (chains, cycles)
}

/// Each path's cut into (start, end, thread) runs, about `cap` copies per
/// thread of `t`, in order; a cut only while `temps` has the slots it needs
/// (a chain: one per cut; a cycle: one per segment), else the path whole.
pub(super) fn plan(paths: &[Path], t: usize, temps: &mut Vec<u32>) -> Vec<Vec<Segment>> {
    let total: usize = paths.iter().map(|p| p.dst.len()).sum();
    let cap = total.div_ceil(t).max(1);
    let mut out = vec![Vec::new(); t];
    let (mut th, mut room) = (0, cap);
    for path in paths {
        let (th0, room0) = (th, room);
        let runs = cut(path.dst.len(), t, cap, &mut th, &mut room);
        let need = match path.end {
            Some(_) => runs.len() - 1,
            None if runs.len() == 1 => 0,
            None => runs.len(),
        };
        if need > temps.len() {
            (th, room) = (th0, room0.saturating_sub(path.dst.len()));
            out[th0].push(Segment { dst: path.dst.clone(), save: None, last: path.end });
            continue;
        }
        let tmp = temps.split_off(temps.len() - need);
        // Segment i's temporary: tmp[i - 1] (a chain) or tmp[i] (a cycle).
        let temp = |i: usize| match path.end {
            Some(_) => i.checked_sub(1).map(|i| tmp[i]),
            None => (need > 0).then(|| tmp[i % runs.len()]),
        };
        for (i, &(a, b, th)) in runs.iter().enumerate() {
            let last = if i + 1 < runs.len() { temp(i + 1) } else { path.end.or(temp(0)) };
            out[th].push(Segment { dst: path.dst[a..b].to_vec(), save: temp(i), last });
        }
    }
    out
}

/// Cuts a path of `len` copies into runs for the threads from `th` on
/// (`room` copies left on it; `cap` a thread's share; the last thread takes
/// what remains).
fn cut(len: usize, t: usize, cap: usize, th: &mut usize, room: &mut usize)
-> Vec<(usize, usize, usize)> {
    let mut runs = Vec::new();
    let mut a = 0;
    while a < len {
        if *room == 0 && *th + 1 < t {
            (*th, *room) = (*th + 1, cap);
        }
        let take = if *th + 1 < t { (*room).min(len - a) } else { len - a };
        runs.push((a, a + take, *th));
        *room = room.saturating_sub(take);
        a += take;
    }
    runs
}

/// Moves every output slice home on `t` threads (as `unscramble`; `src` is
/// left as it was).
pub(super) fn unscramble_mt<T: Copy + Send>(slots: &mut Slots<'_, T>, src: &[u32], t: usize) {
    let full = slots.full();
    if slots.tail_len() > 0 {
        slots.store_tail(src[full]);
    }
    let src = &src[..full];
    let (chains, cycles) = paths(src);
    let total = slots.total();
    let used = sources_aux(src, full, total);
    // Chains: the auxiliary slots free from the start as temporaries.
    let mut temps: Vec<u32> =
        (full..total).filter(|&s| !used[s - full]).map(|s| s as u32).collect();
    let first = plan(&chains, t, &mut temps);
    // Cycles: every auxiliary slot is free by then; a private one per thread.
    let t2 = t.min(total - full);
    let private: Vec<u32> = (full..full + t2).map(|s| s as u32).collect();
    let mut temps: Vec<u32> = (full + t2..total).map(|s| s as u32).collect();
    let second = plan(&cycles, t2, &mut temps);
    let sp = slots.space();
    let barrier = Barrier::new(t);
    std::thread::scope(|s| {
        for th in 1..t {
            let (first, second, barrier) = (&first[th], second.get(th), &barrier);
            let tmp = private.get(th).copied();
            s.spawn(move || run(sp, first, second, tmp, barrier));
        }
        run(sp, &first[0], second.first(), private.first().copied(), &barrier);
    });
}

/// Which auxiliary slots hold a slice of `src` (ids `full` to `total`).
fn sources_aux(src: &[u32], full: usize, total: usize) -> Vec<bool> {
    let mut used = vec![false; total - full];
    for &s in src.iter().filter(|&&s| s as usize >= full) {
        used[s as usize - full] = true;
    }
    used
}

/// One thread: its chain segments, then (after every thread's chains) its
/// cycle segments (`private` its temporary).
fn run<T: Copy>(sp: Space<'_, T>, first: &[Segment], second: Option<&Vec<Segment>>,
                private: Option<u32>, barrier: &Barrier) {
    phase(sp, first, private, barrier);
    barrier.wait();
    phase(sp, second.map_or(&[][..], Vec::as_slice), private, barrier);
}

/// The saves, a barrier, the moves.
fn phase<T: Copy>(sp: Space<'_, T>, segs: &[Segment], private: Option<u32>, barrier: &Barrier) {
    for g in segs {
        if let Some(tmp) = g.save {
            // SAFETY: dst[0] is this segment's slot, written by no one before
            // the barrier; `tmp` is this segment's own free temporary.
            unsafe { sp.copy_slot(g.dst[0], tmp) }
        }
    }
    barrier.wait();
    for g in segs {
        let last = g.last.unwrap_or_else(|| {
            let tmp = private.expect("gargantua: a whole cycle without a temporary");
            // SAFETY: the thread's private temporary, free (no slice in an
            // auxiliary slot once the chains are done); dst[0] is this
            // thread's slot.
            unsafe { sp.copy_slot(g.dst[0], tmp) };
            tmp
        });
        for w in g.dst.windows(2) {
            // SAFETY: both slots are this segment's: written only by this
            // thread, w[1] read before its own turn as a destination.
            unsafe { sp.copy_slot(w[1], w[0]) }
        }
        // SAFETY: `last` is a temporary saved before the barrier, this
        // segment's private one, or an auxiliary chain end read by this
        // segment alone; the destination is this segment's slot.
        unsafe { sp.copy_slot(last, *g.dst.last().expect("gargantua: empty segment")) }
    }
}
