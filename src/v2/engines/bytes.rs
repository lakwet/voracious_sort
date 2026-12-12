//! Bytes (u8, i8): the order check and the counting sort over the 256
//! values, written for one-byte keys (rather than
//! `counting::domain_count`, which also serves the 16-bit keys). Only
//! structural changes, no per-CPU setting:
//!
//! - the order check reads only: a reversed array is reversed only once it
//!   is known to be reversed (`presorted` reverses on 32 spread pairs and
//!   then scans, a whole-array write lost on descending saws);
//! - the counters on the stack (4 KiB), no allocation per call;
//! - 4 tables of counters at every size (one table below 512 keys made
//!   repeated keys wait on the same counter), `u16` counters up to 65535
//!   keys (half the memory to clear and to sum);
//! - the fill skips empty blocks of 16 values with one test;
//! - at most 256 keys (no more keys than values): one-byte counters in 2
//!   tables (at most 128 keys each, no overflow) and each key placed at the
//!   start of its cell in a 256-byte buffer on the stack, then copied back:
//!   work in the keys, not in the 256 cells (idea from blazing-radix 0.1.0,
//!   `byte_scatter`, reimplemented).
//!
//! Kept from `domain_count`: one `u64` load per 8 keys, the fill of each
//! value (runs of at most 64 by blocks of 16 copies). See
//! `algo_doc/comptage_octets.md`.

use std::convert::TryFrom;
use std::mem::MaybeUninit;

use crate::v2::detectors::verge::{explore_forward_asc, explore_forward_desc};
use crate::v2::engines::counting::fill_run;

/// Dev only (feature `ab`): a byte switch of `devour` (`AB_ORD8`, ...).
#[cfg(feature = "ab")]
macro_rules! ab8 {
    ($flag:ident) => {
        crate::v2::pipelines::devour::$flag.load(std::sync::atomic::Ordering::Relaxed)
    };
}
#[cfg(not(feature = "ab"))]
macro_rules! ab8 {
    ($flag:ident) => {
        false
    };
}

/// Whether every key equals `first`: blocks of 64 compared without early
/// exit inside a block (vectorized), an exit between blocks.
#[inline]
fn all_equal<T: Copy + PartialEq>(arr: &[T], first: T) -> bool {
    #[cfg(feature = "ab")]
    if crate::v2::pipelines::devour::AB_EQ8.load(std::sync::atomic::Ordering::Relaxed) {
        return all_equal_wide(arr, first);
    }
    let (blocks, rest) = arr.as_chunks::<64>();
    for block in blocks {
        if !block.iter().fold(true, |all, &v| all & (v == first)) {
            return false;
        }
    }
    rest.iter().all(|&v| v == first)
}

/// Whether `arr` is sorted, reversed (then reversed in place) or constant;
/// nothing written otherwise.
#[inline]
pub(crate) fn sorted_or_reversed<T: Copy + PartialOrd>(arr: &mut [T]) -> bool {
    let n = arr.len();
    let (first, last) = (arr[0], arr[n - 1]);
    if first == last && first == arr[n / 2] && all_equal(arr, first) {
        return true;
    }
    // From 4096 keys only: below, the two scans cost more than they save
    // (Sorted 500-1k 1.06-1.16; from 10k 0.58-0.87, Surface).
    #[cfg(feature = "ab")]
    if ab8!(AB_ORD8) && n >= 4096 {
        if first <= last {
            return ordered_prefix::<T, false>(arr) == n;
        }
        if ordered_prefix::<T, true>(arr) == n {
            arr.reverse();
            return true;
        }
        return false;
    }
    if first <= last {
        return explore_forward_asc(arr, 0) == n;
    }
    if explore_forward_desc(arr, 0) == n {
        arr.reverse();
        return true;
    }
    false
}

