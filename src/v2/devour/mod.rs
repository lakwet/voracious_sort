//! # Devour sort: radix sort for integers (and `char`; `bool`: count and fills)
//!
//! The public entry and its trait, and the decision chain of each type (one
//! file per type; u16 and i16 share the generic `narrow16`, u32 and i32
//! `chain32`, u64 and i64 `chain64`). Shared here:
//! the key encodings (`keys`) and the 128-bit helpers (`wide128`). The
//! engines, detectors, inspections and merges are shared by the three sorts
//! (`engines`, `special`, `inspect`, `decide`, `runs`).

pub(crate) mod keys;
pub(crate) mod wide128;

pub(crate) mod bool;
pub(crate) mod char;
pub(crate) mod i128;
pub(crate) mod i16;
pub(crate) mod i32;
pub(crate) mod i64;
pub(crate) mod i8;
#[macro_use]
pub(crate) mod narrow16;
/// Dev only (feature `ab`): `short32` skips its full scan when 8 spread
/// probes already span at least n values (the count paths cannot apply;
/// the order was settled by the order steps before). ARM only for now.
#[cfg(feature = "ab")]
pub(crate) static AB_SKIP_SCAN: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);

/// Dev only (feature `ab`): `short_bounds` clamps a low bound below 0 to 0
/// instead of dropping the bounds (u32 keys near 0: Int 0..100, Small1, Alt16
/// never reached the count paths).
#[cfg(feature = "ab")]
pub(crate) static AB_BOUNDS_FIX: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);

/// Dev only (feature `ab`): `short32` hands arrays whose 8 spread probes
/// span fewer than 1024 values to the direct SIMD networks (up to their 512
/// keys): narrow, near-sorted and duplicate shapes sort faster there.
#[cfg(feature = "ab")]
pub(crate) static AB_NET_NARROW: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);

/// Dev only (feature `ab`): the form of rule A when `AB_NET_NARROW` is on:
/// 0 = span < 1024; 1 (A1) = and no value on 4 probes or more; 2 (A2) = A1
/// with span < 2n; 3 (A3) = A2 and span at least 256.
#[cfg(feature = "ab")]
pub(crate) static AB_NET_MODE: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(0);

/// Dev only (feature `ab`): small arrays (short32, and the engine of the
/// light chain up to 2048 keys) sorted by the plain byte LSD with its buffer
/// on the stack instead of the DLSD.
#[cfg(feature = "ab")]
pub(crate) static AB_SHORT_LSD: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);

/// Dev only (feature `ab`): from 512 keys the light chain's `few` only when
/// the first 16 sample keys hold at most 14 values (random keys show 16;
/// FakeZipf, Few 16, Few 16 late about 7-11).
#[cfg(feature = "ab")]
pub(crate) static AB_FEW_GATE: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);

/// Dev only (feature `ab`): the 32-bit DLSD samples on ARM from small sizes
/// too and looks for composite keys (`composite_sample` -> LSD) from 257
/// keys instead of 16 384.
#[cfg(feature = "ab")]
pub(crate) static AB_COMP_SMALL: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);

/// Dev only (feature `ab`): the LSD and the DLSD compute the exclusive
/// prefix sums of all their digit tables together (one sweep of the buckets,
/// one independent running sum per table) instead of table after table.
#[cfg(feature = "ab")]
pub(crate) static AB_PREFIX_ILP: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);

