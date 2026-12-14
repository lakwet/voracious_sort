//! Stable LSD on the records themselves (small records beyond the cache).
//! (Kept apart from `by_key::lsd`, which prefaults its buffer: faster on
//! most 8-byte records beyond the cache but much slower on some; to
//! understand first.)

use std::mem::MaybeUninit;

use crate::v2::pipelines::famished::safety::{check_ends, inconsistent_key, Moving};

/// Stable LSD on the elements themselves: byte digits of the encoded key
/// (histograms `hist` taken in the first read), the digits equal in every
/// key skipped, each pass moving the elements between the array and a
/// buffer (the key read again from each element).
pub(crate) fn lsd<T, E: Fn(&T) -> u128>(arr: &mut [T], enc: &E, hist: &[[usize; 256]]) {
    let n = arr.len();
    let mut buf: Vec<MaybeUninit<T>> = Vec::with_capacity(n);
    let mut in_buf = false;
    // SAFETY: each pass moves every element once from one side to the
    // other: every write is checked below n and, after the pass, every head
    // at its bucket's end (else abort: `safety`), so the buckets received
    // exactly their counts and every slot of 0..n was written once. At the
    // end the elements are copied back if they ended in the buffer. The
    // buffer (MaybeUninit) drops nothing; a panic of `enc` while the array
    // and the buffer hold copies aborts (`Moving`).
    unsafe {
        let moving = Moving;
        let a = arr.as_mut_ptr();
        let b = buf.as_mut_ptr() as *mut T;
        for (d, h) in hist.iter().enumerate() {
            if h.contains(&n) {
                continue;
            }
            let mut heads = [0usize; 256];
            let mut s = 0;
            for (hd, &c) in heads.iter_mut().zip(h.iter()) {
                *hd = s;
                s += c;
            }
            let (src, dst) = if in_buf { (b as *const T, a) } else { (a as *const T, b) };
            for i in 0..n {
                let x = &*src.add(i);
                let digit = ((enc(x) as u64 >> (8 * d)) & 0xFF) as usize;
                if heads[digit] >= n {
                    inconsistent_key();
                }
                dst.add(heads[digit]).write(std::ptr::read(x));
                heads[digit] += 1;
            }
            check_ends(&heads, h);
            in_buf = !in_buf;
        }
        if in_buf {
            std::ptr::copy_nonoverlapping(b, a, n);
        }
        moving.done();
    }
}
