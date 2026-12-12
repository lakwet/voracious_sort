//! Bytes (u8, i8): the order check and the counting sort over the 256
//! values, written for one-byte keys (rather than
//! `counting::domain_count`, which also serves the 16-bit keys). Only
//! structural changes, no per-CPU setting:
//!
//! - the order check reads only: a reversed array is reversed only once it
//!   is known to be reversed (`presorted` reverses on 32 spread pairs and
//!   then scans, a whole-array write lost on descending saws); the equal
//!   test and, from 4096 keys, the order scan by large blocks (one test per
//!   block);
//! - the counters on the stack (4 KiB), no allocation per call;
//! - 4 tables of counters at every size (one table below 512 keys made
//!   repeated keys wait on the same counter), `u16` counters up to 65535
//!   keys (half the memory to clear and to sum);
//! - the fill skips empty blocks of 16 values with one test, writes only
//!   the present values of a sparse block, and writes each value by fixed
//!   stores (16 bytes below 4096 keys, then blocks of 64) instead of a test
//!   per run;
//! - at most 256 keys (no more keys than values): one-byte counters in 2
//!   tables (at most 128 keys each, no overflow) and each key placed at the
//!   start of its cell in a 256-byte buffer on the stack, then copied back:
//!   work in the keys, not in the 256 cells (idea from blazing-radix 0.1.0,
//!   `byte_scatter`, reimplemented).
//!
//! Kept from `domain_count`: one `u64` load per 8 keys, split by shifts.
//! See `algo_doc/comptage_octets.md`.

use std::convert::TryFrom;
use std::mem::MaybeUninit;

use crate::v2::detectors::verge::{explore_forward_asc, explore_forward_desc};

/// Dev only (feature `ab`): a byte switch of `devour` (`AB_FEW8P`, ...).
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

/// Keys of the all-equal test's first block: most varying arrays differ
/// within their first keys, so they leave at once.
const EQ_HEAD: usize = 128;
/// Keys per block of the all-equal test after the first: one reduction and
/// one test per 16 KiB, a block well inside the L1 of every CPU we know
/// (32 KiB and more), instead of a test per 64 keys.
const EQ_BLOCK: usize = 16384;