/// Dev only (feature `ab`): one dominant value (Sparse) set aside in one
/// pass, the other keys sorted alone, the value's block put back between
/// them, instead of `sort_unstable` on the whole array.
/// Dev only (feature `ab`): the f32 variants' engine choice in chain32 (the
/// byte LSD where `crate::ab_f32_lsd_gate` says so; never set by u32 / i32).
#[cfg(feature = "ab")]
pub(crate) static AB_ENGINE_LSD: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Dev only (feature `ab`): the 32-bit stack DLSD's whole-key handover to
/// the byte LSD on every CPU up to this many keys (0: off).
#[cfg(feature = "ab")]
pub(crate) static AB_WHOLE_MAX: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
/// Dev only (feature `ab`): `AB_WHOLE_MAX`'s rule (1: exact whole key; 2:
/// any prefix of two passes or more) and its layout print.
#[cfg(feature = "ab")]
pub(crate) static AB_WHOLE_MODE: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(1);
/// Dev only (feature `ab`): the short LSD made faster: bit 0 = the prefix
/// sums of all its tables interleaved, bit 1 = one histogram lane up to 1024
/// keys (4 keys per round).
/// Dev only (feature `ab`): the f32 chain sends every chunk of at least
/// this many keys to the rollercoaster (0: off). Surface f32 3M-10M:
/// rollercoaster 3.65-4.16 ns/key, the LSD 4.3-6.8, blazing 4.7-6.5.
#[cfg(feature = "ab")]
pub(crate) static AB_F32_ROLLER_MIN: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
/// Dev only (feature `ab`): the nearly sorted repair inserts a key smaller
/// than the last kept one in place, within a short reach, instead of
/// setting it aside (a key set aside shifts every later run: Timestamps f32
/// 2.5x blazing).
#[cfg(feature = "ab")]
pub(crate) static AB_REPAIR_INPLACE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
/// Dev only (feature `ab`): the f32 signed-shape LSD gate (`engine_lsd`)
/// also at the engine point of the large arrays (`sort_chunk`).
#[cfg(feature = "ab")]
pub(crate) static AB_CHUNK_LSD: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
/// Dev only (feature `ab`): with `AB_CHUNK_LSD`, the gate also below
/// `CHUNK_LSD_MIN` when the 64-key sample holds a NaN (NaN 5 %: the NaN
/// stretch the raw span, the DLSD's prefix saves nothing).
#[cfg(feature = "ab")]
pub(crate) static AB_CHUNK_NAN: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
#[cfg(feature = "ab")]
pub(crate) static AB_LSD_FAST: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(0);
#[cfg(feature = "ab")]
pub(crate) static AB_WHOLE_DEBUG: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

#[cfg(feature = "ab")]
pub(crate) static AB_DOM_ASIDE: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);

#[cfg(feature = "ab")] pub(crate) mod ab_copy;
#[cfg(feature = "ab")] pub(crate) mod ab_copy32;
#[cfg(feature = "ab")] pub(crate) mod ab_copy64;
#[macro_use]
pub(crate) mod chain32;
pub(crate) mod chain64;
pub(crate) mod narrow64;
pub(crate) mod simd32;
pub(crate) mod u128;
pub(crate) mod u16;
pub(crate) mod u32;
pub(crate) mod u64;
pub(crate) mod u8;

#[cfg(test)] mod tests;

mod sealed {
    pub trait Sealed {}
    macro_rules! sealed {
        ($($t:ty),*) => { $(impl Sealed for $t {})* };
    }
    sealed!(u8, u16, u32, u64, u128, usize, i8, i16, i32, i64, i128, isize, char, bool);
}

/// Integer types, `char` and `bool`, sortable by [`devour_sort`].
pub trait DevourSort: sealed::Sealed + Copy + Ord {
    #[doc(hidden)]
    /// Sorts `arr` by the chain of the type.
    fn devour_sort_impl(arr: &mut [Self]);
}

/// Sorts slices of `u8`, `u16`, `u32`, `u64`, `u128`, `usize`, `i8`, `i16`,
/// `i32`, `i64`, `i128`, `isize`, `char` or `bool`.
///
/// ```
/// use voracious_radix_sort::devour_sort;
///
/// let mut v = vec![5i64, -3, 12, 0, -40];
/// devour_sort(&mut v);
/// assert_eq!(v, vec![-40, -3, 0, 5, 12]);
/// ```
#[inline]
pub fn devour_sort<T: DevourSort>(arr: &mut [T]) { T::devour_sort_impl(arr); }

/// Each type: its own chain (`types`).
macro_rules! own_chain {
    ($($t:ident),*) => {$(
        impl DevourSort for $t {
            #[inline]
            fn devour_sort_impl(arr: &mut [$t]) {
                crate::v2::devour::$t::sort(arr);
            }
        }
    )*};
}
own_chain!(u8, i8, u16, i16, u32, i32, u64, i64, u128, i128, char, bool);

