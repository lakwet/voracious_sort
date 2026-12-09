//! The u32 / i32 decision chain (`chain32!`, instances `cu32` and `ci32`).
//!
//! 1. at most `NETWORK_MAX` keys: a sorting network; up to `MERGE_MAX`:
//!    blocks and a merge;
//! 2. already sorted, reversed or constant arrays (one scan);
//! 3. up to `DIRECT_MAX` keys: comparison networks in SIMD registers
//!    (`simd32`), the range checked in the registers (a narrow one counted);
//! 4. up to `SMALL` keys: `sort_unstable` (no AVX2, or a long sorted head);
//! 5. up to `SHORT32_MAX` keys: `short32`, one inspection pass and few
//!    questions;
//! 6. up to `LIGHT_MAX` keys: the light chain (range and few on the spread
//!    sample, then the engine);
//! 7. beyond: the radix path (`path`), with the detectors (`detect`) and the
//!    engine of each chunk (`sort_chunk`).
//!
//! Choices per architecture (`cfg!`): the direct networks up to 512 keys on
//! x86, from 80 to 256 keys on ARM; the networks in `short32` and its short
//! radix sort on x86 only.

macro_rules! chain32 {
    ($name:ident, $t:ty, $c:ident, $ls:ident, $st:ident, $ro:ident) => {
        chain32!(@chain $name, $t, $c, $ls, $st, $ro, crate::v2::devour::profile32::int32);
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
            use crate::v2::cache::{budget, Budget};
            use crate::v2::decide::path::{
                can_skip_verge, merges_unpredictable, starts_with_random_runs,
            };
            use crate::v2::decide::shape::{globally_ordered, locally_ordered};
            use crate::v2::devour::keys::*;
            use crate::v2::devour::simd32 as simd;
            use crate::v2::devour::DevourSort;
            use crate::v2::engines::counting::exact_count;
            use crate::v2::engines::small::{merge_sort, network_sort, MERGE_MAX, NETWORK_MAX};
            use crate::v2::inspect::presorted::{
                presorted, probe_pairs, repair_nearly_sorted_with, Unsorted,
            };
            use crate::v2::runs::merge::{self, merge_runs};
            use crate::v2::runs::verge::verge_sort_preprocessing_runs;
            use crate::v2::special::heavy::{dominant, heavy_sorted_inline, may_be_heavy, HEAVY_MIN};
            use crate::v2::special::plateaus::plateaus;
            use crate::v2::special::{spread, DENSE_MIN};

            // The macro's parameters under fixed names, for the included parts.
            #[allow(unused_imports, dead_code)]
            type Key = $t;
            #[allow(unused_imports, dead_code)]
            use crate::v2::devour::keys::$c as codec;
            #[allow(unused_imports, dead_code)]
            use crate::v2::engines::dlsd::$st as st_eng;
            #[allow(unused_imports, dead_code)]
            use crate::v2::engines::lsd::$ls as ls_eng;
            #[allow(unused_imports, dead_code)]
            use crate::v2::engines::roller::$ro as ro_eng;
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

            /// ARM: the direct networks from this many keys only (below, the
            /// half-empty 128-key network loses to `sort_unstable`).
            const DIRECT_MIN: usize = if cfg!(target_arch = "aarch64") { 80 } else { 0 };

            /// `short32` up to this many keys (Surface and Ryzen: it wins
            /// 150-500 keys, the light chain from 700: 25-35 cells).
            const SHORT32_MAX: usize = 600;

            /// The light chain up to this many keys.
            const LIGHT_MAX: usize = 8192;

            /// Up to this many keys `short32` ends with the short radix sort on
            /// x86 (it beats the DLSD on 22-28 cells at 170-300 keys, loses
            /// 26-30 from 500).
            const SHORT_MAX: usize = 400;

            /// Below this many keys a chunk goes to the DLSD.
            const DLSD_MAX: usize = 262_144;

            /// The reduced-buffer LSD in this size range (cold, two code
            /// placements, against the best rival, spans of 17-22 bits:
            /// Ryzen 50k 14/1/3 -> 17/0/1, Core Ultra 185H 50k Prefix 20b /
            /// Normale 16 / Timestamps / Bimodal 0.66-0.74 against the
            /// library; from 100k Timestamps loses on every x86 measured,
            /// 1.06-1.5).
            const REDUCED_KEYS: std::ops::Range<usize> = 50_000..65_536;

            /// Spans the reduced-buffer LSD takes, in bits: two balanced
            /// digits of at most 11 bits (12 + 12 lost on uniform 24-bit keys:
            /// Small3, Timestamps 1.07-1.43 on the Core Ultra from 100k).
            const REDUCED_BITS: u32 = 22;


            /// Beyond `DLSD_MAX` keys, keys whose `key - min` fits this many
            /// bits on a sample go to the DLSD (two exact digits), except on
            /// older Intel cores (Ryzen: Normale 16, EightDup, Bimodal
            /// 0.62-0.70; Haswell: Prefix 20b, Int 0..n 1.12-1.21).
            const BIG_BITS: u32 = 22;

            /// With large pages (Apple), spans up to 24 bits: two exact 12-bit
            /// digits, their 4096 write streams within reach of the TLB. M2,
            /// cold, against the rivals: Timestamps 1M 0.84-0.90 of the time,
            /// Int 0..n 5M-10M 0.54-0.60; u32 / i32 lost cells at 5M-10M
            /// 3-5 -> 2-4.
            const BIG_BITS_LARGE_PAGES: u32 = 25;

            /// The span limit of `big_to_dlsd`: `BIG_BITS_LARGE_PAGES` with
            /// large pages, else `BIG_BITS`.
            #[inline(always)]
            fn big_bits() -> u32 {
                if crate::v2::cache::large_pages() {
                    BIG_BITS_LARGE_PAGES
                } else {
                    BIG_BITS
                }
            }

            /// Tails of at most this many keys after a sorted head are
            /// inserted key by key (Front / Middle move one key; a tail of 30
            /// at 300 keys, Asc rnd tail, was 1.43-1.51x slower inserted).
            const TAIL_INSERT_MAX: usize = 8;

            /// x86: the spread probes of the head only beyond this many keys
            /// (below, the direct networks win: FakeZipf 129 0.61-0.65, Binary,
            /// Heavy 4 0.75-0.85 without them; from 300, Few 4 1.44-1.93
            /// faster with them).
            const PROBES_X86_MIN: usize = 257;

            // The parts of the chain, one file per idea.
            include!("steps.rs");
            include!("entry.rs");
            include!("few.rs");
            include!("short.rs");
            include!("path.rs");
        }
    };
}

chain32!(cu32, u32, id32, wu32, s32u, ru32);
chain32!(ci32, i32, flip32, wi32, s32i, ri32);
// The i32 chain on f32 raw bits, with the float profile (`ravenous::f32`).
chain32!(@chain cf32, i32, flip32, wi32, s32i, ri32, crate::v2::ravenous::f32::profile);
