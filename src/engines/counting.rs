//! Counting sorts of integer keys: over the whole domain (8- and 16-bit
//! keys), over an exact range, or in a window that follows the keys in one
//! pass. Counters in 4 lanes when the table is small against the keys
//! (repeated values would otherwise wait on the same counter). At most
//! 2^32 - 1 keys (`u32` counters).

use crate::cache::{budget, Budget};
use crate::pipelines::devour::keys::Key;

/// Narrow-range counting in one pass over the keys, without a min / max
/// pass: the keys are counted in a window around the sample range (twice
/// its width, at least 256 and at most `limit` integers). A key outside the
/// window stops the count: the exact range of what is left (min / max of
/// the remaining keys, first / last used counter for the counted ones)
/// either exceeds `limit` (returns `false`, nothing written) or gives the
/// new window, the counts moved to it and the count resumed. Small windows
/// count on 4 lanes (repeated keys would otherwise wait on the previous
/// increment of the same counter). At most 2^32 - 1 keys.
#[inline]
pub(crate) fn window_count<U: Key, E: Fn(U) -> U + Copy, D: Fn(U) -> U + Copy>(
    keys: &mut [U],
    lo: U,
    hi: U,
    limit: usize,
    encode: E,
    decode: D,
) -> bool {
    window_count_split(keys, lo, hi, limit, encode, decode, 0)
}

/// `window_count` writing the encoded values from `split` on first, then
/// the ones below it (keys counted rotated by half the domain: written back
/// in their true order, no rotation of the array afterwards).
#[inline]
pub(crate) fn window_count_split<U: Key, E: Fn(U) -> U + Copy, D: Fn(U) -> U + Copy>(
    keys: &mut [U],
    lo: U,
    hi: U,
    limit: usize,
    encode: E,
    decode: D,
    split: u64,
) -> bool {
    window_count_with::<U, E, D, false>(keys, lo, hi, limit, encode, decode, split)
}

/// `window_count` for keys that may come in long runs of one value (text):
/// on ARM, when most spread quadruples are one value (`runs_pay`), blocks of
/// 8 equal keys are counted at once (cold, char Plateaus 10k-10M 0.68-0.75,
/// Runs 8 0.61-0.72, Near sorted 0.79-0.90 on the Surface; x86 1.1-2.4x
/// slower: its 4 lanes keep up there).
#[inline]
pub(crate) fn window_count_runs<U: Key, E: Fn(U) -> U + Copy, D: Fn(U) -> U + Copy>(
    keys: &mut [U],
    lo: U,
    hi: U,
    limit: usize,
    encode: E,
    decode: D,
) -> bool {
    if cfg!(target_arch = "aarch64") && runs_pay(keys) {
        return window_count_with::<U, E, D, true>(keys, lo, hi, limit, encode, decode, 0);
    }
    window_count(keys, lo, hi, limit, encode, decode)
}

