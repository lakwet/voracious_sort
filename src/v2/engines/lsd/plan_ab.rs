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
    let mut store = MaybeUninit::<[[u32; BUCKETS]; K]>::uninit();
    // SAFETY: each table's first `mask + 1` counters are zeroed before use,
    // and only those are read below.
    let tables = unsafe {
        let p = store.as_mut_ptr() as *mut [u32; BUCKETS];
        for t in 0..K {
            std::ptr::write_bytes(p.add(t) as *mut u32, 0, mask[t] as usize + 1);
        }
        &mut *store.as_mut_ptr()
    };
    let mut quads = keys.chunks_exact(4);
    for q in &mut quads {
        for t in 0..K {
            // SAFETY: masked digits index a table of `mask + 1` counters.
            unsafe {
                let tb = tables.get_unchecked_mut(t);
                *tb.get_unchecked_mut(((q[0] >> shift[t]) & mask[t]) as usize) += 1;
                *tb.get_unchecked_mut(((q[1] >> shift[t]) & mask[t]) as usize) += 1;
                *tb.get_unchecked_mut(((q[2] >> shift[t]) & mask[t]) as usize) += 1;
                *tb.get_unchecked_mut(((q[3] >> shift[t]) & mask[t]) as usize) += 1;
            }
        }
    }
    for &k in quads.remainder() {
        for t in 0..K {
            tables[t][((k >> shift[t]) & mask[t]) as usize] += 1;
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
            for i in 0..n {
                let k = *src.add(i);
                let at = table.get_unchecked_mut(((k >> s) & m) as usize);
                *dst.add(*at as usize) = k;
                *at += 1;
            }
        }
        in_keys = !in_keys;
    }
    if !in_keys {
        // SAFETY: the buffer was fully written by the last pass.
        keys.copy_from_slice(unsafe { std::slice::from_raw_parts(buf, n) });
    }
}
