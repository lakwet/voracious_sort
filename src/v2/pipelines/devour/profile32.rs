//! Profiles of the 32-bit chain (`chain32!`): the choices proper to a key
//! type, compiled into its instance. The integers' profile (`int32`) keeps
//! the chain as it is; f32 on raw bits has its own (`ravenous::f32::profile`).

/// A dev switch of `devour` (feature `ab`), false in the library.
macro_rules! ab_flag {
    ($flag:ident) => {{
        #[cfg(feature = "ab")]
        let on = crate::v2::pipelines::devour::$flag.load(std::sync::atomic::Ordering::Relaxed);
        #[cfg(not(feature = "ab"))]
        let on = false;
        on
    }};
}

/// u32 / i32: nothing added (every choice off, every function a no-op the
/// compiler removes).
pub(crate) mod int32 {
    /// `short32`: rule A (8 spread probes within 1024 values: the SIMD
    /// networks) before the scan.
    pub(crate) const NET_NARROW: bool = false;
    /// `short32`, ARM: the scan skipped when 8 spread probes span at least n
    /// values (no count path can apply).
    pub(crate) const SKIP_SCAN: bool = false;
    /// `short32`: its low bound clamped at 0 instead of dropped.
    pub(crate) const BOUNDS_FIX: bool = false;
    /// The rollercoaster for every chunk from this many keys.
    pub(crate) const ROLLER_MIN: usize = usize::MAX;
    /// `ROLLER_MIN` (the f32 profile may vary it in dev builds).
    #[inline(always)]
    pub(crate) fn roller_min() -> usize { ROLLER_MIN }
    /// The nearly sorted repair inserting local noise in place.
    pub(crate) const REPAIR_LOCAL: bool = false;

    /// Steps after the order steps; true when they sorted the keys.
    #[inline(always)]
    pub(crate) fn hook<T>(_: &mut [T]) -> bool { false }

    /// The engine of the small arrays (`short32`'s DLSD, the light chain's
    /// end) when the type has its own; true when it sorted the keys.
    #[inline(always)]
    pub(crate) fn small_engine(_: &mut [u32]) -> bool { false }

    /// The engine of a chunk when the type has its own; true when sorted.
    #[inline(always)]
    pub(crate) fn chunk_engine(_: &mut [u32]) -> bool { false }
}
