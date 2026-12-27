//! Trial (`Config::by_word`): a diverting LSD on one thread for keys of several words
//! (arrays of words, 128-bit integers) that fit the caches. Stable passes sort only
//! the highest bits in which the keys differ, as many as tell most keys apart (the
//! prefix: log2 of their number and a few more), through a buffer of the keys' size;
//! one sequential pass then finishes the keys that share the prefix (an insertion sort),
//! or their groups are sorted the same way on the bits under when they are large. The
//! keys are moved whole, where they are: no copy to another type.

use super::digits::Key;
use super::finish::{insertion_within, INSERTION_BUDGET, PREFIX_EXTRA};
use super::known::{room, MAX_WIDTH};
use super::roller::shared_from;
use crate::engines::small::MERGE_MAX;

/// The most passes: the prefix of 2^32 keys (the most sorted here) has 32 bits and
/// `PREFIX_EXTRA` more.
const PASSES_MAX: usize = (u32::BITS + PREFIX_EXTRA).div_ceil(MAX_WIDTH) as usize;

/// The digits of the passes, (shift, width) from the lowest.
#[derive(Clone, Copy, Default)]
pub(super) struct Digits {
    all: [(u32, u32); PASSES_MAX],
    count: usize,
}

impl Digits {
    pub(super) fn as_slice(&self) -> &[(u32, u32)] { &self.all[..self.count] }
}

/// The digits of the passes for `n` keys (2^32 at most) equal from bit `top` up: even
/// widths of `MAX_WIDTH` bits at most, and of no more bits than give a counter per key
/// (a table larger than the keys costs more to clear and to sum than a pass over them:
/// a few hundred keys take two passes of 5 or 6 bits, not one of 11), down to the
/// prefix's lowest bit (the first shift); none for `top` 0.
pub(super) fn digits(n: usize, top: u32) -> Digits {
    // The bits that number `n` keys (the power of two itself may not fit in a `usize`).
    let log = usize::BITS - n.saturating_sub(1).leading_zeros();
    let prefix = (log + PREFIX_EXTRA).min(top);
    let passes = prefix.div_ceil(MAX_WIDTH.min(log.max(PREFIX_EXTRA)));
    let (mut digits, mut at) = (Digits::default(), top - prefix);
    for i in 0..passes {
        let width = (top - at).div_ceil(passes - i);
        digits.all[i as usize] = (at, width);
        at += width;
    }
    digits.count = passes as usize;
    digits
}

/// What the passes need beside the keys, kept from one array to the next of a same sort:
/// the buffer of the largest array so far and the counters of the passes, one after the
/// other, each of its digit's width (a few hundred keys have digits of 5 or 6 bits: whole
/// tables of `MAX_WIDTH` bits to set to zero would cost them more than their passes).
pub(super) struct Scratch<T> {
    buffer: Vec<T>,
    heads: Vec<u32>,
}

impl<T> Scratch<T> {
    pub(super) fn new() -> Self { Self { buffer: Vec::new(), heads: Vec::new() } }
}

/// Sorts `keys` on the calling thread; `small` sorts the arrays of `MERGE_MAX` keys at
/// most (and those past 2^32 keys, whose counts do not fit).
pub(super) fn sort<T: Key>(keys: &mut [T], small: fn(&mut [T])) {
    sort_in(keys, 8 * T::BYTES as u32, small, &mut Scratch::new());
}