/// `window_count_split`, blocks of equal keys counted at once when `RUNS`.
#[inline(always)]
fn window_count_with<U: Key, E: Fn(U) -> U + Copy, D: Fn(U) -> U + Copy, const RUNS: bool>(
    keys: &mut [U],
    lo: U,
    hi: U,
    limit: usize,
    encode: E,
    decode: D,
    split: u64,
) -> bool {
    let n = keys.len();
    // Callers keep these (the counts are u32 lanes; the window covers twice
    // the sample's span within `limit`).
    debug_assert!(n <= u32::MAX as usize, "window_count: more than u32::MAX keys");
    let (lo, hi) = (encode(lo).to_u64(), encode(hi).to_u64());
    debug_assert!(hi - lo < limit as u64, "window_count: span beyond the limit");
    let mut width = ((hi - lo + 1) as usize * 2).max(256).min(limit);
    // Centre the window on the sample range, inside the key domain.
    let pad = (width as u64 - (hi - lo + 1)) / 2;
    let mut base = lo.saturating_sub(pad).min(U::MAX_U64 - (width as u64 - 1));
    let mut lanes = lanes_for(width, n);
    // The first table on the stack when it fits (a heap table per call cost
    // the narrow ranges at 1000 keys: lost against blazing-radix u32 18 -> 12,
    // i32 22 -> 14 on the Snapdragon X, 19 -> 14 / 22 -> 17 on the Ryzen).
    let mut stack = [std::mem::MaybeUninit::<u32>::uninit(); WIN_STACK];
    let mut heap: Vec<u32>;
    let mut counts: &mut [u32] = if width * lanes <= WIN_STACK {
        let t = &mut stack[..width * lanes];
        for c in t.iter_mut() {
            c.write(0);
        }
        // SAFETY: every slot of `t` was just written.
        unsafe { &mut *(t as *mut [std::mem::MaybeUninit<u32>] as *mut [u32]) }
    } else {
        heap = vec![0u32; width * lanes];
        &mut heap[..]
    };
    let mut pos = 0;
    loop {
        let missed = if RUNS && lanes == 4 {
            count_window_runs::<U, E, 8>(&keys[pos..], encode, base, width, counts)
        } else {
            count_window(&keys[pos..], encode, base, width, lanes, counts)
        };
        // Lane 0 receives the sums of the lanes.
        if lanes == 4 {
            let (c0, rest) = counts.split_at_mut(width);
            for l in 0..3 {
                for (a, b) in c0.iter_mut().zip(rest[l * width..(l + 1) * width].iter()) {
                    *a += *b;
                }
            }
        }
        let at = match missed {
            Some(at) => at,
            None => break,
        };
        pos += at;
        let (mut new_lo, mut new_hi) = (u64::MAX, 0u64);
        if let Some(first) = counts[..width].iter().position(|&c| c != 0) {
            let last = counts[..width].iter().rposition(|&c| c != 0).unwrap();
            new_lo = base + first as u64;
            new_hi = base + last as u64;
        }
        for &k in keys[pos..].iter() {
            let k = encode(k).to_u64();
            new_lo = new_lo.min(k);
            new_hi = new_hi.max(k);
        }
        if new_hi - new_lo >= limit as u64 {
            return false;
        }
        let new_width = (new_hi - new_lo + 1) as usize;
        let new_lanes = lanes_for(new_width, n - pos);
        let mut new_counts = vec![0u32; new_width * new_lanes];
        for (d, &c) in counts[..width].iter().enumerate() {
            if c != 0 {
                new_counts[(base + d as u64 - new_lo) as usize] = c;
            }
        }
        heap = new_counts;
        counts = &mut heap[..];
        base = new_lo;
        width = new_width;
        lanes = new_lanes;
    }
    let cut = window_offset(split.max(base), base).min(width);
    let key = |d: usize| decode(U::from_u64(base + d as u64));
    let start = write_values(keys, 0, &counts[cut..width], |d| key(cut + d));
    let end = write_values(keys, start, &counts[..cut], key);
    debug_assert_eq!(end, n);
    true
}

/// The offset of an encoded key in the window from `base`, as an index:
/// saturated where `usize` has fewer bits than the keys (32-bit targets), so
/// that a key 2^32 or more past the window still reads as outside it
/// instead of wrapping into it (a 64-bit target compiles the plain cast).
#[inline(always)]
fn window_offset(e: u64, base: u64) -> usize {
    let d = e.wrapping_sub(base);
    if usize::BITS < u64::BITS {
        d.min(usize::MAX as u64) as usize
    } else {
        d as usize
    }
}

/// Counters of the first window table on the stack: at most `STACK_BUDGET`
/// bytes (16 KiB, 4096 counters).
const WIN_STACK: usize = crate::engines::STACK_BUDGET / 4;

/// Widest table counted on 4 lanes; beyond, one lane, which keeps the
/// table in cache (measured on u32 from 100k to 10M keys; 4096 was too
/// small).
const LANES_MAX_WIDTH: usize = 8192;

/// Counter lanes of a count table of `width` counters for `n` keys: 4 lanes
/// (repeated values would otherwise wait on the previous increment of their
/// counter) when the 4 tables fit in an eighth of the L2 (12 MiB L2: up to
/// ~98k counters; 256 KiB: 2048) and hold at most one counter per 2 keys;
/// else 1 lane (keys spread over many counters rarely repeat, and 4 copies
/// would leave the cache of small-L2 cores). Measured on 32- and 64-bit
/// keys: a fixed 4096-counter cap was 1-2 % slower at 3M-10M (12 MiB L2).
#[inline]
pub(crate) fn lanes_for(width: usize, n: usize) -> usize {
    if width <= LANES_MAX_WIDTH && 4 * width * 4 <= budget(Budget::CountLanes) / 8 && 2 * width <= n
    {
        4
    } else {
        1
    }
}

