//! The u64 / i64 decision chain (`chain64!`, instances `cu64` and `ci64`, and
//! `cf64` for the raw bits of f64 keys).
//!
//! 1. at most `NETWORK_MAX` keys: a sorting network; up to `MERGE_MAX`:
//!    blocks and a merge;
//! 2. already sorted, reversed or constant arrays (the constant test by
//!    blocks of XORs, then one scan; beyond half the largest cache a
//!    reversed array checked while it is reversed);
//! 3. the type's own steps (its profile's hook: f64's float steps; none for
//!    the integers), then up to `SMALL` keys `sort_unstable`;
//! 4. up to `SEPARATE_MAX` keys the separate small sort (`separate`), then
//!    up to `LIGHT_MAX` keys the light chain of the 32-bit keys (few4,
//!    range, a dominant value, few, dense on the spread sample, then the
//!    engine), unless the array shows a sorted half, plateaus or (x86)
//!    sorted runs;
//! 5. beyond: the radix path (`path`: a sorted half then its tail, merged,
//!    a descending tail merged without its reversal), with the detectors
//!    (`detect`, among them keys over many magnitudes sorted by magnitude)
//!    and the engine of each chunk (`sort_chunk`): the DLSD, the
//!    rollercoaster from `roller_from()` keys (x86: 2^18 and L2 / 12; ARM:
//!    the profile's threshold); from 2^22 keys whose span fits 32 bits, or
//!    from 4096 keys with a global trend under local noise, the keys
//!    narrowed in place and sorted by the u32 chain (`narrow64`).
//!
//! The module orders the steps; its detectors are in `detectors/chain64.rs` and its own
//! engines in `engines/chain64.rs` (macros invoked in the module, on its aliases).

