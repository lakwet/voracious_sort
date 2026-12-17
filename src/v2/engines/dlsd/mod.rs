//! Diverting LSD (DLSD), for arrays in the cache (or the leaves of the
//! rollercoaster): a stable LSD sorts only the top bits of `key - min`
//! (about log2(n) + a few bits, enough to tell most keys apart, see
//! `prefix.rs`); one sequential pass then finishes the groups sharing that
//! prefix (insertion sort, or the DLSD again on large groups) and decodes the
//! keys. When the prefix holds every varying bit, the LSD is exact and the
//! decoding is fused into its last pass. Same engineering as the fused LSD.
//!
//! One module per key width and codec (`d64`, `du32`, `di128`...), made by
//! `dlsd_width!` from `sort.rs`, `prefix.rs` and `kernels.rs`.

#[macro_use]
mod kernels;
#[macro_use]
mod sort_stack;
#[macro_use]
mod sort_stack32;
#[cfg(feature = "ab")]
#[macro_use]
mod sort_stack32x64;
#[macro_use]
mod sort_small64;
#[cfg(feature = "ab")]
#[macro_use]
mod sort_packed_ab;
#[macro_use]
mod prefix;
#[macro_use]
mod sort;

use std::mem::MaybeUninit;

/// Up to this size: `sort_unstable` on the encoded keys.
pub(crate) const SMALL: usize = 64;
/// Up to this size on 128-bit keys: `sort_unstable`.
const SMALL_128: usize = 256;
/// Widest digit (4096 buckets: their write streams still fit in L1/L2).
pub(crate) const MAX_DIGIT_BITS: u32 = 12;
/// From this size the layout may sort the whole key in digits wider than
/// the prefix's (capped at log2(n) - 4 bits) when that takes no more passes:
/// 4 keys per bucket of 2^11, the fused LSD's bound for 11-bit digits. Tight
/// clusters and composite keys need a prefix as long as the key: 4 passes of
/// 10 bits at 10 000 keys instead of 3 of 11. u32 / i32 10k-20k: Clusters
/// 0.80 of the time (Snapdragon X), Composite 0.88-0.90 (Ryzen); from every
/// size, 2 000 keys lost up to 1.3x (2 048 buckets for 2 000 keys).
pub(crate) const WHOLE_KEY_MIN: usize = crate::v2::engines::lsd::WIDE_MIN;
/// Widest digit of the whole-key layout: the fused LSD's (2048 buckets).
/// With `MAX_DIGIT_BITS` (12) the 64-bit leaves of 1M-2M keys took 5 passes
/// of 12 bits instead of 6 of 11 (Clusters, Composite 1.07-1.17x slower on
/// the Ryzen and the Snapdragon X).
pub(crate) const WHOLE_KEY_DIGIT: u32 = 11;
/// Min / max of 64-bit keys `^ flip` compiled for AVX2: its 64-bit compares
/// vectorise them; the generic (SSE2) build has none, so its min / max is a
/// chain of conditional moves, each waiting on the previous key (aarch64
/// vectorises the plain loop: the AVX2 path only). Ryzen, the DLSD's random
/// keys 200-100k: 0.89-0.96 (30-40 cells of 62 faster per size, none slower
/// beyond the noise), 1M cold 0.96-0.98; Haswell 0.97-1.0.
#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx2")]
unsafe fn min_max_avx2(keys: &[u64], flip: u64) -> (u64, u64) {
    let mut lo = [u64::MAX; 4];
    let mut hi = [0u64; 4];
    let (quads, rest) = keys.as_chunks::<4>();
    for b in quads {
        for j in 0..4 {
            let e = b[j] ^ flip;
            lo[j] = lo[j].min(e);
            hi[j] = hi[j].max(e);
        }
    }
    for &k in rest {
        let e = k ^ flip;
        lo[0] = lo[0].min(e);
        hi[0] = hi[0].max(e);
    }
    (lo.iter().copied().min().unwrap(), hi.iter().copied().max().unwrap())
}