/// Writes `c` copies of `v` from `start`: runs of at most 64 by fixed blocks
/// of 16 copies (no call, no length-dependent loop for the many short runs
/// of a wide table), the copies past `start + c` being overwritten by the
/// following runs, written later in order; longer runs and runs near the
/// end of the slice by a plain fill (wide stores).
#[inline(always)]
pub(crate) fn fill_run<U: Copy>(keys: &mut [U], start: usize, c: usize, v: U) {
    let end = start + c;
    if c <= 64 && end + 16 <= keys.len() {
        let block = [v; 16];
        let mut p = start;
        while p < end {
            keys[p..p + 16].copy_from_slice(&block);
            p += 16;
        }
    } else {
        keys[start..end].fill(v);
    }
}

/// Writes over `keys`, from `start` on, each value as many times as `counts` says, `key` telling
/// which one; the place after the last. The values that are not there before the first and after
/// the last, half of a counting window, cost a comparison each. A function of its own: set in some
/// of its callers, its loop took twice the time (300 `u32` of 100 values, Apple M2: 2.8 ns a key
/// for 1.2).
#[inline(never)]
fn write_values<K: Copy>(
    keys: &mut [K],
    mut start: usize,
    counts: &[u32],
    key: impl Fn(usize) -> K,
) -> usize {
    let Some(first) = counts.iter().position(|&count| count != 0) else {
        return start;
    };
    let last = counts.iter().rposition(|&count| count != 0).unwrap_or(first);
    if size_of::<K>() < 4 {
        // As many values as keys or more, most of the time, for so few bits: those that are not
        // there would each cost a write (50 000 `u16` of a sensor: 1.3 ns a key for 0.6, Apple M2).
        for (value, &count) in counts[..last + 1].iter().enumerate().skip(first) {
            if count != 0 {
                fill_run(keys, start, count as usize, key(value));
                start += count as usize;
            }
        }
        return start;
    }
    macro_rules! write {
        ($bytes:literal) => {
            for (value, &count) in counts[..last + 1].iter().enumerate().skip(first) {
                write_run::<K, $bytes>(keys, start, count as usize, key(value));
                start += count as usize;
            }
        };
    }
    match short_runs::<K>(keys.len(), last + 1 - first) {
        true => write!(32),
        false => write!(64),
    }
    start
}

/// Whether 32 bytes hold most runs of `keys` keys of `values` values: twice the mean one.
fn short_runs<K>(keys: usize, values: usize) -> bool {
    2 * size_of::<K>() * (keys / values.max(1)) <= 32
}

/// `fill_run` of a value that may not be there: `BYTES` are written each time, the next values
/// write over the surplus, and nothing asks whether `c` is 0. Where about half the values are
/// there, at random, the processor guesses wrong every other time. 3 million `u32`, a key a value
/// at random: 6.1 ns a key with the question, 0.9 without (Snapdragon X), 3.9 and 1.0 (Core Ultra
/// 185H). All there, 10 keys each: 1.3 ns a value with the question, 0.9 without, 1.2 when 32 bytes
/// are written and not 64 (Apple M2); 2 keys each: 1.1 by 32, 1.5 by 64 (i5-4690K).
#[inline(always)]
fn write_run<U: Copy, const BYTES: usize>(keys: &mut [U], start: usize, c: usize, v: U) {
    let most = (BYTES / size_of::<U>()).max(1);
    if c <= most && start + most <= keys.len() {
        // SAFETY: `most` places from `start` on, in `keys`.
        (0..most).for_each(|i| unsafe { *keys.get_unchecked_mut(start + i) = v });
    } else {
        fill_run(keys, start, c, v);
    }
}

/// Counting sort over the whole key domain (`2^bits` encoded values), used
/// when the domain is not wider than the narrow-range limit (8- and 16-bit
/// keys): no sample, no min / max, no bound check. At most 2^32 - 1 keys.
#[inline]
pub(crate) fn domain_count<U: Key, E: Fn(U) -> U + Copy, D: Fn(U) -> U + Copy>(
    keys: &mut [U],
    encode: E,
    decode: D,
) {
    let width = (U::MAX_U64 + 1) as usize;
    // Wide domains (16-bit keys): 4 lanes only when keys repeat nearby; one
    // lane keeps a quarter of the table in cache.
    let four = lanes_for(width, keys.len()) == 4 && (width <= 256 || repeats_near(keys));
    // Mixed index only for keys sharing their low byte (the case it fixes;
    // 3-6 % faster without it otherwise).
    let mix = U::MAX_U64 > 255 && shared_low_byte(keys);
    match (mix, four) {
        (true, true) => domain_count_with::<U, E, D, true, true>(keys, encode, decode),
        (true, false) => domain_count_with::<U, E, D, true, false>(keys, encode, decode),
        (false, true) => domain_count_with::<U, E, D, false, true>(keys, encode, decode),
        (false, false) => domain_count_with::<U, E, D, false, false>(keys, encode, decode),
    }
}

