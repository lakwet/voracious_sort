//! Rollercoaster: in-place MSD passes on the top bits of `key - min` until
//! the buckets fit in the cache, then the DLSD on each bucket (the leaves).
//! The encoding is fused into the pass that finds the range, the decoding
//! into the leaves. The MSD digit starts at the highest varying bit and its
//! values are grouped into buckets of about `LEAF_KEYS` keys (keys are far
//! from uniform over their bits). Memory: the array plus one leaf-sized
//! buffer.

/// Target bucket size (keys) for the leaves: their DLSD prefix then fits in
/// 2 passes of 12 bits.
const LEAF_KEYS: usize = 1 << 15;
/// A bucket up to this many times `LEAF_KEYS` still goes to a leaf sort
/// (cheaper than one more MSD pass over it).
const LEAF_SLACK: usize = 4;
/// Most buckets made by one MSD pass (more write streams slow the in-place
/// permutation down).
const MAX_BUCKETS: usize = 1024;
/// MSD digit width bounds (the width grows with the array, within these).
const MIN_BITS: u32 = 8;
const MAX_BITS: u32 = 18;
/// The same for the 64-bit integers: a 12-bit digit keeps the histogram's
/// lanes and the table digit -> bucket in the L2 (18 bits: 4 MiB of lanes,
/// a 1 MiB table, one cache miss per key in the permutation on a 512 KiB
/// L2). Cold, 3M-100M keys, against 18 bits: Ryzen 18-25 cells of 62 faster
/// per size (random keys 0.58-0.67 at 10M-30M), Surface 21-27 (0.74-0.84);
/// lost: Exponential (Ryzen 1.10, Surface 1.20-1.28: 81 % of its keys share
/// the top digit), Snowflake / Normale 10 at 100M on the Surface.
const MAX_BITS_INT64: u32 = 12;
/// log2 of the average number of keys per digit value.
const KEYS_PER_DIGIT_LOG: u32 = 7;

/// Dev only (feature `ab`): widest MSD digit (`ab_set_roller_bits`; 0:
/// `MAX_BITS`).
#[cfg(feature = "ab")]
pub(crate) static AB_MAX_BITS: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

/// Widest MSD digit (`library`: the width's own, `MAX_BITS` or
/// `MAX_BITS_INT64`).
#[inline]
fn max_bits(library: u32) -> u32 {
    #[cfg(feature = "ab")]
    {
        let b = AB_MAX_BITS.load(std::sync::atomic::Ordering::Relaxed);
        if b != 0 {
            return b;
        }
    }
    library
}

/// Dev only (feature `ab`): most buckets per MSD pass (`ab_set_roller_buckets`;
/// 0: `MAX_BUCKETS`).
#[cfg(feature = "ab")]
pub(crate) static AB_MAX_BUCKETS: std::sync::atomic::AtomicUsize =
    std::sync::atomic::AtomicUsize::new(0);

/// The spread pass (x86-64, 64-bit integer keys; `spread_pass`): from this
/// many times the largest cache (2^23 u64 keys on the Ryzen's 16 MiB L3,
/// 3M on the Haswell's 6 MiB), its digit width (1024 buckets), its sample
/// and its block of keys.
const SPREAD_CACHES: usize = 4;
const SPREAD_BITS: u32 = 10;
const SPREAD_SAMPLE: usize = 1024;
const SPREAD_BLOCK: usize = 256;

/// `SPREAD_CACHES`, or in the dev builds (feature `ab`) the env var
/// `AB_SPREAD_CACHES`.
#[inline(always)]
fn spread_caches() -> usize {
    #[cfg(feature = "ab")]
    {
        static C: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
        return *C.get_or_init(|| {
            std::env::var("AB_SPREAD_CACHES")
                .ok()
                .and_then(|v| v.parse().ok())
                .unwrap_or(SPREAD_CACHES)
        });
    }
    #[allow(unreachable_code)]
    SPREAD_CACHES
}

/// Dev only (feature `ab`): no spread pass in the next sorts
/// (`ab_set_no_spread`).
#[cfg(feature = "ab")]
pub(crate) static AB_NO_SPREAD: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);

/// Whether the spread pass may run (dev only, feature `ab`: switched off by
/// `ab_set_no_spread`).
#[inline(always)]
fn spread_on() -> bool {
    #[cfg(feature = "ab")]
    if AB_NO_SPREAD.load(std::sync::atomic::Ordering::Relaxed) {
        return false;
    }
    cfg!(target_arch = "x86_64")
}