/// `min_max_avx2` when the CPU has AVX2 (x86-64), else `None`.
#[inline]
pub(crate) fn min_max_u64_simd(keys: &[u64], flip: u64) -> Option<(u64, u64)> {
    #[cfg(target_arch = "x86_64")]
    if x86_detected!("avx2") {
        // SAFETY: AVX2 detected.
        return Some(unsafe { min_max_avx2(keys, flip) });
    }
    let _ = (keys, flip);
    None
}
/// 64-bit keys: from this size, two digits under 8 bits become two bytes
/// (`sort_prefix_bytes`).
const BYTES_MIN: usize = 1000;
/// 64-bit keys: a prefix beyond this many bits when the sample missed an
/// outlier (its span 12 bits short of the range) becomes one top digit, the
/// groups then sorted on their own range (`prefix_from_sample`); up to
/// `TOP_DIGIT_KEYS` keys (the rollercoaster's leaves lost 14 cells at 100M).
const TOP_DIGIT_BITS: u32 = 32;
const TOP_DIGIT_KEYS: usize = 8192;
// The last prefix was forced to one top digit (`passes_and_finish` then
// skips the insertion attempt). It may stay set after a sort (the gapped
// sort does not read it): harmless, every prefix clears it before deciding
// (`prefix_from_sample`), so a sort never sees the value another one left.
// Kept as a flag: a returned value would change the signatures around the
// engine's hot loops for no gain.
thread_local! {
    pub(crate) static FORCED_TOP: std::cell::Cell<bool> =
        const { std::cell::Cell::new(false) };
}
// Dev only (feature `ab`; trial 67108864 of the finish switch): the next
// top-level DLSD takes a prefix of exactly log2(n) + 3 bits (the groups it
// leaves sorted on their own ranges); cleared by that prefix.
#[cfg(feature = "ab")]
thread_local! {
    pub(crate) static DENSE_PREFIX: std::cell::Cell<bool> =
        const { std::cell::Cell::new(false) };
}
/// From `GAPPED_MIN` keys, 64-bit integer keys whose varying bits hold a
/// constant run of `GAP_BITS` bits or more take digits placed on the
/// varying bits (`sort_gapped`). Cold, Fields 64 against the plain prefix:
/// Surface 2000-100k 0.39-0.84 (500 1.13, 1000 level), Ryzen 4096-100k
/// 0.53-0.87 (500-1000 1.09-1.19, 2000 level), Haswell 8192-100k 0.69-0.96
/// (500-4096 1.08-1.29). No upper bound since its digits are placed by the
/// rules of `gapped_digits` (Snowflake 150 000-262 144 0.65-0.70 of the
/// plain prefix on the Surface, which the fixed `GAPPED_MAX` of 131 072
/// left to it).
const GAPPED_MIN: usize = if cfg!(target_arch = "aarch64") { 1 << 11 } else { 1 << 12 };
/// Shortest constant run inside the varying bits that `sort_gapped` skips:
/// half a byte digit (8 left the 5-bit run of Snowflake ids, ms << 22 |
/// machine << 12 | counter, to the plain prefix: 2048-10k 0.44-0.70 with 4
/// on the Surface).
const GAP_BITS: u32 = 4;
/// Sample for the prefix length: n / `SAMPLE_DIV` keys, at least
/// `SAMPLE_MIN` (a sample proportional to n keeps seeing pairs of keys of
/// the same tight cluster however many clusters there are).
const SAMPLE_DIV: usize = 256;
const SAMPLE_MIN: usize = 16;
/// Histogram counters kept on the stack (16 KiB); more go to the heap.
const STACK_COUNTERS: usize = 4096;
/// Sample keys kept on the stack.
const STACK_SAMPLE: usize = 256;
/// Moves per key allowed to the finishing insertion sort before the groups
/// of equal prefix are finished one by one.
const INSERTION_BUDGET: usize = 2;
/// Groups of equal prefix up to this size are finished by insertion sort.
const GROUP_INSERTION: usize = 16;

/// Dev only (feature `ab`): the finish trial's mode (0 in the library).
#[inline(always)]
fn finish_trial() -> u32 {
    #[cfg(feature = "ab")]
    {
        crate::v2::pipelines::devour::AB_FINISH.load(std::sync::atomic::Ordering::Relaxed)
    }
    #[cfg(not(feature = "ab"))]
    {
        0
    }
}

/// Floats: the bucket starts are checked for cache aliasing from L2 x 4 / 3
/// bytes of keys (below, keys and buffer mostly stay in L2, where staging
/// costs more than it saves).
fn alias_min_bytes() -> usize {
    crate::v2::cache::budget(crate::v2::cache::Budget::AliasFloat) / 3 * 4
}

/// Integers: from L2 / 32 bytes (integer sequences give regular bucket sizes
/// whose aliased streams cost even inside L2).
fn alias_min_bytes_int() -> usize {
    crate::v2::cache::budget(crate::v2::cache::Budget::AliasInt) / 32
}

