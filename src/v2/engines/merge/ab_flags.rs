//! Dev only (feature `ab`): the switches of this module's A/B trials (set by
//! bench-vora's examples through `v2::dev::ab_api`). Never compiled for
//! users.

/// Dev only (feature `ab`): the merges' trial mode (`mrgN_<sort>`; 0: the
/// library). 1: the one balanced merge of two runs by the gap merge (buffer
/// of the shorter run) in the cache too; 2: the vector merge rounds of
/// integer keys by the k-way merge (buffer n / 2) instead of ping-pong
/// (buffer n); 4: as 1 when the two-ended merge's scratch reaches
/// `FRESH_BUFFER`; 8: as 2 for 64-bit keys only; 16: the runs of 64-bit keys
/// merged from `FRESH_BUFFER` bytes of keys (not 2^16 keys).
pub(crate) static MODE: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