/// Whether 16 spread keys share their low byte (aligned values: their
/// counters would alias in the cache without the mixed index).
#[inline]
fn shared_low_byte<U: Key>(keys: &[U]) -> bool {
    let n = keys.len();
    let first = keys[0].to_u64() & 0xFF;
    (1..16).all(|i| keys[i * (n / 16)].to_u64() & 0xFF == first)
}

/// Whether keys repeat within a few positions (on 256 spread positions, at
/// least 1 in 16 equal to one of the next 3 keys): the increments of one
/// counter would then wait on each other, and 4 lanes of counters pay off;
/// otherwise one lane (a quarter of the table, kept closer in cache).
#[inline]
fn repeats_near<U: Key>(keys: &[U]) -> bool { repeats_near_by(keys.len(), |i| keys[i].to_u64()) }

/// `repeats_near` for `n` keys of any type, `bits(i)` those of key i.
#[inline]
pub(crate) fn repeats_near_by(n: usize, bits: impl Fn(usize) -> u64) -> bool {
    if n < 1024 {
        return true;
    }
    let mut hits = 0;
    for i in 0..256u64 {
        let p = (((i.wrapping_mul(0x9E37_79B9_7F4A_7C15) >> 32) * (n - 4) as u64) >> 32) as usize;
        let k = bits(p);
        hits += (k == bits(p + 1) || k == bits(p + 2) || k == bits(p + 3)) as usize;
    }
    hits >= 16
}

#[inline(always)]
/// `domain_count` with the index mixing and the lanes fixed.
fn domain_count_with<
    U: Key,
    E: Fn(U) -> U + Copy,
    D: Fn(U) -> U + Copy,
    const MIX: bool,
    const FOUR: bool,
>(
    keys: &mut [U],
    encode: E,
    decode: D,
) {
    let n = keys.len();
    let width = (U::MAX_U64 + 1) as usize;
    let lanes = if FOUR { 4 } else { 1 };
    let mut counts = vec![0u32; width * lanes];
    // Wide domains (16-bit keys), `MIX`: counter of key k at k ^ (k >> 8)
    // (a bijection within each block of 256 counters). Keys sharing their
    // low byte would otherwise hit counters 1 KiB apart, all in the same few
    // L1 sets (ten times slower on multiples of 256).
    let idx = |k: U| {
        let e = encode(k).to_u64() as usize;
        if MIX {
            e ^ ((e >> 8) & 0xFF)
        } else {
            e
        }
    };
    let (mut quads, mut tail) = keys.as_chunks::<4>();
    if lanes == 4 {
        let (c0, rest) = counts.split_at_mut(width);
        let (c1, rest) = rest.split_at_mut(width);
        let (c2, c3) = rest.split_at_mut(width);
        if std::mem::size_of::<U>() == 1 {
            // Bytes: one 64-bit load per 8 keys (u8 / i8 counting 3 to 6 %
            // faster than one load per key).
            // SAFETY: `U` is a 1-byte integer here.
            let bytes = unsafe { std::slice::from_raw_parts(keys.as_ptr() as *const u8, n) };
            let (words, rest) = bytes.as_chunks::<8>();
            let at = |w: u64, i: u32| idx(U::from_u64((w >> (8 * i)) & 0xFF));
            for c in words {
                let w = u64::from_le_bytes(*c);
                // SAFETY: an encoded key is below the domain size `width`.
                unsafe {
                    *c0.get_unchecked_mut(at(w, 0)) += 1;
                    *c1.get_unchecked_mut(at(w, 1)) += 1;
                    *c2.get_unchecked_mut(at(w, 2)) += 1;
                    *c3.get_unchecked_mut(at(w, 3)) += 1;
                    *c0.get_unchecked_mut(at(w, 4)) += 1;
                    *c1.get_unchecked_mut(at(w, 5)) += 1;
                    *c2.get_unchecked_mut(at(w, 6)) += 1;
                    *c3.get_unchecked_mut(at(w, 7)) += 1;
                }
            }
            let done = n - rest.len();
            for &k in keys[done..].iter() {
                c0[idx(k)] += 1;
            }
            (quads, tail) = (&[], &[]);
        }
        for q in quads {
            // SAFETY: an encoded key is below the domain size `width`.
            unsafe {
                *c0.get_unchecked_mut(idx(q[0])) += 1;
                *c1.get_unchecked_mut(idx(q[1])) += 1;
                *c2.get_unchecked_mut(idx(q[2])) += 1;
                *c3.get_unchecked_mut(idx(q[3])) += 1;
            }
        }
        for &k in tail {
            c0[idx(k)] += 1;
        }
        for l in 1..4 {
            let (c0, rest) = counts.split_at_mut(width);
            for (a, b) in c0.iter_mut().zip(rest[(l - 1) * width..l * width].iter()) {
                *a += *b;
            }
        }
    } else {
        for q in quads {
            // SAFETY: as above.
            unsafe {
                *counts.get_unchecked_mut(idx(q[0])) += 1;
                *counts.get_unchecked_mut(idx(q[1])) += 1;
                *counts.get_unchecked_mut(idx(q[2])) += 1;
                *counts.get_unchecked_mut(idx(q[3])) += 1;
            }
        }
        for &k in tail {
            counts[idx(k)] += 1;
        }
    }
    let mut start = 0;
    for d in 0..width {
        let c = counts[if MIX { d ^ ((d >> 8) & 0xFF) } else { d }];
        if c != 0 {
            fill_run(keys, start, c as usize, decode(U::from_u64(d as u64)));
            start += c as usize;
        }
    }
    debug_assert_eq!(start, n);
}