/// Dev only (feature `ab`, `AB_EQ8`): `all_equal` with a short first block
/// (128 keys: most varying arrays fail there), then blocks of 16 KiB folded
/// without an exit inside (one reduction and one test per block instead of
/// one per 64 keys; the block sizes of blazing-radix's `constant`, an idea
/// reimplemented).
#[cfg(feature = "ab")]
#[inline]
fn all_equal_wide<T: Copy + PartialEq>(arr: &[T], first: T) -> bool {
    let block = |b: &[T]| b.iter().fold(true, |all, &v| all & (v == first));
    let (head, tail) = arr.split_at(arr.len().min(128));
    block(head) && tail.chunks(16384).all(block)
}

/// Dev only (feature `ab`, `AB_ORD8`): the ordered prefix scanned by large
/// blocks: the first 128 keys by the usual scan (most unsorted arrays stop
/// there), then blocks of `ORDER_BLOCK` pairs folded without an exit inside
/// (one reduction and one test per block instead of one per 32 pairs), the
/// failing block rescanned by the usual scan for the exact position.
#[cfg(feature = "ab")]
#[inline]
fn ordered_prefix<T: Copy + PartialOrd, const DESC: bool>(arr: &[T]) -> usize {
    const ORDER_BLOCK: usize = 1024;
    use std::convert::TryInto;
    let ok = |a: T, b: T| if DESC { a >= b } else { a <= b };
    let scan = |a: &[T], from: usize| {
        if DESC { explore_forward_desc(a, from) } else { explore_forward_asc(a, from) }
    };
    let n = arr.len();
    let head = n.min(128);
    let h = scan(&arr[..head], 0);
    if h < head {
        return h;
    }
    let mut i = head - 1;
    while i + ORDER_BLOCK < n {
        let x: &[T; ORDER_BLOCK] = arr[i..i + ORDER_BLOCK].try_into().unwrap();
        let y: &[T; ORDER_BLOCK] = arr[i + 1..i + ORDER_BLOCK + 1].try_into().unwrap();
        let mut good = true;
        for k in 0..ORDER_BLOCK {
            good &= ok(x[k], y[k]);
        }
        if !good {
            break;
        }
        i += ORDER_BLOCK;
    }
    scan(arr, i)
}

/// Values of a byte.
const VALUES: usize = 1 << u8::BITS;
/// Tables of counters: equal keys up to `TABLES - 1` apart go to different
/// counters (a counter incremented twice in a row makes the second
/// increment wait for the first).
const TABLES: usize = 4;
/// Values per block of the fill (an empty block skipped with one test).
const BLOCK: usize = 16;

/// Counting sort of bytes, keys `b ^ FLIP` (0: u8; 0x80: the bits of i8).
/// At most 2^32 - 1 keys.
#[inline]
pub(crate) fn count<const FLIP: u8>(bytes: &mut [u8]) {
    if bytes.len() <= VALUES {
        place::<FLIP>(bytes);
    } else {
        count_fill::<FLIP>(bytes);
    }
}

/// Tables of one-byte counters of `place`: each sees at most
/// `VALUES / SMALL_TABLES` keys, below 256.
const SMALL_TABLES: usize = 2;