/// Whether every key equals `first`: a short first block, then large blocks
/// folded without an exit inside (vectorized; the block sizes of
/// blazing-radix's `constant`, an idea reimplemented).
#[inline]
fn all_equal<T: Copy + PartialEq>(arr: &[T], first: T) -> bool {
    let block = |b: &[T]| b.iter().fold(true, |all, &v| all & (v == first));
    let (head, tail) = arr.split_at(arr.len().min(EQ_HEAD));
    block(head) && tail.chunks(EQ_BLOCK).all(block)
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
    // From `ORDER_MIN` keys, the scan by large blocks.
    if n >= ORDER_MIN {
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

/// The order scan by large blocks from this many keys (one 4 KiB page of
/// keys): below it the block scan's set-up costs more than it saves
/// (Surface: Sorted 500-1k 1.06-1.16; from 10k 0.58-0.87).
const ORDER_MIN: usize = 4096;
/// Pairs per block of the order scan: one reduction and one test per block
/// instead of one per 32 pairs; a quarter of `ORDER_MIN`, so that an array
/// at the threshold still runs whole blocks.
const ORDER_BLOCK: usize = ORDER_MIN / 4;

/// The ordered prefix scanned by large blocks: the first 128 keys by the
/// usual scan (most unsorted arrays stop there), then blocks of
/// `ORDER_BLOCK` pairs folded without an exit inside, the failing block
/// rescanned by the usual scan for the exact position.
#[inline]
fn ordered_prefix<T: Copy + PartialOrd, const DESC: bool>(arr: &[T]) -> usize {
    use std::convert::TryInto;
    let ok = |a: T, b: T| if DESC { a >= b } else { a <= b };
    let scan = |a: &[T], from: usize| {
        if DESC {
            explore_forward_desc(a, from)
        } else {
            explore_forward_asc(a, from)
        }
    };
    let n = arr.len();
    let head = n.min(EQ_HEAD);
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
    // Dev only (feature `ab`, `AB_HIST8`): 2 the tables filled by byte loads
    // (i5-4690K: 1k-100k won 25-28 of 30 against the word reads; Ryzen 9
    // 3950X: lost 22-27 of 30, 1.2-1.4: pending the Core Ultra); Axelle's
    // vector count of few values (4: `histogram_few`; 5: the same, back to
    // the tables when the guess was wrong; 6 / 7: with 2 / 4 copies of the
    // vector counters).
    #[cfg(feature = "ab")]
    let mode = crate::v2::pipelines::devour::AB_HIST8.load(std::sync::atomic::Ordering::Relaxed);
    #[cfg(not(feature = "ab"))]
    let mode = 0u8;
    macro_rules! go {
        ($c:ty) => {
            match mode {
                2 => count_fill_with::<FLIP, $c, 2>(bytes),
                4 => count_fill_with::<FLIP, $c, 4>(bytes),
                5 => count_fill_with::<FLIP, $c, 5>(bytes),
                6 => count_fill_with::<FLIP, $c, 6>(bytes),
                7 => count_fill_with::<FLIP, $c, 7>(bytes),
                _ => count_fill_with::<FLIP, $c, 0>(bytes),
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

/// From this many keys (16 per value on average) the fill writes fixed blocks
/// of 64 copies; below it most runs are short and a 64-byte block per value
/// outweighs the keys (Ryzen 500: Aligned 1.6, Runs_8 1.17): a first tier of
/// one 16-byte store. Chosen per array, not per value: a tier test per value
/// mispredicts around 16 keys per value (5k: Unif 1.13 against blazing).
const FIXED_MIN: usize = 16 * VALUES;

/// The counts, then each present value written again as many times as it
/// was counted.
#[inline(always)]
fn count_fill_with<const FLIP: u8, C, const FEW: u8>(bytes: &mut [u8])
where
    C: Copy + Default + PartialEq + From<u8> + Into<u64> + TryFrom<u64>,
    C: std::ops::AddAssign,
{
    let n = bytes.len();
    debug_assert!(n as u64 <= u32::MAX as u64);
    let counts = &match FEW {
        4 => histogram_few::<FLIP, C, 1, false>(bytes),
        5 => histogram_few::<FLIP, C, 1, true>(bytes),
        6 => histogram_few::<FLIP, C, 2, true>(bytes),
        7 => histogram_few::<FLIP, C, 4, true>(bytes),
        2 => histogram::<FLIP, C, TABLES, true>(bytes),
        _ => histogram::<FLIP, C, TABLES, false>(bytes),
    };
    let tier16 = n < FIXED_MIN;
    let mut start = 0;
    for (block, cb) in counts.as_chunks::<BLOCK>().0.iter().enumerate() {
        // The block's present values as a bit mask (compared without a
        // branch; an empty block skipped with one test).
        let mut mask = 0u32;
        for (k, &c) in cb.iter().enumerate() {
            mask |= ((c != C::default()) as u32) << k;
        }
        if mask == 0 {
            continue;
        }
        // Half the values or more present (spread keys: Unif at 500, 14 of
        // 16): the straight loop, the bit walk (a serial chain per value)
        // costing more than the stores it saves; fewer: only the present
        // values, lowest first (no store for an empty value: Few_4 / Aligned
        // / Binary wrote 16 bytes for each empty value of a block; no test
        // per value: Zipf's mispredictions). The fills written out at each
        // call (through a closure called from two places they were not
        // inlined: ~300 ns per sort, 500 Unif 1.68 against 1.01 ns per key).
        if 2 * mask.count_ones() as usize >= BLOCK {
            for (k, &c) in cb.iter().enumerate() {
                let (c, v) = (c.into() as usize, ((block * BLOCK + k) as u8) ^ FLIP);
                if tier16 {
                    fill_tiered(bytes, start, c, v);
                } else {
                    fill_fixed(bytes, start, c, v);
                }
                start += c;
            }
            continue;
        }
        while mask != 0 {
            let k = mask.trailing_zeros() as usize;
            mask &= mask - 1;
            let (c, v) = (cb[k].into() as usize, ((block * BLOCK + k) as u8) ^ FLIP);
            if tier16 {
                fill_tiered(bytes, start, c, v);
            } else {
                fill_fixed(bytes, start, c, v);
            }
            start += c;
        }
    }
    debug_assert_eq!(start, n);
}

/// Writes `N` copies of `v` (`N` a multiple of 16) at `start` by 16-byte
/// stores of a register: a copy of `[v; N]` became a `memset` call in the
/// library build on aarch64 (a call per value: 500 keys 1.69 against 1.01
/// ns per key, Surface).
#[inline(always)]
fn store_copies<const N: usize>(keys: &mut [u8], start: usize, v: u8) {
    debug_assert!(N == 16 || N == 64);
    let w = (v as u128).wrapping_mul(u128::MAX / u8::MAX as u128).to_ne_bytes();
    let (lanes, _) = keys[start..start + N].as_chunks_mut::<16>();
    lanes[0] = w;
    if N > 16 {
        lanes[1] = w;
        lanes[2] = w;
        lanes[3] = w;
    }
}

/// `fill_run` without a test of the count (an empty value also writes its
/// block: the next values write over it): one fixed block of 64 copies up
/// to 64, as many blocks as the run needs up to 256 (a trip count that
/// repeats on even counts), else `fill` (the fixed stores of blazing-radix's
/// `fill_byte_bucket`, an idea reimplemented: a test per value mispredicts on
/// scattered values, Zipf; a `fill` call per run of 65-256 costs more than a
/// few stores).
#[inline(always)]
fn fill_fixed(keys: &mut [u8], start: usize, c: usize, v: u8) {
    let n = keys.len();
    if c <= 64 && start + 64 <= n {
        store_copies::<64>(keys, start, v);
    } else if c == 0 {
    } else if c <= 256 && start + 256 <= n {
        for s in 0..c.div_ceil(64) {
            store_copies::<64>(keys, start + 64 * s, v);
        }
    } else {
        keys[start..start + c].fill(v);
    }
}

/// `fill_fixed` with a first tier of one 16-byte store up to 16 copies
/// (empty values included), so that small arrays do not store 64 bytes per
/// value.
#[inline(always)]
fn fill_tiered(keys: &mut [u8], start: usize, c: usize, v: u8) {
    if c <= 16 && start + 16 <= keys.len() {
        store_copies::<16>(keys, start, v);
    } else {
        fill_fixed(keys, start, c, v);
    }
}

#[cfg(test)] mod tests;
