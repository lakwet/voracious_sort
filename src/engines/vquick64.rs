//! A quicksort whose partition works on whole SIMD registers: 64-bit keys, AVX2 (4 keys
//! per register). For arrays between the SIMD networks (`simd64`) and the sizes where a
//! radix sort costs less; unstable, in place, no buffer. The 32-bit form is `vquick`: the
//! same steps and the measures behind them, kept apart while both are measured.
//!
//! Idea: the partition by registers with a compress (Bramas, 2017; Blacher et al., vqsort,
//! 2022; x86-simd-sort, Intel, 2022); the two-ended in-place writes as in these.

// Elsewhere than on x86-64 only the fallback is reached, for now.
#![cfg_attr(not(target_arch = "x86_64"), allow(dead_code))]

use super::simd64;

/// Keys of the buffer on the stack through which small pieces are partitioned (16 KiB).
const ROOM: usize = TOP;

/// The largest piece partitioned through the buffer: the bytes of the 32-bit form's.
const TOP: usize = 2048;
/// The largest piece left to one network: what the networks on columns hold in registers.
const BLOCK: usize = simd64::MAX;

/// Partitions of a piece before the fallback: twice what even splits take for any length,
/// so that keys chosen against the pivots cost n log n at most.
const DEPTH: u32 = 2 * usize::BITS;

/// Whether this CPU runs the engine.
#[inline]
pub(crate) fn available() -> bool {
    #[cfg(target_arch = "x86_64")]
    {
        // The count of a mask's bits is one instruction with POPCNT (every CPU with AVX2 has
        // it, but it is a feature of its own: asked too).
        x86_detected!("avx2") && x86_detected!("popcnt") && simd64::available()
    }
    #[cfg(not(target_arch = "x86_64"))]
    {
        false
    }
}

/// Sorts `keys` compared as `k ^ flip` (0: unsigned keys, the sign bit: signed ones).
/// Without AVX2: the standard unstable sort.
pub(crate) fn sort(keys: &mut [u64], flip: u64) {
    #[cfg(target_arch = "x86_64")]
    if available() {
        let mut room = std::mem::MaybeUninit::<[u64; ROOM]>::uninit();
        // SAFETY: AVX2 and POPCNT were detected; `room` holds `ROOM` keys.
        return unsafe { avx2::quick(keys, flip, DEPTH, room.as_mut_ptr().cast(), None) };
    }
    fallback(keys, flip);
}

/// Sorts the bits of `f64` keys in the `total_cmp` order, as `vquick::sort_floats`: sorted
/// as signed integers, then the negative ones (first, in the reverse order) reversed.
pub(crate) fn sort_floats(bits: &mut [u64]) {
    sort(bits, 1 << 63);
    let negative = bits.partition_point(|b| b >> 63 == 1);
    bits[..negative].reverse();
}

/// The standard sort in the keys' order.
fn fallback(keys: &mut [u64], flip: u64) { keys.sort_unstable_by_key(|k| k ^ flip) }

/// The median of three keys in the order of `k ^ flip`.
fn median(a: u64, b: u64, c: u64, flip: u64) -> u64 {
    let (x, y, z) = (a ^ flip, b ^ flip, c ^ flip);
    (x.max(y).min(x.min(y).max(z))) ^ flip
}

/// Keys of the pivot's sample.
const SAMPLE: usize = 9;

/// `SAMPLE` keys spread over `keys` (`SAMPLE` or more).
fn sample(keys: &[u64]) -> [u64; SAMPLE] {
    let step = keys.len() / SAMPLE;
    std::array::from_fn(|i| keys[i * step + step / 2])
}

/// A pivot: the median of the medians of the three triples of a sample, and how many of the
/// sampled keys equal it.
fn pivot_of(s: &[u64; SAMPLE], flip: u64) -> (u64, usize) {
    let of = |i: usize| median(s[i], s[i + 1], s[i + 2], flip);
    let p = median(of(0), of(3), of(6), flip);
    (p, s.iter().filter(|&&k| k == p).count())
}

/// `pivot_of` the sample of `keys`.
#[cfg(test)]
fn pivot(keys: &[u64], flip: u64) -> (u64, usize) { pivot_of(&sample(keys), flip) }

/// Distinct values up to which a piece is sorted by counting them: each costs a compare
/// per register in the count, so four values cost about one cut, and replace two.
const FEW: usize = 4;

