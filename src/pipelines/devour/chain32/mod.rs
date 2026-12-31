//! The u32 / i32 decision chain (`chain32!`, instances `cu32` and `ci32`).
//!
//! 1. at most `NETWORK_MAX` keys: a sorting network; up to `MERGE_MAX`:
//!    blocks and a merge, except on AArch64;
//! 2. already sorted, reversed or constant arrays (one scan);
//! 3. up to `DIRECT_MAX` keys: comparison networks in SIMD registers
//!    (`simd32`), the range checked in the registers (a narrow one counted);
//! 4. up to `SMALL` keys: `sort_unstable` (no AVX2, or a long sorted head);
//! 5. up to `SHORT32_MAX` keys: `short32`, one inspection pass and few
//!    questions;
//! 6. up to `LIGHT_MAX` keys: the light chain (range and few on the spread
//!    sample, then the engine);
//! 7. beyond: the radix path (`path`), with the detectors (`detect`) and the
//!    engine of each chunk (`sort_chunk`): the vectorised quicksort where the CPU runs it
//!    (`engines::vquick`, x86 with AVX2), a radix sort elsewhere.
//!
//! Choices per architecture (`cfg!`): the direct networks up to 512 keys on
//! x86, up to 256 keys on ARM; the networks in `short32` and its short
//! radix sort on x86 only.
//!
//! The module orders the steps; its detectors are in `detectors/chain32.rs` and its own
//! engines in `engines/chain32.rs` (macros invoked in the module, on its aliases).