/// Keys narrowed to 64 or 32 bits when their range fits (128-bit keys only).
pub(crate) trait WideNarrow: Copy {
    /// `keys` encoded (raw bits if `raw`), `min` and `range` of the encoded
    /// keys. Returns whether the keys were sorted (and decoded).
    fn narrow(
        keys: &mut [Self],
        min: Self,
        range: Self,
        raw: bool,
        enc: fn(Self) -> Self,
        dec: fn(Self) -> Self,
    ) -> bool;
}

impl WideNarrow for u32 {
    #[inline(always)]
    fn narrow(
        _: &mut [Self],
        _: Self,
        _: Self,
        _: bool,
        _: fn(Self) -> Self,
        _: fn(Self) -> Self,
    ) -> bool {
        false
    }
}

impl WideNarrow for u64 {
    #[inline(always)]
    fn narrow(
        _: &mut [Self],
        _: Self,
        _: Self,
        _: bool,
        _: fn(Self) -> Self,
        _: fn(Self) -> Self,
    ) -> bool {
        false
    }
}

impl WideNarrow for u128 {
    #[inline]
    fn narrow(
        keys: &mut [Self],
        min: Self,
        range: Self,
        raw: bool,
        enc: fn(Self) -> Self,
        dec: fn(Self) -> Self,
    ) -> bool {
        if range > u64::MAX as u128 {
            return false;
        }
        if raw {
            crate::v2::pipelines::devour::wide128::narrow_keys(keys, min, range, enc, dec);
        } else {
            crate::v2::pipelines::devour::wide128::narrow_keys(keys, min, range, |k| k, dec);
        }
        true
    }
}

macro_rules! dlsd_width {
    (
        $uint:ty, $w:ident, $m:ident, $alias_min:path
        $(; twin $twin:ident)? $(; tf $tf:literal)?
    ) => {
        pub(crate) mod $m {
            use super::super::lsd::$w as w;
            use super::*;

            /// Keys per staging slot (`STAGING_LINE`).
            const WB: usize = crate::v2::engines::STAGING_LINE / std::mem::size_of::<$uint>();

            dlsd_sort!($uint, $alias_min $(; twin $twin)? $(; tf $tf)?);
            dlsd_prefix!($uint);
            dlsd_kernels!($uint);
        }
    };
}

dlsd_width!(u64, w64, d64, alias_min_bytes);
// The f32 encoded-key DLSD: tests and dev measures only (f32 sorts its raw bits
// through the i32 engines).
#[cfg(any(test, feature = "ab"))]
dlsd_width!(u32, w32, d32, alias_min_bytes);
dlsd_width!(u64, wu64, du64, alias_min_bytes_int; twin du64_bmi2);
dlsd_width!(u32, wu32, du32, alias_min_bytes_int);
dlsd_width!(u64, wi64, di64, alias_min_bytes_int; twin di64_bmi2);
// x86-64 builds without BMI2 (generic builds): the 64-bit DLSD compiled
// with BMI2, taken when the CPU has it (`bmi2`).
#[cfg(all(target_arch = "x86_64", not(target_feature = "bmi2")))]
dlsd_width!(u64, wu64, du64_bmi2, alias_min_bytes_int; tf "bmi2");
#[cfg(all(target_arch = "x86_64", not(target_feature = "bmi2")))]
dlsd_width!(u64, wi64, di64_bmi2, alias_min_bytes_int; tf "bmi2");
dlsd_width!(u32, wi32, di32, alias_min_bytes_int);
dlsd_width!(u128, wu128, du128, alias_min_bytes_int);
dlsd_width!(u128, wi128, di128, alias_min_bytes_int);

#[cfg(test)] mod tests;

/// The DLSD with its scratch on the stack (`sort_stack.rs`): `su64`, `si64`
/// (the u64 / i64 chain on ARM), `su32`, `si32` (dev only).
#[cfg(any(feature = "ab", target_arch = "aarch64"))]
macro_rules! dlsd_width_stack {
    ($uint:ty, $w:ident, $m:ident, $alias_min:path, $smin:expr) => {
        pub(crate) mod $m {
            use super::super::lsd::$w as w;
            use super::*;

            /// Smallest sample for the prefix length (shadows the engine's).
            const SAMPLE_MIN: usize = $smin;

            /// Keys per staging slot (`STAGING_LINE`).
            const WB: usize = crate::v2::engines::STAGING_LINE / std::mem::size_of::<$uint>();

            dlsd_sort_stack!($uint, $alias_min);
            dlsd_prefix!($uint);
            dlsd_kernels!($uint);
        }
    };
}