/// At most `VALUES` keys: one-byte counters (`SMALL_TABLES` tables, keys
/// dealt in turn), the start of each cell per table (so that two
/// neighbouring keys never move the same offset), each key placed in a
/// buffer on the stack, the buffer copied back.
#[inline(never)]
fn place<const FLIP: u8>(bytes: &mut [u8]) {
    let n = bytes.len();
    debug_assert!(n <= VALUES);
    let mut tables = [[0u8; VALUES]; SMALL_TABLES];
    let (pairs, rest) = bytes.as_chunks::<SMALL_TABLES>();
    for pair in pairs {
        for (t, &x) in pair.iter().enumerate() {
            tables[t][(x ^ FLIP) as usize] += 1;
        }
    }
    for (t, &x) in rest.iter().enumerate() {
        tables[t][(x ^ FLIP) as usize] += 1;
    }
    // Start of each cell for each table: table t's keys of value v follow
    // those of the tables before it. Counts summed first (independent
    // additions), then the starts by `starts_of` (short chains).
    let mut counts = [0u16; VALUES];
    for (v, c) in counts.iter_mut().enumerate() {
        *c = tables.iter().map(|t| t[v] as u16).sum();
    }
    // Dev only (`AB_PLACE8F`): few distinct values (at most one block of 16
    // filled per value: the bucket of a value fills with one fixed store):
    // the values written again from their counts instead of each key placed
    // (placing keys of a few values chains each placement on the previous
    // one of its value: Binary 100-256 1.6-1.7, Plateaus 1.4-1.6 against
    // blazing, which fills below 16 distinct values).
    #[cfg(feature = "ab")]
    if ab8!(AB_PLACE8F) {
        let distinct = counts.iter().fold(0usize, |d, &c| d + (c != 0) as usize);
        if distinct <= BLOCK {
            let mut start = 0;
            for (v, &c) in counts.iter().enumerate() {
                if c != 0 {
                    fill_run(bytes, start, c as usize, (v as u8) ^ FLIP);
                    start += c as usize;
                }
            }
            return;
        }
    }
    let mut starts = [starts_of(&counts); SMALL_TABLES];
    for t in 1..SMALL_TABLES {
        for v in 0..VALUES {
            starts[t][v] = starts[t - 1][v] + tables[t - 1][v] as u16;
        }
    }
    // Not zeroed: positions 0..n are each written once below.
    let mut buffer = [MaybeUninit::<u8>::uninit(); VALUES];
    for pair in pairs {
        for (t, &x) in pair.iter().enumerate() {
            let at = &mut starts[t][(x ^ FLIP) as usize];
            buffer[*at as usize].write(x);
            *at += 1;
        }
    }
    for (t, &x) in rest.iter().enumerate() {
        let at = &mut starts[t][(x ^ FLIP) as usize];
        buffer[*at as usize].write(x);
        *at += 1;
    }
    // SAFETY: the starts partition 0..n (counts summing to n), every key
    // written once at its own position: buffer[..n] is initialized.
    let sorted = unsafe { std::slice::from_raw_parts(buffer.as_ptr() as *const u8, n) };
    bytes.copy_from_slice(sorted);
}

/// Values per block of `starts_of`.
const PREFIX_BLOCK: usize = 16;

/// Start of each cell (sum of the counts before it), in blocks of
/// `PREFIX_BLOCK` values: the block totals first, then each block from its
/// own start, so that the additions form short independent chains instead
/// of one chain over all the values.
#[inline(always)]
fn starts_of(counts: &[u16; VALUES]) -> [u16; VALUES] {
    let blocks = counts.as_chunks::<PREFIX_BLOCK>().0;
    let mut block_start = [0u16; VALUES / PREFIX_BLOCK];
    let mut next = 0u16;
    for (start, block) in block_start.iter_mut().zip(blocks) {
        *start = next;
        next += block.iter().sum::<u16>();
    }
    let mut starts = [0u16; VALUES];
    let outs = starts.as_chunks_mut::<PREFIX_BLOCK>().0;
    for ((out, block), &first) in outs.iter_mut().zip(blocks).zip(&block_start) {
        let mut at = first;
        for (o, &c) in out.iter_mut().zip(block) {
            *o = at;
            at += c;
        }
    }
    starts
}

