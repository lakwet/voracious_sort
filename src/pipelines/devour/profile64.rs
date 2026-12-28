//! Profiles of the 64-bit chain (`chain64!`): the choices proper to a key
//! type, compiled into its instance. The integers' profile (`int64`) keeps
//! the chain as it is; f64 on raw bits has its own (`ravenous::f64::profile`).

/// u64 / i64.
pub(crate) mod int64 {
    /// ARM: the rollercoaster from this size (L2 / 12 put it beyond 1M keys
    /// on the Surface). Cold, against the best rival per cell, 400k / 500k /
    /// 600k / 800k / 1M: u64 +3 / +4 / +3 / +3 / +13, i64 +2 / +9 / 0 / +5 /
    /// +10 (A/A control balanced); 262144 lost at 300k.
    pub(crate) const ROLLER_FROM_ARM: usize = 5 << 16;

    /// `ROLLER_FROM_ARM`.
    #[inline(always)]
    pub(crate) fn roller_from_arm() -> usize { ROLLER_FROM_ARM }

    /// Steps after the order steps; true when they sorted the keys. The flag: whether the
    /// chain's own engines follow (false: another one does, `sort_with`).
    #[inline(always)]
    pub(crate) fn hook<T>(_: &mut [T], _: bool) -> bool { false }

    /// The separate small sort declines the arrays whose engine sample shows
    /// repeated keys (`separate`'s `REPEATS`): no, integers with few values
    /// span little and the engine counts them (`exact_count`).
    #[inline(always)]
    pub(crate) fn repeats_declined() -> bool { false }
}