/// The distinct keys of a sample in their order, and how many they are, when `FEW` or
/// fewer.
fn few_of(s: &[u64; SAMPLE], flip: u64) -> Option<([u64; FEW], usize)> { distinct(s, flip) }

/// The distinct keys of `s` in their order, and how many they are, when `M` or fewer.
fn distinct<const S: usize, const M: usize>(s: &[u64; S], flip: u64) -> Option<([u64; M], usize)> {
    let (mut values, mut count) = ([0; M], 0);
    for &k in s {
        if !values[..count].contains(&k) {
            if count == M {
                return None;
            }
            values[count] = k;
            count += 1;
        }
    }
    values[..count].sort_unstable_by_key(|k| k ^ flip);
    Some((values, count))
}

/// Distinct values up to which a piece larger than the L2 is sorted by counting them: a
/// cut of such a piece is paid in memory traffic, and its values take two cuts or more
/// before the pieces are counted; one count reads it once. 8 and 16 are the two
/// numbers the counting loop is compiled for (each register compared with all the values);
/// more values were not measured. As the 32-bit
/// form (`vquick`), where 16 was measured; here inputs of 16 values take x0.54 to x0.92 of
/// the time from 300k keys to 10M, other inputs the same (Core Ultra 185H, cold, two rounds).
#[cfg(target_arch = "x86_64")]
const MANY: usize = 16;

/// Keys of the sample that looks for `MANY` values: four per value.
#[cfg(target_arch = "x86_64")]
const WIDE_SAMPLE: usize = 4 * MANY;

/// Whether a piece of `n` keys with the sample `s` is looked at for `MANY` values: larger
/// than the L2, and a value met twice in its sample (16 values: 94 % of the samples).
#[cfg(target_arch = "x86_64")]
#[inline]
fn many(n: usize, s: &[u64; SAMPLE]) -> bool {
    large(n) && (1..SAMPLE).any(|i| s[..i].contains(&s[i]))
}

/// Whether `n` keys take more than the L2.
#[cfg(target_arch = "x86_64")]
#[inline]
fn large(n: usize) -> bool { n * std::mem::size_of::<u64>() > crate::cache::l2_bytes() }

/// The distinct keys of `WIDE_SAMPLE` keys spread over `keys` (as many or more), in their
/// order, and how many they are, when `MANY` or fewer.
#[cfg(target_arch = "x86_64")]
fn many_of(keys: &[u64], flip: u64) -> Option<([u64; MANY], usize)> {
    let step = keys.len() / WIDE_SAMPLE;
    let s: [u64; WIDE_SAMPLE] = std::array::from_fn(|i| keys[i * step + step / 2]);
    distinct(&s, flip)
}

/// For each mask of a register's keys under the pivot: the lanes of these keys, then the
/// lanes of the others; each lane as its two halves of 32 bits, for the permutation of AVX2.
#[cfg(target_arch = "x86_64")]
static SPLIT: [[u32; 8]; 16] = split_table();

#[cfg(target_arch = "x86_64")]
const fn split_table() -> [[u32; 8]; 16] {
    let mut table = [[0u32; 8]; 16];
    let mut mask = 0;
    while mask < 16 {
        let (mut at, mut bit) = (0, 0);
        while bit < 8 {
            // First the lanes whose bit is set, then the others.
            let (lane, set) = (bit % 4, bit < 4);
            if (mask >> lane & 1 == 1) == set {
                (table[mask][2 * at], table[mask][2 * at + 1]) = (2 * lane, 2 * lane + 1);
                at += 1;
            }
            bit += 1;
        }
        mask += 1;
    }
    table
}

#[cfg(target_arch = "x86_64")]
mod avx2 {
    use super::{fallback, few_of, pivot_of, sample, simd64, BLOCK, FEW, MANY, SPLIT, TOP};
    use std::arch::x86_64::*;

    /// Keys of a register.
    const LANES: usize = 4;
    /// Registers read at once on one side: their loads and compares do not wait for one
    /// another, and a side is read by longer stretches. The measures: `vquick`.
    const ROUND: usize = 8;
    /// Keys of a round.
    const U: usize = ROUND * LANES;