/// Counting sort of keys spanning `width` integers from `base` (encoded),
/// at most 2^32 - 1 keys; 4 lanes of counters when the table is small
/// against the keys.
#[inline]
pub(crate) fn exact_count<U: Key, E: Fn(U) -> U + Copy, D: Fn(U) -> U + Copy>(
    keys: &mut [U],
    base: U,
    width: usize,
    encode: E,
    decode: D,
) {
    exact_count_with::<U, E, D, false>(keys, base, width, encode, decode)
}

/// `exact_count` for keys that may come in long runs of one value (see
/// `window_count_runs`).
#[inline]
pub(crate) fn exact_count_runs<U: Key, E: Fn(U) -> U + Copy, D: Fn(U) -> U + Copy>(
    keys: &mut [U],
    base: U,
    width: usize,
    encode: E,
    decode: D,
) {
    if cfg!(target_arch = "aarch64") && runs_pay(keys) {
        return exact_count_with::<U, E, D, true>(keys, base, width, encode, decode);
    }
    exact_count(keys, base, width, encode, decode)
}

/// `exact_count`, blocks of equal keys counted at once when `RUNS`.
#[inline(always)]
fn exact_count_with<U: Key, E: Fn(U) -> U + Copy, D: Fn(U) -> U + Copy, const RUNS: bool>(
    keys: &mut [U],
    base: U,
    width: usize,
    encode: E,
    decode: D,
) {
    let n = keys.len();
    // Callers keep it: the counts are u32 lanes.
    debug_assert!(n <= u32::MAX as usize, "exact_count: more than u32::MAX keys");
    let base = base.to_u64();
    let lanes = lanes_for(width, n);
    // Tables of a power of two: offsets masked, no bound check.
    let size = width.next_power_of_two();
    if lanes == 1 && (in_bytes(width) || few_keys_in_bytes(n, width)) {
        return exact_count_bytes(keys, base, width, encode, decode);
    }
    let mut counts = vec![0u32; size * lanes];
    if RUNS && lanes == 4 {
        count_masked_runs::<U, E, 8>(keys, encode, base, size, &mut counts);
    } else {
        count_masked(keys, encode, base, size, lanes, &mut counts);
    }
    if lanes == 4 {
        let (c0, rest) = counts.split_at_mut(size);
        for l in 0..3 {
            for (a, b) in c0[..width].iter_mut().zip(&rest[l * size..l * size + width]) {
                *a += *b;
            }
        }
    }
    let end = write_values(keys, 0, &counts[..width], |d| decode(U::from_u64(base + d as u64)));
    debug_assert_eq!(end, n);
}

/// `exact_count` with counters of one byte. Apart on x86: beside the loops of the others, it made
/// the compiler write worse ones for `i32` (i5-4690K, 1500 to 5000 keys within 100 values: 1.35 of
/// the time). Not on ARM, where setting it apart does so for `f64` (Snapdragon X, whole numbers
/// under 100: 1.17).
#[cfg_attr(target_arch = "x86_64", inline(never))]
#[cfg_attr(not(target_arch = "x86_64"), inline(always))]
fn exact_count_bytes<U: Key, E: Fn(U) -> U + Copy, D: Fn(U) -> U + Copy>(
    keys: &mut [U],
    base: u64,
    width: usize,
    encode: E,
    decode: D,
) {
    let mut counts = ByteCounts::new(width.next_power_of_two());
    counts.add(keys, |k| encode(k).to_u64().wrapping_sub(base) as usize);
    counts.write(keys, width, |d| decode(U::from_u64(base + d as u64)));
}