/// More keys than values: `TABLES` tables of counters, as narrow as `n`
/// allows (`u16` up to 65535 keys: half the memory to clear and to sum),
/// then each value written again as many times as it was counted.
#[inline(never)]
fn count_fill<const FLIP: u8>(bytes: &mut [u8]) {
    // Dev only (feature `ab`, `AB_HIST8`): the histogram's variants (0 the
    // library's: 8-byte words split by shifts into `TABLES` tables; 1 the
    // same into 8 tables; 2 byte loads into `TABLES` tables; 3 byte loads
    // into 8 tables; 4 the vector count of few values, `histogram_few`; 5
    // the same, back to the tables when the first keys were a wrong guess;
    // 6 / 7 the same with 2 / 4 copies of the vector counters).
    #[cfg(feature = "ab")]
    let mode = crate::v2::pipelines::devour::AB_HIST8.load(std::sync::atomic::Ordering::Relaxed);
    #[cfg(not(feature = "ab"))]
    let mode = 0u8;
    macro_rules! go {
        ($c:ty) => {
            match mode {
                1 => count_fill_with::<FLIP, $c, 8, false, 0>(bytes),
                2 => count_fill_with::<FLIP, $c, TABLES, true, 0>(bytes),
                3 => count_fill_with::<FLIP, $c, 8, true, 0>(bytes),
                4 => count_fill_with::<FLIP, $c, TABLES, false, 4>(bytes),
                5 => count_fill_with::<FLIP, $c, TABLES, false, 5>(bytes),
                6 => count_fill_with::<FLIP, $c, TABLES, false, 6>(bytes),
                7 => count_fill_with::<FLIP, $c, TABLES, false, 7>(bytes),
                _ => count_fill_with::<FLIP, $c, TABLES, false, 0>(bytes),
            }
        };
    }
    if bytes.len() <= u16::MAX as usize {
        go!(u16);
    } else {
        go!(u32);
    }
}

/// The counts of each value, flipped by `FLIP`, in `TB` tables merged at the
/// end (equal keys close together go to different tables: no increment waits
/// on the one before). `BYTES`: the keys read one by one; otherwise by 8-byte
/// words split by shifts (one load per 8 keys; on x86 a shift and a
/// zero-extension per key).
#[inline(always)]
fn histogram<const FLIP: u8, C, const TB: usize, const BYTES: bool>(bytes: &[u8]) -> [C; VALUES]
where
    C: Copy + Default + From<u8> + std::ops::AddAssign,
{
    let one = C::from(1);
    let mut tables = [[C::default(); VALUES]; TB];
    let (words, rest) = bytes.as_chunks::<8>();
    for w in words {
        if BYTES {
            for (i, &x) in w.iter().enumerate() {
                tables[i % TB][(x ^ FLIP) as usize] += one;
            }
        } else {
            let w = u64::from_le_bytes(*w);
            for i in 0..8 {
                tables[i % TB][(((w >> (8 * i)) as u8) ^ FLIP) as usize] += one;
            }
        }
    }
    for &x in rest {
        tables[0][(x ^ FLIP) as usize] += one;
    }
    let (counts, others) = tables.split_first_mut().unwrap();
    for t in others.iter() {
        for (c, &o) in counts.iter_mut().zip(t.iter()) {
            *c += o;
        }
    }
    *counts
}

/// Most values `histogram_few` compares the keys with: each costs a compare
/// and an add per block of 16 keys. Measured (Surface, cold): 2 values 0.45 of
/// the tables' time, 4 values 0.62; with up to 8, inputs whose first keys
/// hold few values but whose rest does not (a long tail) lost 1.1-1.4.
const FEW_VALUES: usize = 4;