/// The engine of the separate small sort of 64-bit keys (`sort_small64.rs`).
macro_rules! dlsd_width_small {
    (
        $uint:ty, $w:ident, $m:ident, $alias_min:path, $smin:expr
        $(; twin $twin:ident)? $(; tf $tf:literal)?
    ) => {
        pub(crate) mod $m {
            use super::super::lsd::$w as w;
            use super::*;

            /// Smallest sample for the prefix length (shadows the engine's).
            const SAMPLE_MIN: usize = $smin;

            /// Keys per staging slot (`STAGING_LINE`).
            const WB: usize = crate::v2::engines::STAGING_LINE / std::mem::size_of::<$uint>();

            dlsd_sort_small!($uint, $alias_min $(; twin $twin)? $(; tf $tf)?);
            dlsd_prefix!($uint);
            dlsd_kernels!($uint);
        }
    };
}

dlsd_width_small!(u64, wu64, mu64, alias_min_bytes_int, 16; twin mu64_bmi2);
dlsd_width_small!(u64, wi64, mi64, alias_min_bytes_int, 16; twin mi64_bmi2);
// x86-64 builds without BMI2: the small engine compiled with BMI2, taken
// when the CPU has it (`bmi2`), as the 64-bit DLSD's.
#[cfg(all(target_arch = "x86_64", not(target_feature = "bmi2")))]
dlsd_width_small!(u64, wu64, mu64_bmi2, alias_min_bytes_int, 16; tf "bmi2");
#[cfg(all(target_arch = "x86_64", not(target_feature = "bmi2")))]
dlsd_width_small!(u64, wi64, mi64_bmi2, alias_min_bytes_int, 16; tf "bmi2");

// The 2.1.2 stack DLSD (oracle of the A/B runs; the chain runs `s32u`).
#[cfg(feature = "ab")]
dlsd_width_stack!(u32, wu32, su32, alias_min_bytes_int, 16);
#[cfg(feature = "ab")]
dlsd_width_stack!(u32, wi32, si32, alias_min_bytes_int, 16);
// The same for 64-bit keys: on ARM the u64 / i64 chain's engine up to its
// light chain's size (A/B engine `dlsds`).
#[cfg(any(feature = "ab", target_arch = "aarch64"))]
dlsd_width_stack!(u64, wu64, su64, alias_min_bytes_int, 16);
#[cfg(any(feature = "ab", target_arch = "aarch64"))]
dlsd_width_stack!(u64, wi64, si64, alias_min_bytes_int, 16);

/// The stack DLSD of the u32 / i32 chain (`sort_stack32.rs`).
macro_rules! dlsd_width_stack32 {
    (
        $uint:ty, $w:ident, $m:ident, $alias_min:path, $smin:expr
        $(; twin $twin:ident)? $(; tf $tf:literal)?
    ) => {
        pub(crate) mod $m {
            use super::super::lsd::$w as w;
            use super::*;

            /// Smallest sample for the prefix length (shadows the engine's).
            const SAMPLE_MIN: usize = $smin;

            /// Keys per staging slot (`STAGING_LINE`).
            const WB: usize = crate::v2::engines::STAGING_LINE / std::mem::size_of::<$uint>();

            dlsd_sort_stack32!($uint, $alias_min $(; twin $twin)? $(; tf $tf)?);
            dlsd_prefix!($uint);
            dlsd_kernels!($uint);
        }
    };
}

/// Dev only (feature `ab`): the stack DLSD of the u32 / i32 chain made
/// generic for 64-bit keys (`sort_stack32x64.rs`).
#[cfg(feature = "ab")]
macro_rules! dlsd_width_stack32x64 {
    (
        $uint:ty, $w:ident, $m:ident, $alias_min:path, $smin:expr,
        $pack:ident, $plain:ident, $rules:expr, $dev:expr
    ) => {
        pub(crate) mod $m {
            use super::super::lsd::$w as w;
            use super::*;

            /// Smallest sample for the prefix length (shadows the engine's).
            const SAMPLE_MIN: usize = $smin;

            /// Keys per staging slot (`STAGING_LINE`).
            const WB: usize = crate::v2::engines::STAGING_LINE / std::mem::size_of::<$uint>();

            dlsd_sort_stack32x64!($uint, $alias_min, $pack, $plain, $rules, $dev);
            dlsd_prefix!($uint);
            dlsd_kernels!($uint);
        }
    };
}

