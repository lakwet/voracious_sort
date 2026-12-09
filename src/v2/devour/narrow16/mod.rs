//! u16 and i16: one decision chain for both. The keys are handled as their 16 bits;
//! `F` is xored onto them wherever their order matters (comparisons, the
//! digits counted, the values written from a digit): 0 for u16, the sign
//! bit for i16 (its order is that of the bits with the sign bit flipped).
//! Equalities and moves of whole keys need nothing.

macro_rules! narrow16 {
    ($m:ident, $k:ty, $f:expr, $enc:ident) => {
        // Lints that macro code hid and the included parts now show: casts that are
        // needed in the other instance of the macro (u32 / i32, u64 / i64), and index
        // loops kept as written in hot paths.
        #[allow(clippy::needless_range_loop)]
        pub(crate) mod $m {
            use std::mem::MaybeUninit;

            use crate::v2::decide::path::{merges_unpredictable, starts_with_random_runs};
            use crate::v2::detectors::inspect::presorted::{
                presorted, repair_nearly_sorted, Unsorted,
            };
            use crate::v2::detectors::special::heavy::{
                dominant, heavy_sorted_by, may_be_heavy, HEAVY_MIN,
            };
            use crate::v2::detectors::special::{spread, SAMPLE};
            #[allow(unused_imports)] use crate::v2::devour::keys::$enc as enc16;
            use crate::v2::devour::keys::*;
            use crate::v2::devour::DevourSort;
            use crate::v2::engines::small::{merge_sort, network_sort, MERGE_MAX, NETWORK_MAX};
            use crate::v2::runs::merge::{self, merge_runs};
            use crate::v2::runs::verge::verge_sort_preprocessing_fast;

            /// The key type (the slices sorted are its bits).
            type K = $k;
            /// Xored onto the bits for their order.
            const F: u16 = $f;

            /// The order key of the bits `x`.
            #[inline(always)]
            fn ord(x: u16) -> u16 { x ^ F }

            /// The bits as keys of type `K` (for the shared code that compares them).
            #[inline(always)]
            fn keys_of(a: &mut [u16]) -> &mut [K] {
                // SAFETY: K is u16 or i16, same size and alignment, every pattern valid.
                unsafe { std::slice::from_raw_parts_mut(a.as_mut_ptr() as *mut K, a.len()) }
            }

            // The range and few detectors of this type, in module `detectors`.
            int_detectors!(detectors, $k, u16, $enc, $enc, super::roller_min, partial);

            /// The rollercoaster from this size (never: 8 and 16 bits).
            fn roller_min() -> usize { usize::MAX }

            /// Sorts the bits `arr` of keys `K`: a sorting network up to `NETWORK_MAX`
            /// keys, blocks and a merge up to `MERGE_MAX`, the short sort up to
            /// `SHORT_SORT_MAX`, the light chain up to `LIGHT_MAX`, else the chain.
            pub(crate) fn sort(arr: &mut [u16]) {
                let n = arr.len();
                if n <= NETWORK_MAX {
                    trace!("network");
                    network_sort(arr, $enc, $enc);
                } else if n <= MERGE_MAX {
                    trace!("merge_small");
                    merge_sort(arr, $enc, $enc);
                } else if n <= SHORT_SORT_MAX {
                    short_sort(arr);
                } else if n <= LIGHT_MAX {
                    light_chain(arr);
                } else {
                    chain2(arr);
                }
            }

            /// A descending array reversed (`true`), else left as it was: the scan
            /// then the reversal; on x86 with AVX2 from `SIMD_DESC_MIN` keys the SIMD
            /// check fused with the reversal (`simd_desc16`).
            #[inline(always)]
            fn desc_reversed(arr: &mut [u16]) -> bool {
                let n = arr.len();
                if n >= SIMD_DESC_MIN && crate::v2::detectors::inspect::presorted::simd_desc16() {
                    if let Some(r) =
                        crate::v2::detectors::inspect::presorted::reversed_if_desc16(arr, F)
                    {
                        return r;
                    }
                }
                if run_win::<true>(arr) == n {
                    arr.reverse();
                    true
                } else {
                    false
                }
            }

            /// The SIMD reverse-check from this size (300 keys: 1.24-1.67x slower).
            const SIMD_DESC_MIN: usize = 1024;

            /// Up to this size the short sort (its LSD's buffer on the stack).
            const SHORT_SORT_MAX: usize = crate::v2::engines::lsd::short16::STACK_MAX;

            /// Up to this size the light chain: against blazing-radix from 5000 to
            /// 65 000 keys it loses 20-26 cells of 310 where the chain loses 31-48
            /// (Zen 2, Haswell, Surface); beyond, the domain count of the chain (one
            /// key per counter) wins Clusters by 1.7-2.2 times.
            const LIGHT_MAX: usize = crate::v2::engines::lsd::short16::SHORT_MAX;

            // The parts of the chain, one file per idea.
            include!("short.rs");
            include!("chain.rs");
            include!("domain.rs");
            include!("lsd16.rs");
            include!("path.rs");
        }
    };
}

// Tests only, per thread: the size from which the 16-bit chain counts with
// u64 counters (0: `u32::MAX`, the library's), and the calls of that count.
#[cfg(test)]
thread_local! {
    pub(crate) static HUGE16_TEST: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    pub(crate) static COUNT_ALL16_CALLS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

narrow16!(nu16, u16, 0, id16);
narrow16!(ni16, i16, 0x8000, flip16);
