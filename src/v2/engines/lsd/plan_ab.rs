//! Dev only (feature `ab`): an LSD on `u32` keys whose digits are given by
//! the caller (any positions, widths of 1 to 12 bits), for the radix grid of
//! `examples/ab_radix.rs`: which split of the bits to sort is the fastest,
//! per number of bits and array size. Histograms of every digit in one read,
//! digits equal in every key skipped, keys and buffer alternating.

use std::mem::MaybeUninit;

/// Widest digit (4096 buckets).
const MAX_WIDTH: u32 = 12;
/// Most digits in a plan.
const MAX_DIGITS: usize = 6;
const BUCKETS: usize = 1 << MAX_WIDTH;

/// Sorts `keys` by the digits `(shift, width)`, lowest first. The keys must
/// not vary outside the digits (else the order is only partial).
pub(crate) fn lsd_plan(keys: &mut [u32], digits: &[(u32, u32)]) {
    assert!(digits.len() <= MAX_DIGITS);
    assert!(digits.iter().all(|&(s, w)| (1..=MAX_WIDTH).contains(&w) && s + w <= 32));
    if keys.len() < 2 || digits.is_empty() {
        return;
    }
    let d: Vec<Digit> = digits.iter().map(|&(s, w)| Digit { s, m: (1 << w) - 1, s2: 0, m2: 0 }).collect();
    run::<false>(keys, &d);
}

/// One digit: `((k >> s) & m) | ((k >> s2) & m2)`, the second piece (`m2`
/// already shifted above the first) only in packed plans.
#[derive(Clone, Copy, Default)]
struct Digit {
    s: u32,
    m: u32,
    s2: u32,
    m2: u32,
}

fn run<const PACK: bool>(keys: &mut [u32], d: &[Digit]) {
    match d.len() {
        1 => sort_k::<1, PACK>(keys, d),
        2 => sort_k::<2, PACK>(keys, d),
        3 => sort_k::<3, PACK>(keys, d),
        4 => sort_k::<4, PACK>(keys, d),
        5 => sort_k::<5, PACK>(keys, d),
        _ => sort_k::<6, PACK>(keys, d),
    }
}

/// Trial (the user's idea): an LSD over the bits that vary only. The bits
/// equal in every key are left out of the digits without rewriting the keys:
/// each digit gathers up to two pieces of varying bits at the moment its
/// bucket is computed. `max_w`: widest digit; digits balanced.
pub(crate) fn lsd_packed(keys: &mut [u32], max_w: u32) {
    if keys.len() < 2 {
        return;
    }
    let first = keys[0];
    let mask = keys.iter().fold(0u32, |a, &k| a | (k ^ first));
    lsd_packed_mask(keys, mask, max_w);
}

/// Packed digits of `mask` (the bits that vary) and whether one needs two
/// pieces; `None` when a digit would need more than two pieces.
fn packed_digits(mask: u32, max_w: u32) -> Option<(Vec<Digit>, bool)> {
    let pop = mask.count_ones();
    let count = pop.div_ceil(max_w);
    let (mut d, mut bit, mut left, mut pack) = (Vec::new(), 0u32, pop, false);
    let next = |b: u32| b + (mask >> b).trailing_zeros();
    let run_len = |b: u32| (!(mask >> b)).trailing_zeros().min(32 - b);
    while left > 0 {
        let want = left.div_ceil(count.saturating_sub(d.len() as u32).max(1));
        let s = next(bit);
        let l1 = run_len(s).min(want);
        let mut g = Digit { s, m: (1 << l1) - 1, ..Digit::default() };
        bit = s + l1;
        let mut took = l1;
        if took < want {
            let s2 = next(bit);
            let l2 = run_len(s2).min(want - took);
            g.s2 = s2 - l1;
            g.m2 = ((1 << l2) - 1) << l1;
            took += l2;
            bit = s2 + l2;
            pack = true;
        }
        if took < want && left > took {
            return None;
        }
        d.push(g);
        left -= took;
    }
    Some((d, pack))
}

/// Passes of the packed LSD on `mask` when they are fewer than plain digits
/// from its lowest to its highest bit (`None` otherwise).
pub(crate) fn packed_saves(mask: u32, max_w: u32) -> Option<usize> {
    if mask == 0 {
        return None;
    }
    let span = 32 - mask.leading_zeros() - mask.trailing_zeros();
    let (d, _) = packed_digits(mask, max_w)?;
    (d.len() < span.div_ceil(max_w) as usize).then_some(d.len())
}

