//! Heavy keys: a few keys holding much of the array (sparse data, heavy
//! hitters) set apart, the rest sorted, all put back in key order.

use std::mem::MaybeUninit;

use crate::v2::pipelines::famished::safety::{inconsistent_key, Moving};

/// Most heavy keys, and the share of the sample each must hold (1/10).
const HEAVY_MAX: usize = 8;
/// Keys in the spread sample.
const SAMPLE: usize = 256;
/// Shortest array the heavy step takes: the step's limit since 2.0.0 (a
/// literal until 2.1.12), kept as it was; not measured again.
pub(crate) const HEAVY_MIN: usize = 4096;

/// Heavy keys: a spread sample of 256 keys names the keys holding at least
/// a tenth of it (at most 8); when they hold at least 40 % of the sample,
/// one read counts them (giving up below 30 %, nothing moved). Then one
/// pass moves every record into a buffer (the other records first, each
/// heavy key's records in a block, all in their order: stable), the other
/// records are sorted, and one pass moves everything back in key order.
/// Two moves per record plus the sort of the rest.
pub(crate) fn heavy_keys<T, E: Fn(&T) -> u128>(
    arr: &mut [T],
    enc: &E,
    sample: &super::Sample,
    sort: &dyn Fn(&mut [T]),
) -> bool {
    let n = arr.len();
    if n < HEAVY_MIN {
        return false;
    }
    // Pre-test: 16 keys spread over the array; keys holding 40 % of it make
    // a repeat among them all but certain, distinct keys almost never.
    let mut few = [0u128; 16];
    for (i, k) in few.iter_mut().enumerate() {
        *k = enc(&arr[super::spread(i * 2 + 1, 32, n)]);
    }
    let mut repeat = false;
    for i in 0..16 {
        for j in i + 1..16 {
            repeat |= few[i] == few[j];
        }
    }
    if !repeat {
        return false;
    }
    let mut sample = sample.first(arr, enc, SAMPLE);
    sample.sort_unstable();
    let mut heavy: Vec<u128> = Vec::new();
    let mut held = 0;
    let mut i = 0;
    while i < SAMPLE {
        let j = i + sample[i..].partition_point(|&k| k == sample[i]);
        if (j - i) * 10 >= SAMPLE && heavy.len() < HEAVY_MAX {
            heavy.push(sample[i]);
            held += j - i;
        }
        i = j;
    }
    if heavy.is_empty() || held * 10 < SAMPLE * 4 {
        return false;
    }
    let h = heavy.len();
    let class = |k: u128| -> usize {
        let mut c = h;
        for (j, &v) in heavy.iter().enumerate() {
            c = if k == v { j } else { c };
        }
        c
    };
    // Counts: heavy keys 0..h (in key order), the others at h.
    let mut counts = [0usize; HEAVY_MAX + 1];
    for x in arr.iter() {
        counts[class(enc(x))] += 1;
    }
    let others = counts[h];
    // In u128: `10 * n` overflows a 32-bit usize from 429 million records.
    if ((n - others) as u128) * 10 < (n as u128) * 3 {
        return false;
    }
    if h == 1 {
        one_heavy(arr, enc, heavy[0], others, sort);
        return true;
    }
    // Buffer: the others first, then each heavy key's block.
    let mut heads = [0usize; HEAVY_MAX + 1];
    let mut at = others;
    for j in 0..h {
        heads[j] = at;
        at += counts[j];
    }
    heads[h] = 0;
    let mut buf: Vec<MaybeUninit<T>> = Vec::with_capacity(n);
    crate::v2::pipelines::famished::merge::prefault(&mut buf);
    // SAFETY: every record is copied once into the buffer: a write at n or
    // beyond, or a piece not filled to its end, aborts (`safety`: the key
    // function changed its mind), so the pieces cover 0..n exactly. The
    // others are sorted there as a slice of initialised records, the
    // places of the heavy keys among them found, then every record copied
    // once back into the array. The key function runs on the copies in the
    // buffer (the sort of the others, their places): they are the records
    // that come back, the array's are stale; a panic there aborts
    // (`Moving`), since the array would hand back stale copies (a record
    // the key function changed through a `RefCell`, freed memory).
    unsafe {
        let moving = Moving;
        let a = arr.as_mut_ptr();
        let b = buf.as_mut_ptr() as *mut T;
        for i in 0..n {
            let c = class(enc(&*a.add(i)));
            let at = heads[c];
            if at >= n {
                inconsistent_key();
            }
            b.add(at).write(std::ptr::read(a.add(i)));
            heads[c] += 1;
        }
        let mut end = others;
        if heads[h] != end {
            inconsistent_key();
        }
        for j in 0..h {
            end += counts[j];
            if heads[j] != end {
                inconsistent_key();
            }
        }
        let rest = std::slice::from_raw_parts_mut(b, others);
        sort(rest);
        // The others below each heavy key.
        let mut below = [0usize; HEAVY_MAX];
        let mut o = 0;
        for j in 0..h {
            o += rest[o..].partition_point(|x| enc(x) < heavy[j]);
            below[j] = o;
        }
        // Back: the others below each heavy key, then its block.
        let (mut o, mut d) = (0usize, 0usize);
        let mut block = others;
        for j in 0..h {
            std::ptr::copy_nonoverlapping(b.add(o), a.add(d), below[j] - o);
            d += below[j] - o;
            o = below[j];
            std::ptr::copy_nonoverlapping(b.add(block), a.add(d), counts[j]);
            d += counts[j];
            block += counts[j];
        }
        std::ptr::copy_nonoverlapping(b.add(o), a.add(d), others - o);
        moving.done();
    }
    true
}