    /// Sorts `keys`; `depth` cuts left before the fallback. A piece of `BLOCK` keys or fewer
    /// goes to one network; a larger one is cut by a pivot: through `room` up to `TOP` keys,
    /// in place beyond. `low`: a key that no key of the piece is under, when one is known.
    ///
    /// The keys equal to a pivot stay with the larger ones, whose smallest key is then known:
    /// they are set in place, by one cut, only when a later pivot is that key (no key is
    /// under it, so those that go first equal it). The measures: `vquick`.
    ///
    /// # Safety
    /// The CPU has AVX2 and POPCNT (`available`); `room` holds `TOP` keys or more.
    #[target_feature(enable = "avx2,popcnt")]
    pub(super) unsafe fn quick(
        mut keys: &mut [u64],
        flip: u64,
        mut depth: u32,
        room: *mut u64,
        mut low: Option<u64>,
    ) {
        loop {
            if keys.len() <= BLOCK {
                return if keys.len() > 1 {
                    simd64::sort(keys, flip)
                };
            }
            if depth == 0 {
                return fallback(keys, flip);
            }
            depth -= 1;
            let sampled = sample(keys);
            if let Some((values, count)) = few_of(&sampled, flip) {
                // SAFETY: the contract (AVX2).
                if unsafe { counted(keys, &values[..count]) } {
                    return;
                }
            }
            if super::many(keys.len(), &sampled) {
                if let Some((values, count)) = super::many_of(keys, flip) {
                    // SAFETY: the contract (AVX2).
                    let done = unsafe {
                        if count <= MANY / 2 {
                            counted_many::<{ MANY / 2 }>(keys, &values[..count])
                        } else {
                            counted_many::<MANY>(keys, &values[..count])
                        }
                    };
                    if done {
                        return;
                    }
                }
            }
            let p = pivot_of(&sampled, flip).0;
            if low == Some(p) {
                // SAFETY: the contract.
                let equal = unsafe { cut(keys, p, flip, true, room) };
                (keys, low) = (&mut std::mem::take(&mut keys)[equal..], None);
                continue;
            }
            // SAFETY: the contract.
            let under = unsafe { cut(keys, p, flip, false, room) };
            if under == 0 {
                // The pivot is the smallest key: the next cut sets its equals in place.
                low = Some(p);
                continue;
            }
            let (first, last) = std::mem::take(&mut keys).split_at_mut(under);
            // The shorter side by a call, the longer one here: a stack of log n calls.
            let (short, long) = if first.len() <= last.len() {
                ((first, low), (last, Some(p)))
            } else {
                ((last, Some(p)), (first, low))
            };
            // SAFETY: the contract.
            unsafe { quick(short.0, flip, depth, room, short.1) };
            (keys, low) = long;
        }
    }

    /// Whether every key equals `p`.
    #[target_feature(enable = "avx2")]
    #[inline]
    fn one_value(keys: &[u64], p: u64) -> bool {
        // No exit inside a block of `2 * U` keys: its keys are compared by registers.
        keys.chunks(2 * U).all(|block| block.iter().fold(0, |any, &k| any | (k ^ p)) == 0)
    }

    /// Sorts `keys` when they hold no other value than `values` (`FEW` at most, in order):
    /// each value counted, then written as many times, in order. A key with another value:
    /// false, and nothing written (the keys before it were only read). One value: nothing
    /// to write.
    ///
    /// # Safety
    /// The CPU has AVX2 and POPCNT.
    #[target_feature(enable = "avx2,popcnt")]
    pub(super) unsafe fn counted(keys: &mut [u64], values: &[u64]) -> bool {
        if values.len() == 1 {
            return one_value(keys, values[0]);
        }
        let mut counts = [0usize; FEW];
        let (blocks, tail) = keys.as_chunks::<{ 2 * LANES }>();
        // SAFETY: the loads are of the two registers of a block.
        unsafe {
            let wanted: [__m256i; FEW] =
                std::array::from_fn(|i| _mm256_set1_epi64x(values[i.min(values.len() - 1)] as i64));
            for block in blocks {
                let low = _mm256_loadu_si256(block.as_ptr().cast());
                let high = _mm256_loadu_si256(block.as_ptr().add(LANES).cast());
                let mut known = 0;
                for (count, &value) in counts.iter_mut().zip(&wanted).take(values.len()) {
                    let lanes =
                        |v| _mm256_movemask_pd(_mm256_castsi256_pd(_mm256_cmpeq_epi64(v, value)));
                    let equal = lanes(low) | lanes(high) << 4;
                    *count += equal.count_ones() as usize;
                    known |= equal;
                }
                if known != 0xFF {
                    return false;
                }
            }
        }
        for &k in tail {
            match values.iter().position(|&v| v == k) {
                Some(at) => counts[at] += 1,
                None => return false,
            }
        }
        // SAFETY: the contract (AVX2).
        unsafe { fill_values(keys, values, &counts[..values.len()]) };
        true
    }

