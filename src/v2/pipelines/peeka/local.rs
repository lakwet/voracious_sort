//! One block's local sort by one digit, copied from the 1.x peeka sort (`get_histogram`,
//! `prefix_sums`, `ska_swap`): the histogram of the digit, then the keys swapped in place into
//! their buckets (American flag sort's swaps, buckets taken from the smallest, 4 keys a round).

use super::{Key, Params};

/// Keys swapped per round of `ska_swap`.
const UNROLL: usize = 4;

/// The digit's mask (shifted in place) and shift for `p`'s level, counted from the left after
/// `p.offset` bits.
pub(super) fn mask_shift<U: Key>(p: &Params) -> (U, usize) {
    let mask = U::low_mask(p.radix);
    let bits = U::BITS;
    let (mask, shift) = if bits < p.offset + p.radix * (p.level + 1) {
        (mask.shr(p.offset + p.radix * (p.level + 1) - bits), 0)
    } else {
        (mask, bits - p.offset - p.radix * (p.level + 1))
    };
    (mask.shl(shift), shift)
}

/// The histogram of the digit (`mask`, `shift`) over `arr`, `range` buckets.
pub(super) fn histogram<U: Key>(arr: &[U], range: usize, mask: U, shift: usize) -> Vec<usize> {
    let mut h = vec![0; range];
    let (quads, rest) = arr.as_chunks::<4>();
    for q in quads {
        let (b0, b1, b2, b3) = (
            q[0].digit(mask, shift),
            q[1].digit(mask, shift),
            q[2].digit(mask, shift),
            q[3].digit(mask, shift),
        );
        h[b0] += 1;
        h[b1] += 1;
        h[b2] += 1;
        h[b3] += 1;
    }
    for k in rest {
        h[k.digit(mask, shift)] += 1;
    }
    h
}

/// The prefix sums of `h` (n + 1 values), the buckets' heads and tails.
pub(super) fn prefix_sums(h: &[usize]) -> (Vec<usize>, Vec<usize>, Vec<usize>) {
    let mut sums = Vec::with_capacity(h.len() + 1);
    sums.push(0);
    for &c in h {
        sums.push(sums.last().unwrap() + c);
    }
    let heads = sums[..h.len()].to_vec();
    let tails = sums[1..].to_vec();
    (sums, heads, tails)
}

/// The keys of `arr` swapped into their buckets (`heads` / `tails` of the digit's histogram),
/// in place.
pub(super) fn ska_swap<U: Key>(
    arr: &mut [U],
    heads: &mut [usize],
    tails: &[usize],
    mask: U,
    shift: usize,
) {
    let mut sizes: Vec<(usize, usize)> =
        (0..heads.len()).map(|i| (i, tails[i] - heads[i])).collect();
    sizes.sort_unstable_by_key(|e| e.1);
    sizes.pop();
    while !sizes.is_empty() {
        let mut done = Vec::new();
        for (i, &(b, _)) in sizes.iter().enumerate().rev() {
            let span = tails[b] - heads[b];
            if span == 0 {
                done.push(i);
                continue;
            }
            let offset = heads[b];
            let (quotient, remainder) = (span / UNROLL, span % UNROLL);
            for q in 0..quotient {
                let o = offset + q * UNROLL;
                let d0 = arr[o].digit(mask, shift);
                let d1 = arr[o + 1].digit(mask, shift);
                let d2 = arr[o + 2].digit(mask, shift);
                let d3 = arr[o + 3].digit(mask, shift);
                let i0 = heads[d0];
                heads[d0] += 1;
                let i1 = heads[d1];
                heads[d1] += 1;
                let i2 = heads[d2];
                heads[d2] += 1;
                let i3 = heads[d3];
                heads[d3] += 1;
                arr.swap(o, i0);
                arr.swap(o + 1, i1);
                arr.swap(o + 2, i2);
                arr.swap(o + 3, i3);
            }
            let tail = offset + UNROLL * quotient;
            for i in 0..remainder {
                let d = arr[tail + i].digit(mask, shift);
                arr.swap(tail + i, heads[d]);
                heads[d] += 1;
            }
        }
        for i in done {
            sizes.remove(i);
        }
    }
}
