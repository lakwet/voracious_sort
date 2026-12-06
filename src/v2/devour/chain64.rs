//! The u64 / i64 decision chain (`chain64!`, instances `cu64` and `ci64`).
//!
//! 1. at most `NETWORK_MAX` keys: a sorting network; up to `MERGE_MAX`:
//!    blocks and a merge;
//! 2. already sorted, reversed or constant arrays (the constant test by
//!    blocks of XORs, then one scan; beyond half the largest cache a
//!    reversed array checked while it is reversed);
//! 3. up to `SMALL` keys: `sort_unstable`;
//! 4. up to `LIGHT_MAX` keys: the light chain of the 32-bit keys (few4,
//!    range, a dominant value, few, dense on the spread sample, then the
//!    engine), unless the array shows a sorted half, plateaus or (x86)
//!    sorted runs;
//! 5. beyond: the radix path (`path`), with the detectors (`detect`) and the
//!    engine of each chunk (`sort_chunk`): the DLSD, the rollercoaster from
//!    2^18 keys and L2 / 12; from 2^22 keys whose span fits 32 bits, or
//!    from 4096 keys with a global trend under local noise, the keys
//!    narrowed in place and sorted by the u32 chain (`narrow64`).

macro_rules! chain64 {
    ($m:ident, $t:ty, $enc:ident, $d:ident, $s:ident, $w:ident, $r:ident, $sm:ident) => {
        pub(crate) mod $m {
            use std::mem::MaybeUninit;

            use crate::v2::cache::{budget, Budget};
            use crate::v2::decide::path::{
                can_skip_verge, merges_unpredictable, starts_with_random_runs,
            };
            use crate::v2::decide::shape::clustered;
            use crate::v2::devour::keys::*;
            use crate::v2::devour::DevourSort;
            use crate::v2::engines::small::{merge_sort, network_sort, MERGE_MAX, NETWORK_MAX};
            use crate::v2::engines::{dlsd::$d as dd, lsd::$w as ww, roller::$r as rr};
            use crate::v2::inspect::presorted::{
                presorted, presorted_by, probe_pairs, repair_nearly_sorted, Unsorted,
            };
            use crate::v2::runs::merge::{self, merge_runs};
            use crate::v2::runs::verge::verge_sort_preprocessing_fast;
            use crate::v2::special::heavy::{dominant, heavy_sorted_by, may_be_heavy, HEAVY_MIN};
            use crate::v2::special::plateaus::plateaus;
            use crate::v2::special::{spread, DENSE_MIN, SAMPLE};

            /// Up to this size: `sort_unstable` (measured where it crosses the
            /// radix path).
            const SMALL: usize = 150;

            /// Keys per block of the constant-array XOR scan (blocks of 256,
            /// and 128 then 2048, measured the same).
            const CONSTANT_BLOCK: usize = 1024;

            /// The light chain up to this size.
            const LIGHT_MAX: usize = 8192;

            /// The separate small sort up to this size (ARM: the light chain
            /// better at 3000 keys on the Surface, 40 cells of 62 won
            /// against 36).
            const SEPARATE_MAX: usize = if cfg!(target_arch = "aarch64") { 2048 } else { 3000 };

            /// The separate small sort sends ordered shapes to the path from
            /// this size (below, 1.1-1.6x slower there on saw teeth, Killers
            /// and nearly sorted shapes than its engine).
            const PATH_FROM: usize = 1000;

            /// Whether the separate small sort runs (dev only, feature `ab`:
            /// `ab_set_no_separate` keeps the light chain).
            #[inline(always)]
            fn separate_on() -> bool {
                #[cfg(feature = "ab")]
                if super::AB_NO_SEPARATE.load(std::sync::atomic::Ordering::Relaxed) {
                    return false;
                }
                true
            }

            /// The rollercoaster from this size (L2 / 12: where it equals the
            /// DLSD on ARM; on x86 the DLSD stays faster up to `ROLLER_KEYS_MIN`
            /// keys: Haswell 100k 1.4x, Ryzen cold 50k-100k 43 cells faster of
            /// 62).
            fn roller_min() -> usize { budget(Budget::Roller64) / 12 }

            /// Where the engine step takes the rollercoaster.
            fn roller_from() -> usize {
                #[cfg(feature = "ab")]
                {
                    let m = super::AB_ROLLER_FROM.load(std::sync::atomic::Ordering::Relaxed);
                    if m != 0 {
                        return m;
                    }
                }
                if cfg!(target_arch = "aarch64") {
                    return ROLLER_FROM_ARM;
                }
                roller_min().max(ROLLER_KEYS_MIN)
            }

            /// ARM: the rollercoaster from this size (L2 / 12 put it beyond 1M
            /// keys on the Surface). Cold, against the best rival per cell,
            /// 400k / 500k / 600k / 800k / 1M: u64 +3 / +4 / +3 / +3 / +13,
            /// i64 +2 / +9 / 0 / +5 / +10 (A/A control balanced); 262144
            /// lost at 300k.
            #[cfg_attr(not(target_arch = "aarch64"), allow(dead_code))]
            const ROLLER_FROM_ARM: usize = 5 << 16;

            /// Fewest keys for the rollercoaster (Ryzen cold: the DLSD faster
            /// up to 200k keys, even at 262k, the rollercoaster from 350k,
            /// 0.65-0.75 of its time at 1M; from 2^20 keys it lost 28 cells of
            /// 62 at 500k-1M).
            const ROLLER_KEYS_MIN: usize = 1 << 18;

            /// Fewest keys narrowed to 32 bits in the engine step (1M-3M:
            /// mixed, the u32 chain no faster).
            const NARROW_MIN: usize = 1 << 22;

            /// The order-preserving encoding of the raw bits (identity for
            /// u64, the sign bit flipped for i64).
            #[inline(always)]
            fn code(k: u64) -> u64 { $enc(k) }

            /// Fewest keys for the trend narrowing: below, the DLSD is faster
            /// (x86 since its AVX2 bounds; cold, Timestamps 1000-8192: Ryzen
            /// 0.58-0.82, Haswell 4096-8192 0.68-0.82; warm, 10k: Ryzen 0.57,
            /// Haswell 0.87, Surface 0.86-0.92; from 2^15 the Haswell loses
            /// 1.16-1.22 at 20k-30k; lost: Snowflake 4096 Ryzen 1.09).
            const TREND_MIN: usize = 1 << 14;

            /// `TREND_MIN`; dev only (feature `ab`, `ab_set_trend_min`): set at
            /// run time when not 0.
            #[inline(always)]
            fn trend_min() -> usize {
                #[cfg(feature = "ab")]
                {
                    let v = super::AB_TREND_MIN.load(std::sync::atomic::Ordering::Relaxed);
                    if v != 0 {
                        return v;
                    }
                }
                TREND_MIN
            }

            /// Span of 16 spread keys (encoded), a hint read before the
            /// bounds (no full read when the keys are visibly wide).
            #[inline(always)]
            fn spread_span(bits: &[u64]) -> u64 {
                let n = bits.len();
                let (mut lo, mut hi) = (u64::MAX, 0u64);
                for i in 0..16 {
                    let e = code(bits[i * (n - 1) / 15]);
                    lo = lo.min(e);
                    hi = hi.max(e);
                }
                hi - lo
            }

            /// Keys narrowed to 32 bits when 16 spread keys lie within 2^33
            /// and the bounds read shows a span of at most 32 bits.
            #[inline(never)]
            fn narrow_big(bits: &mut [u64]) -> bool {
                use crate::v2::devour::narrow64::{bounds, narrow_known};
                spread_span(bits) <= 1 << 33 && narrow_known(bits, bounds(bits, code), code, code)
            }

            /// Keys with a global trend and no local order, 16 spread keys
            /// within 32 bits: narrowed when the bounds read confirms the span.
            #[inline(never)]
            fn narrow_trend(bits: &mut [u64]) -> bool {
                use crate::v2::decide::shape::{globally_ordered, locally_ordered};
                use crate::v2::devour::narrow64::{bounds, narrow_known};
                spread_span(bits) <= u32::MAX as u64
                    && globally_ordered(bits)
                    && !locally_ordered(bits)
                    && narrow_known(bits, bounds(bits, code), code, code)
            }

            // The range, dense and few detectors of this type, in module
            // `detectors`.
            int_detectors!(detectors, $t, u64, $enc, $enc, super::roller_min);

            /// Sorts `arr`: a sorting network up to `NETWORK_MAX` keys, else
            /// the chain.
            pub(crate) fn sort(arr: &mut [$t]) {
                if arr.len() <= NETWORK_MAX {
                    trace!("network");
                    network_sort(bits_of(arr), $enc, $enc);
                } else {
                    sort_large(arr);
                }
            }

            /// Arrays beyond the sorting network.
            #[inline(never)]
            fn sort_large(arr: &mut [$t]) {
                let n = arr.len();
                chain! {
                    "merge_small" if n <= MERGE_MAX => do { merge_sort(bits_of(arr), $enc, $enc) };
                }
                // Dev only (`ab_set_mid` 8): from `SEPARATE_MAX` to `MID_MAX`
                // keys the engine step at once, no order check either.
                if mid_mode() & 8 != 0 && n > SEPARATE_MAX && n <= MID_MAX {
                    trace!("mid_bare");
                    sort_chunk(bits_of(arr), &mut Vec::new());
                    return;
                }
                // A constant array found by the OR of the XORs with the
                // first key, per block of `CONSTANT_BLOCK` (vectorised),
                // before the comparisons of `presorted`.
                if all_equal_xor(bits_of(arr)) {
                    trace!("equal_xor");
                    return;
                }
                let known = match presorted64(arr) {
                    Ok(()) => {
                        trace!("presorted");
                        return;
                    },
                    Err(known) => known,
                };
                chain! {
                    "std_small" if n <= SMALL => do { arr.sort_unstable() };
                }
                if n <= SEPARATE_MAX && separate_on() {
                    separate(arr, known);
                    return;
                }
                let buffer = std::cell::RefCell::new(Vec::new());
                let sort_chunk =
                    |chunk: &mut [$t]| sort_chunk(bits_of(chunk), &mut buffer.borrow_mut());
                // Dev only (feature `ab`, `ab_set_mid`): 1 up to `LIGHT_MAX`
                // keys, 2 from there to `MID_MAX`, the engine at once after
                // the order check (the detectors' cost, as a bound).
                let mid = mid_mode();
                if (mid & 1 != 0 && n <= LIGHT_MAX)
                    || (mid & 2 != 0 && n > LIGHT_MAX && n <= MID_MAX)
                {
                    trace!("mid_engine");
                    sort_chunk(arr);
                    return;
                }
                if n <= LIGHT_MAX {
                    if light_takes(arr, known) {
                        light(arr, &sort_chunk);
                        return;
                    }
                }
                path(arr, known, &detect, &sort_chunk);
            }

            /// The separate small sort (`SMALL` to `SEPARATE_MAX` keys, after
            /// the constant and presorted checks): from `PATH_FROM` keys the
            /// ordered shapes the light chain leaves to the path, when they
            /// also show a `global_trend`, go to the path; everything else to
            /// the small engine (`sort_small64.rs`), no other detector: its
            /// own min / max and sample count the spans below n and the few
            /// values. Built from the bare engine, detectors added while they
            /// pay (Axelle's plan: one sort per size band). Cold, against the
            /// best rival per cell (cells won of 62, 300 / 500 / 1000 / 2000 /
            /// 3000 keys), against the light chain: Ryzen 23 / 26-29 / 21-38
            /// / 36 / 34-38 (light chain 13-16 / 20 / 19 / 20 / 24), Surface
            /// 21 / 27 / 36 / 35 / 36 (11 / 20 / 19 / 32 / 40: ARM stops at
            /// 2048).
            fn separate(arr: &mut [$t], known: Unsorted) {
                let n = arr.len();
                let engine = |c: &mut [$t]| crate::v2::engines::dlsd::$sm::dlsd(bits_of(c));
                let m = sep_mode();
                let path_from = if m & 1 != 0 { 0 } else { PATH_FROM };
                let half = m & 2 != 0
                    && (known.ascending_prefix >= n / 2
                        || (m & 2048 != 0
                            && (m & 4096 == 0 || n < PATH_FROM)
                            && sorted_end_half(
                                arr,
                                m & 4096 != 0 && known.ascending_prefix > 0,
                                m & 8192 != 0,
                            )));
                if half || (n >= path_from && !light_takes(arr, known) && global_trend(arr)) {
                    trace!("separate_path");
                    path(arr, known, &detect, &engine);
                    return;
                }
                let light_from = match m {
                    m if m & 4 != 0 => 0,
                    m if m & 8 != 0 => 1000,
                    m if m & 16 != 0 => 2000,
                    _ => usize::MAX,
                };
                if n >= light_from {
                    trace!("separate_light");
                    light(arr, &engine);
                    return;
                }
                let dups = match m {
                    m if m & 32 != 0 => 2,
                    m if m & 64 != 0 => 4,
                    _ => 0,
                };
                // 32768 / 65536 / 131072: the arrays whose generic prefix
                // takes 5 / 4 / 6 digits or more declined too; 16384: the
                // declined arrays to `sort_unstable` (repeated or skewed
                // keys, 500 keys: std 1.4-2.2 ns per key on Sparse / FakeZipf
                // against 3.6-4.0, 6.2 on Clusters against 10.6).
                let prefix_out = match m {
                    m if m & 65536 != 0 => 4,
                    m if m & 32768 != 0 => 5,
                    m if m & 131072 != 0 => 6,
                    _ => 0,
                };
                // 262144: the prefix decided on the sample, before min / max;
                // 2097152: the prefix decline up to 1024 keys only; 524288 /
                // 1048576: one value on 1 / 2 or 1 / 4 of the sample declined.
                let prefix_out = if m & 2097152 != 0 && n > 1024 { 0 } else { prefix_out };
                let dominant = match m {
                    m if m & 524288 != 0 => 2,
                    m if m & 1048576 != 0 => 4,
                    _ => 0,
                };
                if (dups != 0 || prefix_out != 0 || dominant != 0) && (m & 256 == 0 || n >= 1000) {
                    trace!("separate");
                    use crate::v2::engines::dlsd::$sm::{
                        DECLINE_DOMINANT, DECLINE_PREFIX, DUPS_LATE, PREFIX_EARLY,
                    };
                    let late = if m & 1024 != 0 { DUPS_LATE } else { 0 };
                    let out = prefix_out * DECLINE_PREFIX;
                    let early = if m & 262144 != 0 { PREFIX_EARLY } else { 0 };
                    let flags = dups | late | out | early | dominant * DECLINE_DOMINANT;
                    if !crate::v2::engines::dlsd::$sm::dlsd_unless_dups(bits_of(arr), flags) {
                        trace!("separate_dups");
                        if m & 16384 != 0 {
                            trace!("separate_std");
                            arr.sort_unstable();
                        } else if m & 128 != 0 {
                            repeated(arr, &engine);
                        } else {
                            light(arr, &engine);
                        }
                    }
                    return;
                }
                trace!("separate");
                engine(arr);
            }

            /// Dev only (feature `ab`): the arrays the small engine declines
            /// (repeated keys in its sample): the light chain's detectors of
            /// repeated values only (few4, a dominant value, few), then the
            /// engine.
            fn repeated(arr: &mut [$t], engine: &dyn Fn(&mut [$t])) {
                let n = arr.len();
                let sample = spread(arr);
                if few4(arr, &sample) {
                    trace!("light_few4");
                    return;
                }
                if dominant16(&sample[..16]) {
                    trace!("light_dominant");
                    arr.sort_unstable();
                    return;
                }
                if (distinct16(&sample) <= 6 || n >= 512) && detectors::few(arr, &sample) {
                    trace!("light_few");
                    return;
                }
                trace!("light_engine");
                engine(arr);
            }

            /// Half the array or more sorted at one end, either way (a
            /// descending prefix: Desc 10pct; a sorted suffix after random
            /// keys: Asc / Desc 10pct st), the presorted
            /// check having seen only an ascending prefix. Three spread pairs
            /// first (end, quarter, middle), then the scan to the first break.
            /// `asc_known`: the ascending prefix already measured (presorted),
            /// not scanned again; `pairs`: the adjacent pairs at the quarter
            /// and the middle tested too (they must go the same way).
            fn sorted_end_half(arr: &[$t], asc_known: bool, pairs: bool) -> bool {
                use crate::v2::runs::verge::scan::{
                    explore_backward_asc, explore_backward_desc, explore_forward_asc,
                    explore_forward_desc,
                };
                let n = arr.len();
                let (h, q, l) = (n / 2, n / 4, n - 1);
                let ge = |a: usize, b: usize| arr[a] >= arr[b];
                let le = |a: usize, b: usize| arr[a] <= arr[b];
                // The adjacent pairs at the quarter and near the middle of
                // the prefix (`front`) or of the suffix, when `pairs`.
                let front =
                    |f: &dyn Fn(usize, usize) -> bool| !pairs || (f(q - 1, q) && f(h - 2, h - 1));
                let back = |f: &dyn Fn(usize, usize) -> bool| {
                    !pairs || (f(l - q, l - q + 1) && f(l - h + 1, l - h + 2))
                };
                (ge(0, 1)
                    && ge(1, q)
                    && ge(q, h)
                    && front(&ge)
                    && explore_forward_desc(arr, 0) >= h)
                    || (!asc_known
                        && le(0, 1)
                        && le(1, q)
                        && le(q, h)
                        && front(&le)
                        && explore_forward_asc(arr, 0) >= h)
                    || (le(l - 1, l)
                        && le(l - q, l - 1)
                        && le(l - h, l - q)
                        && back(&le)
                        && n - explore_backward_asc(arr, l, 0) >= h)
                    || (ge(l - 1, l)
                        && ge(l - q, l - 1)
                        && ge(l - h, l - q)
                        && back(&ge)
                        && n - explore_backward_desc(arr, l, 0) >= h)
            }

            /// Dev only (feature `ab`): more than `FEW_MAX` values for sure
            /// (Chao1, a lower bound of the number of values from the
            /// spread sample's d values, f1 seen once, f2 twice:
            /// `d + f1 (f1 - 1) / 2 (f2 + 1)`). Heavy 4 (40 % random keys) passes `few`'s
            /// half-distinct test, then fails its count after ~640 keys and
            /// a 12 KiB table; a sample's singletons alone (Good-Turing)
            /// also rejected EightDup 2048, whose values repeat a few times.
            fn few_hopeless(sample: &[$t; SAMPLE], _n: usize) -> bool {
                const SLOTS: usize = 2 * SAMPLE;
                let mut keys = [0 as $t; SLOTS];
                let mut counts = [0u8; SLOTS];
                for &v in sample {
                    let mut h = ((v as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15) >> 57) as usize;
                    while counts[h] != 0 && keys[h] != v {
                        h = (h + 1) & (SLOTS - 1);
                    }
                    keys[h] = v;
                    counts[h] += 1;
                }
                let seen = |k: u8| counts.iter().filter(|&&c| c == k).count();
                let (d, f1, f2) = (SLOTS - seen(0), seen(1), seen(2));
                d + f1 * f1.saturating_sub(1) / (2 * (f2 + 1)) > crate::v2::special::FEW_MAX
            }

            /// Dev only (feature `ab`): the mid-size trial mode (`ab_set_mid`;
            /// 0 in the library), see `sort_large`.
            #[inline(always)]
            fn mid_mode() -> u32 {
                #[cfg(feature = "ab")]
                {
                    super::AB_MID.load(std::sync::atomic::Ordering::Relaxed)
                }
                #[cfg(not(feature = "ab"))]
                {
                    0
                }
            }

            /// Dev only: the upper size of the mid-size trial's bit 2.
            #[cfg_attr(not(feature = "ab"), allow(dead_code))]
            const MID_MAX: usize = 1 << 15;

            /// The mode of the separate small sort: `LIBRARY_SEP`, or (dev
            /// only, feature `ab`) the trial mode set by `ab_set_sep`.
            #[inline(always)]
            fn sep_mode() -> u32 {
                #[cfg(feature = "ab")]
                {
                    let m = super::AB_SEP.load(std::sync::atomic::Ordering::Relaxed);
                    if m != 0 {
                        return m;
                    }
                }
                LIBRARY_SEP
            }

            /// The library's mode of the separate small sort (bits of
            /// `separate`): 2 a sorted half to the path, 2048 at either end and
            /// either way (`sorted_end_half`), 4096 that scan only below
            /// `PATH_FROM`, the ascending prefix already known not scanned
            /// again. Cold, against the best rival per cell, 300 / 500 keys:
            /// Ryzen u64 +3 / +3 cells (two code placements +2 / +3), i64
            /// +1 / +2; Surface +2 / +3 (u64), +2 / +1 (i64); Core Ultra
            /// level (Asc / Desc 10pct st 0.27-0.43 of the time, the rivals
            /// still ahead). 1000 keys and more unchanged.
            const LIBRARY_SEP: u32 = 2 | 2048 | 4096;

            /// The light chain takes the array unless it starts with a sorted
            /// half (pipe organ: the path's tail first; light 1.7-3.7x slower
            /// on the Surface), or the spread pairs go mostly one way, show
            /// plateaus (from 2000 keys) or, on x86, sorted runs (from 4096
            /// keys): those take the whole path.
            #[inline(always)]
            fn light_takes(arr: &[$t], known: Unsorted) -> bool {
                let n = arr.len();
                if known.ascending_prefix >= n / 2 {
                    return false;
                }
                let probes = known.probes.unwrap_or_else(|| probe_pairs(arr));
                let runs =
                    cfg!(not(target_arch = "aarch64")) && n >= 4096 && probes.ascending >= 30;
                // Mostly one way (24 of 32 spread pairs or more: a long sorted
                // run beside random keys, saw teeth, nearly sorted keys): the
                // path's repair and Verge (Asc10pctst / Desc10pct 500-8192:
                // 6-11x slower through the light chain's engine).
                let one_way = probes.ascending.max(probes.descending) >= 24;
                !((n >= 2000 && probes.equal() >= 24) || runs || one_way)
            }

            /// The light chain (that of the 32-bit keys, without its repair:
            /// ordered arrays take the path): few4, range, a dominant value,
            /// few, dense on the spread sample; then the engine (no plateaus,
            /// heavy, Verge). 151 to 8192 keys:
            /// Surface 5-20 % faster on most inputs (Few 4 0.26-0.53),
            /// Ryzen 102 cells faster, 7 slower of 217.
            fn light(arr: &mut [$t], sort_chunk: &dyn Fn(&mut [$t])) {
                let n = arr.len();
                let sample = spread(arr);
                if few4(arr, &sample) {
                    trace!("light_few4");
                    return;
                }
                // The sample's bounds read once for range and the full-pass
                // proposal (cold, 500-1000 keys: Ryzen 23-34 cells of 62
                // faster, Haswell 7-32; the Surface level).
                let bounds = detectors::sample_bounds(arr[0], &sample);
                if detectors::range_by(arr, &sample, Some(&bounds)) {
                    trace!("light_range");
                    return;
                }
                let (lo, hi) = (code(bounds.lo as u64), code(bounds.hi as u64));
                if n <= FULL_PASS_MAX
                    && proposes_full_pass(lo, hi, bounds.var as u64, n)
                    && full_pass(arr)
                {
                    return;
                }
                if dominant16(&sample[..16]) {
                    trace!("light_dominant");
                    arr.sort_unstable();
                    return;
                }
                if (distinct16(&sample) <= 6 || n >= 512)
                    && !(sep_mode() & 512 != 0 && few_hopeless(&sample, n))
                    && detectors::few(arr, &sample)
                {
                    trace!("light_few");
                    return;
                }
                if n >= DENSE_MIN {
                    let mut sorted = sample;
                    sorted.sort_unstable();
                    if detectors::dense(arr, &sorted) {
                        trace!("light_dense");
                        return;
                    }
                }
                trace!("light_engine");
                sort_chunk(arr);
            }

            /// Dev only (feature `ab`): the separate small sort (150 to 3000
            /// keys) on the engine `engine` (raw bits), its detectors one by
            /// one behind the bits of `m`: 1 all equal, 2 presorted, 4 the
            /// ordered shapes to the path (needs 2; with 512 only on a
            /// `global_trend`), 8 few4, 16 range, 32 the full pass, 64 a
            /// dominant value, 128 few, 256 dense; the
            /// head (network, merge, `sort_unstable` to `SMALL`) as the chain.
            #[cfg(feature = "ab")]
            pub(crate) fn small_ab(arr: &mut [$t], engine: &dyn Fn(&mut [u64]), m: u32) {
                let n = arr.len();
                if n <= NETWORK_MAX {
                    network_sort(bits_of(arr), $enc, $enc);
                    return;
                }
                if n <= MERGE_MAX {
                    merge_sort(bits_of(arr), $enc, $enc);
                    return;
                }
                if m & 1 != 0 && all_equal_xor(bits_of(arr)) {
                    return;
                }
                let mut known = None;
                if m & 2 != 0 {
                    match presorted64(arr) {
                        Ok(()) => return,
                        Err(k) => known = Some(k),
                    }
                }
                if n <= SMALL {
                    arr.sort_unstable();
                    return;
                }
                let chunk = |c: &mut [$t]| engine(bits_of(c));
                if m & 4 != 0 {
                    if let Some(k) = known {
                        if !light_takes(arr, k) && (m & 512 == 0 || global_trend(arr)) {
                            path(arr, k, &detect, &chunk);
                            return;
                        }
                    }
                }
                if m & 0x1f8 != 0 {
                    let sample = spread(arr);
                    if m & 8 != 0 && few4(arr, &sample) {
                        return;
                    }
                    let bounds = detectors::sample_bounds(arr[0], &sample);
                    if m & 16 != 0 && detectors::range_by(arr, &sample, Some(&bounds)) {
                        return;
                    }
                    let (lo, hi) = (code(bounds.lo as u64), code(bounds.hi as u64));
                    if m & 32 != 0
                        && n <= FULL_PASS_MAX
                        && proposes_full_pass(lo, hi, bounds.var as u64, n)
                        && full_pass(arr)
                    {
                        return;
                    }
                    if m & 64 != 0 && dominant16(&sample[..16]) {
                        arr.sort_unstable();
                        return;
                    }
                    if m & 128 != 0
                        && (distinct16(&sample) <= 6 || n >= 512)
                        && detectors::few(arr, &sample)
                    {
                        return;
                    }
                    if m & 256 != 0 && n >= DENSE_MIN {
                        let mut sorted = sample;
                        sorted.sort_unstable();
                        if detectors::dense(arr, &sorted) {
                            return;
                        }
                    }
                }
                chunk(arr);
            }

            /// 17 keys at even positions mostly going one way (12 of their 16
            /// pairs): a sorted array with some disorder (Middle, Front,
            /// Asc10pct: the path's work), not many short runs (saw teeth,
            /// Runs: the engine's, their points falling in different runs).
            fn global_trend(arr: &[$t]) -> bool {
                let n = arr.len();
                let (mut up, mut down) = (0, 0);
                for i in 0..16 {
                    let (a, b) = (arr[i * n / 17], arr[(i + 1) * n / 17]);
                    up += (a < b) as usize;
                    down += (a > b) as usize;
                }
                up >= 12 || down >= 12
            }

            /// Up to this size the light chain reads every key once when the
            /// sample proposes it (`full_pass`); beyond, the pass was mostly
            /// wasted (EightDup 2000: 1.2).
            const FULL_PASS_MAX: usize = 1024;

            /// The spread sample (its encoded bounds `lo`, `hi` and varying
            /// bits `var`) proposes the full pass: at most `EXACT_MAX` varying
            /// bits (aarch64: the exact windows; on x86 the DLSD's two 12-bit
            /// digits are as fast), or a span below n (a count). Random keys
            /// show about 64 varying bits: no pass.
            #[inline(always)]
            fn proposes_full_pass(lo: u64, hi: u64, var: u64, n: usize) -> bool {
                use crate::v2::engines::small::windows64::EXACT_MAX;
                (cfg!(target_arch = "aarch64") && var.count_ones() <= EXACT_MAX)
                    || hi - lo < n as u64
            }

            /// One pass over the keys (4 lanes): bounds and varying bits. A
            /// span below n is counted, at most `EXACT_MAX` varying bits are
            /// sorted exactly by byte windows (aarch64). Returns whether the
            /// keys are sorted. The sample only proposed: every key is read,
            /// nothing is bet. Cold, 500-1000 keys, against the DLSD: TwoDup /
            /// EightDup 0.4-0.6, Int 0..n 0.7 (Surface, Haswell; the Ryzen's
            /// DLSD is as fast as the count on 1000 distinct keys: 1.14 there,
            /// the one cell lost); Normale 10 / Range 2^16 / Timestamps
            /// 0.85-0.95 on the Surface (x86: the windows lose 1.1-1.3 to
            /// the DLSD, hence aarch64 only).
            fn full_pass(arr: &mut [$t]) -> bool {
                use crate::v2::engines::small::windows64::{sort_exact, EXACT_MAX};
                let bits = bits_of(arr);
                let n = bits.len();
                let first = bits[0];
                let (mut lo, mut hi, mut var) = ([u64::MAX; 4], [0u64; 4], [0u64; 4]);
                let (quads, rest) = bits.as_chunks::<4>();
                for q in quads {
                    for j in 0..4 {
                        let e = code(q[j]);
                        lo[j] = lo[j].min(e);
                        hi[j] = hi[j].max(e);
                        var[j] |= q[j] ^ first;
                    }
                }
                for &b in rest {
                    let e = code(b);
                    lo[0] = lo[0].min(e);
                    hi[0] = hi[0].max(e);
                    var[0] |= b ^ first;
                }
                let lo = lo.iter().copied().min().unwrap();
                let hi = hi.iter().copied().max().unwrap();
                let var = var[0] | var[1] | var[2] | var[3];
                if var == 0 {
                    trace!("light_equal");
                    return true;
                }
                if hi - lo < n as u64 {
                    trace!("light_count");
                    let width = (hi - lo) as usize + 1;
                    crate::v2::engines::counting::exact_count(bits, lo, width, code, code);
                    return true;
                }
                if cfg!(target_arch = "aarch64") && var.count_ones() <= EXACT_MAX {
                    trace!("light_windows");
                    // The flip of the encoding (the sign bit for i64).
                    sort_exact(bits, code(0), var);
                    return true;
                }
                false
            }

            /// Every key equal to the first (ends and middle checked first),
            /// the XOR with the first key ORed per block of `CONSTANT_BLOCK`
            /// (vectorised; a 64-bit `==` is no SSE2 instruction). Cold Equal
            /// 10k-10M against the comparisons of `presorted`: Ryzen
            /// 0.76-0.87, level with the fastest rival; Haswell 0.88-0.92
            /// from 600k.
            #[inline]
            fn all_equal_xor(b: &[u64]) -> bool {
                let (n, f) = (b.len(), b[0]);
                if b[n - 1] != f || b[n / 2] != f {
                    return false;
                }
                let (blocks, rest) = b.as_chunks::<CONSTANT_BLOCK>();
                for block in blocks {
                    if block.iter().fold(0, |a, &v| a | (v ^ f)) != 0 {
                        return false;
                    }
                }
                rest.iter().fold(0, |a, &v| a | (v ^ f)) == 0
            }

            /// `presorted` for 64-bit keys. On ARM its ordered scans by blocks
            /// of 16 pairs (Surface cold Asc 500-50k 0.65-0.95, Desc
            /// 0.81-0.95; x86 keeps 32: 16 neutral on the Ryzen, Asc
            /// 1.13-1.26 on the Haswell). A descending array reversed and
            /// checked in one pass instead of two, in explicit SIMD, where
            /// `fused_desc_64` says (x86 AVX2 always, ARM beyond 512 KiB).
            #[inline(always)]
            fn presorted64(arr: &mut [$t]) -> Result<(), Unsorted> {
                let fused = crate::v2::inspect::presorted::fused_desc_64(arr.len());
                if cfg!(target_arch = "aarch64") {
                    if fused {
                        presorted_by::<16, 3, $t>(arr)
                    } else {
                        presorted_by::<16, 0, $t>(arr)
                    }
                } else if fused {
                    presorted_by::<32, 3, $t>(arr)
                } else {
                    presorted(arr)
                }
            }

            /// One dominant value with a long tail of distinct values on 16
            /// sample keys: the majority vote, its count at least 8 and no
            /// other value 3 times or more.
            #[inline(always)]
            fn dominant16(s16: &[$t]) -> bool {
                let (mut v, mut votes) = (s16[0], 0usize);
                for &x in s16 {
                    if votes == 0 {
                        v = x;
                    }
                    votes = if x == v { votes + 1 } else { votes - 1 };
                }
                let count = |u: $t| s16.iter().filter(|&&x| x == u).count();
                count(v) >= 8 && s16.iter().all(|&u| u == v || count(u) < 3)
            }

            /// Distinct values among the first 16 sample keys.
            #[inline(always)]
            fn distinct16(sample: &[$t]) -> usize {
                let mut distinct = 0;
                for i in 0..16 {
                    distinct += !sample[..i].contains(&sample[i]) as usize;
                }
                distinct
            }

            /// At most 4 distinct values on the sample (Binary, Few 4): each
            /// key compared with them in one pass, the keys written back from
            /// the counts when they are all among them (else nothing written).
            fn few4(arr: &mut [$t], sample: &[$t]) -> bool {
                let mut reps = [sample[0]; 4];
                let mut k = 1;
                for &v in &sample[1..] {
                    if !reps[..k].contains(&v) {
                        if k == 4 {
                            return false;
                        }
                        reps[k] = v;
                        k += 1;
                    }
                }
                reps[..k].sort_unstable();
                match k {
                    1 => few4_k::<1>(arr, &reps),
                    2 => few4_k::<2>(arr, &reps),
                    3 => few4_k::<3>(arr, &reps),
                    _ => few4_k::<4>(arr, &reps),
                }
            }

            fn few4_k<const KN: usize>(arr: &mut [$t], reps: &[$t; 4]) -> bool {
                let mut c = [0usize; KN];
                for &x in arr.iter() {
                    for j in 0..KN {
                        c[j] += (x == reps[j]) as usize;
                    }
                }
                if c.iter().sum::<usize>() != arr.len() {
                    return false;
                }
                let mut at = 0;
                for j in 0..KN {
                    arr[at..at + c[j]].fill(reps[j]);
                    at += c[j];
                }
                true
            }

            /// The detectors, on one spread sample (sorted once, only when the
            /// detectors that need it in order are reached). `equal_pairs`:
            /// equal pairs among the probes of the near-sorted repair.
            fn detect(arr: &mut [$t], equal_pairs: usize) -> bool {
                let mut sample = spread(arr);
                chain! {
                    return true;
                    // ARM: at most 4 values counted by comparisons first
                    // (Surface cold 10k-1M: Binary 0.51-0.68, Few 4 0.56-0.71;
                    // the Ryzen's range count is faster: 1.22-1.43 there).
                    "few4" if cfg!(target_arch = "aarch64") => try few4(arr, &sample);
                    "range" => try detectors::range(arr, &sample);
                    "plateaus" => try plateaus(arr, equal_pairs);
                    // One dominant value among spread ones, short array: the
                    // std partition settles the keys equal to its pivot in one
                    // pass.
                    "dominant" if arr.len() < DENSE_MIN
                        && dominant(&sample, |x, y| x == y)
                        => do { arr.sort_unstable() };
                    "few" => try detectors::few(arr, &sample);
                }
                // Heavy keys and dense ranges: the sample in order.
                if arr.len() < HEAVY_MIN
                    || (arr.len() < DENSE_MIN && !may_be_heavy(&sample, |x, y| x == y))
                {
                    return false;
                }
                sample.sort_unstable();
                chain! {
                    return true;
                    "heavy" => try heavy_sorted_by(
                        arr,
                        &sample,
                        HEAVY_MIN,
                        &|r: &mut [$t]| sort(r),
                        |x, y| x == y,
                        |x, y| x < y,
                    );
                    "dense" if arr.len() >= DENSE_MIN => try detectors::dense(arr, &sample);
                }
                false
            }

            /// The engine of one chunk (the whole array, or a gap between
            /// Verge's runs).
            #[inline(always)]
            fn sort_chunk(bits: &mut [u64], buffer: &mut Vec<MaybeUninit<u64>>) {
                let n = bits.len();
                // From 2^22 keys whose span fits 32 bits: narrowed in place
                // and sorted by the u32 chain (10M keys: Haswell Int 0..n
                // 0.48, Small 4 0.58, Unif 10^9 0.57; Ryzen 1 cell lost to the
                // best rival fewer; Surface cold 0.85-0.97); 16 spread keys
                // within 2^33 before the bounds are read.
                if n >= NARROW_MIN && narrow_big(bits) {
                    trace!("narrow");
                    return;
                }
                // A global trend under local noise (timestamps with jitter)
                // from `TREND_MIN` keys, the span within 32 bits: narrowed, the u32
                // chain has its trend LSD (Timestamps 5000-3M: Ryzen
                // 0.55-0.88, Haswell 0.65-0.89, Surface 0.54-0.85).
                if n >= trend_min() && narrow_trend(bits) {
                    trace!("narrow_trend");
                    return;
                }
                if n >= roller_from() {
                    trace!("roller");
                    rr::roller(bits);
                } else if n >= DENSE_MIN && mid_mode() & 4 != 0 {
                    // Dev only: the DLSD without its cluster check.
                    trace!("dlsd");
                    dd::dlsd_with(bits, buffer);
                } else if n >= DENSE_MIN {
                    // The DLSD, unless its own sorted sample shows tight
                    // clusters.
                    if dlsd_unless(bits, buffer, |sample: &[u64]| clustered(sample)) {
                        trace!("dlsd");
                    } else {
                        trace!("lsd_clustered");
                        ww::lsd(bits);
                    }
                } else {
                    trace!("dlsd");
                    dlsd_small(bits, buffer);
                }
            }

            /// Up to `LIGHT_MAX` keys on ARM: the stack DLSD (a buffer on the
            /// stack up to 4096 keys, 4 histogram lanes from 4096; cold
            /// against the heap one, Surface 4096 keys 30 cells of 62 faster,
            /// 2000 8, none slower; x86 level: Ryzen, Haswell 500 15 cells
            /// faster but 2000 21 slower). Else the heap DLSD.
            #[inline(always)]
            #[cfg_attr(not(target_arch = "aarch64"), allow(dead_code))]
            fn stack_dlsd(n: usize) -> bool {
                #[cfg(feature = "ab")]
                if super::AB_NO_STACK.load(std::sync::atomic::Ordering::Relaxed) {
                    return false;
                }
                cfg!(target_arch = "aarch64") && n <= LIGHT_MAX
            }

            /// The DLSD below `DENSE_MIN` keys (see `stack_dlsd`).
            #[inline(always)]
            fn dlsd_small(bits: &mut [u64], buffer: &mut Vec<MaybeUninit<u64>>) {
                #[cfg(target_arch = "aarch64")]
                if stack_dlsd(bits.len()) {
                    crate::v2::engines::dlsd::$s::dlsd(bits);
                    return;
                }
                dd::dlsd_with(bits, buffer);
            }

            /// The DLSD unless its sorted sample is rejected (see
            /// `stack_dlsd`).
            #[inline(always)]
            fn dlsd_unless(
                bits: &mut [u64],
                buffer: &mut Vec<MaybeUninit<u64>>,
                reject: impl FnOnce(&[u64]) -> bool,
            ) -> bool {
                #[cfg(target_arch = "aarch64")]
                if stack_dlsd(bits.len()) {
                    return crate::v2::engines::dlsd::$s::dlsd_unless(bits, reject);
                }
                dd::dlsd_unless(bits, buffer, reject)
            }

            /// The radix path (copy of `decide::path`); the first matching
            /// rule wins.
            fn path(
                arr: &mut [$t],
                known: Unsorted,
                detect: &dyn Fn(&mut [$t], usize) -> bool,
                sort: &dyn Fn(&mut [$t]),
            ) {
                let n = arr.len();
                let p = known.ascending_prefix;
                chain! {
                    // A sorted prefix of at least half the array: the tail
                    // alone goes through the path, then one merge. A short
                    // tail: sorted (or reversed) as it is, else the engine.
                    "tail_first" if tail_first(n, p) => do {
                        let tail = &mut arr[p..];
                        if tail.len() >= TAIL_PATH_MIN {
                            path(tail, Unsorted::default(), detect, sort);
                        } else if presorted(tail).is_err() {
                            sort(tail);
                        }
                        merge_runs(arr, &mut vec![0, p, n]);
                    };
                }
                let simd_rule = merge::simd_rule_applies::<$t>(n);
                let random_runs = !simd_rule && starts_with_random_runs(arr, p);
                let (sorted, equal_pairs) = if random_runs {
                    (false, known.probes.map_or(0, |p| p.equal()))
                } else {
                    repair_nearly_sorted(arr, known)
                };
                if random_runs {
                    trace!("random_runs");
                }
                chain! {
                    "repaired" if sorted => do {};
                    _ => try detect(arr, equal_pairs);
                    "no_verge" if random_runs || can_skip_verge(arr) => do { sort(arr) };
                }
                // Verge: the unsorted chunks are recorded, sorted after the
                // merge rule.
                let base = arr.as_ptr() as usize;
                let chunks: std::cell::RefCell<Vec<(usize, usize)>> =
                    std::cell::RefCell::new(Vec::new());
                let mut separators =
                    verge_sort_preprocessing_fast::<_, false>(arr, 8, &|chunk: &mut [$t], _| {
                        let start = (chunk.as_ptr() as usize - base) / std::mem::size_of::<$t>();
                        chunks.borrow_mut().push((start, chunk.len()));
                    });
                let chunks = chunks.into_inner();
                // SIMD merges: merging beats the radix sort up to a few merge
                // levels.
                let segments = separators.len().saturating_sub(1);
                let levels = (usize::BITS - segments.saturating_sub(1).leading_zeros()) as usize;
                let simd_merge = simd_rule && levels <= merge::SIMD_LEVELS;
                let unpredictable = merges_unpredictable(arr, &separators, &chunks, levels);
                let sort_chunks = |arr: &mut [$t]| {
                    for &(start, len) in chunks.iter() {
                        sort(&mut arr[start..start + len]);
                    }
                };
                chain! {
                    "verge_whole" if unpredictable && !simd_merge => do { sort(arr) };
                    "verge_simd_merge" if unpredictable => do {
                        sort_chunks(arr);
                        merge::merge_runs_simd(arr, &mut separators);
                    };
                    "verge_merge" => do {
                        sort_chunks(arr);
                        merge_runs(arr, &mut separators);
                    };
                }
            }

            /// Tails from this length go through the whole path (repair,
            /// detectors); shorter ones go to the engine.
            const TAIL_PATH_MIN: usize = 4096;

            /// A sorted prefix of `p` keys out of `n`: the tail-first path.
            fn tail_first(n: usize, p: usize) -> bool { p >= n / 2 && p < n }
        }
    };
}

