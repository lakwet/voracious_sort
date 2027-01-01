//! The reduced-buffer LSD for 32-bit keys whose span
//! fits 17 to 22 bits: two passes over `key - min`, the low digit then the
//! high one. The out-of-place buffer keeps only the high digit (`u16`, half
//! the bytes of the keys): the low digit is the bucket the first pass wrote
//! it into, and the second pass reads the buffer bucket by bucket and
//! rebuilds each key. The two digits split the span's bits evenly (9 + 8 up
//! to 11 + 11). Idea: the reduced-buffer LSD (Axelle Piot, 2026).

use std::mem::MaybeUninit;

/// Exclusive prefix sums of a histogram, `h.len() + 1` offsets.
#[inline]
fn offsets(h: &[u32]) -> Vec<usize> {
    let mut o = Vec::with_capacity(h.len() + 1);
    let mut s = 0usize;
    o.push(0);
    for &c in h {
        s += c as usize;
        o.push(s);
    }
    o
}

macro_rules! reduced_lsd {
    ($name:ident, $b1:expr, $b2:expr) => {
        /// Two passes of `$b1` then `$b2` bits over `key - min` (span within
        /// `2^($b1 + $b2)`), the buffer holding the high digit as `u16`.
        fn $name(keys: &mut [u32], min: u32) {
            const W1: usize = 1 << $b1;
            const W2: usize = 1 << $b2;
            let (m1, m2) = ((W1 - 1) as u32, (W2 - 1) as u32);
            let n = keys.len();
            // Both histograms in one read, 4 lanes of counters.
            let mut h1 = vec![0u32; 4 * W1];
            let mut h2 = vec![0u32; 4 * W2];
            let (quads, tail) = keys.as_chunks::<4>();
            for q in quads {
                for (l, &k) in q.iter().enumerate() {
                    let x = k.wrapping_sub(min);
                    // SAFETY: masked digits, lane l of 4.
                    unsafe {
                        *h1.get_unchecked_mut(l * W1 + (x & m1) as usize) += 1;
                        *h2.get_unchecked_mut(l * W2 + ((x >> $b1) & m2) as usize) += 1;
                    }
                }
            }
            for &k in tail {
                let x = k.wrapping_sub(min);
                h1[(x & m1) as usize] += 1;
                h2[((x >> $b1) & m2) as usize] += 1;
            }
            for l in 1..4 {
                for d in 0..W1 {
                    h1[d] += h1[l * W1 + d];
                }
                for d in 0..W2 {
                    h2[d] += h2[l * W2 + d];
                }
            }
            let o1 = offsets(&h1[..W1]);
            let mut at1 = o1[..W1].to_vec();
            let mut at2 = offsets(&h2[..W2])[..W2].to_vec();
            let mut buf: Vec<MaybeUninit<u16>> = Vec::with_capacity(n);
            // SAFETY: every slot is written by pass 1 before pass 2 reads it.
            unsafe { buf.set_len(n) };
            let bp = buf.as_mut_ptr() as *mut u16;
            for &k in keys.iter() {
                let x = k.wrapping_sub(min);
                // SAFETY: bucket offsets of n keys.
                unsafe {
                    let i = at1.get_unchecked_mut((x & m1) as usize);
                    // The high digit masked as counted in `h2`: pass 2's
                    // indices stay in its table even for a key outside the
                    // span (sorted wrong, never out of bounds).
                    *bp.add(*i) = ((x >> $b1) & m2) as u16;
                    *i += 1;
                }
            }
            for j in 0..W1 {
                let low = (j as u32).wrapping_add(min);
                for i in o1[j]..o1[j + 1] {
                    // SAFETY: slot i written by pass 1; bucket offsets of n.
                    unsafe {
                        let h = *bp.add(i) as u32;
                        let a = at2.get_unchecked_mut(h as usize);
                        *keys.get_unchecked_mut(*a) = (h << $b1).wrapping_add(low);
                        *a += 1;
                    }
                }
            }
        }
    };
}

reduced_lsd!(lsd_9_8, 9, 8);
reduced_lsd!(lsd_9_9, 9, 9);
reduced_lsd!(lsd_10_9, 10, 9);
reduced_lsd!(lsd_10_10, 10, 10);
reduced_lsd!(lsd_11_10, 11, 10);
reduced_lsd!(lsd_11_11, 11, 11);

// A small instance for the Kani proof (2 + 2 bits: the same code, tables of
// 4 counters).
#[cfg(all(kani, feature = "kani_proofs"))]
reduced_lsd!(lsd_2_2, 2, 2);
#[cfg(all(kani, feature = "kani_proofs"))]
pub(crate) fn kani_lsd_2_2(keys: &mut [u32], min: u32) { lsd_2_2(keys, min) }

/// Sorts keys known to lie in `min..=min + span`, `span` of 17 to 22 bits.
pub(crate) fn sort_span(keys: &mut [u32], min: u32, span: u32) {
    match u32::BITS - span.leading_zeros() {
        ..=17 => lsd_9_8(keys, min),
        18 => lsd_9_9(keys, min),
        19 => lsd_10_9(keys, min),
        20 => lsd_10_10(keys, min),
        21 => lsd_11_10(keys, min),
        _ => lsd_11_11(keys, min),
    }
}