/// Most buckets made by one MSD pass.
#[inline]
fn max_buckets() -> usize {
    #[cfg(feature = "ab")]
    {
        let b = AB_MAX_BUCKETS.load(std::sync::atomic::Ordering::Relaxed);
        if b != 0 {
            return b;
        }
    }
    MAX_BUCKETS
}

/// The rollercoaster of one key width and codec, in module `$m` (DLSD
/// leaves `$d`, codec of the LSD module `$w`; `$spread`: the spread pass
/// allowed, 64-bit integer keys).
macro_rules! roller_width {
    ($uint:ty, $w:ident, $d:ident, $m:ident, $max_bits:expr, $spread:expr) => {
        pub(crate) mod $m {
            use std::mem::MaybeUninit;

            use super::super::dlsd::$d as d;
            use super::super::lsd::$w as w;
            use super::*;

            /// Sorts raw bits.
            pub(crate) fn roller(bits: &mut [$uint]) {
                if bits.len() <= LEAF_KEYS {
                    d::dlsd(bits);
                    return;
                }
                // Encode in place and find the range of the keys.
                let (mut min, mut max) = (<$uint>::MAX, 0);
                for b in bits.iter_mut() {
                    let k = w::encode_key(*b);
                    *b = k;
                    min = min.min(k);
                    max = max.max(k);
                }
                let mut scratch: Vec<MaybeUninit<$uint>> = Vec::new();
                msd(bits, min, max, &mut scratch);
            }

            /// Dev only (feature `ab`): seconds spent in the top level's
            /// histogram, permutation and leaves (`ab_roller_prof`).
            #[cfg(feature = "ab")]
            #[allow(dead_code)]
            pub(crate) fn prof(bits: &mut [$uint]) -> [f64; 4] {
                use std::time::Instant;
                let t0 = Instant::now();
                let (mut min, mut max) = (<$uint>::MAX, 0);
                for b in bits.iter_mut() {
                    let k = w::encode_key(*b);
                    *b = k;
                    min = min.min(k);
                    max = max.max(k);
                }
                let keys = bits;
                let range = max - min;
                let top = <$uint>::BITS - range.leading_zeros();
                let log_n = usize::BITS - keys.len().leading_zeros();
                let width = log_n
                    .saturating_sub(KEYS_PER_DIGIT_LOG)
                    .clamp(MIN_BITS, max_bits($max_bits))
                    .min(top);
                let shift = top - width;
                let t1 = Instant::now();
                let counts = histogram(keys, min, shift, 1 << width);
                let (map, ends) = group_digits(&counts, keys.len());
                let starts: Vec<usize> =
                    std::iter::once(0).chain(ends[..ends.len() - 1].iter().copied()).collect();
                let t2 = Instant::now();
                if ends.len() > 1 {
                    permute(keys, &mut starts.clone(), &ends, min, shift, &map);
                }
                let t3 = Instant::now();
                let mut scratch: Vec<MaybeUninit<$uint>> = Vec::new();
                for (&start, &end) in starts.iter().zip(ends.iter()) {
                    let bucket = &mut keys[start..end];
                    if bucket.len() <= LEAF_SLACK * LEAF_KEYS {
                        d::dlsd_encoded(bucket, &mut scratch);
                    } else {
                        let (lo, hi) = min_max(bucket);
                        msd(bucket, lo, hi, &mut scratch);
                    }
                }
                let t4 = Instant::now();
                [
                    (t1 - t0).as_secs_f64(),
                    (t2 - t1).as_secs_f64(),
                    (t3 - t2).as_secs_f64(),
                    (t4 - t3).as_secs_f64(),
                ]
            }

            /// Range of encoded keys.
            fn min_max(keys: &[$uint]) -> ($uint, $uint) {
                keys.iter().fold((<$uint>::MAX, 0), |(lo, hi), &k| (lo.min(k), hi.max(k)))
            }

            /// Sorts encoded keys (all in `min..=max`) and writes them back decoded.
            fn msd(
                keys: &mut [$uint],
                min: $uint,
                max: $uint,
                scratch: &mut Vec<MaybeUninit<$uint>>,
            ) {
                let range = max - min;
                if range == 0 {
                    keys.iter_mut().for_each(|k| *k = w::decode_key(*k));
                    return;
                }
                if $spread && spread_on() && spread_pass(keys, min, range, scratch) {
                    return;
                }
                // `key - min` fits in `top` bits; the digit takes the top `width`.
                let top = <$uint>::BITS - range.leading_zeros();
                let log_n = usize::BITS - keys.len().leading_zeros();
                let width = log_n
                    .saturating_sub(KEYS_PER_DIGIT_LOG)
                    .clamp(MIN_BITS, max_bits($max_bits))
                    .min(top);
                let shift = top - width;
                let counts = histogram(keys, min, shift, 1 << width);
                let (map, ends) = group_digits(&counts, keys.len());
                let starts: Vec<usize> =
                    std::iter::once(0).chain(ends[..ends.len() - 1].iter().copied()).collect();
                if ends.len() > 1 {
                    permute(keys, &mut starts.clone(), &ends, min, shift, &map);
                }
                for (&start, &end) in starts.iter().zip(ends.iter()) {
                    let bucket = &mut keys[start..end];
                    if bucket.len() <= LEAF_SLACK * LEAF_KEYS {
                        d::dlsd_encoded(bucket, scratch);
                    } else {
                        let (lo, hi) = min_max(bucket);
                        msd(bucket, lo, hi, scratch);
                    }
                }
            }

            /// The MSD pass of large spread keys (x86-64): no histogram, the
            /// top `SPREAD_BITS` bits of `key - min` as the bucket, the keys
            /// distributed in place by blocks of `SPREAD_BLOCK`
            /// (`msd::distribute_blocks`: whole blocks scattered instead of
            /// single keys, the buckets counted on the way; the idea of
            /// IPS²Ra), then the leaves or one more level as `msd`. From
            /// `SPREAD_CACHES` times the largest cache, when `looks_spread`:
            /// key by key, ~1000 buckets spread over the array miss the TLB
            /// (Ryzen 100M uniform keys: permutation 6.2 ns per key, by
            /// blocks 3.4, page walks 3x fewer; and the histogram pass is
            /// saved). Cold against the key-by-key pass, 62 distributions,
            /// two code placements: Ryzen 10M 9-10 cells faster, 30M 13,
            /// 100M 14-15, none slower (uniform 0.64-0.98); Haswell 5M-30M
            /// 12-14 (0.78-0.81), 100M 20, TwoDup / EightDup 1.05. ARM level
            /// (Surface 10M-100M: 0.96-1.03, Clusters 1.15 at 10M): x86-64
            /// only. `false`: not taken, nothing done.
            fn spread_pass(
                keys: &mut [$uint],
                min: $uint,
                range: $uint,
                scratch: &mut Vec<MaybeUninit<$uint>>,
            ) -> bool {
                let n = keys.len();
                if n * std::mem::size_of::<$uint>()
                    < spread_caches() * crate::v2::cache::largest_bytes()
                {
                    return false;
                }
                let top = <$uint>::BITS - range.leading_zeros();
                let width = SPREAD_BITS.min(top);
                let shift = top - width;
                let mask = ((1usize << width) - 1) as $uint;
                let digit = |k: &$uint| ((k.wrapping_sub(min) >> shift) & mask) as usize;
                if !looks_spread(keys, &digit, width) {
                    return false;
                }
                trace!("roller_spread");
                let ends = super::super::msd::distribute_blocks::<SPREAD_BLOCK, $uint, _>(
                    keys,
                    1 << width,
                    digit,
                );
                let mut start = 0;
                for &end in ends.iter() {
                    let bucket = &mut keys[start..end];
                    if bucket.len() <= LEAF_SLACK * LEAF_KEYS {
                        if !bucket.is_empty() {
                            d::dlsd_encoded(bucket, scratch);
                        }
                    } else {
                        let (lo, hi) = min_max(bucket);
                        msd(bucket, lo, hi, scratch);
                    }
                    start = end;
                }
                true
            }

            /// Whether `SPREAD_SAMPLE` spread keys look spread over the
            /// `width`-bit digit: at least half the distinct values uniform
            /// keys would give (concentrated keys: Normale, Exponential, few
            /// full buckets), no value holding more than 1 / 64 of them
            /// (Zipf's heavy values), no order trend (ascending neighbour
            /// pairs within 25-75 %: Timestamps, runs, which the key-by-key
            /// permutation serves better). It only picks the pass: both sort.
            fn looks_spread(keys: &[$uint], digit: &impl Fn(&$uint) -> usize, width: u32) -> bool {
                let n = keys.len();
                let s = SPREAD_SAMPLE;
                let mut seen = [0u16; 1 << SPREAD_BITS];
                let (mut distinct, mut asc, mut most) = (0usize, 0usize, 0u16);
                let mut prev = keys[0];
                for i in 0..s {
                    let k = keys[i * (n / s)];
                    let d = digit(&k);
                    distinct += (seen[d] == 0) as usize;
                    seen[d] += 1;
                    most = most.max(seen[d]);
                    asc += (i > 0 && k > prev) as usize;
                    prev = k;
                }
                let buckets = (1usize << width) as f64;
                let uniform = buckets * (1.0 - (-(s as f64) / buckets).exp());
                distinct as f64 >= uniform / 2.0
                    && (most as usize) * 64 <= s
                    && (s / 4..=3 * s / 4).contains(&asc)
            }

            /// Consecutive digit values grouped into buckets of about
            /// `LEAF_KEYS` keys (or more, to stay within `MAX_BUCKETS`; a digit
            /// value holding more keys is a bucket on its own). Returns the
            /// bucket of each digit value and the end of each bucket.
            fn group_digits(counts: &[usize], n: usize) -> (Vec<u32>, Vec<usize>) {
                let target = LEAF_KEYS.max(n.div_ceil(max_buckets()));
                let mut map = vec![0u32; counts.len()];
                let mut ends: Vec<usize> = Vec::new();
                let (mut sum, mut open) = (0usize, 0usize);
                for (digit, &c) in counts.iter().enumerate() {
                    if open > 0 && open + c > target {
                        ends.push(sum);
                        open = 0;
                    }
                    map[digit] = ends.len() as u32;
                    sum += c;
                    open += c;
                }
                ends.push(sum);
                (map, ends)
            }

            /// Counts of the digit `(key - min) >> shift` (`r` buckets), in 4 lanes so
            /// that consecutive keys of the same bucket do not wait on the same counter.
            fn histogram(keys: &[$uint], min: $uint, shift: u32, r: usize) -> Vec<usize> {
                let mask = (r - 1) as $uint;
                let mut total = vec![0usize; r];
                // Blocks of at most 2^31 keys: a u32 lane counter cannot overflow.
                for block in keys.chunks(1 << 31) {
                    let mut lanes = vec![0u32; 4 * r];
                    let (l0, rest) = lanes.split_at_mut(r);
                    let (l1, rest) = rest.split_at_mut(r);
                    let (l2, l3) = rest.split_at_mut(r);
                    let mut quads = block.chunks_exact(4);
                    for q in &mut quads {
                        l0[((q[0].wrapping_sub(min) >> shift) & mask) as usize] += 1;
                        l1[((q[1].wrapping_sub(min) >> shift) & mask) as usize] += 1;
                        l2[((q[2].wrapping_sub(min) >> shift) & mask) as usize] += 1;
                        l3[((q[3].wrapping_sub(min) >> shift) & mask) as usize] += 1;
                    }
                    for &k in quads.remainder() {
                        l0[((k.wrapping_sub(min) >> shift) & mask) as usize] += 1;
                    }
                    for b in 0..r {
                        total[b] += (l0[b] + l1[b] + l2[b] + l3[b]) as usize;
                    }
                }
                total
            }

            /// In-place permutation by bucket `map[(key - min) >> shift]`
            /// (`msd::permute`).
            fn permute(
                keys: &mut [$uint],
                heads: &mut [usize],
                ends: &[usize],
                min: $uint,
                shift: u32,
                map: &[u32],
            ) {
                let mask = (map.len() - 1) as $uint;
                // SAFETY: the masked digit indexes `map`.
                let digit = |k: &$uint| unsafe {
                    *map.get_unchecked(((k.wrapping_sub(min) >> shift) & mask) as usize) as usize
                };
                super::super::msd::permute(keys, heads, ends, digit);
            }
        }
    };
}

roller_width!(u64, w64, d64, r64, MAX_BITS, false);
roller_width!(u32, w32, d32, r32, MAX_BITS, false);
roller_width!(u64, wu64, du64, ru64, MAX_BITS_INT64, true);
roller_width!(u32, wu32, du32, ru32, MAX_BITS, false);
roller_width!(u64, wi64, di64, ri64, MAX_BITS_INT64, true);
roller_width!(u32, wi32, di32, ri32, MAX_BITS, false);
roller_width!(u128, wu128, du128, ru128, MAX_BITS, false);
roller_width!(u128, wi128, di128, ri128, MAX_BITS, false);

#[cfg(test)] mod tests;
