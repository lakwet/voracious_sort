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
//!    and the engine of each chunk (`sort_chunk`): the DLSD, or from
//!    `pantagruel::FEW_FROM` keys pantagruel with little memory when the
//!    pages of a buffer are new and cost more than it (`cache::fresh`);
//!    pantagruel from `split_from()` keys (x86: 2^18, 2^17 on
//!    the Intel CPUs with a large L2, and L2 / 12; ARM:
//!    the profile's threshold); from 2^22 keys whose span fits 32 bits, or
//!    from 4096 keys with a global trend under local noise, the keys
//!    narrowed in place and sorted by the u32 chain (`narrow64`).
//!
//! The module orders the steps; its detectors are in `detectors/chain64.rs` and its own
//! engines in `engines/chain64.rs` (macros invoked in the module, on its aliases).

macro_rules! chain64 {
    ($m:ident, $t:ty, $enc:ident, $d:ident, $s:ident, $w:ident, $sm:ident) => {
        chain64!(
            @chain $m, $t, $enc, $d, $s, $w, $sm,
            crate::pipelines::devour::profile64::int64
        );
    };
    // `$p`: the profile of the instance (`profile64`): the choices proper to
    // a key type (the integers' profile changes nothing; f64 on raw bits:
    // `ravenous::f64::profile`).
    (@chain $m:ident, $t:ty, $enc:ident, $d:ident, $s:ident, $w:ident, $sm:ident,
     $($p:ident)::+) => {
        // Lints that macro code hid and the included parts now show: casts that are
        // needed in the other instance of the macro (u32 / i32, u64 / i64), and index
        // loops kept as written in hot paths.
        #[allow(clippy::unnecessary_cast, clippy::needless_range_loop)]
        pub(crate) mod $m {
            use std::mem::MaybeUninit;

            #[allow(unused_imports)]
            use $($p)::+ as profile;

            use crate::cache::{budget, Budget};
            use crate::detectors::inspect::presorted::{
                presorted, presorted_by, probe_pairs, repair_nearly_sorted_clear, Unsorted,
            };
            use crate::detectors::shape::{clustered, packed};
            use crate::detectors::special::heavy::{dominant, heavy_sorted_by, HEAVY_MIN};
            use crate::detectors::special::plateaus::plateaus;
            use crate::detectors::special::{spread, DENSE_MIN, SAMPLE};
            use crate::detectors::verge::verge_sort_preprocessing_fast;
            use crate::engines::merge::{self, merge_runs};
            use crate::engines::tiny::MERGED_MOST;
            use crate::engines::small::{merge_sort, network_sort, MERGE_MAX, NETWORK_MAX};
            use crate::engines::{dlsd::$d as dd, lsd::$w as ww, magnitude, pantagruel};
            use crate::pipelines::devour::keys::*;
            use crate::pipelines::devour::DevourSort;
            use crate::pipelines::path::{
                can_skip_verge, merges_unpredictable, starts_with_random_runs,
            };

            // The macro's parameters under fixed names, for the included parts.
            #[allow(unused_imports, dead_code)]
            type Key = $t;
            #[allow(unused_imports, dead_code)]
            #[cfg(any(feature = "ab", target_arch = "aarch64"))]
            use crate::engines::dlsd::$s as s_eng;
            #[allow(unused_imports, dead_code)] use crate::engines::dlsd::$sm as sm_eng;
            #[allow(unused_imports, dead_code)]
            use crate::pipelines::devour::keys::$enc as enc64;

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

            /// Pantagruel from this size (L2 / 12: where it equals the
            /// DLSD on ARM; on x86 the DLSD stays faster up to `SPLIT_KEYS_MIN`
            /// keys: Haswell 100k 1.4x, Ryzen cold 50k-100k 43 cells faster of
            /// 62).
            fn roller_min() -> usize { budget(Budget::Split64) / 12 }

            /// Where the engine step takes pantagruel.
            pub(crate) fn split_from() -> usize {
                if cfg!(target_arch = "aarch64") {
                    return profile::split_from_arm();
                }
                roller_min().max(if large_l2_intel() { 1 << 17 } else { SPLIT_KEYS_MIN })
            }

            /// Fewest keys for it (Ryzen cold: the DLSD faster than the engine of large
            /// arrays up to 200k keys, even at 262k, slower from 350k).
            const SPLIT_KEYS_MIN: usize = 1 << 18;

            /// The Intel CPUs with an L2 of 1 MiB at least: once the DLSD's two arrays are
            /// over it, its passes wait for a slower L3 than AMD's, and the split pays as soon
            /// as `roller_min` says (Core Ultra 185H, 200k and 250k keys, 227 cells each:
            /// 91 and 96 faster, 26 and 30 slower, `f64` the most; Ryzen 9 3950X: the other
            /// way round).
            fn large_l2_intel() -> bool {
                #[cfg(target_arch = "x86_64")]
                return crate::engines::vendor::intel() && crate::cache::l2_bytes() >= 1 << 20;
                #[cfg(not(target_arch = "x86_64"))]
                return false;
            }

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

/// The separate small sort's prefix refusal (6 digits and more sent to `sort_unstable`) stops, on
/// x86, at `PREFIX_REFUSAL_X86_MAX` keys, except on small-L2 cores (Intel Haswell to Comet Lake,
/// `cache::small_l2`), which refuse in the whole band as ARM. Cold, 1500 to 3000 keys, clusters
/// and bells: refusing is 1.03-1.43x slower on a Ryzen 9 3950X and a Core Ultra 9 185H, 0.82-0.93x
/// the time on an i5-4690K.
pub(crate) fn prefix_refusal_capped(n: usize) -> bool {
    n > PREFIX_REFUSAL_X86_MAX && !crate::cache::small_l2()
}

/// log2(n) <= 10: up to there the standard sort's comparisons per key stay
/// under the radix passes of a 6-digit prefix; measured as the cross-over
/// on the Ryzen 9 3950X and the Core Ultra 9 185H (at 1000 keys Clusters and
/// Exponential pull opposite ways, 0.87-0.95 against 1.09-1.19).
const PREFIX_REFUSAL_X86_MAX: usize = 1024;

chain64!(cu64, u64, id64, du64, su64, wu64, mu64);
chain64!(ci64, i64, flip64, di64, si64, wi64, mi64);
// The raw bits of f64 keys as i64 (`ravenous::f64`): the i64 chain with the float
// profile.
chain64!(
    @chain cf64, i64, flip64, di64, si64, wi64, mi64,
    crate::pipelines::ravenous::f64::profile
);
