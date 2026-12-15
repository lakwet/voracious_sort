//! Version 2: the radix sorts of 2.0.
//!
//! How a sort goes: `api` (the `RadixSort` trait) or the free functions
//! (`devour_sort`, `ravenous_sort`, `famished_sort_by_key`) call the
//! pipeline of the key type. The code is laid out in three roles, one
//! folder each (`detectors/`, `engines/`, `pipelines/`), beside the support:
//!
//! 1. `detectors`: what reads the keys to find a shape: already sorted or
//!    nearly so (`inspect`), distributions sorted faster than by a radix
//!    sort (`special`: narrow ranges, few values, heavy hitters, dense
//!    ranges, plateaus, floats), the shapes read on samples (`shape`), the
//!    run search of Verge (`verge`), and the detectors proper to one chain
//!    (`chain32`, `char`, `chain64`, `narrow16`, the identical ones once in
//!    `shared`);
//! 2. `engines`: what sorts: the radix engines (fused LSD, DLSD,
//!    rollercoaster, MSD), the counting sorts, the sorting networks and
//!    merges of short arrays (`small`, `simd32`), the merges of sorted runs
//!    (`merge`), and the engines proper to one chain (`chain32`, `char`,
//!    `chain64`, `narrow16`);
//! 3. `pipelines`: the chains, one per key family: `devour` (integers,
//!    `char`, `bool`), `ravenous` (floats), `famished` (records by key),
//!    `gluttonous` (argsort, feature `argsort`); each orders detectors and
//!    engines (a list of rules, the first matching one wins) and can change
//!    without touching the others. What they share sits beside them: the
//!    `chain!` macro they are written with (`pipelines/mod.rs`) and the
//!    radix path of ordered arrays (`path`).
//!
//! The parts of a detector or an engine proper to one chain are macros,
//! invoked in the chain's module: they keep its key type and codec (no
//! generic rewrite).
//!
//! Support: `api` (the `RadixSort` trait: `voracious_sort`, `_by_key`...),
//! `cache` (cache sizes detected at run time, the thresholds' budgets), the
//! key codecs (`pipelines::devour::keys`, the `ravenous::f32` profile...),
//! `dev` (the decision trace, feature `v2_trace`, and the switch of the
//! rule under test), `testing` (test helpers).

pub(crate) mod api;
#[macro_use]
pub(crate) mod cpu;
#[macro_use]
pub(crate) mod dev;
#[macro_use]
pub(crate) mod detectors;
pub(crate) mod cache;
#[macro_use]
pub(crate) mod engines;
pub(crate) mod pipelines;
#[cfg(test)] pub(crate) mod testing;
// Proofs for the Kani model checker (`cargo kani`, see `kani.rs`).
#[cfg(kani)] mod kani;