/// Whether `width` counters are of one byte (`ByteCounts`): those of four would not fit in half the
/// L2.
pub(crate) fn in_bytes(width: usize) -> bool { 4 * width > crate::cache::l2_bytes() / 2 }

/// As `in_bytes` for `n` keys, hardly more than the values (under 1.5 for each one), as soon as
/// counters of four bytes take `WIDE_TABLE`: in an isolated sort their pages are new, and a fault
/// for each costs as much as the sort (Ryzen 9 3950X, 0..n: 20 000 keys 1.9 ns each on pages that
/// served already, 3.8 on new ones, 2.1 with one byte on both; Apple M2, 100 000 keys: 1.24 against
/// 1.45). With more keys for each value, the counters of one byte wait for one another (Ryzen, 500
/// 000 keys on 65 536 values: 1.1 to 1.4 ns with four bytes, 1.8 with one).
fn few_keys_in_bytes(n: usize, width: usize) -> bool { 2 * n < 3 * width && 4 * width > WIDE_TABLE }

/// Twice the L1 data cache of the x86-64 cores (32 KiB, 48 since Ice Lake), that of Apple's fast
/// cores on ARM: a smaller table is served as fast with counters of four bytes, which need no list
/// (M2, 20 000 keys: 0.93 of the time).
const WIDE_TABLE: usize = if cfg!(target_arch = "aarch64") { 128 << 10 } else { 64 << 10 };

/// Counters of one byte, four times as many in a cache as counters of `u32`. One that passes 255
/// starts again from 0; its value is then noted in a list.
pub(crate) struct ByteCounts {
    low: Vec<u8>,
    /// A value each time its counter started again: for one key in 256 at most.
    again: Vec<u32>,
}

impl ByteCounts {
    /// `size` counters, a power of two, 2^32 at most.
    pub(crate) fn new(size: usize) -> Self {
        assert!(size.is_power_of_two() && size as u64 <= 1 << 32);
        Self { low: vec![0; size], again: Vec::new() }
    }

    /// Counts `keys` by their value, which `value` tells, masked.
    #[inline(always)]
    pub(crate) fn add<K: Copy>(&mut self, keys: &[K], value: impl Fn(K) -> usize) {
        let mask = self.low.len() - 1;
        let low = self.low.as_mut_ptr();
        for &key in keys {
            let value = value(key) & mask;
            // SAFETY: masked: under the length, a power of two.
            let again = unsafe {
                let counter = low.add(value);
                *counter = (*counter).wrapping_add(1);
                *counter == 0
            };
            if again {
                self.note(value);
            }
        }
    }

    #[cold]
    #[inline(never)]
    fn note(&mut self, value: usize) { self.again.push(value as u32) }

    /// The `width` first values, each as many times as it was counted, over `keys`.
    #[inline(never)]
    pub(crate) fn write<K: Copy>(mut self, keys: &mut [K], width: usize, key: impl Fn(usize) -> K) {
        self.again.sort_unstable();
        let mut again = self.again.iter().map(|&value| value as usize).peekable();
        let mut start = 0;
        macro_rules! write {
            ($write:expr) => {
                for (value, &low) in self.low[..width].iter().enumerate() {
                    let mut count = usize::from(low);
                    while again.next_if_eq(&value).is_some() {
                        count += 256;
                    }
                    $write(keys, start, count, value);
                    start += count;
                }
            };
        }
        if short_runs::<K>(keys.len(), width) {
            write!(|keys: &mut [K], start, count, value| {
                write_run::<K, 32>(keys, start, count, key(value))
            });
        } else {
            write!(|keys: &mut [K], start, count, value| {
                write_run::<K, 64>(keys, start, count, key(value))
            });
        }
        debug_assert_eq!(start, keys.len());
    }
}