/// One heavy key: its records compacted in place (forward, in order), the
/// others moved to a buffer of their size, sorted there, then the block
/// moved to its place and the others put around it.
fn one_heavy<T, E: Fn(&T) -> u128>(
    arr: &mut [T],
    enc: &E,
    key: u128,
    others: usize,
    sort: &dyn Fn(&mut [T]),
) {
    let n = arr.len();
    let c = n - others;
    let mut buf: Vec<MaybeUninit<T>> = Vec::with_capacity(others + 1);
    crate::v2::pipelines::famished::merge::prefault(&mut buf);
    // SAFETY: each record is written both to the array at `w <= i` (kept
    // when of the heavy key) and to the buffer at `o <= others` (kept
    // otherwise; checked, the buffer holds `others + 1`); the array slot `w`
    // was already read. At the end (`o == others` checked, else abort: the
    // key function changed its mind) the array holds the `c` heavy records
    // in order in 0..c, the buffer the others. The block is moved (memmove)
    // to its final place, the others copied around it: every record ends
    // once in the array. The array holds copies from the first write to the
    // last: a panic there aborts (`Moving`).
    unsafe {
        let moving = Moving;
        let a = arr.as_mut_ptr();
        let b = buf.as_mut_ptr() as *mut T;
        let (mut w, mut o) = (0usize, 0usize);
        for i in 0..n {
            // The key read in place: a copy held across `enc` would be
            // dropped by a panic.
            let is = enc(&*a.add(i)) == key;
            if o > others {
                inconsistent_key();
            }
            let x = std::ptr::read(a.add(i));
            b.add(o).write(std::ptr::read(&x));
            a.add(w).write(x);
            w += is as usize;
            o += !is as usize;
        }
        if o != others {
            inconsistent_key();
        }
        let rest = std::slice::from_raw_parts_mut(b, others);
        sort(rest);
        let below = rest.partition_point(|x| enc(x) < key);
        std::ptr::copy(a, a.add(below), c);
        std::ptr::copy_nonoverlapping(b, a, below);
        std::ptr::copy_nonoverlapping(b.add(below), a.add(below + c), others - below);
        moving.done();
    }
}
