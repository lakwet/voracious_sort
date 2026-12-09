//! char: a copy of the u32 chain (`chain32.rs`, macro renamed `chain_char`,
//! one instance on the code points), so that `char` can be tuned on its own
//! (code points of at most 21 bits, text: few values in narrow ranges).
//! Same steps as `chain32` (see there).
//!
//! The module orders the steps; its detectors are in `detectors/char.rs` and its own
//! engines in `engines/char.rs` (macros invoked in the module, on its aliases).

use crate::v2::detectors::char::runs_of_equal;
use crate::v2::engines::char::{byte_count, half_buffer_lsd};

macro_rules! chain_char {
    ($name:ident, $t:ty, $c:ident, $ls:ident, $st:ident, $ro:ident) => {
        // Lints that macro code hid and the included parts now show: casts that are
        // needed in the other instance of the macro (u32 / i32, u64 / i64), and index
        // loops kept as written in hot paths.
        #[allow(clippy::unnecessary_cast, clippy::needless_range_loop)]
        pub(crate) mod $name {
            use crate::v2::cache::{budget, Budget};
            use crate::v2::detectors::inspect::presorted::{
                presorted, probe_pairs, repair_nearly_sorted, Unsorted,
            };
            use crate::v2::detectors::shape::{globally_ordered, locally_ordered};
            use crate::v2::detectors::special::heavy::{
                dominant, heavy_from_spread, heavy_sorted_inline, may_be_heavy, HEAVY_MIN,
            };
            use crate::v2::detectors::special::{spread, DENSE_MIN};
            use crate::v2::detectors::verge::verge_sort_preprocessing_runs;
            use crate::v2::engines::counting::exact_count;
            use crate::v2::engines::merge::{self, merge_runs};
            use crate::v2::engines::simd32 as simd;
            use crate::v2::engines::small::{merge_sort, network_sort, MERGE_MAX, NETWORK_MAX};
            use crate::v2::pipelines::devour::keys::*;
            use crate::v2::pipelines::devour::DevourSort;
            use crate::v2::pipelines::path::{can_skip_verge, merges_unpredictable};

            // The macro's parameters under fixed names, for the included parts.
            #[allow(unused_imports, dead_code)]
            type Key = $t;
            #[allow(unused_imports, dead_code)] use crate::v2::engines::dlsd::$st as st_eng;
            #[allow(unused_imports, dead_code)] use crate::v2::engines::lsd::$ls as ls_eng;
            #[allow(unused_imports, dead_code)] use crate::v2::engines::roller::$ro as ro_eng;
            #[allow(unused_imports, dead_code)]
            use crate::v2::pipelines::devour::keys::$c as codec;

            /// Up to this size, when the direct networks do not apply:
            /// `sort_unstable`.
            const SMALL: usize = 96;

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

            /// From this many keys to `HALF_MAX` (the ordered cases aside) the LSD
            /// through a half buffer (`half_buffer_lsd`): the buffer's new pages
            /// are most of the gain of a cold sort. Cold, wide code points:
            /// Ryzen 0.54-0.56 at 30k-50k, 0.80-0.91 at 100k-1M (nothing slower
            /// from 16 384); Surface 0.59-0.87 at 50k-1M, slower below (CJK
            /// 1.26 at 30k).
            const HALF_MIN: usize = if cfg!(target_arch = "aarch64") { 50_000 } else { 16_384 };

            /// Up to this many keys the half buffer LSD, and beyond while its
            /// buffer (2 bytes per key) stays within twice the largest cache
            /// (`half_up_to`).
            const HALF_MAX: usize = 1 << 20;

            /// The half buffer LSD up to `HALF_MAX` keys, or beyond while n keys
            /// of 2 bytes fit twice the largest cache. Cold, wide code points,
            /// 1M-4M: Ryzen 0.70-0.79, Haswell 0.63-0.81 (up to 6M), Surface
            /// 0.63-0.82; the Haswell 1.21x slower at 10M (beyond its L3).
            #[inline(always)]
            fn half_up_to(n: usize) -> bool {
                n < HALF_MAX || n <= crate::v2::cache::largest_bytes()
            }

            /// Below this many keys a chunk goes to the DLSD.
            const DLSD_MAX: usize = 262_144;

            use crate::v2::pipelines::devour::big_bits;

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
            int_detectors!(detectors, Key, u32, codec, codec, super::roller_min, runs);

            // The parts of the chain, one file per idea.
            include!("entry.rs");
            include!("short.rs");
            include!("path.rs");

            // The detectors of the chain (`detectors/char.rs`).
            char_detectors!();

            // The engines of the chain (`engines/char.rs`).
            char_engines!();
        }
    };
}

chain_char!(cchar, u32, id32, wu32, s32u, ru32);

/// Sorts `arr` as its code points (`u32`, same order).
pub(crate) fn sort(arr: &mut [char]) {
    // SAFETY: `char` has the size and alignment of `u32`, every `char` is a
    // valid `u32`, and the sorted slice holds the same values.
    let codes = unsafe { std::slice::from_raw_parts_mut(arr.as_mut_ptr() as *mut u32, arr.len()) };
    cchar::sort(codes);
}