macro_rules! chain64 {
    ($m:ident, $t:ty, $enc:ident, $d:ident, $s:ident, $w:ident, $r:ident, $sm:ident) => {
        chain64!(
            @chain $m, $t, $enc, $d, $s, $w, $r, $sm,
            crate::v2::pipelines::devour::profile64::int64
        );
    };
    // `$p`: the profile of the instance (`profile64`): the choices proper to
    // a key type (the integers' profile changes nothing; f64 on raw bits:
    // `ravenous::f64::profile`).
    (@chain $m:ident, $t:ty, $enc:ident, $d:ident, $s:ident, $w:ident, $r:ident, $sm:ident,
     $($p:ident)::+) => {
        // Lints that macro code hid and the included parts now show: casts that are
        // needed in the other instance of the macro (u32 / i32, u64 / i64), and index
        // loops kept as written in hot paths.
        #[allow(clippy::unnecessary_cast, clippy::needless_range_loop)]
        pub(crate) mod $m {
            use std::mem::MaybeUninit;

            #[allow(unused_imports)]
            use $($p)::+ as profile;

            use crate::v2::cache::{budget, Budget};
            use crate::v2::detectors::inspect::presorted::{
                presorted, presorted_by, probe_pairs, repair_nearly_sorted_clear, Unsorted,
            };
            use crate::v2::detectors::shape::clustered;
            use crate::v2::detectors::special::heavy::{dominant, heavy_sorted_by, HEAVY_MIN};
            use crate::v2::detectors::special::plateaus::plateaus;
            use crate::v2::detectors::special::{spread, DENSE_MIN, SAMPLE};
            use crate::v2::detectors::verge::verge_sort_preprocessing_fast;
            use crate::v2::engines::merge::{self, merge_runs};
            use crate::v2::engines::small::{merge_sort, network_sort, MERGE_MAX, NETWORK_MAX};
            use crate::v2::engines::{dlsd::$d as dd, lsd::$w as ww, magnitude, roller::$r as rr};
            use crate::v2::pipelines::devour::keys::*;
            use crate::v2::pipelines::devour::DevourSort;
            use crate::v2::pipelines::path::{
                can_skip_verge, merges_unpredictable, starts_with_random_runs,
            };

            // The macro's parameters under fixed names, for the included parts.
            #[allow(unused_imports, dead_code)]
            type Key = $t;
            #[allow(unused_imports, dead_code)]
            #[cfg(any(feature = "ab", target_arch = "aarch64"))]
            use crate::v2::engines::dlsd::$s as s_eng;
            #[allow(unused_imports, dead_code)] use crate::v2::engines::dlsd::$sm as sm_eng;
            #[allow(unused_imports, dead_code)]
            use crate::v2::pipelines::devour::keys::$enc as enc64;

            /// Up to this size: `sort_unstable` (measured where it crosses the
            /// radix path).
            const SMALL: usize = 150;

            /// Keys per block of the constant-array XOR scan (blocks of 256,
            /// and 128 then 2048, measured the same).
            const CONSTANT_BLOCK: usize = 1024;

            /// The light chain up to this size.
            pub(crate) const LIGHT_MAX: usize = 8192;

            /// The separate small sort up to this size (ARM: the light chain
            /// better at 3000 keys on the Surface, 40 cells of 62 won
            /// against 36).
            pub(crate) const SEPARATE_MAX: usize =
                if cfg!(target_arch = "aarch64") { 2048 } else { 3000 };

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
            pub(crate) fn roller_from() -> usize {
                if cfg!(target_arch = "aarch64") {
                    return profile::roller_from_arm();
                }
                roller_min().max(ROLLER_KEYS_MIN)
            }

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

            // The range, dense and few detectors of this type, in module
            // `detectors`.
            int_detectors!(detectors, $t, u64, $enc, $enc, super::roller_min);

            // The parts of the chain, one file per idea.
            include!("entry.rs");
            include!("separate.rs");
            include!("light.rs");
            include!("path.rs");

            // The detectors of the chain (`detectors/chain64.rs`).
            chain64_detectors!();

            // The engines of the chain (`engines/chain64.rs`).
            chain64_engines!();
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

/// The separate small sort's prefix refusal (6 digits and more sent to
/// `sort_unstable`, bit 2097152 of its mode on x86) stops at
/// `PREFIX_REFUSAL_X86_MAX` keys, except on small-L2 cores (Intel Haswell to
/// Comet Lake, `cache::small_l2`), which refuse in the whole band as ARM.
/// Cold, 2 or 3 rounds, u64 / i64, refused against the engine from 1500 to
/// 3000 keys: Ryzen 9 3950X Clusters 1.12-1.43, Bimodal 1.03-1.31 slower
/// when refused; Core Ultra 9 185H Clusters / Bimodal 1.06-1.22 slower;
/// i5-4690K Exponential 0.82-0.90, Bimodal 0.89-0.93 faster (Clusters
/// 2000-3000 1.05).
pub(crate) fn prefix_refusal_capped(n: usize) -> bool {
    n > PREFIX_REFUSAL_X86_MAX && !crate::v2::cache::small_l2()
}

/// log2(n) <= 10: up to there the standard sort's comparisons per key stay
/// under the radix passes of a 6-digit prefix; measured as the cross-over
/// on the Ryzen 9 3950X and the Core Ultra 9 185H (at 1000 keys Clusters and
/// Exponential pull opposite ways, 0.87-0.95 against 1.09-1.19).
const PREFIX_REFUSAL_X86_MAX: usize = 1024;

chain64!(cu64, u64, id64, du64, su64, wu64, ru64, mu64);
chain64!(ci64, i64, flip64, di64, si64, wi64, ri64, mi64);
// The raw bits of f64 keys as i64 (`ravenous::f64`): the i64 chain with the
// float digit width in its rollercoaster (`roller::rf64`) and the float
// profile.
chain64!(
    @chain cf64, i64, flip64, di64, si64, wi64, rf64, mi64,
    crate::v2::pipelines::ravenous::f64::profile
);