/// `exact_count` with its tables on the stack (`STACK_BUDGET` bytes, `None`
/// beyond: nothing done), only the counters used zeroed: the small 64-bit
/// engine's count (a heap table zeroed and freed every call; Surface, cold,
/// 500-3000 keys: counted shapes 0.92-0.97). (The runs by stores of 16
/// copies without a branch per count, fixed-size fills, were tried:
/// TwoDup / EightDup 500-1000 keys 1.4-1.8x slower, most counters empty,
/// each a store of 128 bytes.)
pub(crate) fn exact_count_stack<U: Key, E: Fn(U) -> U + Copy, D: Fn(U) -> U + Copy>(
    keys: &mut [U],
    base: U,
    width: usize,
    encode: E,
    decode: D,
) -> Option<()> {
    const STACK: usize = crate::engines::STACK_BUDGET / 4;
    let n = keys.len();
    let base = base.to_u64();
    let size = width.next_power_of_two();
    let lanes = if 4 * size <= STACK && 2 * width <= n { 4 } else { 1 };
    if size * lanes > STACK {
        return None;
    }
    // Only the counters used are zeroed (the whole budget costs more than
    // the count at 500 keys).
    let mut table = [std::mem::MaybeUninit::<u32>::uninit(); STACK];
    for c in &mut table[..size * lanes] {
        c.write(0);
    }
    // SAFETY: the first `size * lanes` counters were just written.
    let counts: &mut [u32] = unsafe {
        &mut *(&mut table[..size * lanes] as *mut [std::mem::MaybeUninit<u32>] as *mut [u32])
    };
    count_masked(keys, encode, base, size, lanes, counts);
    if lanes == 4 {
        let (c0, rest) = counts.split_at_mut(size);
        for l in 0..3 {
            for (a, b) in c0[..width].iter_mut().zip(&rest[l * size..l * size + width]) {
                *a += *b;
            }
        }
    }
    let end = write_values(keys, 0, &counts[..width], |d| decode(U::from_u64(base + d as u64)));
    debug_assert_eq!(end, n);
    Some(())
}

/// Counts `keys`, all within `base..base + size` (`size` a power of two),
/// in `lanes` tables of `size` counters: offsets masked, no bound check.
#[inline(always)]
fn count_masked<U: Key, E: Fn(U) -> U + Copy>(
    keys: &[U],
    encode: E,
    base: u64,
    size: usize,
    lanes: usize,
    counts: &mut [u32],
) {
    let mask = size - 1;
    let off = |k: U| encode(k).to_u64().wrapping_sub(base) as usize & mask;
    let (quads, tail) = keys.as_chunks::<4>();
    if lanes == 4 {
        let (c0, rest) = counts.split_at_mut(size);
        let (c1, rest) = rest.split_at_mut(size);
        let (c2, c3) = rest.split_at_mut(size);
        let (c0, c1, c2, c3) = (&mut c0[..size], &mut c1[..size], &mut c2[..size], &mut c3[..size]);
        for q in quads {
            // SAFETY: a masked offset is below `size`, the length of each table.
            unsafe {
                *c0.get_unchecked_mut(off(q[0])) += 1;
                *c1.get_unchecked_mut(off(q[1])) += 1;
                *c2.get_unchecked_mut(off(q[2])) += 1;
                *c3.get_unchecked_mut(off(q[3])) += 1;
            }
        }
        for &k in tail {
            c0[off(k)] += 1;
        }
    } else {
        let c = &mut counts[..size];
        for q in quads {
            // SAFETY: as above.
            unsafe {
                *c.get_unchecked_mut(off(q[0])) += 1;
                *c.get_unchecked_mut(off(q[1])) += 1;
                *c.get_unchecked_mut(off(q[2])) += 1;
                *c.get_unchecked_mut(off(q[3])) += 1;
            }
        }
        for &k in tail {
            c[off(k)] += 1;
        }
    }
}

/// Counts `keys` in `counts` (`lanes` tables of `width` counters for the
/// keys `base..base + width`); stops at the first group of keys holding one
/// outside the window, uncounted, and returns its position.
#[inline(always)]
fn count_window<U: Key, E: Fn(U) -> U + Copy>(
    keys: &[U],
    encode: E,
    base: u64,
    width: usize,
    lanes: usize,
    counts: &mut [u32],
) -> Option<usize> {
    let off = |k: U| window_offset(encode(k).to_u64(), base);
    if lanes == 4 {
        let (c0, rest) = counts.split_at_mut(width);
        let (c1, rest) = rest.split_at_mut(width);
        let (c2, c3) = rest.split_at_mut(width);
        let (quads, tail) = keys.as_chunks::<4>();
        let mut i = 0;
        for q in quads {
            let (d0, d1, d2, d3) = (off(q[0]), off(q[1]), off(q[2]), off(q[3]));
            if d0.max(d1).max(d2.max(d3)) >= width {
                return Some(i);
            }
            // SAFETY: each offset is below width.
            unsafe {
                *c0.get_unchecked_mut(d0) += 1;
                *c1.get_unchecked_mut(d1) += 1;
                *c2.get_unchecked_mut(d2) += 1;
                *c3.get_unchecked_mut(d3) += 1;
            }
            i += 4;
        }
        for &k in tail {
            let d = off(k);
            if d >= width {
                return Some(i);
            }
            c0[d] += 1;
            i += 1;
        }
    } else {
        for (i, &k) in keys.iter().enumerate() {
            let d = off(k);
            if d >= width {
                return Some(i);
            }
            // SAFETY: d < width.
            unsafe { *counts.get_unchecked_mut(d) += 1 };
        }
    }
    None
}