dlsd_width_stack32!(u32, wu32, s32u, alias_min_bytes_int, 16; twin s32u_bmi2);
dlsd_width_stack32!(u32, wi32, s32i, alias_min_bytes_int, 16; twin s32i_bmi2);
// x86-64 builds without BMI2 (generic builds): the same engines compiled
// with BMI2, taken when the CPU has it (`bmi2`).
#[cfg(all(target_arch = "x86_64", not(target_feature = "bmi2")))]
dlsd_width_stack32!(u32, wu32, s32u_bmi2, alias_min_bytes_int, 16; tf "bmi2");
#[cfg(all(target_arch = "x86_64", not(target_feature = "bmi2")))]
dlsd_width_stack32!(u32, wi32, s32i_bmi2, alias_min_bytes_int, 16; tf "bmi2");

/// x86-64 generic builds: whether the BMI2 twins run: the CPU has BMI2 and
/// is an Intel core (read once). Its shifts by a register (`shrx`) cost 1
/// uop where `shr r, cl` costs 3 on Intel cores, and the DLSD's digits are
/// shifted by run-time amounts
/// (i5-4690K, generic build: 18-27 % of the DLSD's and LSD's hot-loop
/// samples on them). With the twin, lost cells against blazing at 1k keys:
/// i5-4690K f32 27 -> 16, u32 36 -> 20, i32 39 -> 26 (10k u32 12 -> 4);
/// Core Ultra 185H u32 25 -> 15, i32 25 -> 18, f32 16 -> 13; Ryzen 9 3950X
/// (AMD: `shr r, cl` is 1 uop) neutral. The 64-bit DLSD's twins (`du64_bmi2`,
/// `di64_bmi2`): i5-4690K i64 / u64, two code placements, won 26-37 of 61-62
/// shapes per size from 5k to 1M keys, none lost; without them, the hot
/// loops came from the legacy decoder in three placements out of four (10 G
/// uops against 0.9 G with the twin, i64 10k), the 2.1.9 loss on that CPU.
/// AMD cores (Zen: `shr r, cl` is 1 uop) keep the plain modules: there the
/// twin gains nothing and only moves the code (Ryzen 9 3950X, 500 / 1k
/// 64-bit keys: 9-14 shapes lost by 3-23 % in each code placement; u32
/// Timestamps 1M, 4 % since the 32-bit LSD's twin).
#[cfg(all(target_arch = "x86_64", not(target_feature = "bmi2")))]
#[inline(always)]
pub(crate) fn bmi2() -> bool {
    static TWIN: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *TWIN.get_or_init(|| x86_detected!("bmi2") && crate::v2::engines::vendor::intel())
}
// Dev only (feature `ab`): the 32-bit chain's DLSD decisions on 64-bit keys
// (the packed LSD `p64`), to port them one by one.
#[cfg(feature = "ab")]
dlsd_width_stack32x64!(u64, wu64, s64u, alias_min_bytes_int, 16, p64, wu64, 15, true);
#[cfg(feature = "ab")]
dlsd_width_stack32x64!(u64, wi64, s64i, alias_min_bytes_int, 16, p64, wu64, 15, true);
// Dev only (feature `ab`): the 64-bit candidate for the chain, the packed
// bits only (`p64`), on the stack DLSD.
#[cfg(feature = "ab")]
dlsd_width_stack32x64!(u64, wu64, k64u, alias_min_bytes_int, 16, p64, wu64, 2, false);
#[cfg(feature = "ab")]
dlsd_width_stack32x64!(u64, wi64, k64i, alias_min_bytes_int, 16, p64, wu64, 2, false);

/// Dev only (feature `ab`): the 64-bit DLSD with the packed prefix trial.
#[cfg(feature = "ab")]
macro_rules! dlsd_width_packed {
    ($uint:ty, $w:ident, $m:ident, $alias_min:path) => {
        pub(crate) mod $m {
            use super::super::lsd::$w as w;
            use super::*;

            /// Keys per staging slot (`STAGING_LINE`).
            const WB: usize = crate::v2::engines::STAGING_LINE / std::mem::size_of::<$uint>();

            dlsd_sort_packed!($uint, $alias_min);
            dlsd_prefix!($uint);
            dlsd_kernels!($uint);
        }
    };
}

#[cfg(feature = "ab")]
dlsd_width_packed!(u64, wu64, du64x, alias_min_bytes_int);
#[cfg(feature = "ab")]
dlsd_width_packed!(u64, wi64, di64x, alias_min_bytes_int);
