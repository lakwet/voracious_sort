//! Profiles of the 32-bit chain (`chain32!`): the choices proper to a key
//! type, compiled into its instance. The integers' profile (`int32`) keeps
//! the chain as it is; f32 on raw bits has its own (`ravenous::f32::profile`).

/// u32 / i32: the short arrays' four choices on (together against the best
/// rival, won / tied / lost: Surface u32 500 37/2/14, 1k 36/5/12, i32 500
/// 37/2/14, 1k 39/1/13; Ryzen 9 3950X and Core Ultra 185H: 4 to 6 fewer
/// lost cells per machine and type); the other functions no-ops the
/// compiler removes.
pub(crate) mod int32 {
    /// `short32`: rule A (8 spread probes within `NARROW_SPAN` values: the
    /// SIMD networks) before the scan.
    pub(crate) const NET_NARROW: bool = true;
    /// `short32`, ARM: the scan skipped when 8 spread probes span at least n
    /// values (no count path can apply).
    pub(crate) const SKIP_SCAN: bool = true;
    /// `short32`: its low bound clamped at 0 instead of dropped (keys near
    /// 0: Int 0..100, Small1, Alt16 never reached the count paths).
    pub(crate) const BOUNDS_FIX: bool = true;
    /// A dominant value of the probes set aside in one pass, the other keys
    /// sorted by the chain, its block put back (Surface, Sparse 90 %: 1k
    /// 0.65-0.67 of the time, lost -> won; 500 0.83-0.85), instead of
    /// `sort_unstable`.
    pub(crate) const DOM_ASIDE: bool = true;
    /// The split by blocks for the large arrays (`blocks_from`).
    pub(crate) const BLOCKS: bool = true;
    /// The rollercoaster for every chunk from this many keys.
    pub(crate) const ROLLER_MIN: usize = usize::MAX;
    /// `ROLLER_MIN` (the f32 profile may vary it in dev builds).
    #[inline(always)]
    pub(crate) fn roller_min() -> usize { ROLLER_MIN }
    /// The nearly sorted repair inserting local noise in place.
    pub(crate) const REPAIR_LOCAL: bool = false;

    /// Steps after the order steps; true when they sorted the keys. The flag: whether the
    /// chain's own engines follow (false: another one does, `sort_with`).
    #[inline(always)]
    pub(crate) fn hook<T>(_: &mut [T], _: bool) -> bool { false }

    /// The engine of the small arrays (`short32`'s DLSD, the light chain's
    /// end) when the type has its own; true when it sorted the keys.
    #[inline(always)]
    pub(crate) fn small_engine(_: &mut [u32]) -> bool { false }

    /// The engine of a chunk when the type has its own; true when sorted.
    #[inline(always)]
    pub(crate) fn chunk_engine(_: &mut [u32]) -> bool { false }
}