/// Whether counting runs of equal keys pays (copy of the 16-bit
/// `runs_pay`, stricter): at least 56 of 64 spread aligned quadruples are
/// one value (half of them: Padded 90 % 1.2-1.4x slower, its blocks one
/// value at random).
fn runs_pay<U: Key>(keys: &[U]) -> bool {
    let (quads, _) = keys.as_chunks::<4>();
    if quads.len() < 64 {
        return false;
    }
    let step = quads.len() / 64;
    let same = (0..64)
        .filter(|&i| {
            let q = quads[i * step];
            let v = q[0].to_u64();
            q[1].to_u64() == v && q[2].to_u64() == v && q[3].to_u64() == v
        })
        .count();
    same >= 56
}

/// Adds the block `d` (offsets of `R` keys) to the 4 lanes `p`: a block
/// of one value adds `R` to one counter of lane `*rot` (rotating, so a
/// lane waits on its own increment once per 4 blocks), else key `j` on
/// lane `j % 4`.
#[inline(always)]
unsafe fn add_block<U: Key, const R: usize>(
    _b: &[U; R],
    d: &[usize; R],
    p: &[*mut u32; 4],
    rot: &mut usize,
) {
    if d.iter().all(|&x| x == d[0]) {
        *p[*rot & 3].add(d[0]) += R as u32;
        *rot += 1;
    } else {
        for j in 0..R {
            *p[j & 3].add(d[j]) += 1;
        }
    }
}

/// `count_window` by blocks of `R` keys on 4 lanes, a block of one value
/// counted at once (`add_block`).
#[inline(always)]
fn count_window_runs<U: Key, E: Fn(U) -> U + Copy, const R: usize>(
    keys: &[U],
    encode: E,
    base: u64,
    width: usize,
    counts: &mut [u32],
) -> Option<usize> {
    let off = |k: U| window_offset(encode(k).to_u64(), base);
    let (blocks, tail) = keys.as_chunks::<R>();
    let mut i = 0;
    let mut rot = 0;
    {
        let mut it = counts.chunks_exact_mut(width);
        let p: [*mut u32; 4] = std::array::from_fn(|_| it.next().unwrap().as_mut_ptr());
        for b in blocks {
            let d: [usize; R] = std::array::from_fn(|j| off(b[j]));
            if d.iter().fold(0, |a, &x| a.max(x)) >= width {
                return Some(i);
            }
            // SAFETY: each offset is below width, the length of each lane.
            unsafe { add_block(b, &d, &p, &mut rot) };
            i += R;
        }
    }
    for &k in tail {
        let d = off(k);
        if d >= width {
            return Some(i);
        }
        counts[d] += 1;
        i += 1;
    }
    None
}

/// `count_masked` by blocks of `R` keys on 4 lanes (`add_block`).
#[inline(always)]
fn count_masked_runs<U: Key, E: Fn(U) -> U + Copy, const R: usize>(
    keys: &[U],
    encode: E,
    base: u64,
    size: usize,
    counts: &mut [u32],
) {
    let mask = size - 1;
    let off = |k: U| encode(k).to_u64().wrapping_sub(base) as usize & mask;
    let (blocks, tail) = keys.as_chunks::<R>();
    let mut rot = 0;
    {
        let mut it = counts.chunks_exact_mut(size);
        let p: [*mut u32; 4] = std::array::from_fn(|_| it.next().unwrap().as_mut_ptr());
        for b in blocks {
            let d: [usize; R] = std::array::from_fn(|j| off(b[j]));
            // SAFETY: a masked offset is below `size`, the length of each lane.
            unsafe { add_block(b, &d, &p, &mut rot) };
        }
    }
    for &k in tail {
        counts[off(k)] += 1;
    }
}

#[cfg(test)] mod tests;