/// `usize` / `isize`: sorted as the integer of the same width.
macro_rules! pointer_width {
    ($t:ty, $as:ty) => {
        impl DevourSort for $t {
            #[inline]
            fn devour_sort_impl(arr: &mut [$t]) {
                const _: () = assert!(std::mem::size_of::<$t>() == std::mem::size_of::<$as>());
                // SAFETY: same size, alignment and value representation.
                let same = unsafe {
                    std::slice::from_raw_parts_mut(arr.as_mut_ptr() as *mut $as, arr.len())
                };
                <$as as DevourSort>::devour_sort_impl(same);
            }
        }
    };
}

#[cfg(target_pointer_width = "64")]
pointer_width!(usize, u64);
#[cfg(target_pointer_width = "64")]
pointer_width!(isize, i64);
#[cfg(target_pointer_width = "32")]
pointer_width!(usize, u32);
#[cfg(target_pointer_width = "32")]
pointer_width!(isize, i32);
#[cfg(target_pointer_width = "16")]
pointer_width!(usize, u16);
#[cfg(target_pointer_width = "16")]
pointer_width!(isize, i16);

/// Dev only (feature `ab`): with `AB_PROF` set, the time from `t0` to mark
/// `i` summed per mark (`ab_prof_dump` prints the means and resets).
#[cfg(feature = "ab")]
pub(crate) static AB_PROF: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
#[cfg(feature = "ab")]
static AB_PROF_NS: [std::sync::atomic::AtomicU64; 8] = [const { std::sync::atomic::AtomicU64::new(0) }; 8];
#[cfg(feature = "ab")]
static AB_PROF_N: [std::sync::atomic::AtomicU64; 8] = [const { std::sync::atomic::AtomicU64::new(0) }; 8];
#[cfg(feature = "ab")]
#[inline(always)]
pub(crate) fn ab_prof(i: usize, t0: std::time::Instant) {
    use std::sync::atomic::Ordering::Relaxed;
    if AB_PROF.load(Relaxed) {
        AB_PROF_NS[i].fetch_add(t0.elapsed().as_nanos() as u64, Relaxed);
        AB_PROF_N[i].fetch_add(1, Relaxed);
    }
}
#[cfg(feature = "ab")]
pub fn ab_prof_dump() -> String {
    use std::sync::atomic::Ordering::Relaxed;
    let mut out = String::new();
    for i in 0..8 {
        let (t, c) = (AB_PROF_NS[i].swap(0, Relaxed), AB_PROF_N[i].swap(0, Relaxed));
        if c > 0 {
            out += &format!(" m{}={:.0}ns(x{})", i, t as f64 / c as f64, c);
        }
    }
    out
}

/// Dev only (feature `ab`): the DLSD's sample of 32-bit keys sorted by the
/// sorting network (as the 64-bit keys) when it has at most 32 keys.
#[cfg(feature = "ab")]
pub(crate) static AB_NET_SAMPLE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Dev only (feature `ab`): chain32's all-equal test with 16 accumulators.
#[cfg(feature = "ab")]
pub(crate) static AB_EQ_MODE: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(0);

/// Dev only (feature `ab`): the 32-bit stack DLSD's prefix lengthened by the
/// constant bits inside it.
#[cfg(feature = "ab")]
pub(crate) static AB_PREFIX_VAR: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Dev only (feature `ab`): chain32's `few4` counted in 32-bit lanes.
#[cfg(feature = "ab")]
pub(crate) static AB_FEW4_FAST: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Dev only (feature `ab`): chain32's `count_stack` writes blocks of 4 keys.
#[cfg(feature = "ab")]
pub(crate) static AB_COUNT4: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Dev only (feature `ab`): short32's `few4_early` counted over the keys in
/// 8 lanes (Few 4 300-500: 1.08-1.12, slower).
#[cfg(feature = "ab")]
pub(crate) static AB_FEW4E: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
