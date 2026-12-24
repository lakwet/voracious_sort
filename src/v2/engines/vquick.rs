//! A quicksort whose partition works on whole SIMD registers: 32-bit keys, AVX2 (8 keys
//! per register). For arrays between the SIMD networks (`simd32`) and the sizes where a
//! radix sort costs less; unstable, in place, no buffer.
//!
//! One step: a pivot from a sample; each register is compared with it at once, a table
//! gives the permutation that puts its smaller keys first and the others last, and the
//! register is written at both ends of the free room. No branch on a key. Small pieces are
//! cut the same way through a buffer on the stack, down to pieces for one network.
//!
//! Idea: the partition by registers with a compress (Bramas, 2017; Blacher et al., vqsort,
//! 2022; x86-simd-sort, Intel, 2022); the two-ended in-place writes as in these.

// Elsewhere than on x86-64 only the fallback is reached, for now.
#![cfg_attr(not(target_arch = "x86_64"), allow(dead_code))]

#[cfg(target_arch = "x86_64")] use super::simd32;

/// Keys of the buffer on the stack through which small pieces are partitioned (16 KiB).
const ROOM: usize = TOP;

/// The largest piece partitioned through the buffer: with 4096 the sort takes x0.89 of its
/// time without the buffer (Core Ultra 185H, cold, 500 keys to 10M); 1024 is slower, 16384
/// the same within the noise.
const TOP: usize = 4096;
/// The largest piece left to one network: what the networks on columns hold in registers
/// (`simd32`: 32 registers of 8 keys). With pieces of 128 keys the sort takes x1.04 to x1.15
/// of that time from 1000 to 100k keys (Core Ultra 185H, cold).
const BLOCK: usize = 256;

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
        x86_detected!("avx2") && x86_detected!("popcnt") && simd32::available()
    }
    #[cfg(not(target_arch = "x86_64"))]
    {
        false
    }
}

/// Whether this CPU runs the AVX-512 form (with `available`).
#[cfg(target_arch = "x86_64")]
#[inline]
fn wide() -> bool { x86_detected!("avx512f") }

/// Sorts `keys` compared as `k ^ flip` (0: unsigned keys, the sign bit: signed ones).
/// Without AVX2: the standard unstable sort.
pub(crate) fn sort(keys: &mut [u32], flip: u32) {
    #[cfg(target_arch = "x86_64")]
    if available() {
        let mut room = std::mem::MaybeUninit::<[u32; ROOM]>::uninit();
        let room = room.as_mut_ptr().cast();
        // SAFETY: the instruction sets of each form were detected; `room` holds `ROOM` keys.
        return unsafe {
            if wide() { avx512::quick(keys, flip, DEPTH, room, None) } else {
                avx2::quick::<true>(keys, flip, DEPTH, room, None)
            }
        };
    }
    fallback(keys, flip);
}

/// Sorts the bits of `f32` keys in the `total_cmp` order: as signed integers the keys of
/// each sign are together, the negative ones first but in the reverse order (a larger
/// magnitude is a larger integer), so they are sorted as signed integers (no bias, see
/// `avx2::cut`) and the negative ones are then reversed. No conversion of a key.
pub(crate) fn sort_floats(bits: &mut [u32]) {
    sort(bits, 1 << 31);
    let negative = bits.partition_point(|b| b >> 31 == 1);
    bits[..negative].reverse();
}

/// The standard sort in the keys' order.
fn fallback(keys: &mut [u32], flip: u32) { keys.sort_unstable_by_key(|k| k ^ flip) }

/// The median of three keys in the order of `k ^ flip`.
fn median(a: u32, b: u32, c: u32, flip: u32) -> u32 {
    let (x, y, z) = (a ^ flip, b ^ flip, c ^ flip);
    (x.max(y).min(x.min(y).max(z))) ^ flip
}

/// Keys of the pivot's sample.
const SAMPLE: usize = 9;

/// `SAMPLE` keys spread over `keys` (`SAMPLE` or more).
fn sample(keys: &[u32]) -> [u32; SAMPLE] {
    let step = keys.len() / SAMPLE;
    std::array::from_fn(|i| keys[i * step + step / 2])
}

/// The place sampled in the `i`-th stretch of `step` keys: anywhere in it, by a hash of
/// `i`. Places at a regular step see one residue only of keys that follow a period (signs
/// that alternate: every sampled key of one sign).
#[cfg(target_arch = "x86_64")]
fn spot(i: usize, step: usize) -> usize {
    let hash = (i as u32).wrapping_add(1).wrapping_mul(0x9E37_79B9);
    i * step + ((u64::from(hash) * step as u64) >> 32) as usize
}

/// A pivot: the median of the medians of the three triples of a sample, and how many of the
/// sampled keys equal it.
fn pivot_of(s: &[u32; SAMPLE], flip: u32) -> (u32, usize) {
    let of = |i: usize| median(s[i], s[i + 1], s[i + 2], flip);
    let p = median(of(0), of(3), of(6), flip);
    (p, s.iter().filter(|&&k| k == p).count())
}

/// `pivot_of` the sample of `keys`.
#[cfg(test)]
fn pivot(keys: &[u32], flip: u32) -> (u32, usize) { pivot_of(&sample(keys), flip) }

/// Distinct values up to which a piece is sorted by counting them: each costs a compare
/// per register in the count, so four values cost about one cut, and replace two. With it
/// 16 values take x0.79 to x0.94 of the time from 10k keys to 1M, values in runs x0.64 to
/// x0.91, other inputs the same (Core Ultra 185H, cold, two rounds).
const FEW: usize = 4;