/// Passes of the packed LSD on `mask` when they are fewer than the LSD's
/// digits (windows of `max_w` bits from bit 0, constant ones skipped).
pub(crate) fn packed_saves_aligned(mask: u32, max_w: u32) -> Option<usize> {
    if mask == 0 {
        return None;
    }
    let m = (1u64 << max_w) - 1;
    let lsd = (0..32).step_by(max_w as usize).filter(|&s| (mask as u64 >> s) & m != 0).count();
    let plain = packed_saves(mask, max_w).unwrap_or_else(|| {
        (32 - mask.leading_zeros() - mask.trailing_zeros()).div_ceil(max_w) as usize
    });
    (plain < lsd).then_some(plain)
}

/// `lsd_packed` with the mask of the varying bits known.
pub(crate) fn lsd_packed_mask(keys: &mut [u32], mask: u32, max_w: u32) {
    let pop = mask.count_ones();
    if pop == 0 {
        return;
    }
    let (d, pack) = packed_digits(mask, max_w).unwrap_or((Vec::new(), false));
    // Too many pieces to save a pass: plain balanced digits from the lowest
    // to the highest varying bit.
    let low = mask.trailing_zeros();
    let span = 32 - mask.leading_zeros() - low;
    let plain = span.div_ceil(max_w);
    if d.is_empty() || d.len() >= plain as usize {
        let mut digits = Vec::new();
        let (mut at, mut left) = (low, span);
        for r in (1..=plain).rev() {
            let w = left.div_ceil(r);
            digits.push((at, w));
            at += w;
            left -= w;
        }
        lsd_plan(keys, &digits);
        return;
    }
    if pack { run::<true>(keys, &d) } else { run::<false>(keys, &d) }
}

fn sort_k<const K: usize, const PACK: bool>(keys: &mut [u32], d: &[Digit]) {
    let n = keys.len();
    let mut shift = [0u32; K];
    let mut mask = [0u32; K];
    let mut shift2 = [0u32; K];
    let mut mask2 = [0u32; K];
    for (t, g) in d.iter().enumerate() {
        shift[t] = g.s;
        mask[t] = g.m;
        shift2[t] = g.s2;
        mask2[t] = g.m2;
    }
    let dg = |k: u32, t: usize| -> usize {
        let a = (k >> shift[t]) & mask[t];
        (if PACK { a | ((k >> shift2[t]) & mask2[t]) } else { a }) as usize
    };
    // K tables of 4096 counters on the stack (at most 96 KiB), only the
    // part each digit uses zeroed.
    // Two lanes of tables (consecutive keys alternate: repeated digits do
    // not wait on one counter), summed into the first.
    let mut store = MaybeUninit::<[[u32; BUCKETS]; K]>::uninit();
    let mut store2 = MaybeUninit::<[[u32; BUCKETS]; K]>::uninit();
    // SAFETY: each table's first `mask + 1` counters are zeroed before use,
    // and only those are read below.
    let (tables, lane2) = unsafe {
        let p = store.as_mut_ptr() as *mut [u32; BUCKETS];
        let p2 = store2.as_mut_ptr() as *mut [u32; BUCKETS];
        for t in 0..K {
            std::ptr::write_bytes(p.add(t) as *mut u32, 0, (mask[t] | mask2[t]) as usize + 1);
            std::ptr::write_bytes(p2.add(t) as *mut u32, 0, (mask[t] | mask2[t]) as usize + 1);
        }
        (&mut *store.as_mut_ptr(), &mut *store2.as_mut_ptr())
    };
    let mut quads = keys.chunks_exact(4);
    for q in &mut quads {
        for t in 0..K {
            // SAFETY: masked digits index a table of `mask + 1` counters.
            unsafe {
                let (ta, tb) = (tables.get_unchecked_mut(t), lane2.get_unchecked_mut(t));
                *ta.get_unchecked_mut(dg(q[0], t)) += 1;
                *tb.get_unchecked_mut(dg(q[1], t)) += 1;
                *ta.get_unchecked_mut(dg(q[2], t)) += 1;
                *tb.get_unchecked_mut(dg(q[3], t)) += 1;
            }
        }
    }
    for &k in quads.remainder() {
        for t in 0..K {
            tables[t][dg(k, t)] += 1;
        }
    }
    for t in 0..K {
        for x in 0..=(mask[t] | mask2[t]) as usize {
            tables[t][x] += lane2[t][x];
        }
    }
    let mut buffer: Vec<MaybeUninit<u32>> = Vec::with_capacity(n);
    // SAFETY: `MaybeUninit` needs no initialization; every slot is written by
    // the first pass before it is read.
    unsafe { buffer.set_len(n) };
    let buf = buffer.as_mut_ptr() as *mut u32;
    let mut in_keys = true;
    let first = keys[0];
    for t in 0..K {
        let table = &mut tables[t][..(mask[t] | mask2[t]) as usize + 1];
        // A digit equal in every key: no pass.
        if table[dg(first, t)] as usize == n {
            continue;
        }
        let mut sum = 0u32;
        for c in table.iter_mut() {
            let v = *c;
            *c = sum;
            sum += v;
        }
        // SAFETY: the source holds n initialized keys (the input, or the
        // buffer fully written by the previous pass); the heads are the
        // prefix sums of this digit over the same keys, so each of the n
        // destination slots is written once; source and destination differ.
        unsafe {
            let (src, dst): (*const u32, *mut u32) =
                if in_keys { (keys.as_ptr(), buf) } else { (buf as *const u32, keys.as_mut_ptr()) };
            let dig = |k: u32| dg(k, t);
            // Four keys read before any write; four in one bucket: one
            // counter update (as the library's scatter).
            let mut i = 0;
            while i + 4 <= n {
                let (a, b, c, d) = (*src.add(i), *src.add(i + 1), *src.add(i + 2), *src.add(i + 3));
                let (da, db, dc, dd) = (dig(a), dig(b), dig(c), dig(d));
                if da == db && db == dc && dc == dd {
                    let h = table.get_unchecked_mut(da);
                    let p = *h as usize;
                    *h += 4;
                    let w = dst.add(p);
                    w.write(a);
                    w.add(1).write(b);
                    w.add(2).write(c);
                    w.add(3).write(d);
                } else {
                    let pa = *table.get_unchecked(da);
                    *table.get_unchecked_mut(da) += 1;
                    let pb = *table.get_unchecked(db);
                    *table.get_unchecked_mut(db) += 1;
                    let pc = *table.get_unchecked(dc);
                    *table.get_unchecked_mut(dc) += 1;
                    let pd = *table.get_unchecked(dd);
                    *table.get_unchecked_mut(dd) += 1;
                    dst.add(pa as usize).write(a);
                    dst.add(pb as usize).write(b);
                    dst.add(pc as usize).write(c);
                    dst.add(pd as usize).write(d);
                }
                i += 4;
            }
            while i < n {
                let k = *src.add(i);
                let at = table.get_unchecked_mut(dig(k));
                *dst.add(*at as usize) = k;
                *at += 1;
                i += 1;
            }
        }
        in_keys = !in_keys;
    }
    if !in_keys {
        // SAFETY: the buffer was fully written by the last pass.
        keys.copy_from_slice(unsafe { std::slice::from_raw_parts(buf, n) });
    }
}

