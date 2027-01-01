//! Profiles of the 64-bit chain (`chain64!`): the choices proper to a key
//! type, compiled into its instance. The integers' profile (`int64`) keeps
//! the chain as it is; f64 on raw bits has its own (`ravenous::f64::profile`).

/// u64 / i64.
pub(crate) mod int64 {
    /// ARM: pantagruel from this size (L2 / 12 would put it beyond 1M keys on the
    /// Snapdragon X). There, the shapes that no detector settles, against the DLSD:
    /// 2 won, 10 tied, 16 lost at 200 000 keys, 19 / 6 / 3 at 300 000.
    pub(crate) const SPLIT_FROM_ARM: usize = 5 << 16;

    /// `SPLIT_FROM_ARM`.
    #[inline(always)]
    pub(crate) fn split_from_arm() -> usize { SPLIT_FROM_ARM }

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