    /// Keys counted between two checks that every key read holds one of the values: an
    /// input with other values is left after that many keys at most (2 KiB read).
    const CHECKED: usize = 512;

    /// `counted` for `K` values at most: each value's count kept by lanes in a
    /// register, every key compared with the `K` values (the last one repeated up to `K`:
    /// a fixed loop), and every `CHECKED` keys the counts checked against the keys read.
    ///
    /// # Safety
    /// The CPU has AVX2.
    #[target_feature(enable = "avx2")]
    pub(super) unsafe fn counted_many<const K: usize>(keys: &mut [u64], values: &[u64]) -> bool {
        let given = values.len();
        assert!((1..=K).contains(&given));
        let mut counts = [0usize; K];
        // SAFETY: the loads are of a whole register of a chunk.
        unsafe {
            let wanted: [__m256i; K] =
                std::array::from_fn(|i| _mm256_set1_epi64x(values[i.min(given - 1)] as i64));
            for chunk in keys.chunks(CHECKED) {
                let (registers, tail) = chunk.as_chunks::<LANES>();
                let mut lanes = [_mm256_setzero_si256(); K];
                for register in registers {
                    let v = _mm256_loadu_si256(register.as_ptr().cast());
                    for (count, &value) in lanes.iter_mut().zip(&wanted) {
                        // An equal lane is -1.
                        *count = _mm256_sub_epi64(*count, _mm256_cmpeq_epi64(v, value));
                    }
                }
                let mut seen = 0;
                for (count, lane) in counts.iter_mut().zip(&lanes).take(given) {
                    let mut each = [0u64; LANES];
                    _mm256_storeu_si256(each.as_mut_ptr().cast(), *lane);
                    let sum = each.iter().sum::<u64>() as usize;
                    *count += sum;
                    seen += sum;
                }
                for &k in tail {
                    match values.iter().position(|&v| v == k) {
                        Some(at) => counts[at] += 1,
                        None => return false,
                    }
                    seen += 1;
                }
                if seen != chunk.len() {
                    return false;
                }
            }
        }
        // SAFETY: the contract (AVX2).
        unsafe { fill_values(keys, values, &counts[..given]) };
        true
    }

    /// Writes each of `values` as many times as its count, in order, over `keys` (as many
    /// as the counts' sum). Keys that take more than the L2 are written by streaming
    /// stores: their lines are not read first, and they are not in the cache anyway.
    ///
    /// # Safety
    /// The CPU has AVX2.
    #[target_feature(enable = "avx2")]
    unsafe fn fill_values(keys: &mut [u64], values: &[u64], counts: &[usize]) {
        if super::large(keys.len()) {
            // SAFETY: the contract.
            return unsafe { stream_values(keys, values, counts) };
        }
        let mut from = 0;
        for (&value, &count) in values.iter().zip(counts) {
            keys[from..from + count].fill(value);
            from += count;
        }
    }

    /// Writes each of `values` as many times as its count, in order, over `keys` (as many
    /// as the counts' sum), by streaming stores: whole registers at the addresses aligned
    /// on a register, the keys before and after them one by one.
    ///
    /// # Safety
    /// The CPU has AVX2.
    #[target_feature(enable = "avx2")]
    pub(super) unsafe fn stream_values(keys: &mut [u64], values: &[u64], counts: &[usize]) {
        let mut from = 0;
        for (&value, &count) in values.iter().zip(counts) {
            let run = &mut keys[from..from + count];
            // SAFETY: a `u64` slice split at a register's alignment: the middle part is
            // whole registers of initialised keys, each written whole.
            unsafe {
                let (head, registers, tail) = run.align_to_mut::<__m256i>();
                head.fill(value);
                let wide = _mm256_set1_epi64x(value as i64);
                for register in registers {
                    _mm256_stream_si256(register, wide);
                }
                tail.fill(value);
            }
            from += count;
        }
        // The streamed lines are visible to every later load.
        _mm_sfence();
    }

