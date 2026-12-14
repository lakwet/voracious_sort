//! Dev only (feature `ab`): the switches of this module's A/B trials (set by
//! bench-vora's examples through `v2::dev::ab_api`). Never compiled for users.

/// Dev only (feature `ab`): the layout never widened to the whole key (as
/// before `WHOLE_KEY_MIN`), for the A/B examples (`v2_pfx`).
pub(crate) static PREFIX_ONLY: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);