macro_rules! chain32 {
    ($name:ident, $t:ty, $c:ident, $ls:ident, $st:ident, $ro:ident) => {
        chain32!(@chain $name, $t, $c, $ls, $st, $ro, crate::pipelines::devour::profile32::int32);
    };
    // `$p`: the profile of the instance (`profile32`): the choices proper to
    // a key type, constants and small functions compiled in (the integers'
    // profile changes nothing; f32 on raw bits: `ravenous::f32::profile`).
    (@chain $name:ident, $t:ty, $c:ident, $ls:ident, $st:ident, $ro:ident, $($p:ident)::+) => {
        // Lints that macro code hid and the included parts now show: casts that are
        // needed in the other instance of the macro (u32 / i32, u64 / i64), and index
        // loops kept as written in hot paths.
        #[allow(clippy::unnecessary_cast, clippy::needless_range_loop)]
        pub(crate) mod $name {
            use crate::cache::{budget, Budget};
            use crate::pipelines::path::{
                can_skip_verge, merges_unpredictable, starts_with_random_runs,
            };
            use crate::detectors::shape::{globally_ordered, locally_ordered};
            use crate::detectors::inspect::presorted::{
                presorted, probe_pairs, repair_nearly_sorted_with, Unsorted,
            };
            use crate::detectors::special::heavy::{
                dominant, heavy_sorted_inline, HEAVY_MIN,
            };
            use crate::detectors::special::plateaus::plateaus;
            use crate::detectors::special::{spread, spread_at, DENSE_MIN};
            use crate::pipelines::devour::keys::*;
            use crate::engines::simd32 as simd;
            use crate::pipelines::devour::DevourSort;
            use crate::engines::counting::exact_count;
            use crate::engines::small::{merge_sort, network_sort, MERGE_MAX, NETWORK_MAX};
            use crate::engines::merge::{self, merge_runs};
            use crate::detectors::verge::verge_sort_preprocessing_runs;

            // The macro's parameters under fixed names, for the included parts.
            #[allow(unused_imports, dead_code)]
            type Key = $t;
            #[allow(unused_imports, dead_code)]
            use crate::pipelines::devour::keys::$c as codec;
            #[allow(unused_imports, dead_code)]
            use crate::engines::dlsd::$st as st_eng;
            #[allow(unused_imports, dead_code)]
            use crate::engines::lsd::$ls as ls_eng;
            #[allow(unused_imports, dead_code)]
            use crate::engines::roller::$ro as ro_eng;
            #[allow(unused_imports, dead_code)]
            use $($p)::+ as profile;

            /// Up to this size, when the direct networks do not apply:
            /// `sort_unstable`.
            const SMALL: usize = 96;

            /// The SIMD reverse-check of a descending-ended array from this
            /// size (500 keys: 0.79-1.14, not kept).
            const SIMD_DESC_MIN: usize = 1024;

            /// The direct SIMD networks up to this many keys: x86 512 (the
            /// networks' limit); ARM 256 (Surface, 129-256 keys: 27-34 cells won
            /// against the best rival, 4-22 through `short32`; from 300 the
            /// radix path wins).
            const DIRECT_MAX: usize =
                if cfg!(target_arch = "aarch64") { 256 } else { simd::SIMD_MAX };

            /// The merge sort of small blocks up to `MERGE_MAX` keys, before the order steps.
            /// Not on ARM, where the networks on the registers' columns are faster from
            /// `NETWORK_MAX` keys on (Surface, 40 to 64 keys: 0.53-0.76 of the time).
            const MERGED_FIRST: bool = cfg!(not(target_arch = "aarch64"));

            /// `short32` up to this many keys (Surface and Ryzen: it wins
            /// 150-500 keys, the light chain from 700: 25-35 cells).
            const SHORT32_MAX: usize = 600;

            /// The light chain up to this many keys.
            pub(crate) const LIGHT_MAX: usize = 8192;

            /// Up to this many keys `short32` ends with the short radix sort on
            /// x86 (it beats the DLSD on 22-28 cells at 170-300 keys, loses
            /// 26-30 from 500).
            pub(crate) const SHORT_MAX: usize = 400;

            /// Below this many keys a chunk goes to the DLSD. Between two measures of the
            /// DLSD against the engines of then, on a Ryzen 9 3950X (the Snapdragon X alike):
            /// ahead on 13 to 28 cells from 300 to 500 000 keys (behind on 4 to 9), behind
            /// at a million (uniform keys 5.0 ns each against 4.0). Any limit from 200 000 to
            /// 500 000 keys fits these; this one is the power of two there (1 MiB of keys).
            const DLSD_MAX: usize = 262_144;

            /// Up to this many keys a chunk's DLSD is that of the small arrays (`small_dlsd`):
            /// the same engine, after the type's own one if it has one. `TWO_DIGITS` starts
            /// over it.
            const SMALL_DLSD_MAX: usize = 2048;

            /// The reduced-buffer LSD in this size range (cold, two code
            /// placements, against the best rival, spans of 17-22 bits:
            /// Ryzen 50k 14/1/3 -> 17/0/1, Core Ultra 185H 50k Prefix 20b /
            /// Normale 16 / Timestamps / Bimodal 0.66-0.74 against the
            /// library; from 100k Timestamps loses on every x86 measured,
            /// 1.06-1.5).
            const REDUCED_KEYS: std::ops::Range<usize> = 50_000..65_536;

            /// The keys that a radix sort of two passes (`two_digits`) takes less time on than the
            /// vectorised quicksort, which partitions them once per doubling of their number: over
            /// what `small_dlsd` takes (`SMALL_DLSD_MAX`), and as long as the radix sort's buffer
            /// does not come fresh from the system. Keys of 16 to 20 bits against the quicksort,
            /// 5000 to 20 000 of them: x0.67 to x1 on a Ryzen 9 3950X, x0.86 to x1.1 on a Core
            /// Ultra 185H; 1000 and 40 000: x1.1 to x1.6.
            const TWO_DIGITS: std::ops::Range<usize> =
                SMALL_DLSD_MAX + 1..crate::cache::FRESH_BUFFER / size_of::<u32>();

            /// Spans the reduced-buffer LSD takes, in bits: two balanced
            /// digits of at most 11 bits (12 + 12 lost on uniform 24-bit keys:
            /// Small3, Timestamps 1.07-1.43 on the Core Ultra from 100k).
            const REDUCED_BITS: u32 = 22;


            use crate::pipelines::devour::big_bits;

            /// Tails of at most this many keys after a sorted head are
            /// inserted key by key (Front / Middle move one key; a tail of 30
            /// at 300 keys, Asc rnd tail, was 1.43-1.51x slower inserted).
            const TAIL_INSERT_MAX: usize = 8;

            /// x86: the spread probes of the head only beyond this many keys
            /// (below, the direct networks win: FakeZipf 129 0.61-0.65, Binary,
            /// Heavy 4 0.75-0.85 without them; from 300, Few 4 1.44-1.93
            /// faster with them).
            const PROBES_X86_MIN: usize = 257;

            /// The rollercoaster from this size (the L2 bytes; for its memory, n instead of 2n).
            fn roller_min() -> usize { budget(Budget::Roller32) }

            // The range, dense and few detectors of this type, in module `detectors`.
            int_detectors!(detectors, Key, u32, codec, codec, super::roller_min);

            // The parts of the chain, one file per idea.
            include!("entry.rs");
            #[cfg(feature = "ab")]
            include!("entry_ab.rs");
            include!("short.rs");
            include!("path.rs");

            // The detectors of the chain (`detectors/chain32.rs`).
            chain32_detectors!();

            // The engines of the chain (`engines/chain32.rs`).
            chain32_engines!();
        }
    };
}

chain32!(cu32, u32, id32, wu32, s32u, ru32);
chain32!(ci32, i32, flip32, wi32, s32i, ri32);
// The i32 chain on f32 raw bits, with the float profile (`ravenous::f32`).
chain32!(@chain cf32, i32, flip32, wi32, s32i, ri32, crate::pipelines::ravenous::f32::profile);