    /// The keys under `pivot` (or equal to it too, with `equal`) moved to the start of
    /// `keys`; how many they are. The keys equal to the pivot too are those under the next
    /// value, so every cut is of the keys under a value: one form of compare in the loops.
    /// Signed keys are compared as they are, the others take a bias first (`BIASED`): with
    /// both, signed keys take x0.91 to x0.99 of the time, the others the same (Core Ultra
    /// 185H, cold, two rounds, 1000 keys to 10M).
    ///
    /// # Safety
    /// As `quick`.
    #[target_feature(enable = "avx2,popcnt")]
    #[inline]
    pub(super) unsafe fn cut(
        keys: &mut [u64],
        pivot: u64,
        flip: u64,
        equal: bool,
        room: *mut u64,
    ) -> usize {
        let mut under = pivot;
        if equal {
            // No value after the largest one: every key is under it or equal.
            let Some(next) = (pivot ^ flip).checked_add(1) else { return keys.len() };
            under = next ^ flip;
        }
        // SAFETY: the contract; `partition` gets more than four rounds of keys.
        unsafe {
            match (keys.len() <= TOP, flip == 1 << 63) {
                (true, true) => through::<false>(keys, under, flip, room),
                (true, false) => through::<true>(keys, under, flip, room),
                (false, true) => partition::<false>(keys, under, flip),
                (false, false) => partition::<true>(keys, under, flip),
            }
        }
    }

    /// `partition` of a small piece, through `room`: its keys read in sequence, each
    /// register's first keys written forwards from the start of `room` and its last ones
    /// backwards from the end, then all copied back. No choice of a side, nothing kept
    /// aside: only the counts go from a register to the next.
    ///
    /// # Safety
    /// The CPU has AVX2 and POPCNT; `room` holds as many keys as `keys` or more.
    #[target_feature(enable = "avx2,popcnt")]
    unsafe fn through<const BIASED: bool>(
        keys: &mut [u64],
        pivot: u64,
        flip: u64,
        room: *mut u64,
    ) -> usize {
        let n = keys.len();
        let bias = flip ^ (1 << 63);
        let (mut small, mut large) = (0, n);
        // SAFETY: the stores are of `LANES` keys between `small` and `large`, inside the `n`
        // places of `room`: the keys left to place are a multiple of `LANES` once the odd
        // ones are placed, so the room left is the same store twice (one register left) or
        // two apart.
        unsafe {
            let odd = n % LANES;
            let (ordered_pivot, ordered) = (pivot ^ flip, |k: u64| k ^ flip);
            for &k in &keys[..odd] {
                if ordered(k) < ordered_pivot {
                    *room.add(small) = k;
                    small += 1;
                } else {
                    large -= 1;
                    *room.add(large) = k;
                }
            }
            let bias_v = _mm256_set1_epi64x(bias as i64);
            let pivot_v = _mm256_set1_epi64x((pivot ^ bias) as i64);
            let at = keys.as_ptr();
            let mut i = odd;
            while i < n {
                let v = _mm256_loadu_si256(at.add(i).cast());
                let mask = first::<BIASED>(v, bias_v, pivot_v);
                let lanes = _mm256_loadu_si256(SPLIT[mask].as_ptr().cast());
                let split = _mm256_permutevar8x32_epi32(v, lanes);
                let count = mask.count_ones() as usize;
                _mm256_storeu_si256(room.add(small).cast(), split);
                small += count;
                _mm256_storeu_si256(room.add(large - LANES).cast(), split);
                large -= LANES - count;
                i += LANES;
            }
            debug_assert_eq!(small, large);
            std::ptr::copy_nonoverlapping(room, keys.as_mut_ptr(), n);
        }
        small
    }

    /// The lanes of the keys of `v` under the pivot. `BIASED`: the keys take `bias` before
    /// the signed compare (not `BIASED`: none to take).
    #[target_feature(enable = "avx2,popcnt")]
    #[inline]
    fn first<const BIASED: bool>(v: __m256i, bias: __m256i, pivot: __m256i) -> usize {
        let key = if BIASED { _mm256_xor_si256(v, bias) } else { v };
        _mm256_movemask_pd(_mm256_castsi256_pd(_mm256_cmpgt_epi64(pivot, key))) as usize
    }