/// `sort` on keys equal from bit `below` up, with the buffer and counters of `scratch`.
pub(super) fn sort_in<T: Key>(
    keys: &mut [T],
    below: u32,
    small: fn(&mut [T]),
    scratch: &mut Scratch<T>,
) {
    let n = keys.len();
    if n <= MERGE_MAX || n > u32::MAX as usize {
        return small(keys);
    }
    let digits = digits(n, shared_from(keys, below));
    let digits = digits.as_slice();
    let Some(&(low, _)) = digits.first() else { return };
    // The tables of the passes, one after the other from `starts`.
    let mut starts = [0; PASSES_MAX + 1];
    for (i, &(_, width)) in digits.iter().enumerate() {
        starts[i + 1] = starts[i] + (1 << width);
    }
    scratch.heads.clear();
    scratch.heads.resize(starts[digits.len()], 0);
    let heads = &mut scratch.heads[..];
    // Every digit counted in one read, then the first place of each value.
    // The prefix fits the 64 bits read from its lowest one: a read per key.
    for key in keys.iter() {
        let bits = key.high(low);
        for (&start, &(shift, width)) in starts.iter().zip(digits) {
            heads[start + ((bits >> (shift - low)) as usize & ((1 << width) - 1))] += 1;
        }
    }
    let table = |i: usize| starts[i]..starts[i + 1];
    for i in 0..digits.len() {
        let mut at = 0;
        for count in heads[table(i)].iter_mut() {
            at += std::mem::replace(count, at);
        }
    }
    // The passes, from the array to the buffer and back.
    let buffer = room(&mut scratch.buffer, n);
    for (pass, &(shift, _)) in digits.iter().enumerate() {
        match pass % 2 {
            0 => scatter(keys, buffer, shift, &mut heads[table(pass)]),
            _ => scatter(buffer, keys, shift, &mut heads[table(pass)]),
        }
    }
    if digits.len() % 2 == 1 {
        keys.copy_from_slice(buffer);
    }
    // Most keys alone on their prefix: an insertion sort ends it. Else its groups, each
    // by the passes again.
    if low > 0 && (crowded(keys, low) || !insertion_within(keys, INSERTION_BUDGET * n)) {
        groups(keys, low, small, scratch);
    }
}

/// Pairs of neighbours looked at by `crowded`.
const PROBES: usize = 32;

/// Whether most keys, sorted on their bits from `shift` up, share these bits with their
/// neighbour without being equal to it (`PROBES` pairs of neighbours, evenly spaced):
/// the groups are then large, and the insertion sort would spend its budget before
/// giving up. A wrong answer costs little either way: the groups' walk of keys nearly
/// all alone is one comparison per key, as the insertion's; large groups missed here
/// are found by the insertion giving up.
pub(super) fn crowded<T: Key>(keys: &[T], shift: u32) -> bool {
    let step = keys.len() / PROBES;
    let shares = |i: usize| {
        let (a, b) = (keys[i * step], keys[i * step + 1]);
        a != b && a.apart(b) <= shift
    };
    step >= 2 && (0..PROBES).filter(|&i| shares(i)).count() > PROBES / 2
}

/// Sorts each run of keys equal on their bits from `shift` up by `sort_in`, on the bits
/// under: keys that share more bits than the prefix (clusters: a few values of the top
/// bits, then bits equal in each cluster) leave large groups, which a comparison sort
/// of each would take at its own speed after passes made for nothing; sorted again here,
/// a group is told apart on the bits in which its own keys differ. Each level sorts at
/// least a bit of the keys: no more levels than bits.
fn groups<T: Key>(keys: &mut [T], shift: u32, small: fn(&mut [T]), scratch: &mut Scratch<T>) {
    let mut i = 0;
    while i < keys.len() {
        let first = keys[i];
        let mut j = i + 1;
        while j < keys.len() && keys[j].apart(first) <= shift {
            j += 1;
        }
        if j - i > 1 {
            sort_in(&mut keys[i..j], shift, small, scratch);
        }
        i = j;
    }
}

/// One pass over the keys of `src`: each to the place its digit (the bits from `shift`,
/// as many as give `head`'s counters, a power of two of them) has in `head`, in `dst`;
/// four keys read, then written in order. As `known::scatter`, on a table of the
/// digit's own width.
#[inline(never)]
pub(super) fn scatter<T: Key>(src: &[T], dst: &mut [T], shift: u32, head: &mut [u32]) {
    let mask = head.len() - 1;
    let mut put = |k: T, d: usize| {
        let at = &mut head[d & mask];
        dst[*at as usize] = k;
        *at += 1;
    };
    let (fours, rest) = src.as_chunks::<4>();
    for &[a, b, c, d] in fours {
        let i = [a, b, c, d].map(|k| k.high(shift) as usize);
        put(a, i[0]);
        put(b, i[1]);
        put(c, i[2]);
        put(d, i[3]);
    }
    rest.iter().for_each(|&k| put(k, k.high(shift) as usize));
}