/// Trial (the user's idea, the engine corrected after the histogram): count
/// the top 11 bits of `key - min` first; when few buckets hold keys (packs:
/// Clusters, Bimodal), one pass on those bits, then each bucket sorted on
/// its own range (narrower: fewer digits). Else the LSD over the varying bits
/// (both through `pack_ab`, the copy of the library's LSD).
/// `occupied_max`: most occupied buckets (in 1/1024 of n) for the MSD pass.
pub(crate) fn hist_msd(keys: &mut [u32], occupied_max: usize) {
    let n = keys.len();
    if n < 64 {
        keys.sort_unstable();
        return;
    }
    let (mut min, mut max, mut var) = (u32::MAX, 0u32, 0u32);
    let first = keys[0];
    for &k in keys.iter() {
        min = min.min(k);
        max = max.max(k);
        var |= k ^ first;
    }
    let span = 32 - (max - min).leading_zeros();
    if span <= 11 {
        super::pack_ab::pu32::lsd(keys, var);
        return;
    }
    const TOP: u32 = 11;
    let sh = span - TOP;
    let mut counts = vec![0u32; 1 << TOP];
    for &k in keys.iter() {
        counts[((k - min) >> sh) as usize] += 1;
    }
    let occupied = counts.iter().filter(|&&c| c != 0).count();
    if occupied * 1024 > occupied_max * n {
        super::pack_ab::pu32::lsd(keys, var);
        return;
    }
    // One pass on the top bits into the buffer, then back bucket by bucket.
    let mut heads = vec![0usize; (1 << TOP) + 1];
    for i in 0..1 << TOP {
        heads[i + 1] = heads[i] + counts[i] as usize;
    }
    let mut buf = vec![0u32; n];
    let mut at = heads.clone();
    for &k in keys.iter() {
        let d = ((k - min) >> sh) as usize;
        buf[at[d]] = k;
        at[d] += 1;
    }
    keys.copy_from_slice(&buf);
    for i in 0..1 << TOP {
        let b = &mut keys[heads[i]..heads[i + 1]];
        if b.len() <= 64 {
            b.sort_unstable();
        } else {
            let f = b[0];
            let m = b.iter().fold(0u32, |a, &k| a | (k ^ f));
            super::pack_ab::pu32::lsd(b, m);
        }
    }
}