    /// Moves the keys under `pivot` to the start of `keys`, the others after them; returns
    /// how many they are.
    ///
    /// # Safety
    /// The CPU has AVX2 and POPCNT; `keys` holds four rounds or more.
    #[target_feature(enable = "avx2,popcnt")]
    unsafe fn partition<const BIASED: bool>(keys: &mut [u64], pivot: u64, flip: u64) -> usize {
        let n = keys.len();
        assert!(n >= 4 * U, "vquick64: {} keys", n);
        // Signed compares: the keys' order as that of signed integers.
        let bias = flip ^ (1 << 63);
        let at = keys.as_mut_ptr();
        // SAFETY: every load and store below is of `LANES` keys inside `keys`: `left` and
        // `right` stay within 0..=n, as far apart as what is read; the stores go to the room
        // freed by the keys already read (see the loops).
        unsafe {
            let bias_v = _mm256_set1_epi64x(bias as i64);
            let pivot_v = _mm256_set1_epi64x((pivot ^ bias) as i64);
            // A register's keys split: the first ones written at the start, the last ones at
            // the end; what the two stores write beside them is free room.
            let put = |v: __m256i, small: &mut usize, large: &mut usize| {
                let mask = first::<BIASED>(v, bias_v, pivot_v);
                let lanes = _mm256_loadu_si256(SPLIT[mask].as_ptr().cast());
                let split = _mm256_permutevar8x32_epi32(v, lanes);
                let count = mask.count_ones() as usize;
                _mm256_storeu_si256(at.add(*small).cast(), split);
                *small += count;
                _mm256_storeu_si256(at.add(*large - LANES).cast(), split);
                *large -= LANES - count;
            };
            let load = |i: usize| _mm256_loadu_si256(at.add(i).cast());
            // `2 * ROUND` registers of each end are kept aside: their places are the first
            // free room, four rounds, and stay that much before every read.
            let aside: [__m256i; 4 * ROUND] = std::array::from_fn(|i| {
                load(if i < 2 * ROUND { i * LANES } else { n - (4 * ROUND - i) * LANES })
            });
            let (mut left, mut right) = (2 * U, n - 2 * U);
            let (mut small, mut large) = (0, n);
            // A round is read on a side whose other side keeps a round of room or more: no
            // store then reaches keys not read yet, whatever the registers' shares. That
            // side is chosen one round ahead, from the room as it is before the round in
            // hand is written (two rounds of room on the other side: one is left whatever
            // these keys are), and without a branch: a choice that follows the keys is
            // mistaken half of the time (a branch per round: 2.5 cycles per register), and
            // an address that waited for the last counts would chain the rounds (measured).
            let mut from_left = 1;
            while right - left >= U {
                let from = [right - U, left][from_left];
                left += U * from_left;
                right -= U * (1 - from_left);
                let round: [__m256i; ROUND] = std::array::from_fn(|i| load(from + i * LANES));
                from_left = usize::from(large - right >= 2 * U);
                round.iter().for_each(|&v| put(v, &mut small, &mut large));
            }
            // Under a round left: by registers, on the left while the right keeps one's room.
            while right - left >= LANES {
                let v = if large - right >= LANES {
                    left += LANES;
                    load(left - LANES)
                } else {
                    right -= LANES;
                    load(right)
                };
                put(v, &mut small, &mut large);
            }
            // Left: the registers aside and the keys between `left` and `right`, as many as
            // the free places from `small` to `large`. The keys between are taken out first:
            // their places are free room too. A register aside is split as the others while
            // the room holds two registers or more (its two stores then cannot reach each
            // other's keys); the last one and the keys between go one by one.
            let mut rest = [0u64; 3 * LANES];
            let between = right - left;
            std::ptr::copy_nonoverlapping(at.add(left), rest.as_mut_ptr(), between);
            let mut pending = between;
            for &v in &aside {
                if large - small >= 2 * LANES {
                    put(v, &mut small, &mut large);
                } else {
                    _mm256_storeu_si256(rest.as_mut_ptr().add(pending).cast(), v);
                    pending += LANES;
                }
            }
            debug_assert_eq!(large - small, pending);
            let (pivot, ordered) = (pivot ^ flip, |k: u64| k ^ flip);
            for &k in &rest[..pending] {
                if ordered(k) < pivot {
                    *at.add(small) = k;
                    small += 1;
                } else {
                    large -= 1;
                    *at.add(large) = k;
                }
            }
            debug_assert_eq!(small, large);
            small
        }
    }
}

#[cfg(test)] mod tests;