/// Dev only (feature `ab`, `AB_HIST8` = 4; Axelle's vectorized histogram):
/// the counts by vector compares when 64 spread keys hold at most
/// `FEW_VALUES` values: each block of 16 keys compared with every such value
/// (an equal key adds one to its value's byte lane: compares and adds the
/// compiler vectorises), the lanes summed into totals every 255 blocks.
/// No bet: a block with a key outside these values counts that key in a
/// table, so the pass is never lost; more values among the first 64 keys:
/// `histogram` (4 tables).
#[inline(always)]
fn histogram_few<const FLIP: u8, C, const SETS: usize, const RESUME: bool>(
    bytes: &[u8],
) -> [C; VALUES]
where
    C: Copy + Default + From<u8> + std::ops::AddAssign + TryFrom<u64>,
{
    let n = bytes.len();
    // Below one cache line per sampled key, the sample's scattered reads are
    // not lines the count reads anyway, and the sample plus the counters'
    // flushes cost more than they save (Surface, cold: 500-1k lost 1.1-2.1):
    // the tables.
    let sample_floor = crate::v2::detectors::special::SAMPLE * crate::v2::cache::line_bytes();
    if n < sample_floor {
        return histogram::<FLIP, C, TABLES, false>(bytes);
    }
    let mut cand = [0u8; FEW_VALUES];
    let mut k = 0;
    // The values of 64 keys spread over the array at the golden-ratio
    // positions (`special::spread`; Axelle: not the first keys alone, which
    // an adversary shapes, nor a fixed stride, which aliases with periodic
    // keys). Deterministic, so the traces stay reproducible: robustness to an
    // adversary that knows these positions comes from the resume below.
    // Dev only (`AB_FEW8P`): the sample spread over the first `sample_floor`
    // bytes only (about one key per cache line): lines the count reads first
    // anyway, so the sample's misses are the count's own (spread over a cold
    // array, its 64 scattered reads cost ~270 ns at 5k keys, Surface; the
    // adversary Spread64 lost 1.17-1.21 there).
    let region = if ab8!(AB_FEW8P) { &bytes[..sample_floor] } else { bytes };
    let sample = crate::v2::detectors::special::spread(region);
    for &x in sample.iter() {
        if !cand[..k].contains(&x) {
            if k == FEW_VALUES {
                return histogram::<FLIP, C, TABLES, false>(bytes);
            }
            cand[k] = x;
            k += 1;
        }
    }
    let mut totals = [0u64; VALUES];
    // `SETS` copies of the byte counters (Axelle's idea: the vector count
    // replicated like the tables), one per block of a group: the adds of
    // consecutive blocks do not wait on each other.
    let mut acc = [[[0u8; 16]; FEW_VALUES]; SETS];
    let flush = |acc: &mut [[[u8; 16]; FEW_VALUES]; SETS], totals: &mut [u64; VALUES]| {
        for set in acc.iter_mut() {
            for c in 0..k {
                let sum: u64 = set[c].iter().map(|&a| a as u64).sum();
                totals[(cand[c] ^ FLIP) as usize] += sum;
                set[c] = [0; 16];
            }
        }
    };
    let (blocks, tail) = bytes.as_chunks::<16>();
    let (groups, rest) = blocks.as_chunks::<SETS>();
    let mut since = 0;
    // Keys outside the values, counted one by one so far: more than one per
    // block on average and the values were a wrong guess (the first keys
    // were not like the rest): with `RESUME`, the remaining keys go to the
    // tables, the counts made so far kept (widen and resume, never restart).
    let mut outside = 0usize;
    for (g, group) in groups.iter().enumerate() {
        if RESUME && outside > g * SETS {
            flush(&mut acc, &mut totals);
            let others = histogram::<FLIP, u32, TABLES, false>(&bytes[16 * SETS * g..]);
            for (t, &r) in totals.iter_mut().zip(others.iter()) {
                *t += r as u64;
            }
            return totals.map(|t| C::try_from(t).ok().unwrap_or_default());
        }
        for (set, block) in acc.iter_mut().zip(group.iter()) {
            let mut hit = [0u8; 16];
            for c in 0..k {
                let v = cand[c];
                for j in 0..16 {
                    let e = (block[j] == v) as u8;
                    set[c][j] += e;
                    hit[j] |= e;
                }
            }
            if hit.iter().fold(1u8, |a, &h| a & h) == 0 {
                for j in 0..16 {
                    let miss = (hit[j] == 0) as u64;
                    totals[(block[j] ^ FLIP) as usize] += miss;
                    outside += miss as usize;
                }
            }
        }
        since += 1;
        if since == 255 {
            flush(&mut acc, &mut totals);
            since = 0;
        }
    }
    flush(&mut acc, &mut totals);
    for block in rest {
        for &x in block {
            totals[(x ^ FLIP) as usize] += 1;
        }
    }
    for &x in tail {
        totals[(x ^ FLIP) as usize] += 1;
    }
    totals.map(|t| C::try_from(t).ok().unwrap_or_default())
}