/// The distinct keys of a sample in their order, and how many they are, when `FEW` or
/// fewer.
fn few_of(s: &[u32; SAMPLE], flip: u32) -> Option<([u32; FEW], usize)> { distinct(s, flip) }

/// The distinct keys of `s` in their order, and how many they are, when `M` or fewer.
fn distinct<const S: usize, const M: usize>(s: &[u32; S], flip: u32)
-> Option<([u32; M], usize)> {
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
/// before the pieces are counted; one count reads it once. With 16, inputs of 16 values
/// take x0.59 to x0.87 of the time from 1M keys to 10M (streaming stores included, see
/// `fill_values`), other inputs the same (Core Ultra 185H, cold, two rounds). Smaller
/// pieces are left to the cuts: looked at too, inputs with a few frequent values among
/// many others took up to x1.4 of the time at 10k keys (the sample, then a count given up).
#[cfg(target_arch = "x86_64")]
const MANY: usize = 16;

/// Keys of the sample that looks for `MANY` values: eight per value, so that 16 values
/// of equal shares are all met but once in 300 (four per value: one missed once in four).
/// With it inputs of 16 values take x0.88 to x1.02 of the time from 600k keys (Core Ultra
/// 185H, cold, two rounds). Taken at places off a regular step (`spot`).
#[cfg(target_arch = "x86_64")]
const WIDE_SAMPLE: usize = 8 * MANY;

/// Whether a piece of `n` keys with the sample `s` is looked at for `MANY` values: larger
/// than the L2, and a value met twice in its sample (16 values: 94 % of the samples).
#[cfg(target_arch = "x86_64")]
#[inline]
fn many(n: usize, s: &[u32; SAMPLE]) -> bool {
    large(n) && (1..SAMPLE).any(|i| s[..i].contains(&s[i]))
}

/// Trials (dev builds) of the AVX-512 form. Bits 3 to 6: its cut (`avx512::cut2`). Bit 7:
/// the AVX-512 networks take pieces of half their largest size at most (a larger piece
/// is cut once more).
#[cfg(feature = "ab")]
pub(crate) static TRIAL: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(0);

/// Whether `n` keys take more than the L2.
#[cfg(target_arch = "x86_64")]
#[inline]
fn large(n: usize) -> bool { n * std::mem::size_of::<u32>() > crate::v2::cache::l2_bytes() }

/// The distinct keys of `WIDE_SAMPLE` keys spread over `keys` (as many or more), in their
/// order, and how many they are, when `MANY` or fewer.
#[cfg(target_arch = "x86_64")]
fn many_of(keys: &[u32], flip: u32) -> Option<([u32; MANY], usize)> {
    let step = keys.len() / WIDE_SAMPLE;
    let s: [u32; WIDE_SAMPLE] = std::array::from_fn(|i| keys[spot(i, step)]);
    distinct(&s, flip)
}

/// For each mask of a register's keys under the pivot: the lanes of these keys, then the
/// lanes of the others.
#[cfg(target_arch = "x86_64")]
static SPLIT: [[u8; 8]; 256] = split_table();

#[cfg(target_arch = "x86_64")]
const fn split_table() -> [[u8; 8]; 256] {
    let mut table = [[0u8; 8]; 256];
    let mut mask = 0;
    while mask < 256 {
        let (mut at, mut bit) = (0, 0);
        while bit < 16 {
            // First the lanes whose bit is set, then the others.
            let (lane, set) = (bit % 8, bit < 8);
            if (mask >> lane & 1 == 1) == set {
                table[mask][at] = lane as u8;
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
    use super::{fallback, few_of, pivot_of, sample, simd32, BLOCK, FEW, MANY, SPLIT, TOP};
    use std::arch::x86_64::*;

    /// Keys of a register.
    const LANES: usize = 8;
    /// Registers read at once on one side: their loads and compares do not wait for one
    /// another, and a side is read by longer stretches. With 8 the sort takes x0.87 to
    /// x0.95 of its time with 4 from 300k keys to 10M (Core Ultra 185H, cold, two rounds);
    /// 16 is the same within the noise.
    const ROUND: usize = 8;
    /// Keys of a round.
    const U: usize = ROUND * LANES;

    /// Sorts `keys`; `depth` cuts left before the fallback. A piece of `BLOCK` keys or fewer
    /// goes to one network; a larger one is cut by a pivot: through `room` up to `TOP` keys,
    /// in place beyond. `low`: a key that no key of the piece is under, when one is known.
    ///
    /// The keys equal to a pivot stay with the larger ones, whose smallest key is then known:
    /// they are set in place, by one cut, only when a later pivot is that key (no key is
    /// under it, so those that go first equal it). With 16 values this takes x0.86 to x0.93
    /// of the time of a second cut after each pivot met several times in its sample (Core
    /// Ultra 185H, 10k to 1M keys); other inputs the same.
    ///
    /// # Safety
    /// The CPU has AVX2 and POPCNT (`available`); `room` holds `TOP` keys or more.
    #[target_feature(enable = "avx2,popcnt")]
    pub(super) unsafe fn quick<const APART: bool>(
        mut keys: &mut [u32], flip: u32, mut depth: u32, room: *mut u32, mut low: Option<u32>,
    ) {
        loop {
            if keys.len() <= BLOCK {
                return if keys.len() > 1 { simd32::sort(keys, flip) };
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
                    if APART {
                        // The count met a key with another value: these keys are few, as
                        // far as the sample tells, and are set apart in one read.
                        // SAFETY: the contract.
                        return unsafe {
                            if count <= MANY / 2 {
                                apart::<{ MANY / 2 }>(keys, &values[..count], flip, depth, room)
                            } else {
                                apart::<MANY>(keys, &values[..count], flip, depth, room)
                            }
                        };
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
            unsafe { quick::<APART>(short.0, flip, depth, room, short.1) };
            (keys, low) = long;
        }
    }

    /// Sorts `keys`, most of which hold one of `values` (`K` at most, in order): one read
    /// counts each value and packs the other keys at the start (`tally`), these are
    /// sorted, then the values' runs are written between them from the end (`weave`).
    /// When the other keys are more than half (the sample was wrong), they are sorted
    /// without a further try (`quick::<false>`): a wrong sample costs one read. Inputs of a
    /// few frequent values among rare others take x0.77 to x0.97 of the time from 600k
    /// keys to 10M, others the same (Core Ultra 185H, cold, two rounds); set apart before
    /// any count, inputs of 16 values alone took x1.2 to x1.3: hence after the count.
    ///
    /// # Safety
    /// As `quick`.
    #[target_feature(enable = "avx2,popcnt")]
    unsafe fn apart<const K: usize>(
        keys: &mut [u32], values: &[u32], flip: u32, depth: u32, room: *mut u32,
    ) {
        // SAFETY: the contract.
        unsafe {
            let (counts, others) = tally::<K>(keys, values);
            if others <= keys.len() / 2 {
                quick::<true>(&mut keys[..others], flip, depth, room, None);
            } else {
                quick::<false>(&mut keys[..others], flip, depth, room, None);
            }
            weave(keys, others, values, &counts[..values.len()], flip);
        }
    }

    /// Counts the keys equal to each of `values` (`K` at most) and moves the other keys to
    /// the start of `keys`, in their order; returns the counts and how many the others
    /// are. What follows them in `keys` is then unspecified.
    ///
    /// # Safety
    /// The CPU has AVX2 and POPCNT.
    #[target_feature(enable = "avx2,popcnt")]
    pub(super) unsafe fn tally<const K: usize>(keys: &mut [u32], values: &[u32])
    -> ([usize; K], usize) {
        let (n, given) = (keys.len(), values.len());
        assert!((1..=K).contains(&given));
        let (mut counts, mut others) = ([0usize; K], 0);
        let at = keys.as_mut_ptr();
        let mut i = 0;
        // SAFETY: the loads are of `LANES` keys from `i`, inside `keys`; the stores are of
        // `LANES` keys from `others`, which is `i` at most: inside the keys already read
        // and the register in hand.
        unsafe {
            let wanted: [__m256i; K] =
                std::array::from_fn(|i| _mm256_set1_epi32(values[i.min(given - 1)] as i32));
            while i + LANES <= n {
                // The counts by lanes are added up every `CHECKED` keys (no lane overflows).
                let stop = (i + CHECKED).min(n);
                let mut lanes = [_mm256_setzero_si256(); K];
                while i + LANES <= stop {
                    let v = _mm256_loadu_si256(at.add(i).cast());
                    let mut known = _mm256_setzero_si256();
                    for (count, &value) in lanes.iter_mut().zip(&wanted) {
                        let equal = _mm256_cmpeq_epi32(v, value);
                        // An equal lane is -1.
                        *count = _mm256_sub_epi32(*count, equal);
                        known = _mm256_or_si256(known, equal);
                    }
                    let other = !_mm256_movemask_ps(_mm256_castsi256_ps(known)) as usize & 0xFF;
                    let first = _mm_loadl_epi64(SPLIT[other].as_ptr().cast());
                    let packed = _mm256_permutevar8x32_epi32(v, _mm256_cvtepu8_epi32(first));
                    _mm256_storeu_si256(at.add(others).cast(), packed);
                    others += other.count_ones() as usize;
                    i += LANES;
                }
                for (count, lane) in counts.iter_mut().zip(&lanes).take(given) {
                    let mut each = [0u32; LANES];
                    _mm256_storeu_si256(each.as_mut_ptr().cast(), *lane);
                    *count += each.iter().sum::<u32>() as usize;
                }
            }
        }
        for j in i..n {
            let k = keys[j];
            match values.iter().position(|&v| v == k) {
                Some(at) => counts[at] += 1,
                None => {
                    keys[others] = k;
                    others += 1;
                }
            }
        }
        (counts, others)
    }

    /// Writes the sorted keys from the `others` first keys of `keys`, sorted, and the
    /// `counts` of `values` (in order, none of them among the others): from the end, each
    /// value's run after the other keys over it. A place is written only once the key it
    /// held is moved: the places left are as many as the keys left to write.
    ///
    /// # Safety
    /// The CPU has AVX2; `others` and the counts add up to the keys.
    #[target_feature(enable = "avx2")]
    pub(super) unsafe fn weave(
        keys: &mut [u32], others: usize, values: &[u32], counts: &[usize], flip: u32,
    ) {
        let stream = super::large(keys.len());
        let (mut out, mut left) = (keys.len(), others);
        assert_eq!(out, others + counts.iter().sum::<usize>());
        for (&value, &count) in values.iter().zip(counts).rev() {
            while left > 0 && keys[left - 1] ^ flip > value ^ flip {
                out -= 1;
                left -= 1;
                keys[out] = keys[left];
            }
            let run = &mut keys[out - count..out];
            if stream {
                // SAFETY: the contract.
                unsafe { stream_values(run, &[value], &[count]) };
            } else {
                run.fill(value);
            }
            out -= count;
        }
        debug_assert_eq!(out, left);
    }

    /// Whether every key equals `p`.
    #[target_feature(enable = "avx2")]
    #[inline]
    fn one_value(keys: &[u32], p: u32) -> bool {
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
    pub(super) unsafe fn counted(keys: &mut [u32], values: &[u32]) -> bool {
        if values.len() == 1 {
            return one_value(keys, values[0]);
        }
        let mut counts = [0usize; FEW];
        let (blocks, tail) = keys.as_chunks::<{ 2 * LANES }>();
        // SAFETY: the loads are of the two registers of a block.
        unsafe {
            let wanted: [__m256i; FEW] = std::array::from_fn(|i| {
                _mm256_set1_epi32(values[i.min(values.len() - 1)] as i32)
            });
            for block in blocks {
                let low = _mm256_loadu_si256(block.as_ptr().cast());
                let high = _mm256_loadu_si256(block.as_ptr().add(LANES).cast());
                let mut known = 0;
                for (count, &value) in counts.iter_mut().zip(&wanted).take(values.len()) {
                    let lanes = |v| {
                        _mm256_movemask_ps(_mm256_castsi256_ps(_mm256_cmpeq_epi32(v, value)))
                    };
                    let equal = lanes(low) | lanes(high) << 8;
                    *count += equal.count_ones() as usize;
                    known |= equal;
                }
                if known != 0xFFFF {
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
    pub(super) unsafe fn counted_many<const K: usize>(keys: &mut [u32], values: &[u32])
    -> bool {
        // SAFETY: the contract.
        unsafe { counted_or_where::<K>(keys, values) }.is_ok()
    }

    /// `counted_many`; when given up: the start of the `CHECKED` keys that hold a key with
    /// another value.
    ///
    /// # Safety
    /// The CPU has AVX2.
    #[target_feature(enable = "avx2")]
    pub(super) unsafe fn counted_or_where<const K: usize>(keys: &mut [u32], values: &[u32])
    -> Result<(), usize> {
        let given = values.len();
        assert!((1..=K).contains(&given));
        let mut counts = [0usize; K];
        // SAFETY: the loads are of a whole register of a chunk.
        unsafe {
            let wanted: [__m256i; K] =
                std::array::from_fn(|i| _mm256_set1_epi32(values[i.min(given - 1)] as i32));
            for (nth, chunk) in keys.chunks(CHECKED).enumerate() {
                let (registers, tail) = chunk.as_chunks::<LANES>();
                let mut lanes = [_mm256_setzero_si256(); K];
                for register in registers {
                    let v = _mm256_loadu_si256(register.as_ptr().cast());
                    for (count, &value) in lanes.iter_mut().zip(&wanted) {
                        // An equal lane is -1.
                        *count = _mm256_sub_epi32(*count, _mm256_cmpeq_epi32(v, value));
                    }
                }
                let mut seen = 0;
                for (count, lane) in counts.iter_mut().zip(&lanes).take(given) {
                    let mut each = [0u32; LANES];
                    _mm256_storeu_si256(each.as_mut_ptr().cast(), *lane);
                    let sum = each.iter().sum::<u32>() as usize;
                    *count += sum;
                    seen += sum;
                }
                for &k in tail {
                    match values.iter().position(|&v| v == k) {
                        Some(at) => counts[at] += 1,
                        None => return Err(nth * CHECKED),
                    }
                    seen += 1;
                }
                if seen != chunk.len() {
                    return Err(nth * CHECKED);
                }
            }
        }
        // SAFETY: the contract (AVX2).
        unsafe { fill_values(keys, values, &counts[..given]) };
        Ok(())
    }

    /// Writes each of `values` as many times as its count, in order, over `keys` (as many
    /// as the counts' sum). Keys that take more than the L2 are written by streaming
    /// stores: their lines are not read first, and they are not in the cache anyway (with
    /// them 16 values take x0.8 of the time at 10M keys, Core Ultra 185H).
    ///
    /// # Safety
    /// The CPU has AVX2.
    #[target_feature(enable = "avx2")]
    unsafe fn fill_values(keys: &mut [u32], values: &[u32], counts: &[usize]) {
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
    pub(super) unsafe fn stream_values(keys: &mut [u32], values: &[u32], counts: &[usize]) {
        let mut from = 0;
        for (&value, &count) in values.iter().zip(counts) {
            let run = &mut keys[from..from + count];
            // SAFETY: a `u32` slice split at a register's alignment: the middle part is
            // whole registers of initialised keys, each written whole.
            unsafe {
                let (head, registers, tail) = run.align_to_mut::<__m256i>();
                head.fill(value);
                let wide = _mm256_set1_epi32(value as i32);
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
    /// both, signed keys take x0.90 to x0.98 of the time, the others the same (Core Ultra
    /// 185H, cold, two rounds, 10k keys to 10M).
    ///
    /// # Safety
    /// As `quick`.
    #[target_feature(enable = "avx2,popcnt")]
    #[inline]
    pub(super) unsafe fn cut(
        keys: &mut [u32], pivot: u32, flip: u32, equal: bool, room: *mut u32,
    ) -> usize {
        let mut under = pivot;
        if equal {
            // No value after the largest one: every key is under it or equal.
            let Some(next) = (pivot ^ flip).checked_add(1) else { return keys.len() };
            under = next ^ flip;
        }
        // SAFETY: the contract; `partition` gets more than four rounds of keys.
        unsafe {
            match (keys.len() <= TOP, flip == 1 << 31) {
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
        keys: &mut [u32], pivot: u32, flip: u32, room: *mut u32,
    ) -> usize {
        let n = keys.len();
        let bias = flip ^ (1 << 31);
        debug_assert!(BIASED || bias == 0);
        let (mut small, mut large) = (0, n);
        // SAFETY: the stores are of `LANES` keys between `small` and `large`, inside the `n`
        // places of `room`: the keys left to place are a multiple of `LANES` once the odd
        // ones are placed, so the room left is the same store twice (one register left) or
        // two apart.
        unsafe {
            let odd = n % LANES;
            let (ordered_pivot, ordered) = (pivot ^ flip, |k: u32| k ^ flip);
            for &k in &keys[..odd] {
                if ordered(k) < ordered_pivot {
                    *room.add(small) = k;
                    small += 1;
                } else {
                    large -= 1;
                    *room.add(large) = k;
                }
            }
            let bias_v = _mm256_set1_epi32(bias as i32);
            let pivot_v = _mm256_set1_epi32((pivot ^ bias) as i32);
            let at = keys.as_ptr();
            let mut i = odd;
            while i < n {
                let v = _mm256_loadu_si256(at.add(i).cast());
                let mask = first::<BIASED>(v, bias_v, pivot_v);
                let lanes = _mm256_cvtepu8_epi32(_mm_loadl_epi64(SPLIT[mask].as_ptr().cast()));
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
        _mm256_movemask_ps(_mm256_castsi256_ps(_mm256_cmpgt_epi32(pivot, key))) as usize
    }

    /// Moves the keys under `pivot` to the start of `keys`, the others after them; returns
    /// how many they are.
    ///
    /// # Safety
    /// The CPU has AVX2 and POPCNT; `keys` holds four rounds or more.
    #[target_feature(enable = "avx2,popcnt")]
    unsafe fn partition<const BIASED: bool>(keys: &mut [u32], pivot: u32, flip: u32)
    -> usize {
        let n = keys.len();
        assert!(n >= 4 * U, "vquick: {} keys", n);
        // Signed compares: the keys' order as that of signed integers.
        let bias = flip ^ (1 << 31);
        let at = keys.as_mut_ptr();
        // SAFETY: every load and store below is of `LANES` keys inside `keys`: `left` and
        // `right` stay within 0..=n, as far apart as what is read; the stores go to the room
        // freed by the keys already read (see the loops).
        unsafe {
            let bias_v = _mm256_set1_epi32(bias as i32);
            let pivot_v = _mm256_set1_epi32((pivot ^ bias) as i32);
            // A register's keys split: the first ones written at the start, the last ones at
            // the end; what the two stores write beside them is free room.
            let put = |v: __m256i, small: &mut usize, large: &mut usize| {
                let mask = first::<BIASED>(v, bias_v, pivot_v);
                let lanes = _mm256_cvtepu8_epi32(_mm_loadl_epi64(SPLIT[mask].as_ptr().cast()));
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
            let mut rest = [0u32; 3 * LANES];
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
            let (pivot, ordered) = (pivot ^ flip, |k: u32| k ^ flip);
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

/// The same sort in AVX-512 registers (16 keys each): the keys of a register that go first
/// are packed by one instruction (a compress under the compare's mask), no table; pieces of
/// `WIDE` keys or fewer go to the AVX-512 networks.
#[cfg(target_arch = "x86_64")]
mod avx512 {
    use super::{fallback, few_of, pivot_of, sample, simd32, MANY, TOP};
    use std::arch::x86_64::*;

    /// Keys of a register.
    const LANES: usize = 16;
    /// The largest piece left to one network: what the AVX-512 networks hold.
    const WIDE: usize = simd32::WIDE_MAX;
    /// The largest piece left to the AVX2 networks: under a half-full AVX-512 one.
    const NARROW: usize = simd32::COLUMNS_MAX / 2;
    /// Registers read at once on one side: their loads and compares do not wait for one
    /// another.
    const ROUND: usize = 4;
    /// Keys of a round.
    const U: usize = ROUND * LANES;

    /// Sorts `keys`; `depth` cuts left before the fallback. A piece of `WIDE` keys or fewer
    /// goes to one network; a larger one is cut by a pivot: through `room` up to `TOP` keys,
    /// in place beyond. `low`: a key that no key of the piece is under, when one is known.
    ///
    /// The keys equal to a pivot stay with the larger ones, whose smallest key is then known:
    /// they are set in place, by one cut, only when a later pivot is that key (no key is
    /// under it, so those that go first equal it). With 16 values this takes x0.86 to x0.93
    /// of the time of a second cut after each pivot met several times in its sample (Core
    /// Ultra 185H, 10k to 1M keys); other inputs the same.
    ///
    /// # Safety
    /// The CPU has AVX-512F, AVX2 and POPCNT (`wide`); `room` holds `TOP` keys or more.
    #[target_feature(enable = "avx512f,avx2,popcnt")]
    pub(super) unsafe fn quick(
        mut keys: &mut [u32], flip: u32, mut depth: u32, room: *mut u32, mut low: Option<u32>,
    ) {
        loop {
            if keys.len() <= NARROW {
                return if keys.len() > 1 { simd32::sort(keys, flip) };
            }
            #[cfg(feature = "ab")]
            let wide = if super::TRIAL.load(std::sync::atomic::Ordering::Relaxed) & 128 != 0 {
                WIDE / 2
            } else {
                WIDE
            };
            #[cfg(not(feature = "ab"))]
            let wide = WIDE;
            if keys.len() <= wide {
                simd32::sort_columns_wide(keys, flip);
                return;
            }
            if depth == 0 {
                return fallback(keys, flip);
            }
            depth -= 1;
            let sampled = sample(keys);
            if let Some((values, count)) = few_of(&sampled, flip) {
                // SAFETY: the contract (AVX2 too).
                if unsafe { super::avx2::counted(keys, &values[..count]) } {
                    return;
                }
            }
            if super::many(keys.len(), &sampled) {
                if let Some((values, count)) = super::many_of(keys, flip) {
                    // SAFETY: the contract (AVX2 is part of it).
                    let done = unsafe {
                        if count <= MANY / 2 {
                            super::avx2::counted_many::<{ MANY / 2 }>(keys, &values[..count])
                        } else {
                            super::avx2::counted_many::<MANY>(keys, &values[..count])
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

    /// The keys under `pivot` (or equal to it too, with `equal`) moved to the start of
    /// `keys`; how many they are.
    ///
    /// # Safety
    /// As `quick`.
    #[target_feature(enable = "avx512f,avx2,popcnt")]
    #[inline]
    unsafe fn cut(keys: &mut [u32], pivot: u32, flip: u32, equal: bool, room: *mut u32) -> usize {
        // SAFETY: the contract; `partition` gets more than four rounds of keys.
        unsafe {
            #[cfg(feature = "ab")]
            {
                let trial = super::TRIAL.load(std::sync::atomic::Ordering::Relaxed);
                if trial & 8 != 0 {
                    let top = if trial & 64 != 0 { TOP / 4 } else { TOP };
                    return cut2(
                        keys, pivot, flip, equal, room, trial & 16 != 0, trial & 32 != 0, top,
                    );
                }
            }
            if keys.len() <= TOP { through(keys, pivot, flip, equal, room) } else {
                partition(keys, pivot, flip, equal)
            }
        }
    }

    /// `cut` (trial, bit 3 of `TRIAL`): as the AVX2 form's cut, the keys equal to the pivot
    /// too are those under the next value, and the keys are compared as they are (signed
    /// or unsigned compares, no flip applied). `long` (bit 4): rounds of 8 registers in
    /// place. `joined` (bit 5): a register's keys joined in one register, written whole at
    /// both ends (no masked store). `top` (bit 6: a quarter of `TOP`): the largest piece cut
    /// through the buffer; a larger one is cut in place (it holds four rounds of 8).
    ///
    /// # Safety
    /// As `quick`; `flip` is 0 or the sign bit.
    #[cfg(feature = "ab")]
    #[target_feature(enable = "avx512f,avx2,popcnt")]
    pub(super) unsafe fn cut2(
        keys: &mut [u32], pivot: u32, flip: u32, equal: bool, room: *mut u32, long: bool,
        joined: bool, top: usize,
    ) -> usize {
        assert!(flip == 0 || flip == 1 << 31);
        let mut under = pivot;
        if equal {
            // No value after the largest one: every key is under it or equal.
            let Some(next) = (pivot ^ flip).checked_add(1) else { return keys.len() };
            under = next ^ flip;
        }
        // SAFETY: the contract; `partition2` gets more than four rounds of keys.
        unsafe {
            match (keys.len() <= top, flip != 0, joined, long) {
                (true, false, false, _) => through2::<false, false>(keys, under, flip, room),
                (true, false, true, _) => through2::<false, true>(keys, under, flip, room),
                (true, true, false, _) => through2::<true, false>(keys, under, flip, room),
                (true, true, true, _) => through2::<true, true>(keys, under, flip, room),
                (false, false, false, false) => partition2::<false, false, 4>(keys, under, flip),
                (false, false, true, false) => partition2::<false, true, 4>(keys, under, flip),
                (false, true, false, false) => partition2::<true, false, 4>(keys, under, flip),
                (false, true, true, false) => partition2::<true, true, 4>(keys, under, flip),
                (false, false, false, true) => partition2::<false, false, 8>(keys, under, flip),
                (false, false, true, true) => partition2::<false, true, 8>(keys, under, flip),
                (false, true, false, true) => partition2::<true, false, 8>(keys, under, flip),
                (false, true, true, true) => partition2::<true, true, 8>(keys, under, flip),
            }
        }
    }

    /// For each count of a register's first keys: the lanes of a register that joins them
    /// (packed at the start of a first source) with the others (packed at the start of a
    /// second source, whose lanes are numbered from `LANES`).
    #[cfg(feature = "ab")]
    static JOIN: [[u32; LANES]; LANES + 1] = {
        let mut table = [[0u32; LANES]; LANES + 1];
        let mut count = 0;
        while count <= LANES {
            let mut lane = 0;
            while lane < LANES {
                table[count][lane] =
                    if lane < count { lane as u32 } else { (LANES + lane - count) as u32 };
                lane += 1;
            }
            count += 1;
        }
        table
    };

    /// The lanes of the keys of `v` under the pivot, compared as they are.
    #[cfg(feature = "ab")]
    #[target_feature(enable = "avx512f,avx2,popcnt")]
    #[inline]
    fn under<const SIGNED: bool>(v: __m512i, pivot: __m512i) -> u16 {
        if SIGNED { _mm512_cmplt_epi32_mask(v, pivot) } else { _mm512_cmplt_epu32_mask(v, pivot) }
    }

    /// `put`, or with `JOINED` the keys of `v` in one register, the first ones then the
    /// others, written whole from `small` and whole up to `large` (as the AVX2 form: what
    /// the two stores write beside the keys is free room).
    ///
    /// # Safety
    /// As `put`; with `JOINED` the places from `small` to `large` are a register or
    /// more, or exactly the keys of `v`.
    #[cfg(feature = "ab")]
    #[target_feature(enable = "avx512f,avx2,popcnt")]
    #[inline]
    unsafe fn put2<const JOINED: bool>(
        v: __m512i, mask: u16, to: *mut u32, small: &mut usize, large: &mut usize,
    ) {
        // SAFETY: the contract.
        unsafe {
            if !JOINED {
                return put(v, mask, to, small, large);
            }
            let count = mask.count_ones() as usize;
            let lanes = _mm512_loadu_si512(JOIN[count].as_ptr().cast());
            let all = _mm512_permutex2var_epi32(
                _mm512_maskz_compress_epi32(mask, v),
                lanes,
                _mm512_maskz_compress_epi32(!mask, v),
            );
            _mm512_storeu_si512(to.add(*small).cast(), all);
            *small += count;
            _mm512_storeu_si512(to.add(*large - LANES).cast(), all);
            *large -= LANES - count;
        }
    }

    /// `through` for the keys under `pivot`, compared as they are (trial).
    ///
    /// # Safety
    /// As `through`.
    #[cfg(feature = "ab")]
    #[target_feature(enable = "avx512f,avx2,popcnt")]
    unsafe fn through2<const SIGNED: bool, const JOINED: bool>(
        keys: &mut [u32], pivot: u32, flip: u32, room: *mut u32,
    ) -> usize {
        let n = keys.len();
        let (mut small, mut large) = (0, n);
        // SAFETY: as `through`.
        unsafe {
            let odd = n % LANES;
            for &k in &keys[..odd] {
                if k ^ flip < pivot ^ flip {
                    *room.add(small) = k;
                    small += 1;
                } else {
                    large -= 1;
                    *room.add(large) = k;
                }
            }
            let pivot_v = _mm512_set1_epi32(pivot as i32);
            let at = keys.as_ptr();
            let mut i = odd;
            while i < n {
                let v = _mm512_loadu_si512(at.add(i).cast());
                put2::<JOINED>(v, under::<SIGNED>(v, pivot_v), room, &mut small, &mut large);
                i += LANES;
            }
            debug_assert_eq!(small, large);
            std::ptr::copy_nonoverlapping(room, keys.as_mut_ptr(), n);
        }
        small
    }

    /// `partition` for the keys under `pivot`, compared as they are, by rounds of `R`
    /// registers (8 at most) (trial).
    ///
    /// # Safety
    /// As `partition`; `keys` holds four rounds of `R` registers or more.
    #[cfg(feature = "ab")]
    #[target_feature(enable = "avx512f,avx2,popcnt")]
    unsafe fn partition2<const SIGNED: bool, const JOINED: bool, const R: usize>(
        keys: &mut [u32], pivot: u32, flip: u32,
    ) -> usize {
        let (n, u) = (keys.len(), R * LANES);
        assert!(R <= 8 && n >= 4 * u, "vquick (AVX-512): {} keys", n);
        let at = keys.as_mut_ptr();
        // SAFETY: as `partition`.
        unsafe {
            let pivot_v = _mm512_set1_epi32(pivot as i32);
            let put = |v: __m512i, small: &mut usize, large: &mut usize| {
                put2::<JOINED>(v, under::<SIGNED>(v, pivot_v), at, small, large)
            };
            let load = |i: usize| _mm512_loadu_si512(at.add(i).cast());
            // The `4 * R` first registers of the array are the ones kept aside.
            let aside: [__m512i; 32] = std::array::from_fn(|i| {
                if i >= 4 * R {
                    _mm512_setzero_si512()
                } else {
                    load(if i < 2 * R { i * LANES } else { n - (4 * R - i) * LANES })
                }
            });
            let (mut left, mut right) = (2 * u, n - 2 * u);
            let (mut small, mut large) = (0, n);
            let mut from_left = 1;
            while right - left >= u {
                let from = [right - u, left][from_left];
                left += u * from_left;
                right -= u * (1 - from_left);
                let round: [__m512i; R] = std::array::from_fn(|i| load(from + i * LANES));
                from_left = usize::from(large - right >= 2 * u);
                for &v in &round {
                    put(v, &mut small, &mut large);
                }
            }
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
            let mut rest = [0u32; 3 * LANES];
            let between = right - left;
            std::ptr::copy_nonoverlapping(at.add(left), rest.as_mut_ptr(), between);
            let mut pending = between;
            for &v in &aside[..4 * R] {
                if large - small >= 2 * LANES {
                    put(v, &mut small, &mut large);
                } else {
                    _mm512_storeu_si512(rest.as_mut_ptr().add(pending).cast(), v);
                    pending += LANES;
                }
            }
            debug_assert_eq!(large - small, pending);
            for &k in &rest[..pending] {
                if k ^ flip < pivot ^ flip {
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

    /// `partition` of a small piece, through `room`: its keys read in sequence, each
    /// register's first keys written forwards from the start of `room` and its last ones
    /// backwards from the end, then all copied back. No choice of a side, nothing kept
    /// aside: only the counts go from a register to the next.
    ///
    /// # Safety
    /// The CPU has AVX2 and POPCNT; `room` holds as many keys as `keys` or more.
    #[target_feature(enable = "avx512f,avx2,popcnt")]
    unsafe fn through(keys: &mut [u32], pivot: u32, flip: u32, equal: bool, room: *mut u32)
    -> usize {
        let n = keys.len();
        let (mut small, mut large) = (0, n);
        // SAFETY: the stores are of `LANES` keys between `small` and `large`, inside the `n`
        // places of `room`: the keys left to place are a multiple of `LANES` once the odd
        // ones are placed, so the room left is the same store twice (one register left) or
        // two apart.
        unsafe {
            let odd = n % LANES;
            let (ordered_pivot, ordered) = (pivot ^ flip, |k: u32| k ^ flip);
            for &k in &keys[..odd] {
                if ordered(k) < ordered_pivot || equal && ordered(k) == ordered_pivot {
                    *room.add(small) = k;
                    small += 1;
                } else {
                    large -= 1;
                    *room.add(large) = k;
                }
            }
            let flip_v = _mm512_set1_epi32(flip as i32);
            let pivot_v = _mm512_set1_epi32((pivot ^ flip) as i32);
            let at = keys.as_ptr();
            let mut i = odd;
            while i < n {
                let v = _mm512_loadu_si512(at.add(i).cast());
                put(v, first(v, flip_v, pivot_v, equal), room, &mut small, &mut large);
                i += LANES;
            }
            debug_assert_eq!(small, large);
            std::ptr::copy_nonoverlapping(room, keys.as_mut_ptr(), n);
        }
        small
    }

    /// The lanes of the keys of `v` that go first: under the pivot, or equal to it too
    /// (keys and pivot compared as unsigned once flipped).
    #[target_feature(enable = "avx512f,avx2,popcnt")]
    #[inline]
    fn first(v: __m512i, flip: __m512i, pivot: __m512i, equal: bool) -> u16 {
        let key = _mm512_xor_si512(v, flip);
        if equal { _mm512_cmple_epu32_mask(key, pivot) } else {
            _mm512_cmplt_epu32_mask(key, pivot)
        }
    }

    /// The keys of `v` under `mask` packed at `to + small`, the others packed so that they
    /// end at `to + large`; both counts moved on. The first store is of a whole register
    /// (the lanes past its keys are free room, or the others' places, written next), the
    /// second one under a mask: of its keys only.
    ///
    /// # Safety
    /// A register's room between `to + small` and `to + large`, writable.
    #[target_feature(enable = "avx512f,avx2,popcnt")]
    #[inline]
    unsafe fn put(v: __m512i, mask: u16, to: *mut u32, small: &mut usize, large: &mut usize) {
        let count = mask.count_ones() as usize;
        let others = (u16::MAX as u32 >> count) as u16;
        // SAFETY: the contract.
        unsafe {
            _mm512_storeu_si512(to.add(*small).cast(), _mm512_maskz_compress_epi32(mask, v));
            *small += count;
            *large -= LANES - count;
            let last = _mm512_maskz_compress_epi32(!mask, v);
            _mm512_mask_storeu_epi32(to.add(*large).cast(), others, last);
        }
    }

    /// Moves the keys under `pivot` (or equal to it too, with `equal`) to the start of
    /// `keys`, the others after them; returns how many they are.
    ///
    /// # Safety
    /// The CPU has AVX2 and POPCNT; `keys` holds four rounds or more.
    #[target_feature(enable = "avx512f,avx2,popcnt")]
    unsafe fn partition(keys: &mut [u32], pivot: u32, flip: u32, equal: bool) -> usize {
        let n = keys.len();
        assert!(n >= 4 * U, "vquick (AVX-512): {} keys", n);
        let at = keys.as_mut_ptr();
        // SAFETY: every load and store below is of `LANES` keys inside `keys`: `left` and
        // `right` stay within 0..=n, as far apart as what is read; the stores go to the room
        // freed by the keys already read (see the loops).
        unsafe {
            let flip_v = _mm512_set1_epi32(flip as i32);
            let pivot_v = _mm512_set1_epi32((pivot ^ flip) as i32);
            // A register's keys split: the first ones written at the start, the last ones at
            // the end; what the first store writes beside them is free room.
            let put = |v: __m512i, small: &mut usize, large: &mut usize| {
                put(v, first(v, flip_v, pivot_v, equal), at, small, large)
            };
            let load = |i: usize| _mm512_loadu_si512(at.add(i).cast());
            // `2 * ROUND` registers of each end are kept aside: their places are the first
            // free room, four rounds, and stay that much before every read.
            let aside: [__m512i; 4 * ROUND] = std::array::from_fn(|i| {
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
                let round: [__m512i; ROUND] = std::array::from_fn(|i| load(from + i * LANES));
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
            let mut rest = [0u32; 3 * LANES];
            let between = right - left;
            std::ptr::copy_nonoverlapping(at.add(left), rest.as_mut_ptr(), between);
            let mut pending = between;
            for &v in &aside {
                if large - small >= 2 * LANES {
                    put(v, &mut small, &mut large);
                } else {
                    _mm512_storeu_si512(rest.as_mut_ptr().add(pending).cast(), v);
                    pending += LANES;
                }
            }
            debug_assert_eq!(large - small, pending);
            let (pivot, ordered) = (pivot ^ flip, |k: u32| k ^ flip);
            for &k in &rest[..pending] {
                if ordered(k) < pivot || equal && ordered(k) == pivot {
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
