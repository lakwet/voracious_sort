//! The sort of a gathered bucket's groups when their keys are known to be
//! equal from a bit up (`Config::known`): no detector, no sample, no bounds;
//! two passes on the bits right under it, as many as tell most keys apart
//! (the diverting mode's prefix, at the group's scale), then its finish.
//! Keys whose bits there do not vary go to the crate's sort instead: seen on
//! the counts, before any key moves.

use super::digits::Key;
use super::finish::finish;

/// Passes over a group: two, so that the keys come back where they were.
const PASSES: u32 = 2;

/// Widest digit: 2^11 counters of 4 bytes, an L1 half full on x86 (the
/// crate's LSD's wide digits). The groups aimed at (`gather::SPLIT_BYTES`: 2^14 keys
/// of 4 bytes) need 9 bits per pass.
const MAX_WIDTH: u32 = 11;

/// Bits of prefix beyond log2(n): 1 key in 64 then follows a larger one of
/// its group (uniform keys), so most blocks of 16 keys pass the finish's
/// order check at once. Two more than for the passes over the whole array:
/// a digit one bit wider costs a group in cache nothing.
const PREFIX_EXTRA: u32 = 5;

/// Under this many keys the crate's small sorts (networks, merges) do
/// better than two passes with their counters (2 x 2^6 at 256 keys).
const MIN_KEYS: usize = 256;

/// The two digits sorted for a group of `n` keys equal from bit `below` up:
/// the lower one's shift, the lower one's and the upper one's widths. Every
/// bit below when two digits hold them (no finish then).
pub(super) fn layout(n: usize, below: u32) -> (u32, u32, u32) {
    let need = n.next_power_of_two().trailing_zeros() + PREFIX_EXTRA;
    let most = PASSES * MAX_WIDTH;
    let bits = if below <= most { below } else { need.min(most) };
    (below - bits, bits / 2, bits - bits / 2)
}

/// Sorts `keys`, all equal from bit `below` up; `scratch`: a buffer kept
/// from one group to the next (grown when needed).
pub(super) fn sort_known<T: Key>(keys: &mut [T], below: u32, scratch: &mut Vec<T>) {
    let n = keys.len();
    let (low, w0, w1) = layout(n, below);
    if n < MIN_KEYS || w0 == 0 || n > u32::MAX as usize {
        return T::leaf_sort(keys);
    }
    let mut heads = [[0u32; 1 << MAX_WIDTH]; 2];
    count_two(keys, low, w0, w1, &mut heads);
    let [h0, h1] = &mut heads;
    if !(starts(&mut h0[..1 << w0], n) && starts(&mut h1[..1 << w1], n)) {
        return T::leaf_sort(keys);
    }
    if scratch.len() < n {
        scratch.resize(n, T::default());
    }
    let buf = &mut scratch[..n];
    scatter(keys, buf, low, w0, h0);
    scatter(buf, keys, low + w0, w1, h1);
    if low > 0 {
        finish(keys, low);
    }
}

/// The digit of `w` bits at `shift`.
#[inline(always)]
fn digit<T: Key>(k: T, shift: u32, w: u32) -> usize {
    k.high(shift) as usize & ((1 << w) - 1)
}

/// Counts both digits in one read.
#[inline(never)]
fn count_two<T: Key>(keys: &[T], low: u32, w0: u32, w1: u32, h: &mut [[u32; 1 << MAX_WIDTH]; 2]) {
    let [h0, h1] = h;
    for &k in keys {
        h0[digit(k, low, w0) & ((1 << MAX_WIDTH) - 1)] += 1;
        h1[digit(k, low + w0, w1) & ((1 << MAX_WIDTH) - 1)] += 1;
    }
}

/// Counts to start positions; false (`h` then meaningless) when one value
/// holds all the `n` keys.
fn starts(h: &mut [u32], n: usize) -> bool {
    let mut sum = 0;
    for c in h.iter_mut() {
        if *c as usize == n {
            return false;
        }
        sum += std::mem::replace(c, sum);
    }
    true
}

/// One pass: each key of `src` to its digit's head in `dst`; four keys read,
/// then written in order.
#[inline(never)]
fn scatter<T: Key>(src: &[T], dst: &mut [T], shift: u32, w: u32, h: &mut [u32; 1 << MAX_WIDTH]) {
    assert_eq!(src.len(), dst.len());
    let mut put = |k: T, d: usize| {
        let head = &mut h[d & ((1 << MAX_WIDTH) - 1)];
        dst[*head as usize] = k;
        *head += 1;
    };
    let (fours, rest) = src.as_chunks::<4>();
    for &[a, b, c, d] in fours {
        let i = [a, b, c, d].map(|k| digit(k, shift, w));
        put(a, i[0]);
        put(b, i[1]);
        put(c, i[2]);
        put(d, i[3]);
    }
    for &k in rest {
        put(k, digit(k, shift, w));
    }
}
