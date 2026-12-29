//! # Voracious sort
//!
//! Radix sorts for every primitive type (`bool`, `char`, `u8`, `u16`, `u32`,
//! `u64`, `u128`, `usize`, `i8`, `i16`, `i32`, `i64`, `i128`, `isize`, `f32`,
//! `f64`) and for any element sorted by a key.
//!
//! Version 2.0 is a rewrite of the single-thread sort and a breaking change
//! (see `RELEASES.md`); version 1.2.2 stays available. Since 3.0 a sort is set up
//! by options then started: [`Voracious::voracious`] on the calling thread,
//! [`Voracious::voracious_mt`] on several threads (a new multithread sort, feature
//! `multithread`). They replace the methods of 1.x and 2.x (`voracious_sort`
//! and its variants), removed in 3.0.
//!
//! # Primitive types
//!
//! ```
//! use voracious_radix_sort::Voracious;
//!
//! let mut v = vec![10i32, -3, 7, 0, -42];
//! v.voracious().sort();
//! assert_eq!(v, vec![-42, -3, 0, 7, 10]);
//!
//! // Floats: the order of `f64::total_cmp` (NaNs of both signs, -0.0 < +0.0).
//! let mut f = vec![2.5f64, -1.0, f64::INFINITY, -0.0, 0.0];
//! f.voracious().sort();
//! assert_eq!(f.iter().map(|x| x.to_bits()).collect::<Vec<_>>(),
//!            [-1.0, -0.0, 0.0, 2.5, f64::INFINITY].iter().map(|x: &f64| x.to_bits()).collect::<Vec<_>>());
//! ```
//!
//! # Any element, by a key
//!
//! ```
//! use voracious_radix_sort::Voracious;
//!
//! #[derive(Clone, Copy, Debug, PartialEq)]
//! struct Order { price: f32, id: u32 }
//!
//! let mut orders = vec![Order { price: 9.5, id: 1 }, Order { price: 1.25, id: 2 }, Order { price: 9.5, id: 3 }];
//! // Stable: equal keys keep their order.
//! orders.voracious().stable().sort_by_key(|o| o.price);
//! assert_eq!(orders.iter().map(|o| o.id).collect::<Vec<_>>(), vec![2, 1, 3]);
//! // Without `stable()`: equal keys in any order.
//! orders.voracious().sort_by_key(|o| o.price);
//! assert_eq!(orders[0].id, 2);
//! ```
//!
//! # A key type of your own
//!
//! Encode it into an unsigned integer of the same order:
//!
//! ```
//! use voracious_radix_sort::{SortKey, Voracious};
//!
//! #[derive(Clone, Copy)]
//! struct Date { year: u16, month: u8, day: u8 }
//!
//! impl SortKey for Date {
//!     fn encode(self) -> u128 {
//!         ((self.year as u128) << 16) | ((self.month as u128) << 8) | self.day as u128
//!     }
//! }
//!
//! let mut days = vec![Date { year: 2026, month: 11, day: 21 }, Date { year: 2020, month: 3, day: 22 }];
//! days.voracious().sort_by_key(|d| *d);
//! assert_eq!(days[0].year, 2020);
//! ```
//!
//! # Memory
//!
//! Some paths use a buffer of the size of the array or half of it, allocated
//! by the call and freed at its end; small arrays and many large ones are
//! sorted in place, but the path depends on the data: plan for a buffer as
//! large as the array. A strictly in-place sort will be added later.

// The thread-local flags are initialised in `const` blocks already; clippy
// 1.99 still reports them (false positive of missing_const_for_thread_local).
#![allow(clippy::missing_const_for_thread_local)]