#[inline(always)]
fn count_fill_with<const FLIP: u8, C, const TB: usize, const BYTES: bool, const FEW: u8>(
    bytes: &mut [u8],
) where
    C: Copy + Default + PartialEq + From<u8> + Into<u64> + TryFrom<u64>,
    C: std::ops::AddAssign + std::ops::BitOr<Output = C>,
{
    let n = bytes.len();
    debug_assert!(n as u64 <= u32::MAX as u64);
    let counts = &match FEW {
        4 => histogram_few::<FLIP, C, 1, false>(bytes),
        5 => histogram_few::<FLIP, C, 1, true>(bytes),
        6 => histogram_few::<FLIP, C, 2, true>(bytes),
        7 => histogram_few::<FLIP, C, 4, true>(bytes),
        _ => histogram::<FLIP, C, TB, BYTES>(bytes),
    };
    let mut start = 0;
    #[cfg(feature = "ab")]
    let fixed = crate::v2::pipelines::devour::AB_FILL8.load(std::sync::atomic::Ordering::Relaxed)
        && !(ab8!(AB_FILL8N) && !ab8!(AB_FILL8T) && n < FIXED_MIN);
    #[cfg(not(feature = "ab"))]
    let fixed = false;
    // With both: the 16-byte tier below `FIXED_MIN` keys, the fixed blocks
    // from it (the tier chosen per array, not per value: its test per value
    // mispredicts at 5k, Unif 1.13 against blazing, Surface).
    let tier16 = ab8!(AB_FILL8T) && !(ab8!(AB_FILL8N) && n >= FIXED_MIN);
    // Dev only (`AB_FILL8A`): the tier from the keys per present value
    // instead of the array's size: the 16-byte tier's test (count up to 16)
    // mispredicts when the counts lie around 16 (64 values in 1k keys: 1.25
    // against blazing; 32 values in 500: 1.16): the tier when the average
    // count is at most half of 16, the fixed blocks otherwise.
    // (`AB_FILL8A`: decided per block of 16 values below.)
    let per_block = ab8!(AB_FILL8A) && ab8!(AB_FILL8T);
    // Read once, out of the loop (an atomic load per value slowed every
    // fixed fill 1.3-2x at 500 keys, Surface).
    let chunked = ab8!(AB_FILL8C);
    let set_bits = ab8!(AB_FILL8B);
    for (block, cb) in counts.as_chunks::<BLOCK>().0.iter().enumerate() {
        if cb.iter().fold(C::default(), |any, &c| any | c) == C::default() {
            continue;
        }
        if set_bits {
            // The block's present values as a bit mask (compared without a
            // branch), then only those values, lowest first: no store for an
            // empty value (Few_4 / Aligned / Binary wrote 16 bytes for each
            // empty value of a block) and no test per value (Zipf's
            // mispredictions); one loop exit per block.
            let mut mask = 0u32;
            for (k, &c) in cb.iter().enumerate() {
                mask |= ((c != C::default()) as u32) << k;
            }
            // Dev only (`AB_FILL8A`): the tier of this block from its keys per
            // present value (its sum against 8 per present value: the
            // 16-byte tier's test mispredicts when the counts lie around 16;
            // 64 values in 1k keys lost 1.25 against blazing, 32 in 500
            // 1.16), decided per block in the pass that reads the block
            // anyway (a pass over the 256 counts first cost 1.05-1.10 at
            // 500-1k).
            let tier16 = if per_block {
                let sum = cb.iter().fold(0u64, |a, &c| a + c.into());
                sum <= 8 * mask.count_ones() as u64
            } else {
                tier16
            };
            // Half the values or more present (spread keys: Unif at 500, 14 of
            // 16): the straight loop, the bit walk (a serial chain per value)
            // costing more than the stores it saves; fewer: the walk.
            if 2 * mask.count_ones() as usize >= BLOCK {
                for (k, &c) in cb.iter().enumerate() {
                    let c = c.into() as usize;
                    let v = ((block * BLOCK + k) as u8) ^ FLIP;
                    if tier16 {
                        fill_tiered(bytes, start, c, v, chunked);
                    } else {
                        fill_fixed(bytes, start, c, v, chunked);
                    }
                    start += c;
                }
                continue;
            }
            while mask != 0 {
                let k = mask.trailing_zeros() as usize;
                mask &= mask - 1;
                let c = cb[k].into() as usize;
                let v = ((block * BLOCK + k) as u8) ^ FLIP;
                // The tier as chosen for the array (from `FIXED_MIN` keys the
                // 16-byte test mispredicts: ~20 keys per value at 5k).
                if tier16 {
                    fill_tiered(bytes, start, c, v, chunked);
                } else {
                    fill_fixed(bytes, start, c, v, chunked);
                }
                start += c;
            }
            continue;
        }
        for (k, &c) in cb.iter().enumerate() {
            let c = c.into() as usize;
            let v = ((block * BLOCK + k) as u8) ^ FLIP;
            if fixed && tier16 {
                fill_tiered(bytes, start, c, v, chunked);
                start += c;
            } else if fixed {
                fill_fixed(bytes, start, c, v, chunked);
                start += c;
            } else if c != 0 {
                fill_run(bytes, start, c, v);
                start += c;
            }
        }
    }
    debug_assert_eq!(start, n);
}

