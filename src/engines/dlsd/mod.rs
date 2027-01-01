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
#[macro_use]
mod sort_small64;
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
pub(crate) const WHOLE_KEY_MIN: usize = crate::engines::lsd::WIDE_MIN;
/// The bits of each of the two digits that sort `n` random keys in the least time, `log_n` the bits
/// of `n`: six bits more than it takes to count the keys, in all. Narrower, the keys left to the
/// finish cost more than wider tables do. Random `u64`, a bare sort of two digits (Snapdragon X /
/// Core Ultra 185H, ns a key): 5000 keys, 8 bits 2.40 / 3.08, 9 bits 2.11 / 2.85; 10 000, 9 bits
/// 2.21 / 2.98, 10 bits 2.07 / 2.99; 50 000, 10 bits 2.51 / 3.42, 11 bits 2.50 / 3.20. In the sort,
/// 3000 keys of 62 shapes: 51 faster, none slower (Snapdragon X). With a small L2, which the keys,
/// their buffer and 1024 write streams overflow, no wider than 8 bits past 4096 keys: the sample
/// decides alone (i5-4690K, 10 000 keys: 10 bits 1.09 of the time of 9).
pub(crate) fn filled_digit(log_n: u32) -> u32 {
    match crate::cache::small_l2() && log_n > 12 {
        true => 8,
        false => ((log_n + 6) / 2).clamp(8, 11),
    }
}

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
/// `TOP_DIGIT_KEYS` keys.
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
/// From `GAPPED_MIN` keys, 64-bit integer keys whose varying bits hold a constant run of `GAP_BITS`
/// bits or more take digits placed on the varying bits (`sort_gapped`). Cold, bit fields and
/// Snowflake identifiers of 2048 (x86: 4096) to 262 144 keys: 0.39-0.96 of the plain prefix's time
/// on a Snapdragon X, a Ryzen 9 3950X, an i5-4690K and a Core Ultra 185H. On x86 they gain from 2048
/// keys too, but the bits that vary may leave many keys together: records sorted by rounded floats
/// took twice the time from 2048 to 4096 (Ryzen 9 3950X).
const GAPPED_MIN: usize = if cfg!(target_arch = "aarch64") { 1 << 11 } else { 1 << 12 };
/// Shortest constant run inside the varying bits that `sort_gapped` skips:
/// half a byte digit, a size of the digits, not of an input. A skipped run
/// shortens the digits by its length; from half a digit on it saves at
/// least half a digit's pass over every key (shorter runs were not measured
/// as a threshold of their own). A whole digit (8) is too
/// coarse: it left 5-bit runs to the plain prefix (ids of a millisecond, a
/// machine and a counter: 2048-10k 0.44-0.70 with 4 on the Surface).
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

/// Floats (the encoded-key DLSDs, tests and dev measures only): the bucket
/// starts are checked for cache aliasing from L2 x 4 / 3 bytes of keys
/// (below, keys and buffer mostly stay in L2, where staging costs more than
/// it saves). The L2 read through the integers' budget: no float chain
/// takes this engine any more.
#[cfg(any(test, feature = "ab"))]
fn alias_min_bytes() -> usize { crate::cache::budget(crate::cache::Budget::AliasInt) / 3 * 4 }

/// Integers: from L2 / 32 bytes (integer sequences give regular bucket sizes
/// whose aliased streams cost even inside L2).
fn alias_min_bytes_int() -> usize { crate::cache::budget(crate::cache::Budget::AliasInt) / 32 }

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
            crate::pipelines::devour::wide128::narrow_keys(keys, min, range, enc, dec);
        } else {
            crate::pipelines::devour::wide128::narrow_keys(keys, min, range, |k| k, dec);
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
            const WB: usize = crate::engines::STAGING_LINE / std::mem::size_of::<$uint>();

            dlsd_sort!($uint, $alias_min $(; twin $twin)? $(; tf $tf)?);
            dlsd_prefix!($uint);
            dlsd_kernels!($uint);
        }
    };
}

// The float encoded-key DLSDs: tests (and, f32, dev measures) only (f32 and
// f64 sort their raw bits through the i32 / i64 engines).
#[cfg(test)]
dlsd_width!(u64, w64, d64, alias_min_bytes);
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
/// (the u64 / i64 chain on ARM).
#[cfg(any(feature = "ab", target_arch = "aarch64"))]
macro_rules! dlsd_width_stack {
    ($uint:ty, $w:ident, $m:ident, $alias_min:path, $smin:expr) => {
        pub(crate) mod $m {
            use super::super::lsd::$w as w;
            use super::*;

            /// Smallest sample for the prefix length (shadows the engine's).
            const SAMPLE_MIN: usize = $smin;

            /// Keys per staging slot (`STAGING_LINE`).
            const WB: usize = crate::engines::STAGING_LINE / std::mem::size_of::<$uint>();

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
            const WB: usize = crate::engines::STAGING_LINE / std::mem::size_of::<$uint>();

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

// On ARM the u64 / i64 chain's engine up to its light chain's size (A/B
// engine `dlsds`).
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
            const WB: usize = crate::engines::STAGING_LINE / std::mem::size_of::<$uint>();

            dlsd_sort_stack32!($uint, $alias_min $(; twin $twin)? $(; tf $tf)?);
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

/// x86-64 generic builds: whether the BMI2 twins run: the CPU has BMI2 and is an Intel core (read
/// once). Its shifts by a register (`shrx`) cost 1 uop where `shr r, cl` costs 3 on Intel cores,
/// and the DLSD's digits are shifted by run-time amounts. On an i5-4690K, those shifts were 18-27
/// % of the hot loops' samples, and the 64-bit twins won 26-37 of 61-62 shapes per size from 5k to
/// 1M keys in two code placements, none lost; 32-bit keys gain on a Core Ultra 185H too. AMD cores
/// (`shr r, cl` is 1 uop) keep the plain modules: the twin gains nothing there and only moves the
/// code.
#[cfg(all(target_arch = "x86_64", not(target_feature = "bmi2")))]
#[inline(always)]
pub(crate) fn bmi2() -> bool {
    static TWIN: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *TWIN.get_or_init(|| x86_detected!("bmi2") && crate::engines::vendor::intel())
}