#[cfg(feature = "voracious_multithread")]
#[cfg(test)]
mod generators;
// Adversarial generators: tests only, never the benchmarks (`src/adversarial`).
#[cfg(test)] mod adversarial;
#[cfg(feature = "voracious_multithread")]
#[cfg(test)]
mod tests;
// How the code is laid out.
//
// How a sort goes: `api` (the `Voracious` trait) or the free functions
// (`devour_sort`, `ravenous_sort`, `famished_sort_by_key`) call the
// pipeline of the key type. The code is laid out in three roles, one
// folder each (`detectors/`, `engines/`, `pipelines/`), beside the support:
//
// 1. `detectors`: what reads the keys to find a shape: already sorted or
//    nearly so (`inspect`), distributions sorted faster than by a radix
//    sort (`special`: narrow ranges, few values, heavy hitters, dense
//    ranges, plateaus, floats), the shapes read on samples (`shape`), the
//    run search of Verge (`verge`), and the detectors proper to one chain
//    (`chain32`, `char`, `chain64`, `narrow16`, the identical ones once in
//    `shared`);
// 2. `engines`: what sorts: the radix engines (fused LSD, DLSD,
//    rollercoaster, MSD), the counting sorts, the sorting networks and
//    merges of short arrays (`small`, `simd32`), the merges of sorted runs
//    (`merge`), and the engines proper to one chain (`chain32`, `char`,
//    `chain64`, `narrow16`);
// 3. `pipelines`: the chains, one per key family: `devour` (integers,
//    `char`, `bool`), `ravenous` (floats), `famished` (records by key),
//    `gluttonous` (argsort, feature `argsort`); each orders detectors and
//    engines (a list of rules, the first matching one wins) and can change
//    without touching the others. What they share sits beside them: the
//    `chain!` macro they are written with (`pipelines/mod.rs`) and the
//    radix path of ordered arrays (`path`).
//
// The multithread sort (`voracious_mt`, feature `voracious_multithread`) follows the same
// roles: its detectors in `detectors::multithread`, its engine in `engines::gargantua`,
// its chain and its rule for the number of threads in `pipelines::gargantua`.
//
// The parts of a detector or an engine proper to one chain are macros,
// invoked in the chain's module: they keep its key type and codec (no
// generic rewrite).
//
// Support: `api` (the `Voracious` trait: `voracious()`, `voracious_mt()`),
// `cache` (cache sizes detected at run time, the thresholds' budgets), the
// key codecs (`pipelines::devour::keys`, the `ravenous::f32` profile...),
// `dev` (the decision trace, feature `v2_trace`, and the switch of the
// rule under test), `testing` (test helpers).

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
// Proofs for the Kani model checker (`make kani`, see `kani.rs`): not in the published package,
// hence the feature (`cfg(kani)` alone is on for every crate of a project that Kani checks).
#[cfg(all(kani, feature = "kani_proofs"))] mod kani;

// The examples of the user documentation, compiled and run by `make test-docs` (docs/ is not in
// the published package, so only under this cfg).
#[cfg(all(doctest, voracious_docs))]
mod docs {
    macro_rules! pages {
        ($($name:ident: $path:literal,)*) => {$(
            #[doc = include_str!(concat!("../docs/", $path))]
            struct $name;
        )*};
    }
    pages!(
        EnStart: "en/01-start.md",
        EnSingle: "en/02-single-thread.md",
        EnMulti: "en/03-multithread.md",
        EnArgsort: "en/04-argsort.md",
        EnFeatures: "en/05-features.md",
        EnGuarantees: "en/06-guarantees.md",
        FrStart: "fr/01-start.md",
        FrSingle: "fr/02-single-thread.md",
        FrMulti: "fr/03-multithread.md",
        FrArgsort: "fr/04-argsort.md",
        FrFeatures: "fr/05-features.md",
        FrGuarantees: "fr/06-guarantees.md",
    );
}

#[cfg(feature = "voracious_multithread")] pub use crate::api::mt::{MtSort, MtSortable};
pub use crate::api::{InPlaceSort, Sort, Sortable, StableSort, Voracious};
pub use crate::pipelines::devour::{devour_sort, DevourSort};
pub use crate::pipelines::famished::{
    famished_sort_by_key, famished_sort_unstable_by_key, SortKey,
};
#[cfg(feature = "argsort")] pub use crate::pipelines::gluttonous::voracious_argsort;
pub use crate::pipelines::ravenous::{ravenous_sort, RavenousSort};

/// Dev only (feature `bench_api`, no dependency): what the benchmarks of
/// `bench-vora/` read and override, as the unit tests see it: the cache sizes
/// and the budget of each decision, the switches of the parameter sweeps.
#[cfg(feature = "bench_api")]
#[doc(hidden)]
pub mod bench_api {
    pub use crate::cache::{
        l2_bytes, page_bytes, reported_l2, reported_levels, Budget, BUDGETS, BUDGET_OVERRIDE,
        L2_OVERRIDE,
    };
    use std::sync::atomic::{AtomicBool, AtomicUsize};

    /// The version of this library (the benchmark reports it).
    pub const VERSION: &str = env!("CARGO_PKG_VERSION");

    /// Records: 11-bit digits in the LSD of `famished` (sweep switch).
    pub fn lsd11() -> &'static AtomicBool { &crate::pipelines::famished::LSD11 }

    /// Records: the four-way merge threshold (sweep switch).
    pub fn four_way_min() -> &'static AtomicUsize { &crate::pipelines::famished::FOUR_WAY_MIN }

    /// The rule under test of `crate::dev::ab` (column "v2 new").
    pub fn new_rule() -> &'static AtomicBool { &crate::dev::ab::NEW_RULE }
}

/// Dev only (features `ab` and `v2_trace`): the decision labels noted
/// since the last call.
#[cfg(all(feature = "ab", feature = "v2_trace"))]
#[doc(hidden)]
pub fn ab_trace_take() -> Vec<&'static str> { crate::dev::trace::take() }

// Dev only (feature `ab`): the A/B entry points of bench-vora's examples
// (`crate::dev::ab_api`), not part of the API.
#[cfg(feature = "ab")]
#[doc(hidden)]
pub use crate::dev::ab_api::*;