/// Dev only (feature `ab`): the trend narrowing threshold of the next sorts
/// (`ab_set_trend_min`, 0: `TREND_MIN`).
#[cfg(feature = "ab")]
pub(crate) static AB_TREND_MIN: std::sync::atomic::AtomicUsize =
    std::sync::atomic::AtomicUsize::new(0);
/// Dev only (feature `ab`): the mid-size trial mode (`ab_set_mid`).
#[cfg(feature = "ab")]
pub(crate) static AB_MID: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
/// Dev only (feature `ab`): the size from which the engine step takes the
/// rollercoaster (`ab_set_roller_from`; 0: the library's).
#[cfg(feature = "ab")]
pub(crate) static AB_ROLLER_FROM: std::sync::atomic::AtomicUsize =
    std::sync::atomic::AtomicUsize::new(0);
/// Dev only (feature `ab`): the light chain instead of the separate small
/// sort (`ab_set_no_separate`).
#[cfg(feature = "ab")]
pub(crate) static AB_NO_SEPARATE: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);
/// Dev only (feature `ab`): the separate small sort's trial mode
/// (`ab_set_sep`).
#[cfg(feature = "ab")]
pub(crate) static AB_SEP: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
/// Dev only (feature `ab`): the heap DLSD on ARM too (`ab_set_no_stack`).
#[cfg(feature = "ab")]
pub(crate) static AB_NO_STACK: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);

chain64!(cu64, u64, id64, du64, su64, wu64, ru64, mu64);
chain64!(ci64, i64, flip64, di64, si64, wi64, ri64, mi64);
