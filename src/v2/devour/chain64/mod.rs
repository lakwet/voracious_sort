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
        // Lints that macro code hid and the included parts now show: casts that are
        // needed in the other instance of the macro (u32 / i32, u64 / i64), and index
        // loops kept as written in hot paths.
        #[allow(clippy::unnecessary_cast, clippy::needless_range_loop)]
        pub(crate) mod $m {
            use std::mem::MaybeUninit;

            use crate::v2::cache::{budget, Budget};
            use crate::v2::decide::path::{
                can_skip_verge, merges_unpredictable, starts_with_random_runs,
            };
            use crate::v2::decide::shape::clustered;
            use crate::v2::detectors::inspect::presorted::{
                presorted, presorted_by, probe_pairs, repair_nearly_sorted, Unsorted,
            };
            use crate::v2::detectors::special::heavy::{
                dominant, heavy_sorted_by, may_be_heavy, HEAVY_MIN,
            };
            use crate::v2::detectors::special::plateaus::plateaus;
            use crate::v2::detectors::special::{spread, DENSE_MIN, SAMPLE};
            use crate::v2::devour::keys::*;
            use crate::v2::devour::DevourSort;
            use crate::v2::engines::small::{merge_sort, network_sort, MERGE_MAX, NETWORK_MAX};
            use crate::v2::engines::{dlsd::$d as dd, lsd::$w as ww, roller::$r as rr};
            use crate::v2::runs::merge::{self, merge_runs};
            use crate::v2::runs::verge::verge_sort_preprocessing_fast;

            // The macro's parameters under fixed names, for the included parts.
            #[allow(unused_imports, dead_code)]
            type Key = $t;
            #[allow(unused_imports, dead_code)] use crate::v2::devour::keys::$enc as enc64;
            #[allow(unused_imports, dead_code)]
            #[cfg(any(feature = "ab", target_arch = "aarch64"))]
            use crate::v2::engines::dlsd::$s as s_eng;
            #[allow(unused_imports, dead_code)] use crate::v2::engines::dlsd::$sm as sm_eng;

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

            /// The rollercoaster from this size (L2 / 12: where it equals the
            /// DLSD on ARM; on x86 the DLSD stays faster up to `ROLLER_KEYS_MIN`
            /// keys: Haswell 100k 1.4x, Ryzen cold 50k-100k 43 cells faster of
            /// 62).
            fn roller_min() -> usize { budget(Budget::Roller64) / 12 }

            /// Where the engine step takes the rollercoaster.
            fn roller_from() -> usize {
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

            // The parts of the chain, one file per idea.
            include!("entry.rs");
            include!("separate.rs");
            include!("light.rs");
            include!("few.rs");
            include!("path.rs");
        }
    };
}

/// Dev only (feature `ab`): the mid-size trial mode (`ab_set_mid`).
#[cfg(feature = "ab")]
pub(crate) static AB_MID: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
/// Dev only (feature `ab`): the separate small sort's trial mode
/// (`ab_set_sep`).
#[cfg(feature = "ab")]
pub(crate) static AB_SEP: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

chain64!(cu64, u64, id64, du64, su64, wu64, ru64, mu64);
chain64!(ci64, i64, flip64, di64, si64, wi64, ri64, mi64);
