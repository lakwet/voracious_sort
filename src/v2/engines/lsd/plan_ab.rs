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
    match digits.len() {
        1 => sort_k::<1>(keys, digits),
        2 => sort_k::<2>(keys, digits),
        3 => sort_k::<3>(keys, digits),
        4 => sort_k::<4>(keys, digits),
        5 => sort_k::<5>(keys, digits),
        _ => sort_k::<6>(keys, digits),
    }
}

// Dev trial code: the tables indexed per digit as measured.
#[allow(clippy::needless_range_loop, clippy::chunks_exact_to_as_chunks)]
fn sort_k<const K: usize>(keys: &mut [u32], digits: &[(u32, u32)]) {
    let n = keys.len();
    let mut shift = [0u32; K];
    let mut mask = [0u32; K];
    for (t, &(s, w)) in digits.iter().enumerate() {
        shift[t] = s;
        mask[t] = (1u32 << w) - 1;
    }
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
            std::ptr::write_bytes(p.add(t) as *mut u32, 0, mask[t] as usize + 1);
            std::ptr::write_bytes(p2.add(t) as *mut u32, 0, mask[t] as usize + 1);
        }
        (&mut *store.as_mut_ptr(), &mut *store2.as_mut_ptr())
    };
    let mut quads = keys.chunks_exact(4);
    for q in &mut quads {
        for t in 0..K {
            // SAFETY: masked digits index a table of `mask + 1` counters.
            unsafe {
                let (ta, tb) = (tables.get_unchecked_mut(t), lane2.get_unchecked_mut(t));
                *ta.get_unchecked_mut(((q[0] >> shift[t]) & mask[t]) as usize) += 1;
                *tb.get_unchecked_mut(((q[1] >> shift[t]) & mask[t]) as usize) += 1;
                *ta.get_unchecked_mut(((q[2] >> shift[t]) & mask[t]) as usize) += 1;
                *tb.get_unchecked_mut(((q[3] >> shift[t]) & mask[t]) as usize) += 1;
            }
        }
    }
    for &k in quads.remainder() {
        for t in 0..K {
            tables[t][((k >> shift[t]) & mask[t]) as usize] += 1;
        }
    }
    for t in 0..K {
        for d in 0..=mask[t] as usize {
            tables[t][d] += lane2[t][d];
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
        let table = &mut tables[t][..mask[t] as usize + 1];
        // A digit equal in every key: no pass.
        if table[((first >> shift[t]) & mask[t]) as usize] as usize == n {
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
            let (s, m) = (shift[t], mask[t]);
            let dig = |k: u32| ((k >> s) & m) as usize;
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