/// Dev only (feature `ab`, `AB_FILL8`): `fill_run` without a test of the
/// count (an empty value also writes its block: the next values write over
/// it), one fixed block of 64 copies up to 64, four up to 256, else `fill`
/// (the fixed stores of blazing-radix's `fill_byte_bucket`, an idea
/// reimplemented: a test per value mispredicts on scattered values, Zipf;
/// a `fill` call per run of 65-256 costs more than four stores).
#[inline(always)]
fn fill_fixed(keys: &mut [u8], start: usize, c: usize, v: u8, chunked: bool) {
    let n = keys.len();
    if c <= 64 && start + 64 <= n {
        keys[start..start + 64].copy_from_slice(&[v; 64]);
    } else if c == 0 {
    } else if c <= 256 && start + 256 <= n && chunked {
        // As many blocks as the run needs (a trip count that repeats on
        // even counts, Unif 30k: 2 blocks instead of 4).
        for s in 0..c.div_ceil(64) {
            keys[start + 64 * s..start + 64 * (s + 1)].copy_from_slice(&[v; 64]);
        }
    } else if c <= 256 && start + 256 <= n {
        for s in 0..4 {
            keys[start + 64 * s..start + 64 * (s + 1)].copy_from_slice(&[v; 64]);
        }
    } else {
        keys[start..start + c].fill(v);
    }
}

/// Dev only (feature `ab`, `AB_FILL8N`): `fill_fixed` from this many keys
/// only: 16 per value on average, below it most values are empty or short
/// and the 64-byte block of every value outweighs the keys (Ryzen 500:
/// Aligned 1.6, Runs_8 1.17).
#[cfg_attr(not(feature = "ab"), allow(dead_code))]
const FIXED_MIN: usize = 16 * VALUES;

/// Dev only (feature `ab`, `AB_FILL8T`): `fill_fixed` with a first tier of
/// one 16-byte store up to 16 copies (empty values included), so that small
/// arrays do not store 64 bytes per value.
#[inline(always)]
fn fill_tiered(keys: &mut [u8], start: usize, c: usize, v: u8, chunked: bool) {
    if c <= 16 && start + 16 <= keys.len() {
        keys[start..start + 16].copy_from_slice(&[v; 16]);
    } else {
        fill_fixed(keys, start, c, v, chunked);
    }
}

#[cfg(test)] mod tests;
