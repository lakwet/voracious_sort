//! # Voracious sort
//!
//! Radix sorts for every primitive type (`bool`, `char`, `u8`, `u16`, `u32`,
//! `u64`, `u128`, `usize`, `i8`, `i16`, `i32`, `i64`, `i128`, `isize`, `f32`,
//! `f64`) and for any element sorted by a key.
//!
//! Version 2.0 is a rewrite of the single-thread sort and a breaking change
//! (see `RELEASES.md`); version 1.2.2 stays available. The multithread sort
//! (`voracious_mt_sort`, feature `voracious_multithread`) is still the one
//! of 1.x, not reworked yet.
//!
//! # Primitive types
//!
//! ```
//! use voracious_radix_sort::RadixSort;
//!
//! let mut v = vec![10i32, -3, 7, 0, -42];
//! v.voracious_sort();
//! assert_eq!(v, vec![-42, -3, 0, 7, 10]);
//!
//! // Floats: the order of `f64::total_cmp` (NaNs of both signs, -0.0 < +0.0).
//! let mut f = vec![2.5f64, -1.0, f64::INFINITY, -0.0, 0.0];
//! f.voracious_sort();
//! assert_eq!(f.iter().map(|x| x.to_bits()).collect::<Vec<_>>(),
//!            [-1.0, -0.0, 0.0, 2.5, f64::INFINITY].iter().map(|x: &f64| x.to_bits()).collect::<Vec<_>>());
//! ```
//!
//! # Any element, by a key
//!
//! ```
//! use voracious_radix_sort::RadixSort;
//!
//! #[derive(Clone, Copy, Debug, PartialEq)]
//! struct Order { price: f32, id: u32 }
//!
//! let mut orders = vec![Order { price: 9.5, id: 1 }, Order { price: 1.25, id: 2 }, Order { price: 9.5, id: 3 }];
//! // Stable: equal keys keep their order.
//! orders.voracious_sort_by_key(|o| o.price);
//! assert_eq!(orders.iter().map(|o| o.id).collect::<Vec<_>>(), vec![2, 1, 3]);
//! // Unstable: equal keys in any order.
//! orders.voracious_sort_unstable_by_key(|o| o.price);
//! assert_eq!(orders[0].id, 2);
//! ```
//!
//! # A key type of your own
//!
//! Encode it into an unsigned integer of the same order:
//!
//! ```
//! use voracious_radix_sort::{RadixSort, SortKey};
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
//! days.voracious_sort_by_key(|d| *d);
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
#[cfg(feature = "voracious_multithread")]
#[cfg(test)]
mod tests;
// The 1.x code: only the multithread sort (peeka) still runs on it, and the
// tests and benchmarks (built with the same feature) compare against it.
#[cfg(feature = "voracious_multithread")] mod v1;
mod v2;

pub use v2::api::{RadixSort, Sortable};
pub use v2::devour::{devour_sort, DevourSort};
pub use v2::famished::{famished_sort_by_key, famished_sort_unstable_by_key, SortKey};
#[cfg(feature = "argsort")] pub use v2::gluttonous::voracious_argsort;
pub use v2::ravenous::{ravenous_sort, RavenousSort};

/// Dev only (feature `bench_api`, no dependency): what the benchmarks of
/// `bench-vora/` read and override, as the unit tests see it: the cache sizes
/// and the budget of each decision, the switches of the parameter sweeps.
#[cfg(feature = "bench_api")]
#[doc(hidden)]
pub mod bench_api {
    pub use crate::v2::cache::{
        l2_bytes, page_bytes, reported_l2, reported_levels, Budget, BUDGETS, BUDGET_OVERRIDE,
        L2_OVERRIDE,
    };
    use std::sync::atomic::{AtomicBool, AtomicUsize};

    /// The version of this library (the benchmark reports it).
    pub const VERSION: &str = env!("CARGO_PKG_VERSION");

    /// Records: 11-bit digits in the LSD of `famished` (sweep switch).
    pub fn lsd11() -> &'static AtomicBool { &crate::v2::famished::LSD11 }

    /// Records: the four-way merge threshold (sweep switch).
    pub fn four_way_min() -> &'static AtomicUsize { &crate::v2::famished::FOUR_WAY_MIN }

    /// The rule under test of `v2::dev::ab` (column "v2 new").
    pub fn new_rule() -> &'static AtomicBool { &crate::v2::dev::ab::NEW_RULE }
}

/// Dev only (feature `ab`, the measuring examples): the cache sizes read on
/// this machine (L2, largest level), in bytes.
#[cfg(feature = "ab")]
#[doc(hidden)]
pub fn ab_cache() -> (usize, usize) { (v2::cache::l2_bytes(), v2::cache::largest_bytes()) }

/// Dev only (feature `ab`): the u16 chain (`narrow16`).
#[cfg(feature = "ab")]
#[doc(hidden)]
pub fn ab_u16_gen(keys: &mut [u16]) { v2::devour::narrow16::nu16::sort(keys) }

/// Dev only (feature `ab`): the i16 chain (`narrow16`).
#[cfg(feature = "ab")]
#[doc(hidden)]
pub fn ab_i16_gen(keys: &mut [i16]) { v2::devour::i16::sort(keys) }

/// Dev only (feature `ab`): the u16 chain of the A/B copy (`ab_copy`).
#[cfg(feature = "ab")]
#[doc(hidden)]
pub fn ab_u16_copy(keys: &mut [u16]) { v2::devour::ab_copy::cu16::sort(keys) }

/// Dev only (feature `ab`): the i16 chain of the A/B copy (`ab_copy`).
#[cfg(feature = "ab")]
#[doc(hidden)]
pub fn ab_i16_copy(keys: &mut [i16]) {
    v2::devour::ab_copy::ci16::sort(v2::devour::keys::bits_of(keys))
}

/// Dev only (feature `ab`): an LSD with the digits given, `(shift, width)`
/// lowest first (the radix grid of `examples/ab_radix.rs`).
#[cfg(feature = "ab")]
#[doc(hidden)]
pub fn ab_lsd_plan(keys: &mut [u32], digits: &[(u32, u32)]) {
    v2::engines::lsd::plan_ab::lsd_plan(keys, digits)
}

/// Dev only (feature `ab`): the u32 LSD engine alone, no detector (the
/// floor of the chain's radix path).
#[cfg(feature = "ab")]
#[doc(hidden)]
pub fn ab_u32_lsd(keys: &mut [u32]) { v2::engines::lsd::wu32::lsd(keys) }

/// Dev only (feature `ab`): the i32 LSD engine alone.
#[cfg(feature = "ab")]
#[doc(hidden)]
pub fn ab_i32_lsd(keys: &mut [i32]) { v2::engines::lsd::wi32::lsd(v2::devour::keys::bits_of(keys)) }

#[cfg(feature = "ab")]
thread_local! {
    static SCRATCH32: std::cell::RefCell<Vec<std::mem::MaybeUninit<u32>>> =
        const { std::cell::RefCell::new(Vec::new()) };
}

/// Dev only (feature `ab`): u32 engines alone, by name (`dlsd`, `roller`;
/// i32 through their signed codec).
#[cfg(feature = "ab")]
#[doc(hidden)]
pub fn ab_u32_engine(name: &str, keys: &mut [u32]) {
    use v2::engines::{dlsd::du32, roller::ru32};
    match name {
        d if d.starts_with("lsdv") => {
            use std::sync::atomic::Ordering::Relaxed;
            v2::engines::lsd::LV.store(d[4..].parse().unwrap_or(0), Relaxed);
            v2::engines::lsd::wu32::lsd(keys);
            v2::engines::lsd::LV.store(0, Relaxed);
        },
        "lsd8" => {
            use std::sync::atomic::Ordering::Relaxed;
            v2::engines::lsd::FORCE_BYTES.store(true, Relaxed);
            v2::engines::lsd::wu32::lsd(keys);
            v2::engines::lsd::FORCE_BYTES.store(false, Relaxed);
        },
        // The byte-digit LSD with its passes beyond the largest cache
        // through per-bucket lines: `lsdnt1` non-temporal stores, `lsdnt2`
        // ordinary stores (`NT`).
        d if d.starts_with("lsdnt") => {
            use std::sync::atomic::Ordering::Relaxed;
            v2::engines::lsd::FORCE_BYTES.store(true, Relaxed);
            v2::engines::lsd::NT.store(d[5..].parse().unwrap_or(0), Relaxed);
            v2::engines::lsd::wu32::lsd(keys);
            v2::engines::lsd::NT.store(0, Relaxed);
            v2::engines::lsd::FORCE_BYTES.store(false, Relaxed);
        },
        // The library chain with `short32`'s scan skipped on wide probes
        // (`v2skip`), its low bound clamped at 0 (`v2bound`), or both.
        // v2netd and its base at the same harness cost (the same stores,
        // all off for `v2off`): the per-call switch stores cost ~20 ns,
        // Asc / Equal at 500 read 1.1-1.3 against plain `v2`.
        // v2on + the DLSD's whole-key LSD handover up to <max> keys
        // (`v2onw<max>`), any 2-pass prefix (`v2onv<max>`), with the layout
        // printed (`v2onp<max>`).
        m if (m.starts_with("v2onw") || m.starts_with("v2onv") || m.starts_with("v2onp")) && m[5..].parse::<usize>().is_ok() => {
            use std::sync::atomic::Ordering::Relaxed;
            v2::devour::AB_WHOLE_MAX.store(m[5..].parse().unwrap(), Relaxed);
            v2::devour::AB_WHOLE_MODE.store(if m.starts_with("v2onw") { 1 } else { 2 }, Relaxed);
            v2::devour::AB_WHOLE_DEBUG.store(m.starts_with("v2onp"), Relaxed);
            v2::devour::AB_PREFIX_VAR.store(m.starts_with("v2onp"), Relaxed);
            v2::devour::AB_DOM_ASIDE.store(true, Relaxed);
            v2::devour::AB_SKIP_SCAN.store(true, Relaxed);
            v2::devour::AB_BOUNDS_FIX.store(true, Relaxed);
            v2::devour::AB_NET_NARROW.store(true, Relaxed);
            devour_sort(keys);
            v2::devour::AB_DOM_ASIDE.store(false, Relaxed);
            v2::devour::AB_SKIP_SCAN.store(false, Relaxed);
            v2::devour::AB_BOUNDS_FIX.store(false, Relaxed);
            v2::devour::AB_NET_NARROW.store(false, Relaxed);
            v2::devour::AB_WHOLE_MAX.store(0, Relaxed);
            v2::devour::AB_WHOLE_DEBUG.store(false, Relaxed);
            v2::devour::AB_PREFIX_VAR.store(false, Relaxed);
        },
        // v2on with the DLSD's 32-bit sample sorted by the network
        // (`v2onn`), and the wide all-equal test (`v2one`).
        m @ ("v2onn" | "v2one" | "v2one2" | "v2onv" | "v2onf" | "v2onc" | "v2best") => {
            let all = m == "v2best";
            use std::sync::atomic::Ordering::Relaxed;
            v2::devour::AB_NET_SAMPLE.store(all || m == "v2onn", Relaxed);
            v2::devour::AB_EQ_MODE.store(if all || m == "v2one" { 1 } else if m == "v2one2" { 2 } else { 0 }, Relaxed);
            v2::devour::AB_PREFIX_VAR.store(all || m == "v2onv", Relaxed);
            v2::devour::AB_FEW4_FAST.store(all || m == "v2onf", Relaxed);
            v2::devour::AB_COUNT4.store(all || m == "v2onc", Relaxed);
            v2::devour::AB_DOM_ASIDE.store(true, Relaxed);
            v2::devour::AB_SKIP_SCAN.store(true, Relaxed);
            v2::devour::AB_BOUNDS_FIX.store(true, Relaxed);
            v2::devour::AB_NET_NARROW.store(true, Relaxed);
            devour_sort(keys);
            v2::devour::AB_DOM_ASIDE.store(false, Relaxed);
            v2::devour::AB_SKIP_SCAN.store(false, Relaxed);
            v2::devour::AB_BOUNDS_FIX.store(false, Relaxed);
            v2::devour::AB_NET_NARROW.store(false, Relaxed);
            v2::devour::AB_NET_SAMPLE.store(false, Relaxed);
            v2::devour::AB_EQ_MODE.store(0, Relaxed);
            v2::devour::AB_PREFIX_VAR.store(false, Relaxed);
            v2::devour::AB_FEW4_FAST.store(false, Relaxed);
            v2::devour::AB_COUNT4.store(false, Relaxed);
        },
        // v2best + the DLSD's handover to the LSD when its prefix takes
        // three digits or more, up to 2048 keys (`AB_WHOLE_MODE` 3), and the
        // short LSD made faster (`AB_LSD_FAST`): v2bw0 = same stores, all
        // off; 1 = handover; 2 = + interleaved sums; 3 = + one lane; 4 =
        // fast LSD only.
        m if m.starts_with("v2bw") && m[4..].parse::<u8>().is_ok() => {
            let k: u8 = m[4..].parse().unwrap();
            use std::sync::atomic::Ordering::Relaxed;
            v2::devour::AB_WHOLE_MAX.store(if (1..=3).contains(&k) { 2048 } else { 0 }, Relaxed);
            v2::devour::AB_WHOLE_MODE.store(3, Relaxed);
            v2::devour::AB_LSD_FAST.store(match k { 2 => 1, 3 | 4 => 3, _ => 0 }, Relaxed);
            v2::devour::AB_NET_SAMPLE.store(true, Relaxed);
            v2::devour::AB_EQ_MODE.store(1, Relaxed);
            v2::devour::AB_PREFIX_VAR.store(true, Relaxed);
            v2::devour::AB_FEW4_FAST.store(true, Relaxed);
            v2::devour::AB_COUNT4.store(true, Relaxed);
            v2::devour::AB_DOM_ASIDE.store(true, Relaxed);
            v2::devour::AB_SKIP_SCAN.store(true, Relaxed);
            v2::devour::AB_BOUNDS_FIX.store(true, Relaxed);
            v2::devour::AB_NET_NARROW.store(true, Relaxed);
            devour_sort(keys);
            v2::devour::AB_DOM_ASIDE.store(false, Relaxed);
            v2::devour::AB_SKIP_SCAN.store(false, Relaxed);
            v2::devour::AB_BOUNDS_FIX.store(false, Relaxed);
            v2::devour::AB_NET_NARROW.store(false, Relaxed);
            v2::devour::AB_NET_SAMPLE.store(false, Relaxed);
            v2::devour::AB_EQ_MODE.store(0, Relaxed);
            v2::devour::AB_PREFIX_VAR.store(false, Relaxed);
            v2::devour::AB_FEW4_FAST.store(false, Relaxed);
            v2::devour::AB_COUNT4.store(false, Relaxed);
            v2::devour::AB_WHOLE_MAX.store(0, Relaxed);
            v2::devour::AB_WHOLE_MODE.store(1, Relaxed);
            v2::devour::AB_LSD_FAST.store(0, Relaxed);
        },
        // The short LSD on the stack, made faster (`lsd8sf<bits>`).
        m if m.starts_with("lsd8sf") && m[6..].parse::<u8>().is_ok() => {
            use std::sync::atomic::Ordering::Relaxed;
            v2::devour::AB_LSD_FAST.store(m[6..].parse().unwrap(), Relaxed);
            ab_u32_engine("lsd8s", keys);
            v2::devour::AB_LSD_FAST.store(0, Relaxed);
        },
        m @ ("v2off" | "v2on") => {
            use std::sync::atomic::Ordering::Relaxed;
            let on = m == "v2on";
            v2::devour::AB_DOM_ASIDE.store(on, Relaxed);
            v2::devour::AB_SKIP_SCAN.store(on, Relaxed);
            v2::devour::AB_BOUNDS_FIX.store(on, Relaxed);
            v2::devour::AB_NET_NARROW.store(on, Relaxed);
            devour_sort(keys);
            v2::devour::AB_DOM_ASIDE.store(false, Relaxed);
            v2::devour::AB_SKIP_SCAN.store(false, Relaxed);
            v2::devour::AB_BOUNDS_FIX.store(false, Relaxed);
            v2::devour::AB_NET_NARROW.store(false, Relaxed);
        },
        "v2skip" | "v2bound" | "v2both" | "v2net" | "v2net1" | "v2net2" | "v2net3" | "v2netl" | "v2netf"
        | "v2netc" | "v2netp" | "v2netlp" | "v2netd" => {
            use std::sync::atomic::Ordering::Relaxed;
            v2::devour::AB_DOM_ASIDE.store(name == "v2netd", Relaxed);
            v2::devour::AB_PREFIX_ILP.store(name == "v2netp" || name == "v2netlp", Relaxed);
            v2::devour::AB_COMP_SMALL.store(name == "v2netc", Relaxed);
            v2::devour::AB_FEW_GATE.store(name == "v2netf", Relaxed);
            v2::devour::AB_SHORT_LSD.store(name == "v2netl" || name == "v2netlp", Relaxed);
            v2::devour::AB_SKIP_SCAN.store(name != "v2bound", Relaxed);
            v2::devour::AB_BOUNDS_FIX.store(name != "v2skip", Relaxed);
            v2::devour::AB_NET_NARROW.store(name.starts_with("v2net"), Relaxed);
            v2::devour::AB_NET_MODE.store(name[5..].parse().unwrap_or(0), Relaxed);
            devour_sort(keys);
            v2::devour::AB_SKIP_SCAN.store(false, Relaxed);
            v2::devour::AB_BOUNDS_FIX.store(false, Relaxed);
            v2::devour::AB_NET_NARROW.store(false, Relaxed);
            v2::devour::AB_NET_MODE.store(0, Relaxed);
            v2::devour::AB_SHORT_LSD.store(false, Relaxed);
            v2::devour::AB_FEW_GATE.store(false, Relaxed);
            v2::devour::AB_COMP_SMALL.store(false, Relaxed);
            v2::devour::AB_PREFIX_ILP.store(false, Relaxed);
            v2::devour::AB_DOM_ASIDE.store(false, Relaxed);
        },
        // `short32` alone with both fixes (wide-probes skip, low bound at 0).
        "step_short32fix" => {
            use std::sync::atomic::Ordering::Relaxed;
            v2::devour::AB_SKIP_SCAN.store(true, Relaxed);
            v2::devour::AB_BOUNDS_FIX.store(true, Relaxed);
            v2::devour::chain32::cu32::ab_step("short32", keys);
            v2::devour::AB_SKIP_SCAN.store(false, Relaxed);
            v2::devour::AB_BOUNDS_FIX.store(false, Relaxed);
        },
        // One test of the chain alone (`step_<test>`, `chain32::ab_step`).
        st if st.starts_with("step_") => v2::devour::chain32::cu32::ab_step(&st[5..], keys),
        "dlsd" => du32::dlsd(keys),
        "dlsd_fa" => v2::engines::dlsd::du32_float_alias::dlsd(keys),
        // Upper bound of a buffer that costs nothing: one scratch kept per
        // thread (measure only, never in the library).
        "dlsdr" => SCRATCH32.with(|s| du32::dlsd_with(keys, &mut s.borrow_mut())),
        // rollercoaster2 (Axelle's MSD by cache-sized pieces, prototype).
        "roller2" => roller2(keys),
        // First passes alone, `bits`-bit digit: `p_flag<bits>` the current
        // rollercoaster's (key by key), `p_r2a<bits>` / `p_r2s<bits>`
        // rollercoaster2's (buffer without copy back / ska in place).
        p if p.starts_with("p_scat") => one_scatter_pass(keys, p[6..].parse().unwrap_or(8)),
        p if p.starts_with("p_flag") => {
            let bits = p[6..].parse().unwrap_or(8);
            first_pass_flag(keys, bits);
            check_first_pass(keys, bits);
        },
        // rollercoaster2 by fixed blocks (`p_blk<bits>`, `p_blkn<bits>` with
        // non-temporal block writes): first pass alone.
        p if p.starts_with("p_blk") => {
            let nt = p.starts_with("p_blkn");
            let bits = p[if nt { 6 } else { 5 }..].parse().unwrap_or(8);
            first_pass_blocks(keys, bits, nt);
            if nt {
                v2::engines::lsd::stream_fence();
            }
            check_first_pass(keys, bits);
        },
        p if p.starts_with("p_r2") => {
            use std::sync::atomic::Ordering::Relaxed;
            let bits: u32 = p[5..].parse().unwrap_or(8);
            let m = &p[4..5];
            R2_BITS.store(bits, Relaxed);
            R2_PASS_ONLY.store(true, Relaxed);
            // n: buffer + non-temporal; t: ska in place + non-temporal.
            R2_NT.store(m == "n" || m == "t", Relaxed);
            roller2_w(keys, m == "a" || m == "n", false, false, m == "s" || m == "t");
            if m == "n" || m == "t" {
                v2::engines::lsd::stream_fence();
            }
            R2_NT.store(false, Relaxed);
            R2_PASS_ONLY.store(false, Relaxed);
            R2_BITS.store(0, Relaxed);
            check_first_pass(keys, bits);
        },
        // rollercoaster2 reshaped: a = no copy back, b = 11-bit digit,
        // c = oversize buckets split again (`roller2_<letters>`).
        r if r.starts_with("roller2_") => {
            let m = &r[8..];
            roller2_w(keys, m.contains('a'), m.contains('b'), m.contains('c'), m.contains('s'));
        },
        // The light LSD (up to 4096 keys; beyond, the library).
        "lsdlight" => {
            if keys.len() <= LIGHT_LSD_KEYS {
                lsd_light(keys, 0);
            } else {
                devour_sort(keys);
            }
        },
        // lsd8s with the interleaved prefix sums.
        "lsd8sp" => {
            use std::sync::atomic::Ordering::Relaxed;
            v2::devour::AB_PREFIX_ILP.store(true, Relaxed);
            ab_u32_engine("lsd8s", keys);
            v2::devour::AB_PREFIX_ILP.store(false, Relaxed);
            v2::devour::AB_DOM_ASIDE.store(false, Relaxed);
        },
        // The stack DLSD of the chain alone, interleaved prefix sums or not.
        "dlsd32" => v2::engines::dlsd::s32u::dlsd(keys),
        "dlsd32n" => {
            use std::sync::atomic::Ordering::Relaxed;
            v2::devour::AB_NET_SAMPLE.store(true, Relaxed);
            v2::engines::dlsd::s32u::dlsd(keys);
            v2::devour::AB_NET_SAMPLE.store(false, Relaxed);
        },
        // dlsd32 with its phases timed (marks summed; printed every 20000
        // calls): measure only.
        "dlsdprof" => {
            use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
            static CALLS: AtomicU64 = AtomicU64::new(0);
            v2::devour::AB_PROF.store(true, Relaxed);
            v2::engines::dlsd::s32u::dlsd(keys);
            v2::devour::AB_PROF.store(false, Relaxed);
            if CALLS.fetch_add(1, Relaxed) % 20000 == 19999 {
                eprintln!("PROF n {}{}", keys.len(), v2::devour::ab_prof_dump());
            }
        },
        "dlsd32p" => {
            use std::sync::atomic::Ordering::Relaxed;
            v2::devour::AB_PREFIX_ILP.store(true, Relaxed);
            v2::engines::dlsd::s32u::dlsd(keys);
            v2::devour::AB_PREFIX_ILP.store(false, Relaxed);
            v2::devour::AB_DOM_ASIDE.store(false, Relaxed);
        },
        // The byte LSD with its buffer on the stack (up to 1024 keys).
        "lsd8s" => {
            use std::sync::atomic::Ordering::Relaxed;
            v2::engines::lsd::FORCE_BYTES.store(true, Relaxed);
            v2::engines::lsd::wu32::lsd_stack(keys);
            v2::engines::lsd::FORCE_BYTES.store(false, Relaxed);
        },
        // The byte LSD with its buffer kept between calls: the upper bound of
        // what a buffer on the stack could save (measure only).
        "lsd8r" => {
            use std::sync::atomic::Ordering::Relaxed;
            v2::engines::lsd::FORCE_BYTES.store(true, Relaxed);
            SCRATCH32.with(|s| v2::engines::lsd::wu32::lsd_encoded(keys, &mut s.borrow_mut()));
            v2::engines::lsd::FORCE_BYTES.store(false, Relaxed);
        },
        "dlsds" => v2::engines::dlsd::su32::dlsd(keys),
        "pack" => v2::engines::lsd::ab_packed(keys),
        d if d.starts_with("dv") => {
            use std::sync::atomic::Ordering::Relaxed;
            v2::engines::dlsd::su32x::DV.store(d[2..].parse().unwrap_or(0), Relaxed);
            v2::engines::dlsd::su32x::dlsd(keys);
            v2::engines::dlsd::su32x::DV.store(0, Relaxed);
        },
        "rollo" => v2::engines::roller_ab::ou32::roller(keys),
        // The reduced-buffer LSD when the span fits 24 bits, else the library
        // (`rb`); the same kernel with a full buffer (`rbf`).
        "rb" | "rbf" => {
            if !v2::engines::lsd::reduced_ab::sort_short_span(keys, name == "rb") {
                devour_sort(keys);
            }
        },
        _ => ru32::roller(keys),
    }
}

/// Dev only (feature `ab`): f32 engines alone, by name, in the total order:
/// the float-codec engines (`lsd`, `dlsd`, `roller`: the codec fused into
/// their passes), or `u_<name>` the u32 code on the encoded keys (one pass
/// each way): `u_chain` the whole u32 chain, `u_<engine>` a u32 engine
/// (`ab_u32_engine`). Anything else: the library.
#[cfg(feature = "ab")]
#[doc(hidden)]
pub fn ab_f32_engine(name: &str, keys: &mut [f32]) {
    use v2::engines::{dlsd::d32, lsd::w32, roller::r32};
    use v2::ravenous::f32_bits::{bits, decode, encode};
    let b = bits(keys);
    match name {
        // Dispatch cost (measure only): first arm / last arm.
        "nop_first" => {
            std::hint::black_box(&b);
        },
        "lsd" => w32::lsd(b),
        "dlsd" => d32::dlsd(b),
        "dlsd_ia" => v2::engines::dlsd::d32_int_alias::dlsd(b),
        "roller" => r32::roller(b),
        // The u32 chain on the raw bits, no encoding (raw order: positives
        // right, negatives reversed): `raw_split` sorts each sign apart
        // (negatives first, then reversed), `raw_whole` sorts all then moves
        // the reversed negative block to the front.
        "raw_split" | "raw_whole" => {
            let neg = b.iter().filter(|&&k| k >> 31 == 1).count();
            let pos = b.len() - neg;
            if neg == 0 {
                devour_sort(b);
            } else if name == "raw_split" {
                let mut i = 0;
                for j in 0..b.len() {
                    if b[j] >> 31 == 1 {
                        b.swap(i, j);
                        i += 1;
                    }
                }
                let (n, p) = b.split_at_mut(neg);
                devour_sort(n);
                n.reverse();
                devour_sort(p);
            } else {
                devour_sort(b);
                b[pos..].reverse();
                b.rotate_left(pos);
            }
        },
        // raw_split with a branchless partition (always swap, advance on a
        // negative key), each side through the u32 chain.
        "raw_split2" => {
            let mut i = 0;
            for j in 0..b.len() {
                let x = b[j];
                b[j] = b[i];
                b[i] = x;
                i += (x >> 31) as usize;
            }
            let (n, p) = b.split_at_mut(i);
            devour_sort(n);
            n.reverse();
            devour_sort(p);
        },
        // raw_auto: one pass for the negatives' count and each sign's
        // span (min, max, varying low bits); split by sign when each side
        // needs at least <gain> bits fewer than the whole (`raw_auto<gain>`,
        // 4 by default; the sign makes the middle gap: F16 / BF16 upcasts,
        // Bimodal), else raw_i32.
        a if a.starts_with("raw_auto") => {
            let gain = a[8..].parse().unwrap_or(4);
            if raw_split_pays(b, gain) {
                ab_f32_engine("raw_split", keys);
            } else {
                ab_f32_engine("raw_i32", keys);
            }
        },
        // An i32 engine alone on the raw bits (no chain, no encoding), the
        // negative block reversed after: `raw_e_<engine>` (ab_i32_engine).
        e if e.starts_with("raw_e_") => {
            // SAFETY: u32 and i32 have the same size and alignment.
            let s = unsafe { std::slice::from_raw_parts_mut(b.as_mut_ptr().cast::<i32>(), b.len()) };
            ab_i32_engine(&e[6..], s);
            let neg = s.partition_point(|&x| x < 0);
            s[..neg].reverse();
        },
        // raw_i32 without the counting pass: once sorted the negatives
        // lead, their count is found by a binary search.
        "raw_i32b" => raw_i32_sorted(b),
        // raw_int: keys that are integers once scaled by 2^s (s from 0 to
        // GRID_MAX_SHIFT: counts, ratings, grids of 0.5 / 0.25...) sorted as
        // i32 integers (the chain's range paths), converted back exactly;
        // else raw_i32b. Idea of blazing-radix (integer-valued floats),
        // written our own way: a sample picks the scale, the full pass
        // converts in place and undoes what it converted on the first key
        // that does not fit (no work lost but that pass).
        "raw_int" => {
            if !int_valued_sort(b) {
                raw_i32_sorted(b);
            }
        },
        // raw_auto with the sign statistics read 8 keys per round in lanes
        // (negatives counted in the same pass), raw_i32b when not split.
        a if a.starts_with("rawb_auto") => {
            let gain = a[9..].parse().unwrap_or(4);
            let st = sign_stats(b.iter().copied());
            if st.split_pays(gain) {
                raw_split_known(b, st.neg);
            } else {
                raw_i32_sorted(b);
            }
        },
        // rawc_cut<cut>: split by sign when each side spans at most <cut>
        // bits (F16 / BF16 upcasts, Bimodal, grids; not the wide sides of
        // uniform or normal keys). A spread sample can only see sides
        // narrower than they are: when it finds them narrow, the exact pass
        // confirms before the split (no work lost on a wrong sample).
        c if c.starts_with("rawc_cut") => {
            let cut = c[8..].parse().unwrap_or(16);
            if b.len() >= 64 {
                let step = b.len() / 64;
                let sample = sign_stats((0..64).map(|i| b[i * step]));
                if sample.narrow_sides(cut) {
                    let st = sign_stats(b.iter().copied());
                    if st.narrow_sides(cut) {
                        raw_split_known(b, st.neg);
                        return;
                    }
                }
            }
            raw_i32_sorted(b);
        },
        // rawd_cut<cut>: rawc_cut from 2^16 keys only (below, the split
        // never paid), the exact statistics read during the partition
        // itself (no pass of their own); a sample wrong about narrow sides
        // costs the partition pass, the i32 chain then sorts the whole.
        c if c.starts_with("rawd_cut") => {
            if !split_if_narrow(b, c[8..].parse().unwrap_or(16)) {
                raw_i32_sorted(b);
            }
        },
        // raw_eq: all keys equal (one tight pass that stops at the first
        // difference, before anything else: Axelle's rule) -> done; else
        // raw_i32b.
        "raw_eq" => {
            if !all_equal(b) {
                raw_i32_sorted(b);
            }
        },
        // raw_combo: the f32 inspection assembled, in this order: all equal
        // (done); integer-valued keys below 2^14 (`raw_int`, its order
        // check first); sides narrow by sign from 2^16 (`rawd_cut16`);
        // else raw_i32b.
        "raw_combo" => {
            if all_equal(b) || int_valued_sort(b) || split_if_narrow(b, 16) {
                return;
            }
            raw_i32_sorted(b);
        },
        // raw_hook: the f32 inspection inside the i32 chain (Axelle's order,
        // 2026-12-07): the chain's order steps first (constant, reversed,
        // sorted, short tail: tested once), then raw_int below 2^14 and the
        // narrow-sides split from 2^16, then the rest of the chain; the
        // negative block reversed unless a hook step sorted in the float
        // order itself.
        "raw_hook" => raw_hooked(b, 0, false),
        // The f32 chain instance (the inspection compiled in, no copy
        // called through a pointer); `raw_chain_eq`: raw_eq's check first.
        "raw_chain" => raw_chain(b, false),
        "raw_chain_eq" => raw_chain(b, true),
        // raw_chain_sp with short32's fixes on (wide-probes scan skip, low
        // bound at 0, narrow probes to the networks): `raw_chain_x`.
        "raw_chain_x" => {
            use std::sync::atomic::Ordering::Relaxed;
            SPECIALS_ON.store(true, Relaxed);
            v2::devour::AB_SKIP_SCAN.store(true, Relaxed);
            v2::devour::AB_BOUNDS_FIX.store(true, Relaxed);
            v2::devour::AB_NET_NARROW.store(true, Relaxed);
            raw_chain(b, true);
            v2::devour::AB_SKIP_SCAN.store(false, Relaxed);
            v2::devour::AB_BOUNDS_FIX.store(false, Relaxed);
            v2::devour::AB_NET_NARROW.store(false, Relaxed);
            SPECIALS_ON.store(false, Relaxed);
        },
        // raw_chain_x without the wide-probes scan skip (`_y`), with the
        // hook doing nothing (`_xh`), both (`_yh`).
        m @ ("raw_chain_y" | "raw_chain_xh" | "raw_chain_yh") => {
            use std::sync::atomic::Ordering::Relaxed;
            SPECIALS_ON.store(true, Relaxed);
            HOOK_OFF.store(m.ends_with('h'), Relaxed);
            v2::devour::AB_SKIP_SCAN.store(!m.contains('y'), Relaxed);
            v2::devour::AB_BOUNDS_FIX.store(true, Relaxed);
            v2::devour::AB_NET_NARROW.store(true, Relaxed);
            raw_chain(b, true);
            v2::devour::AB_SKIP_SCAN.store(false, Relaxed);
            v2::devour::AB_BOUNDS_FIX.store(false, Relaxed);
            v2::devour::AB_NET_NARROW.store(false, Relaxed);
            HOOK_OFF.store(false, Relaxed);
            SPECIALS_ON.store(false, Relaxed);
        },
        // The f32 hook alone (its cost when it does not sort; measure only,
        // run cold without CHECK): `hk_all` the whole hook, `hk_sp` the
        // specials test, `hk_int` the integer test.
        m @ ("hk_allf" | "hk_alll") => {
            f32_x_switches(true, true, if m == "hk_alll" { 1000 } else { 0 }, 4096);
            // SAFETY: u32 and i32 have the same size and alignment.
            let s = unsafe { std::slice::from_raw_parts_mut(b.as_mut_ptr().cast::<i32>(), b.len()) };
            std::hint::black_box(ab_f32_hook(s));
            f32_x_switches(false, false, 0, 4096);
        },
        "hk_stat" => {
            let v = &b[..64];
            let neg = v.iter().filter(|&&x| x >> 31 == 1).count();
            let mut tops: Vec<u32> = v.iter().map(|&x| x >> 24).collect();
            tops.sort_unstable();
            tops.dedup();
            let mut d: Vec<u32> = v.to_vec();
            d.sort_unstable();
            d.dedup();
            let mut e: Vec<u32> = v.iter().map(|&x| (x >> 23) & 0xFF).collect();
            e.sort_unstable();
            e.dedup();
            let emin = v.iter().map(|&x| (x >> 23) & 0xFF).min().unwrap();
            let emax = v.iter().map(|&x| (x >> 23) & 0xFF).max().unwrap();
            let eqn = (1..64).filter(|&i| v[i] == v[i - 1]).count();
            eprintln!("STAT n {} neg {} tops {} exps {} distinct {} erange {} eqn {}", b.len(), neg, tops.len(), e.len(), d.len(), emax - emin, eqn);
        },
        "hk_tops" => {
            // SAFETY: u32 and i32 have the same size and alignment.
            let s = unsafe { std::slice::from_raw_parts_mut(b.as_mut_ptr().cast::<i32>(), b.len()) };
            std::hint::black_box((few_tops_unordered(s, 1000), few_tops_unordered(s, 2000)));
        },
        m @ ("hk_all" | "hk_sp" | "hk_int") => {
            use std::sync::atomic::Ordering::Relaxed;
            SPECIALS_ON.store(true, Relaxed);
            // SAFETY: u32 and i32 have the same size and alignment.
            let s = unsafe { std::slice::from_raw_parts_mut(b.as_mut_ptr().cast::<i32>(), b.len()) };
            let r = match m {
                "hk_all" => ab_f32_hook(s),
                "hk_sp" => specials_aside_sort(b),
                _ => int_valued_sort_with(b, false),
            };
            std::hint::black_box(r);
            SPECIALS_ON.store(false, Relaxed);
        },
        // raw_chain_x with int_gate (`_xf`); `hk_intf`: int_gate's test alone.
        "raw_chain_xf" => {
            f32_x_switches(true, true, 0, 4096);
            raw_chain(b, true);
            f32_x_switches(false, false, 0, 4096);
        },
        // raw_chain_xf with the small LSD in the hook: `raw_chain_xl<top>`
        // (`_xl8`: at most 8 top bytes), up to 4096 keys; `_xm<top>`: up to
        // 1024 keys.
        m if (m.starts_with("raw_chain_xl") || m.starts_with("raw_chain_xm")) && m[12..].parse::<u32>().is_ok() => {
            let max = if m.starts_with("raw_chain_xm") { 1024 } else { 4096 };
            f32_x_switches(true, true, m[12..].parse().unwrap(), max);
            raw_chain(b, true);
            f32_x_switches(false, false, 0, 4096);
        },
        // raw_chain_xf with the byte LSD chosen at the engine point of the
        // chain (`raw_chain_xe<span>`: exponent span limit).
        // `raw_chain_xr`: exponent span 24, from 601 to 4096 keys only.
        // `raw_chain_xs`: from 257 keys with the distinct estimate;
        // `raw_chain_xt`: xr with the distinct estimate.
        // raw_chain_xs + large-array fixes (`raw_chain_xz<bits>`, same stores
        // for every bit set): 1 = rollercoaster from 2^21 keys, 2 = from
        // 2^19, 4 = in-place repair of nearly sorted keys, 8 = wide all-equal.
        // 8 = the chain's all-equal check (16 accumulators) instead of the
        // one before it, 16 = no sign split on an ordered sample, 32 = no
        // sign split, 64 = the signed byte LSD gate up to 32768 keys, 128 =
        // integer-valued keys converted up to 2^17 keys.
        m if m.starts_with("raw_chain_xz") && m[12..].parse::<u16>().is_ok() => {
            use std::sync::atomic::Ordering::Relaxed;
            let k: u16 = m[12..].parse().unwrap();
            let roll = if k & 2 != 0 { 1 << 19 } else if k & 1 != 0 { 1 << 21 } else { 0 };
            v2::devour::AB_F32_ROLLER_MIN.store(roll, Relaxed);
            v2::devour::AB_REPAIR_INPLACE.store(k & 4 != 0, Relaxed);
            v2::devour::AB_EQ_MODE.store(if k & 8 != 0 { 1 } else { 0 }, Relaxed);
            F32_NO_EQ_FIRST.store(k & 8 != 0, Relaxed);
            F32_SPLIT_ORDER_SKIP.store(k & 16 != 0, Relaxed);
            F32_SPLIT_OFF.store(k & 32 != 0, Relaxed);
            F32_INT_MAX_BIG.store(k & 128 != 0, Relaxed);
            v2::devour::AB_CHUNK_LSD.store(k & 256 != 0, Relaxed);
            v2::devour::AB_CHUNK_NAN.store(k & 1024 != 0, Relaxed);
            F32_EQ_WIDE.store(k & 512 != 0, Relaxed);
            // raw_chain_xs, its LSD gate up to 32768 keys with bit 64, to
            // 262144 with bit 256 alone.
            LSD_MIN.store(257, Relaxed);
            let max = if k & 64 != 0 { 32_768 } else if k & 256 != 0 { 262_144 } else { 4096 };
            LSD_MAX.store(max, Relaxed);
            LSD_DISTINCT.store(true, Relaxed);
            ab_f32_engine("raw_chain_xe24", keys);
            LSD_DISTINCT.store(false, Relaxed);
            LSD_MIN.store(64, Relaxed);
            LSD_MAX.store(usize::MAX, Relaxed);
            v2::devour::AB_F32_ROLLER_MIN.store(0, Relaxed);
            v2::devour::AB_REPAIR_INPLACE.store(false, Relaxed);
            v2::devour::AB_EQ_MODE.store(0, Relaxed);
            F32_NO_EQ_FIRST.store(false, Relaxed);
            F32_SPLIT_ORDER_SKIP.store(false, Relaxed);
            F32_SPLIT_OFF.store(false, Relaxed);
            F32_INT_MAX_BIG.store(false, Relaxed);
            v2::devour::AB_CHUNK_LSD.store(false, Relaxed);
            v2::devour::AB_CHUNK_NAN.store(false, Relaxed);
            F32_EQ_WIDE.store(false, Relaxed);
        },
        // The 2.1.8 candidate, per architecture (`raw_chain_cand`): ARM =
        // rollercoaster from 2^21 + repair + grids as integers + signed LSD
        // gate from 64k (NaN rule below) ; x86 = rollercoaster + repair +
        // signed LSD gate (from the light chain's end).
        "raw_chain_cand" => {
            // ARM: 1 + 4 + 128 + 256 + 512 + 1024; x86: 4 + 256, no rollercoaster (gros intel 10M 42/3/1 -> 34/4/8 with it: TLB) (a
            // fixed name: no allocation per call).
            let name = if cfg!(target_arch = "aarch64") { "raw_chain_xz1925" } else { "raw_chain_xz260" };
            ab_f32_engine(name, keys);
        },
        // raw_chain_xz<bits> with its phases timed (`f32prof<bits>`; sums
        // printed every 64 calls: m3 all-equal, m4 chain, m5 reversal from
        // the start; m0 order steps, m1 hook, m2 path from the chain's
        // start).
        m if m.starts_with("f32prof") && m[7..].parse::<u16>().is_ok() => {
            use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
            static CALLS: AtomicU64 = AtomicU64::new(0);
            v2::devour::AB_PROF.store(true, Relaxed);
            ab_f32_engine(&format!("raw_chain_xz{}", &m[7..]), keys);
            v2::devour::AB_PROF.store(false, Relaxed);
            if CALLS.fetch_add(1, Relaxed) % 64 == 63 {
                let c: Vec<u64> =
                    v2::inspect::near_sorted::AB_REPAIR_COUNTS.iter().map(|a| a.swap(0, Relaxed) / 64).collect();
                eprintln!("PROF n {}{} repair {:?}", keys.len(), v2::devour::ab_prof_dump(), c);
            }
        },
        // The all-equal check alone, wide form, no switch stores (`raw_eqw`):
        // the floor of the Equal cells without the harness.
        "raw_eqw" => {
            F32_EQ_WIDE.store(true, std::sync::atomic::Ordering::Relaxed);
            std::hint::black_box(all_equal(b));
            F32_EQ_WIDE.store(false, std::sync::atomic::Ordering::Relaxed);
        },
        m @ ("raw_chain_xs" | "raw_chain_xt") => {
            use std::sync::atomic::Ordering::Relaxed;
            LSD_MIN.store(if m == "raw_chain_xs" { 257 } else { 601 }, Relaxed);
            LSD_MAX.store(4096, Relaxed);
            LSD_DISTINCT.store(true, Relaxed);
            ab_f32_engine("raw_chain_xe24", keys);
            LSD_DISTINCT.store(false, Relaxed);
            LSD_MIN.store(64, Relaxed);
            LSD_MAX.store(usize::MAX, Relaxed);
        },
        "raw_chain_xr" => {
            use std::sync::atomic::Ordering::Relaxed;
            LSD_MIN.store(601, Relaxed);
            LSD_MAX.store(4096, Relaxed);
            ab_f32_engine("raw_chain_xe24", keys);
            LSD_MIN.store(64, Relaxed);
            LSD_MAX.store(usize::MAX, Relaxed);
        },
        m if m.starts_with("raw_chain_xe") && m[12..].parse::<u32>().is_ok() => {
            use std::sync::atomic::Ordering::Relaxed;
            LSD_EXP_SPAN.store(m[12..].parse().unwrap(), Relaxed);
            f32_x_switches(true, true, 0, 4096);
            v2::devour::AB_ENGINE_LSD.store(true, Relaxed);
            raw_chain(b, true);
            v2::devour::AB_ENGINE_LSD.store(false, Relaxed);
            f32_x_switches(false, false, 0, 4096);
        },
        "hk_intf" => {
            use std::sync::atomic::Ordering::Relaxed;
            INT_FAST.store(true, Relaxed);
            std::hint::black_box(int_valued_sort_with(b, false));
            INT_FAST.store(false, Relaxed);
        },
        // raw_chain_x with the composite test of the DLSD from 257 keys.
        "raw_chain_xk" => {
            use std::sync::atomic::Ordering::Relaxed;
            v2::devour::AB_COMP_SMALL.store(true, Relaxed);
            ab_f32_engine("raw_chain_x", keys);
            v2::devour::AB_COMP_SMALL.store(false, Relaxed);
            v2::devour::AB_PREFIX_ILP.store(false, Relaxed);
            v2::devour::AB_DOM_ASIDE.store(false, Relaxed);
        },
        // raw_chain_x with the integer-valued keys counted directly.
        "raw_chain_xc" => {
            use std::sync::atomic::Ordering::Relaxed;
            INT_COUNT_ON.store(true, Relaxed);
            ab_f32_engine("raw_chain_x", keys);
            INT_COUNT_ON.store(false, Relaxed);
        },
        // raw_chain_sp with the small arrays' engine chosen in the hook.
        m if m.starts_with("raw_chain_s") && m[11..].parse::<u8>().is_ok() => {
            use std::sync::atomic::Ordering::Relaxed;
            SPECIALS_ON.store(true, Relaxed);
            SMALL_ENGINE.store(m[11..].parse().unwrap_or(1), Relaxed);
            raw_chain(b, true);
            SMALL_ENGINE.store(0, Relaxed);
            SPECIALS_ON.store(false, Relaxed);
        },
        // raw_chain_eq with the signed zeros and NaNs set aside in the hook.
        "raw_chain_sp" => {
            use std::sync::atomic::Ordering::Relaxed;
            SPECIALS_ON.store(true, Relaxed);
            raw_chain(b, true);
            SPECIALS_ON.store(false, Relaxed);
        },
        // The hook doing nothing: the cost of the hooked copy of the chain.
        "raw_hook0" => raw_hooked(b, usize::MAX, false),
        // raw_hook with raw_eq's all-equal check first and raw_int from
        // 2048 keys only.
        "raw_hook2" => {
            if !all_equal(b) {
                raw_hooked(b, 2048, false);
            }
        },
        // The i32 chain on the raw bits (its sign flip fused in its passes):
        // negatives first in reverse order (-0 first), positives in order;
        // only the negative block is reversed, no rotation.
        "raw_i32" => {
            let neg = b.iter().filter(|&&k| k >> 31 == 1).count();
            // SAFETY: u32 and i32 have the same size and alignment.
            let s = unsafe { std::slice::from_raw_parts_mut(b.as_mut_ptr().cast::<i32>(), b.len()) };
            devour_sort(s);
            s[..neg].reverse();
        },
        u if u.starts_with("u_") => {
            b.iter_mut().for_each(|k| *k = encode(*k));
            if u == "u_chain" {
                devour_sort(b);
            } else {
                ab_u32_engine(&u[2..], b);
            }
            b.iter_mut().for_each(|k| *k = decode(*k));
        },
        "nop_last" => {
            std::hint::black_box(&b);
        },
        _ => ravenous_sort(keys),
    }
}

/// Dev only (feature `ab`): whether sorting each sign apart narrows the
/// keys by `gain` bits or more: bits of a span once its constant low bits
/// are dropped, each sign against the whole (in the i32 order of the raw
/// bits).
#[cfg(feature = "ab")]
fn raw_split_pays(b: &[u32], gain: u32) -> bool {
    // Branchless and in registers (an array indexed by the sign made a
    // store-to-load chain per key: 2 ns per key): each key enters both
    // signs' folds, masked to a neutral value on the other sign.
    let (mut lo0, mut hi0, mut or0, mut and0) = (u32::MAX, 0u32, 0u32, u32::MAX);
    let (mut lo1, mut hi1, mut or1, mut and1) = (u32::MAX, 0u32, 0u32, u32::MAX);
    for &k in b {
        let n = ((k as i32) >> 31) as u32; // all ones on a negative key
        let p = !n;
        lo0 = lo0.min(k | n);
        hi0 = hi0.max(k & p);
        or0 |= k & p;
        and0 &= k | n;
        lo1 = lo1.min(k | p);
        hi1 = hi1.max(k & n);
        or1 |= k & n;
        and1 &= k | p;
    }
    let (lo, hi, or, and) = ([lo0, lo1], [hi0, hi1], [or0, or1], [and0, and1]);
    if hi[0] < lo[0] || hi[1] < lo[1] {
        return false;
    }
    let bits = |span: u32, varying: u32| {
        let tz = varying.trailing_zeros().min(31);
        32 - (span >> tz).leading_zeros()
    };
    let side = |s: usize| bits(hi[s] - lo[s], or[s] ^ and[s]);
    // The whole in the i32 order: from the most negative raw key (largest
    // negative as i32 is lo[1] as i32) to the largest positive.
    let whole_span = (hi[0] as i32).wrapping_sub(lo[1] as i32) as u32;
    let whole = bits(whole_span, (or[0] | or[1]) ^ (and[0] & and[1]));
    side(0).max(side(1)) + gain <= whole
}

/// Dev only (feature `ab`): whether every key equals the first, read by
/// blocks of 16 (vectorised) and stopped at the first block that differs.
#[cfg(feature = "ab")]
fn all_equal(b: &[u32]) -> bool {
    let Some(&first) = b.first() else { return true };
    if F32_EQ_WIDE.load(std::sync::atomic::Ordering::Relaxed) {
        // Blocks of 64 keys folded (vectorised), 16 blocks per test.
        if b[b.len() - 1] != first || b[b.len() / 2] != first {
            return false;
        }
        let (blocks, rest) = b.as_chunks::<64>();
        for group in blocks.chunks(16) {
            let mut acc = 0u32;
            for block in group {
                acc |= block.iter().fold(0, |a, &k| a | (k ^ first));
            }
            if acc != 0 {
                return false;
            }
        }
        return rest.iter().all(|&k| k == first);
    }
    let (blocks, rest) = b.as_chunks::<16>();
    for block in blocks {
        if block.iter().fold(0, |acc, &k| acc | (k ^ first)) != 0 {
            return false;
        }
    }
    rest.iter().all(|&k| k == first)
}

/// Dev only (feature `ab`): `rawd_cut<cut>` (from `SPLIT_MIN_KEYS` keys, a
/// spread sample of narrow sides, then the partition with the exact
/// statistics); true when it sorted the keys. When the exact statistics
/// say no, the keys are left partitioned by sign (any order is fine for
/// the i32 chain that sorts them next).
#[cfg(feature = "ab")]
fn split_if_narrow(b: &mut [u32], cut: u32) -> bool {
    if b.len() < SPLIT_MIN_KEYS {
        return false;
    }
    let step = b.len() / 64;
    if !sign_stats((0..64).map(|i| b[i * step])).narrow_sides(cut) {
        return false;
    }
    let st = partition_stats(b);
    if !st.narrow_sides(cut) {
        return false;
    }
    let (n, p) = b.split_at_mut(st.neg);
    devour_sort(n);
    n.reverse();
    devour_sort(p);
    true
}

#[cfg(feature = "ab")]
thread_local! {
    /// Dev only (feature `ab`): set by `ab_f32_hook` when it sorted the keys
    /// in the float total order (nothing left to reverse).
    static F32_FLOAT_ORDER: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Dev only (feature `ab`): the float inspection of the f32 chain instance
/// (`chain32::cf32`), called after its order steps on the raw bits read as
/// i32: integer-valued keys (`raw_int`, its order checks left to the
/// chain), then narrow sides by sign from 2^16 keys; true when it sorted.
#[cfg(feature = "ab")]
pub(crate) fn ab_f32_hook(a: &mut [i32]) -> bool {
    if HOOK_OFF.load(std::sync::atomic::Ordering::Relaxed) {
        return false;
    }
    // SAFETY: i32 and u32 have the same size and alignment.
    let u = unsafe { std::slice::from_raw_parts_mut(a.as_mut_ptr().cast::<u32>(), a.len()) };
    if SPECIALS_ON.load(std::sync::atomic::Ordering::Relaxed) && specials_aside_sort(u) {
        F32_FLOAT_ORDER.with(|f| f.set(true));
        return true;
    }
    if int_valued_sort_with(u, false) {
        F32_FLOAT_ORDER.with(|f| f.set(true));
        return true;
    }
    let top = SMALL_LSD_TOP.load(std::sync::atomic::Ordering::Relaxed);
    if top != 0 && u.len() <= SMALL_LSD_MAX.load(std::sync::atomic::Ordering::Relaxed) && few_tops_unordered(a, top) {
        small_lsd(a);
        return true;
    }
    let mode = SMALL_ENGINE.load(std::sync::atomic::Ordering::Relaxed);
    if mode != 0 && u.len() <= SMALL_ENGINE_MAX {
        small_engine(a, mode);
        return true;
    }
    if u.len() < SPLIT_MIN_KEYS || F32_SPLIT_OFF.load(std::sync::atomic::Ordering::Relaxed) {
        return false;
    }
    let step = u.len() / 64;
    if F32_SPLIT_ORDER_SKIP.load(std::sync::atomic::Ordering::Relaxed) {
        // Float total order on the raw bits.
        let ord = |k: u32| k ^ ((((k as i32) >> 31) as u32) | 0x8000_0000);
        let mut turns = 0;
        let mut dir = 0i8;
        for i in 1..64 {
            let (a, b) = (ord(u[(i - 1) * step]), ord(u[i * step]));
            let d = (b > a) as i8 - (b < a) as i8;
            if d != 0 && d != dir {
                turns += (dir != 0) as usize;
                dir = d;
            }
        }
        if turns <= 12 {
            return false;
        }
    }
    if !sign_stats((0..64).map(|i| u[i * step])).narrow_sides(16) {
        return false;
    }
    // The partition changes the order the chain's steps learnt: the keys
    // are sorted here whatever the exact statistics say.
    let st = partition_stats(u);
    if st.narrow_sides(16) {
        // The f32 chain's rollercoaster rule (dev) stays out of the u32
        // chain that sorts each side.
        let roll = v2::devour::AB_F32_ROLLER_MIN.swap(0, std::sync::atomic::Ordering::Relaxed);
        let (n, p) = u.split_at_mut(st.neg);
        devour_sort(n);
        n.reverse();
        devour_sort(p);
        v2::devour::AB_F32_ROLLER_MIN.store(roll, std::sync::atomic::Ordering::Relaxed);
    } else {
        raw_i32_sorted(u);
    }
    F32_FLOAT_ORDER.with(|f| f.set(true));
    true
}

/// Dev only (feature `ab`): small f32 arrays whose sample takes at most this
/// many top bytes (sign + exponent) and is not ordered sorted by the LSD on
/// bytes in the hook (0: off). Concentrated exponents leave the DLSD's first
/// split few large buckets: the LSD 0.89-0.93 of the rival at 1k where the
/// DLSD is 0.96-1.07 (Normale, Small, Unif +-, NaN 5 %).
#[cfg(feature = "ab")]
static SMALL_LSD_TOP: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
/// Dev only (feature `ab`): `SMALL_LSD_TOP` up to this many keys.
#[cfg(feature = "ab")]
static SMALL_LSD_MAX: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(4096);

/// Dev only (feature `ab`): the switches of `raw_chain_x` (specials aside,
/// short32's fixes), `int_gate`, the small LSD, set or cleared together
/// (flat: the variants calling one another through `ab_f32_engine` cost
/// per level).
#[cfg(feature = "ab")]
fn f32_x_switches(x: bool, fast: bool, top: u32, max: usize) {
    use std::sync::atomic::Ordering::Relaxed;
    SPECIALS_ON.store(x, Relaxed);
    v2::devour::AB_SKIP_SCAN.store(x, Relaxed);
    v2::devour::AB_BOUNDS_FIX.store(x, Relaxed);
    v2::devour::AB_NET_NARROW.store(x, Relaxed);
    INT_FAST.store(fast, Relaxed);
    SMALL_LSD_TOP.store(top, Relaxed);
    SMALL_LSD_MAX.store(max, Relaxed);
}

/// Dev only (feature `ab`): the engine choice of the f32 chain (raw bits as
/// i32): the byte LSD when the first 64 keys hold both signs, their
/// exponents (zeros, subnormals, infinities and NaNs left out) span 2 to
/// `LSD_EXP_SPAN`, and they are not ordered. Both signs spread the raw bits
/// over the whole i32 range (the DLSD saves no bit); a narrow exponent
/// range leaves the low bytes random. Bimodal (one exponent per side) and
/// Magnitudes (40 exponents) stay with the DLSD.
/// Dev only (feature `ab`): a NaN among the first 64 keys (raw f32 bits).
#[cfg(feature = "ab")]
pub(crate) fn ab_f32_sample_has_nan(bits: &[u32]) -> bool {
    bits.len() >= 64 && bits[..64].iter().any(|&x| x & 0x7FFF_FFFF > 0x7F80_0000)
}

#[cfg(feature = "ab")]
pub(crate) fn ab_f32_lsd_gate(bits: &[u32]) -> bool {
    use std::sync::atomic::Ordering::Relaxed;
    if bits.len() < LSD_MIN.load(Relaxed) || bits.len() > LSD_MAX.load(Relaxed) {
        return false;
    }
    let v: &[u32] = &bits[..64];
    let neg: u32 = v.iter().map(|&x| x >> 31).sum();
    if neg == 0 || neg == 64 {
        return false;
    }
    let (mut lo, mut hi) = (255u32, 0u32);
    for &x in v {
        let e = (x >> 23) & 0xFF;
        let special = (e == 0) | (e == 0xFF);
        lo = lo.min(if special { 255 } else { e });
        hi = hi.max(if special { 0 } else { e });
    }
    if hi < lo + 2 || hi > lo + LSD_EXP_SPAN.load(std::sync::atomic::Ordering::Relaxed) {
        return false;
    }
    // Few values (Few 16, Heavy 4 reach short32's DLSD: the chain's own
    // paths do better): 64 hashed keys in a 64-bit bitmap, its popcount
    // estimates the distinct values (64 distinct fill ~41 bits, 16 ~14).
    // In a register: no dependency through memory.
    if LSD_DISTINCT.load(Relaxed) {
        let mut map = 0u64;
        for &x in v {
            map |= 1 << (x.wrapping_mul(0x9E37_79B1) >> 26);
        }
        if map.count_ones() < 32 {
            return false;
        }
    }
    let o = |x: u32| x as i32;
    let mut turns = 0u32;
    for i in 2..64 {
        turns += ((o(v[i - 2]) < o(v[i - 1])) != (o(v[i - 1]) < o(v[i]))) as u32;
    }
    turns as usize > INT_VALUED_MAX_TURNS
}

/// Dev only (feature `ab`): sizes of `ab_f32_lsd_gate` (Few 16 / Heavy 4 at
/// 500 reach short32's DLSD: the LSD 1.16 there; Normale at 8000: the heap
/// LSD 1.07).
#[cfg(feature = "ab")]
static LSD_MIN: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(64);
#[cfg(feature = "ab")]
static LSD_MAX: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(usize::MAX);

/// Dev only (feature `ab`): `ab_f32_lsd_gate`'s distinct estimate on.
#[cfg(feature = "ab")]
static LSD_DISTINCT: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Dev only (feature `ab`): see `ab_f32_lsd_gate`.
#[cfg(feature = "ab")]
static LSD_EXP_SPAN: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(24);

/// Dev only (feature `ab`): the LSD on bytes for `SMALL_LSD_TOP`, out of
/// line: inlined, its stack buffer enlarged the hook's frame on every call
/// (Unif 500, where it never runs: +230 ns).
#[cfg(feature = "ab")]
#[inline(never)]
fn small_lsd(a: &mut [i32]) {
    ab_i32_engine(if a.len() <= 1024 { "lsd8s" } else { "lsd8" }, a);
}

/// Dev only (feature `ab`): a 64-key sample of at most `top` distinct top
/// bytes and more than `INT_VALUED_MAX_TURNS` changes of direction.
#[cfg(feature = "ab")]
fn few_tops_unordered(a: &[i32], top: u32) -> bool {
    // top >= 2000: the first 64 keys, contiguous (cold keys: 64 keys spread
    // over the whole array touch every line in an order the prefetcher does
    // not follow; the first 64 keys are 4 lines).
    let step = if top >= 2000 { 1 } else { a.len() / 64 };
    let mut v = [0i32; 64];
    for (i, x) in v.iter_mut().enumerate() {
        *x = a[i * step];
    }
    let mut turns = 0u32;
    for i in 2..64 {
        turns += ((v[i - 2] < v[i - 1]) != (v[i - 1] < v[i])) as u32;
    }
    if turns as usize <= INT_VALUED_MAX_TURNS {
        return false;
    }
    // top >= 1000: both signs in the sample instead of few top bytes (the
    // raw bits of the negatives spread over the whole i32 range: the DLSD
    // saves no bit). Counted without a branch (a bitset of the top bytes
    // read and written per key is a dependency chain: ~100 ns).
    if top >= 1000 {
        let neg: u32 = v.iter().map(|&x| (x < 0) as u32).sum();
        return neg != 0 && neg != 64;
    }
    let mut seen = [0u64; 4];
    for &x in &v {
        let t = (x as u32 >> 24) as usize;
        seen[t >> 6] |= 1 << (t & 63);
    }
    seen.iter().map(|w| w.count_ones()).sum::<u32>() <= top
}

/// Dev only (feature `ab`): the f32 hook does nothing (its cost measured).
#[cfg(feature = "ab")]
static HOOK_OFF: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Dev only (feature `ab`): small arrays in the f32 hook sorted by an
/// engine chosen at once instead of the rest of the chain (`raw_chain_s1`:
/// LSD on bytes when the sample's top bytes (sign + exponent) take at most
/// `TOP_FEW` values, else the stack DLSD; 2: always the LSD; 3: always the
/// DLSD).
#[cfg(feature = "ab")]
static SMALL_ENGINE: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(0);

/// Dev only (feature `ab`): `SMALL_ENGINE` up to this many keys.
#[cfg(feature = "ab")]
const SMALL_ENGINE_MAX: usize = 2048;

/// Dev only (feature `ab`): distinct top bytes of the 64-key sample at or
/// below which the LSD on bytes sorts small f32 arrays (concentrated
/// exponents: the DLSD's first split leaves few large buckets).
#[cfg(feature = "ab")]
const TOP_FEW: u32 = 8;

/// Dev only (feature `ab`): see `SMALL_ENGINE`; keys left in the i32 order
/// of the raw bits (the caller reverses the negative block).
#[cfg(feature = "ab")]
fn small_engine(a: &mut [i32], mode: u8) {
    let lsd = match mode {
        2 => true,
        3 => false,
        _ => {
            let step = (a.len() / 64).max(1);
            let mut seen = [0u64; 4];
            for i in (0..a.len()).step_by(step).take(64) {
                let top = (a[i] as u32 >> 24) as usize;
                seen[top >> 6] |= 1 << (top & 63);
            }
            seen.iter().map(|w| w.count_ones()).sum::<u32>() <= TOP_FEW
        },
    };
    if lsd {
        ab_i32_engine("lsd8", a);
    } else {
        ab_i32_engine("dlsds", a);
    }
}

/// Dev only (feature `ab`): `specials_aside_sort` in the f32 hook
/// (`raw_chain_sp`).
#[cfg(feature = "ab")]
static SPECIALS_ON: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Dev only (feature `ab`): keys whose sample (64 spread keys) holds at
/// least `SPECIAL_ZEROS` signed zeros or any NaN: one pass sets the zeros
/// aside (counted) and the NaNs aside (kept), the rest is sorted (the f32
/// chain again), then everything is put in the total order: negative NaNs,
/// negatives, -0, +0, positives, positive NaNs. True when it sorted. A
/// sample wrong about them costs that pass, the sort stays right.
#[cfg(feature = "ab")]
fn specials_aside_sort(u: &mut [u32]) -> bool {
    let n = u.len();
    // From 4096 keys the chain's heavy path does better (Zeros +- 10k:
    // 1.09, Sparse 90 %: 1.31); below, the chain has none.
    if !(64..ZEROS_ASIDE_MAX).contains(&n) {
        return false;
    }
    let step = n / 64;
    let is_zero = |k: u32| k << 1 == 0;
    // NaNs stay with the keys (setting 5 % of them aside cost 1.23 times:
    // the sort puts them in the total order anyway).
    let is_nan = |_: u32| false;
    let zeros = (0..64).filter(|&i| is_zero(u[i * step])).count();
    if zeros < SPECIAL_ZEROS {
        return false;
    }
    // One pass: the other keys compacted to the front, zeros counted,
    // NaNs kept apart (their bits differ: payload and sign).
    let (mut neg_zeros, mut pos_zeros) = (0usize, 0usize);
    let mut nan_keys: Vec<u32> = Vec::new();
    let mut r = 0;
    for j in 0..n {
        let k = u[j];
        if is_zero(k) {
            neg_zeros += (k >> 31) as usize;
            pos_zeros += 1 - (k >> 31) as usize;
        } else if is_nan(k) {
            nan_keys.push(k);
        } else {
            u[r] = k;
            r += 1;
        }
    }
    // The rest in the float order (negatives first).
    raw_chain(&mut u[..r], false);
    let negs = u[..r].partition_point(|&k| k >> 31 == 1);
    // NaNs in the total order: negative ones (larger magnitude first),
    // then positive ones (smaller first).
    let ord = |k: u32| k ^ ((((k as i32) >> 31) as u32) | 0x8000_0000);
    nan_keys.sort_unstable_by_key(|&k| ord(k));
    let neg_nans = nan_keys.partition_point(|&k| k >> 31 == 1);
    let pos_nans = nan_keys.len() - neg_nans;
    // Final layout, filled from the end so that nothing is overwritten
    // before it moved: positives shifted right, negatives shifted right by
    // the negative NaNs, then the zeros and the NaNs written.
    let pos_len = r - negs;
    let pos_at = n - pos_nans - pos_len;
    u.copy_within(negs..r, pos_at);
    u.copy_within(0..negs, neg_nans);
    u[..neg_nans].copy_from_slice(&nan_keys[..neg_nans]);
    let z = neg_nans + negs;
    u[z..z + neg_zeros].fill(0x8000_0000);
    u[z + neg_zeros..z + neg_zeros + pos_zeros].fill(0);
    u[n - pos_nans..].copy_from_slice(&nan_keys[neg_nans..]);
    true
}

/// Dev only (feature `ab`): `all_equal` by blocks of 1024 keys in 16
/// accumulators (first form of `raw_chain_xz` bit 8: 2.5-6x slower).
#[cfg(feature = "ab")]
static F32_EQ_WIDE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
/// Dev only (feature `ab`, `raw_chain_xz`): no all-equal check before the
/// chain (its own, `AB_EQ_MODE`, decides).
#[cfg(feature = "ab")]
static F32_NO_EQ_FIRST: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
/// Dev only (feature `ab`, `raw_chain_xz`): the hook's sign split skipped
/// when its 64-key sample is ordered (at most 12 changes of direction:
/// nearly sorted keys belong to the chain's repair).
#[cfg(feature = "ab")]
static F32_SPLIT_ORDER_SKIP: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
/// Dev only (feature `ab`, `raw_chain_xz`): no sign split at all.
#[cfg(feature = "ab")]
static F32_SPLIT_OFF: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
/// Dev only (feature `ab`, `raw_chain_xz`): integer-valued keys converted
/// up to 2^17 keys (Grid 30k fell between the int path and the range).
#[cfg(feature = "ab")]
static F32_INT_MAX_BIG: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Dev only (feature `ab`): `specials_aside_sort` below this many keys.
#[cfg(feature = "ab")]
const ZEROS_ASIDE_MAX: usize = 4096;

/// Dev only (feature `ab`): signed zeros in the 64-key sample from which
/// `specials_aside_sort` sets them aside (one in 8).
#[cfg(feature = "ab")]
const SPECIAL_ZEROS: usize = 8;

/// Dev only (feature `ab`): f32 raw bits through the f32 chain instance
/// (`raw_chain`), the negative block reversed unless the inspection sorted
/// in the float order; `eq_first`: raw_eq's all-equal check before it.
#[cfg(feature = "ab")]
fn raw_chain(b: &mut [u32], eq_first: bool) {
    let t0 = std::time::Instant::now();
    if eq_first && !F32_NO_EQ_FIRST.load(std::sync::atomic::Ordering::Relaxed) && all_equal(b) {
        v2::devour::ab_prof(3, t0);
        return;
    }
    v2::devour::ab_prof(3, t0);
    F32_FLOAT_ORDER.with(|f| f.set(false));
    // SAFETY: u32 and i32 have the same size and alignment.
    let s = unsafe { std::slice::from_raw_parts_mut(b.as_mut_ptr().cast::<i32>(), b.len()) };
    v2::devour::chain32::cf32::sort(s);
    v2::devour::ab_prof(4, t0);
    if !F32_FLOAT_ORDER.with(|f| f.get()) {
        let neg = s.partition_point(|&x| x < 0);
        s[..neg].reverse();
    }
    v2::devour::ab_prof(5, t0);
}

/// Dev only (feature `ab`): see "raw_hook".
#[cfg(feature = "ab")]
fn raw_hooked(b: &mut [u32], int_min: usize, _unused: bool) {
    use std::cell::Cell;
    // Sorted by a hook step in the float total order (nothing to reverse).
    let float_order = Cell::new(false);
    let as_u32 = |a: &mut [i32]| -> &mut [u32] {
        // SAFETY: i32 and u32 have the same size and alignment.
        unsafe { std::slice::from_raw_parts_mut(a.as_mut_ptr().cast::<u32>(), a.len()) }
    };
    let hook = |a: &mut [i32]| -> bool {
        let u = as_u32(a);
        if int_min == usize::MAX {
            return false;
        }
        if u.len() >= int_min && int_valued_sort_with(u, false) {
            float_order.set(true);
            return true;
        }
        if u.len() < SPLIT_MIN_KEYS {
            return false;
        }
        let step = u.len() / 64;
        if !sign_stats((0..64).map(|i| u[i * step])).narrow_sides(16) {
            return false;
        }
        // The partition changes the order the chain's steps learnt: from
        // here the keys are sorted here, whatever the exact statistics say.
        let st = partition_stats(u);
        if st.narrow_sides(16) {
            let (n, p) = u.split_at_mut(st.neg);
            devour_sort(n);
            n.reverse();
            devour_sort(p);
            float_order.set(true);
        } else {
            raw_i32_sorted(u);
            float_order.set(true);
        }
        true
    };
    // SAFETY: u32 and i32 have the same size and alignment.
    let s = unsafe { std::slice::from_raw_parts_mut(b.as_mut_ptr().cast::<i32>(), b.len()) };
    v2::devour::chain32::ci32::sort_hooked(s, &hook);
    if !float_order.get() {
        let neg = s.partition_point(|&x| x < 0);
        s[..neg].reverse();
    }
}

/// Dev only (feature `ab`): the raw bits of f32 keys sorted by the i32
/// chain, then the negative block (first, in reverse order) reversed; its
/// length found by a binary search.
#[cfg(feature = "ab")]
fn raw_i32_sorted(b: &mut [u32]) {
    // SAFETY: u32 and i32 have the same size and alignment.
    let s = unsafe { std::slice::from_raw_parts_mut(b.as_mut_ptr().cast::<i32>(), b.len()) };
    devour_sort(s);
    let neg = s.partition_point(|&x| x < 0);
    s[..neg].reverse();
}

/// Dev only (feature `ab`): each sign sorted apart by the u32 chain, the
/// number of negatives known (negatives moved to the front, sorted, then
/// reversed).
#[cfg(feature = "ab")]
fn raw_split_known(b: &mut [u32], neg: usize) {
    if neg == 0 || neg == b.len() {
        devour_sort(b);
        if neg != 0 {
            b.reverse();
        }
        return;
    }
    // Branchless (always swap, advance on a negative key): the sign of
    // mixed keys is unpredictable, the branch cost 2 ns per key (Surface,
    // F16 upcasts 1M: 3.35 against 1.10).
    let mut i = 0;
    for j in 0..b.len() {
        let x = b[j];
        b[j] = b[i];
        b[i] = x;
        i += (x >> 31) as usize;
    }
    debug_assert_eq!(i, neg);
    let (n, p) = b.split_at_mut(neg);
    devour_sort(n);
    n.reverse();
    devour_sort(p);
}

/// Dev only (feature `ab`): `int_valued_sort` below this many keys only
/// (from 30k the chain's own paths on the raw bits sort these keys
/// faster: Int 0..100 30k 1.27 times the time, 10k 0.39, Surface cold).
#[cfg(feature = "ab")]
const INT_VALUED_MAX_KEYS: usize = 1 << 14;

/// Dev only (feature `ab`): span of the scaled integers (sample) that
/// `int_valued_sort` always accepts (beyond: at most 4 per key).
#[cfg(feature = "ab")]
const INT_VALUED_MAX_SPAN: usize = 1 << 16;

/// Dev only (feature `ab`): changes of direction along the 64-key sample
/// at or below which `int_valued_sort` leaves the keys to the chain.
#[cfg(feature = "ab")]
const INT_VALUED_MAX_TURNS: usize = 12;

/// Dev only (feature `ab`): largest scale tried by `int_valued_sort`
/// (keys multiple of 2^-GRID_MAX_SHIFT).
#[cfg(feature = "ab")]
const GRID_MAX_SHIFT: i32 = 4;

/// Dev only (feature `ab`): the integer of raw f32 bits `k` scaled by
/// `scale`, when exact and within +-2^30 (no -0.0, NaN or infinity).
#[cfg(feature = "ab")]
#[inline(always)]
fn scaled_int(k: u32, scale: f32) -> Option<i32> {
    let y = f32::from_bits(k) * scale;
    let i = y as i32;
    let fits = k != 0x8000_0000 && i as f32 == y && i.unsigned_abs() <= 1 << 30;
    fits.then_some(i)
}

/// Dev only (feature `ab`): `int_valued_sort`'s sample tests without a
/// branch per key (`raw_chain_xf`).
#[cfg(feature = "ab")]
static INT_FAST: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Dev only (feature `ab`): `int_valued_sort`'s tests on a 64-key sample
/// copied once, each a loop without early exit (vectorised): the turns
/// first (ordered keys: the chain's runs path), then the scale read from
/// the bits, then the span from the floats' min / max. The scale, or None.
#[cfg(feature = "ab")]
fn int_gate(b: &[u32]) -> Option<f32> {
    let step = b.len() / 64;
    // Floats that are not integers fail at the first keys: tested alone
    // before the sample is copied.
    sample_shift((0..4).map(|i| b[i * step]))?;
    let mut v = [0u32; 64];
    for (i, x) in v.iter_mut().enumerate() {
        let k = b[i * step];
        *x = k ^ ((((k as i32) >> 31) as u32) | 0x8000_0000);
    }
    let mut turns = 0u32;
    for i in 2..64 {
        turns += ((v[i - 2] < v[i - 1]) != (v[i - 1] < v[i])) as u32;
    }
    if turns as usize <= INT_VALUED_MAX_TURNS {
        return None;
    }
    let (mut bad, mut shift, mut emax) = (0u32, 0i32, 0i32);
    let (mut lo, mut hi) = (f32::INFINITY, f32::NEG_INFINITY);
    for i in 0..64 {
        let k = b[i * step];
        let zero = k << 1 == 0;
        let e = ((k >> 23) & 0xFF) as i32;
        let m = (k & 0x7F_FFFF) | 0x80_0000;
        let frac = 150 - e - m.trailing_zeros() as i32;
        bad |= ((k == 0x8000_0000) | (!zero & ((e == 0) | (e == 0xFF)))) as u32;
        shift = shift.max(if zero { 0 } else { frac });
        emax = emax.max(if zero { 0 } else { e });
        let f = f32::from_bits(k);
        lo = lo.min(f);
        hi = hi.max(f);
    }
    if bad != 0 || shift > GRID_MAX_SHIFT || emax - 127 + shift > 29 {
        return None;
    }
    let scale = (shift as f32).exp2();
    if (hi - lo) * scale > (4 * b.len()).max(INT_VALUED_MAX_SPAN) as f32 {
        return None;
    }
    Some(scale)
}

/// Dev only (feature `ab`): the smallest power of two (at most
/// 2^GRID_MAX_SHIFT) that makes every key of `keys` (f32 raw bits) an
/// integer within +-2^30, read from the bits in one pass (exponent and
/// trailing zeros of the mantissa: the bits after the binary point), or
/// None (a -0.0, NaN, infinity, subnormal, too many fraction bits or too
/// large).
#[cfg(feature = "ab")]
fn sample_shift(keys: impl Iterator<Item = u32>) -> Option<i32> {
    let mut shift = 0;
    for k in keys {
        if k << 1 == 0 {
            if k != 0 {
                return None; // -0.0
            }
            continue;
        }
        let e = ((k >> 23) & 0xFF) as i32;
        if e == 0 || e == 0xFF {
            return None;
        }
        let m = (k & 0x7F_FFFF) | 0x80_0000;
        // Value = m * 2^(e - 150): fraction bits = 150 - e - tz(m).
        let frac = 150 - e - m.trailing_zeros() as i32;
        shift = shift.max(frac);
        if shift > GRID_MAX_SHIFT || e - 127 + shift > 29 {
            return None;
        }
    }
    Some(shift)
}

/// Dev only (feature `ab`): `int_count_sort` inside `int_valued_sort`
/// (`raw_chain_xc`).
#[cfg(feature = "ab")]
static INT_COUNT_ON: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Dev only (feature `ab`): span of the scaled integers counted directly by
/// `int_count_sort` (a table of this many counters on the stack).
#[cfg(feature = "ab")]
const INT_COUNT_MAX: usize = 4096;

/// Dev only (feature `ab`): f32 raw bits that are integers once multiplied
/// by `scale` counted directly: one read checks every key and finds the
/// integers' min / max (nothing written: a key that does not fit returns
/// None, the keys untouched), a second read counts them in a table on the
/// stack when their span is at most `INT_COUNT_MAX`, then the floats are
/// written back from the counts (the same integer is the same float, bit for
/// bit; -0.0 never counted). Some(false): span too wide, keys untouched.
#[cfg(feature = "ab")]
fn int_count_sort(b: &mut [u32], scale: f32, inv: f32) -> Option<bool> {
    let (mut lo, mut hi) = (i32::MAX, i32::MIN);
    let mut fit = true;
    for block in b.chunks(64) {
        for &k in block {
            let y = f32::from_bits(k) * scale;
            let i = y as i32;
            fit &= (k != 0x8000_0000) & (i as f32 == y) & (i.unsigned_abs() <= 1 << 30);
            lo = lo.min(i);
            hi = hi.max(i);
        }
        if !fit {
            return None;
        }
    }
    let span = (hi as i64 - lo as i64) as usize + 1;
    if span > INT_COUNT_MAX {
        return Some(false);
    }
    // Four count tables (keys of few values hit the same counter back to
    // back: one table serialises the increments), only the span's counters
    // cleared (a span of at most INT_COUNT_MAX / 4: else one table).
    let lanes = if span * 4 <= INT_COUNT_MAX { 4 } else { 1 };
    let mut raw = [std::mem::MaybeUninit::<u32>::uninit(); INT_COUNT_MAX];
    for c in &mut raw[..lanes * span] {
        c.write(0);
    }
    // SAFETY: the first `lanes * span` counters were just initialised; only
    // those are read or written below.
    let table = unsafe {
        &mut *(&mut raw[..lanes * span] as *mut [std::mem::MaybeUninit<u32>] as *mut [u32])
    };
    let stride = span;
    let mut quads = b.chunks_exact(4);
    if lanes == 4 {
        for q in &mut quads {
            for (j, &k) in q.iter().enumerate() {
                let i = (f32::from_bits(k) * scale) as i32;
                table[j * stride + (i - lo) as usize] += 1;
            }
        }
    }
    let rest: &[u32] = if lanes == 4 { quads.remainder() } else { &b[..] };
    for &k in rest {
        let i = (f32::from_bits(k) * scale) as i32;
        table[(i - lo) as usize] += 1;
    }
    if lanes == 4 {
        for v in 0..span {
            table[v] += table[stride + v] + table[2 * stride + v] + table[3 * stride + v];
        }
    }
    let counts = &table[..span];
    let n = b.len();
    let mut at = 0;
    for (v, &c) in counts.iter().enumerate() {
        let c = c as usize;
        if c == 0 {
            continue;
        }
        let bits = (((lo + v as i32) as f32) * inv).to_bits();
        if c <= 16 && at + 16 <= n {
            // A fixed block of 16 (the extra keys are overwritten by the
            // next values): a `fill` call per short run cost more than the
            // sort (Int 0..100 at 500 keys, ~5 keys per value).
            b[at..at + 16].copy_from_slice(&[bits; 16]);
        } else {
            b[at..at + c].fill(bits);
        }
        at += c;
    }
    Some(true)
}

/// Dev only (feature `ab`): sorts f32 raw bits that are all integers once
/// scaled by a power of two (see "raw_int"); false (keys unchanged) when
/// they are not.
#[cfg(feature = "ab")]
fn int_valued_sort(b: &mut [u32]) -> bool { int_valued_sort_with(b, true) }

/// Dev only (feature `ab`): `int_valued_sort`, its order checks only when
/// `check_order` (false when the chain's order steps already ran).
#[cfg(feature = "ab")]
fn int_valued_sort_with(b: &mut [u32], check_order: bool) -> bool {
    let max = if F32_INT_MAX_BIG.load(std::sync::atomic::Ordering::Relaxed) {
        1 << 17
    } else {
        INT_VALUED_MAX_KEYS
    };
    if b.len() < 64 || b.len() >= max {
        return false;
    }
    let step = b.len() / 64;
    // First the order (Axelle's rule: equal / ascending / descending before
    // anything else): the first keys and a monotone sample mean sorted or
    // nearly sorted keys, left to the chain's run detection (the
    // conversions would cost more than the sort); a wrong guess only
    // misses this path. Compared in the float total order.
    let ord = |k: u32| k ^ ((((k as i32) >> 31) as u32) | 0x8000_0000);
    let r = |i: usize| ord(b[i]);
    let head = b.len().min(16);
    if check_order && ((1..head).all(|i| r(i - 1) <= r(i)) || (1..head).all(|i| r(i - 1) >= r(i))) {
        return false;
    }
    let v = |i: usize| ord(b[i * step]);
    if check_order && ((1..64).all(|i| v(i - 1) <= v(i)) || (1..64).all(|i| v(i - 1) >= v(i))) {
        return false;
    }
    let scale = if INT_FAST.load(std::sync::atomic::Ordering::Relaxed) {
        match int_gate(b) {
            Some(scale) => scale,
            None => return false,
        }
    } else {
        // The scale first: on floats that are not integers it fails at the
        // first key read (the cheapest test that settles most arrays).
        let Some(shift) = sample_shift((0..64).map(|i| b[i * step])) else {
            return false;
        };
        // Few changes of direction along the sample (nearly sorted, pipe
        // organ, saw): ordered keys the chain's runs path sorts faster than the
        // two conversions (random keys: about half the 62 pairs change).
        let changes = (2..64).filter(|&i| (v(i - 2) < v(i - 1)) != (v(i - 1) < v(i))).count();
        if changes <= INT_VALUED_MAX_TURNS {
            return false;
        }
        let scale = (shift as f32).exp2();
        // Integers of a narrow span only (counts, ratings, grids: the chain's
        // range paths): wide floats of few mantissa bits also read as a grid
        // (Bimodal near 1e6: multiples of 1/16, integers over +-16 M), sorted
        // better on their raw bits. From the sample: a wrong guess (an outlier
        // it missed) only loses speed, the i32 chain sorts any integers.
        let ints = (0..64).map(|i| scaled_int(b[i * step], scale).unwrap_or(0));
        let (lo, hi) = ints.fold((i32::MAX, i32::MIN), |(l, h), x| (l.min(x), h.max(x)));
        if (hi as i64 - lo as i64) as usize > (4 * b.len()).max(INT_VALUED_MAX_SPAN) {
            return false;
        }
        scale
    };
    // Past the usual size, grids only (integers stay with the chain:
    // Int 0..100 / Int 0..n 30k-100k 1.28-1.65 converted).
    if b.len() >= INT_VALUED_MAX_KEYS && scale == 1.0 {
        return false;
    }
    let inv = 1.0 / scale;
    if INT_COUNT_ON.load(std::sync::atomic::Ordering::Relaxed) {
        match int_count_sort(b, scale, inv) {
            Some(true) => return true,
            Some(false) => {},
            // A key that is not an integer at this scale: nothing was
            // written, the keys are left to the caller.
            None => return false,
        }
    }
    // Blocks of 64 keys converted without a branch (vectorised) and checked
    // together, from a copy of the block: a block that does not fit is
    // restored from its copy and the blocks before it converted back
    // (exact both ways).
    let mut done = 0;
    while done < b.len() {
        let end = (done + 64).min(b.len());
        let block = &mut b[done..end];
        let mut copy = [0u32; 64];
        copy[..block.len()].copy_from_slice(block);
        let mut fit = true;
        for k in block.iter_mut() {
            let y = f32::from_bits(*k) * scale;
            let i = y as i32;
            fit &= (*k != 0x8000_0000) & (i as f32 == y) & (i.unsigned_abs() <= 1 << 30);
            *k = i as u32;
        }
        if !fit {
            block.copy_from_slice(&copy[..block.len()]);
            for k in &mut b[..done] {
                *k = ((*k as i32) as f32 * inv).to_bits();
            }
            return false;
        }
        done = end;
    }
    // SAFETY: u32 and i32 have the same size and alignment.
    let s = unsafe { std::slice::from_raw_parts_mut(b.as_mut_ptr().cast::<i32>(), b.len()) };
    devour_sort(s);
    for k in s.iter_mut() {
        *k = ((*k as f32) * inv).to_bits() as i32;
    }
    true
}

/// Dev only (feature `ab`): keys from which the split by sign is tried.
#[cfg(feature = "ab")]
const SPLIT_MIN_KEYS: usize = 1 << 16;

/// Dev only (feature `ab`): negatives moved to the front (branchless:
/// always swap, advance on a negative key) and `SignStats` of the keys
/// read in the same pass.
#[cfg(feature = "ab")]
fn partition_stats(b: &mut [u32]) -> SignStats {
    let (mut lo0, mut hi0, mut or0, mut and0) = (u32::MAX, 0u32, 0u32, u32::MAX);
    let (mut lo1, mut hi1, mut or1, mut and1) = (u32::MAX, 0u32, 0u32, u32::MAX);
    let mut i = 0;
    for j in 0..b.len() {
        let k = b[j];
        let n = ((k as i32) >> 31) as u32;
        let p = !n;
        lo0 = lo0.min(k | n);
        hi0 = hi0.max(k & p);
        or0 |= k & p;
        and0 &= k | n;
        lo1 = lo1.min(k | p);
        hi1 = hi1.max(k & n);
        or1 |= k & n;
        and1 &= k | p;
        b[j] = b[i];
        b[i] = k;
        i += (n & 1) as usize;
    }
    SignStats { neg: i, lo: [lo0, lo1], hi: [hi0, hi1], or: [or0, or1], and: [and0, and1] }
}

/// Dev only (feature `ab`): bits of the whole's span (constant low bits
/// dropped) at or below which the split by sign does not pay.
#[cfg(feature = "ab")]
const WHOLE_NARROW: u32 = 16;

/// Dev only (feature `ab`): per sign (0 positive, 1 negative) the smallest
/// and largest raw key, the OR and AND of the keys; the negatives' count.
#[cfg(feature = "ab")]
struct SignStats {
    neg: usize,
    lo: [u32; 2],
    hi: [u32; 2],
    or: [u32; 2],
    and: [u32; 2],
}

#[cfg(feature = "ab")]
impl SignStats {
    /// Both signs present, each side's span (constant low bits dropped)
    /// at most `cut` bits and narrower than the whole.
    fn narrow_sides(&self, cut: u32) -> bool {
        if self.neg == 0 || self.hi[0] < self.lo[0] || self.hi[1] < self.lo[1] {
            return false;
        }
        let (s0, s1, whole) = self.widths();
        let side = s0.max(s1);
        // A whole of at most 16 bits is sorted well already (BF16 upcasts,
        // grids: 0.6-0.7 ns per key at 1M, the split 1.0).
        side <= cut && side < whole && whole > WHOLE_NARROW
    }

    /// Bits of each side's span and of the whole's (i32 order), constant
    /// low bits dropped.
    fn widths(&self) -> (u32, u32, u32) {
        let bits = |span: u32, varying: u32| {
            let tz = varying.trailing_zeros().min(31);
            32 - (span >> tz).leading_zeros()
        };
        let side = |s: usize| bits(self.hi[s] - self.lo[s], self.or[s] ^ self.and[s]);
        let whole_span = (self.hi[0] as i32).wrapping_sub(self.lo[1] as i32) as u32;
        let whole = bits(whole_span, (self.or[0] | self.or[1]) ^ (self.and[0] & self.and[1]));
        (side(0), side(1), whole)
    }

    /// Whether each sign apart needs `gain` bits fewer than the whole.
    fn split_pays(&self, gain: u32) -> bool {
        if self.neg == 0 || self.hi[0] < self.lo[0] {
            return false;
        }
        let bits = |span: u32, varying: u32| {
            let tz = varying.trailing_zeros().min(31);
            32 - (span >> tz).leading_zeros()
        };
        let side = |s: usize| bits(self.hi[s] - self.lo[s], self.or[s] ^ self.and[s]);
        let whole_span = (self.hi[0] as i32).wrapping_sub(self.lo[1] as i32) as u32;
        let whole = bits(whole_span, (self.or[0] | self.or[1]) ^ (self.and[0] & self.and[1]));
        if std::env::var("SIGN_DEBUG").is_ok() {
            let tz = |s: usize| (self.or[s] ^ self.and[s]).trailing_zeros();
            eprintln!(
                "sides {} {} (tz {} {}) whole {} neg {}",
                side(0), side(1), tz(0), tz(1), whole, self.neg
            );
        }
        side(0).max(side(1)) + gain <= whole
    }
}

/// Dev only (feature `ab`): `SignStats` in one pass, branchless and in
/// registers (each key folded into both signs, a neutral value on the
/// other sign; the lane version of 8 keys per round was twice slower).
#[cfg(feature = "ab")]
fn sign_stats(keys: impl Iterator<Item = u32>) -> SignStats {
    let (mut lo0, mut hi0, mut or0, mut and0) = (u32::MAX, 0u32, 0u32, u32::MAX);
    let (mut lo1, mut hi1, mut or1, mut and1) = (u32::MAX, 0u32, 0u32, u32::MAX);
    let mut neg = 0usize;
    for k in keys {
        let n = ((k as i32) >> 31) as u32;
        let p = !n;
        lo0 = lo0.min(k | n);
        hi0 = hi0.max(k & p);
        or0 |= k & p;
        and0 &= k | n;
        lo1 = lo1.min(k | p);
        hi1 = hi1.max(k & n);
        or1 |= k & n;
        and1 &= k | p;
        neg += (n & 1) as usize;
    }
    SignStats { neg, lo: [lo0, lo1], hi: [hi0, hi1], or: [or0, or1], and: [and0, and1] }
}

/// Dev only (feature `ab`): rollercoaster2, Axelle's MSD by cache-sized
/// pieces (first prototype, u32): the global histogram of the first digit
/// (8 bits or more, so that each bucket fits the largest cache); the bucket
/// regions handled in order: the unplaced keys at the head of the current
/// region, at most half the largest cache, are sorted in the cache on the
/// first digit (counting into a buffer); the current bucket's run then
/// leads the piece (no key of an earlier, complete bucket remains) and stays;
/// every other run is swapped with the block under its bucket's head, the
/// displaced keys coming back into the piece, which starts again; then each
/// bucket (now within the cache) is sorted by the DLSD.
#[cfg(feature = "ab")]
fn roller2(keys: &mut [u32]) {
    let n = keys.len();
    let cache = v2::cache::largest_bytes();
    let piece = (cache / 2 / 4).max(1024);
    if n <= 2 * piece {
        devour_sort(keys);
        return;
    }
    let (lo, hi) = keys.iter().fold((u32::MAX, 0u32), |(l, h), &k| (l.min(k), h.max(k)));
    if lo == hi {
        return;
    }
    let span_bits = 32 - (hi - lo).leading_zeros();
    // Buckets enough for each to fit the cache, 256 at least, 2048 at most.
    let need = (n * 4).div_ceil(cache).next_power_of_two().trailing_zeros();
    let d_bits = need.clamp(8, 11).min(span_bits);
    let shift = span_bits - d_bits;
    let nb = 1usize << d_bits;
    let digit = |k: u32| ((k - lo) >> shift) as usize;
    let mut counts = vec![0usize; nb];
    for &k in keys.iter() {
        counts[digit(k)] += 1;
    }
    let mut start = vec![0usize; nb + 1];
    for b in 0..nb {
        start[b + 1] = start[b] + counts[b];
    }
    let mut head = start[..nb].to_vec();
    let mut buf: Vec<u32> = vec![0; piece];
    let mut local = vec![0usize; nb + 1];
    for b in 0..nb {
        let end = start[b + 1];
        while head[b] < end {
            let p0 = head[b];
            let p1 = (p0 + piece).min(end);
            let len = p1 - p0;
            // The piece sorted on the first digit, in the cache.
            local.iter_mut().for_each(|c| *c = 0);
            for &k in &keys[p0..p1] {
                local[digit(k) + 1] += 1;
            }
            for d in 0..nb {
                local[d + 1] += local[d];
            }
            let mut pos = local.clone();
            for &k in &keys[p0..p1] {
                let d = digit(k);
                buf[pos[d]] = k;
                pos[d] += 1;
            }
            keys[p0..p1].copy_from_slice(&buf[..len]);
            // Runs: [local[d], local[d + 1]) within the piece; digits below
            // `b` cannot occur (their buckets are complete).
            let own = local[b + 1] - local[b];
            debug_assert_eq!(local[b], 0);
            head[b] += own;
            for d in b + 1..nb {
                let (r0, r1) = (local[d], local[d + 1]);
                if r0 == r1 {
                    continue;
                }
                let l = r1 - r0;
                let h = head[d];
                // The run and the block under the head swapped (disjoint:
                // bucket d's region lies after bucket b's).
                let (left, right) = keys.split_at_mut(h);
                left[p0 + r0..p0 + r1].swap_with_slice(&mut right[..l]);
                head[d] += l;
            }
        }
    }
    for b in 0..nb {
        let r = &mut keys[start[b]..start[b + 1]];
        if r.len() > 1 {
            v2::engines::dlsd::s32u::dlsd(r);
        }
    }
}

/// Dev only (feature `ab`): rollercoaster2 reshaped (`roller2_v`): `no_copy`
/// (a): the piece sorted into the buffer, the current bucket's run written to
/// its place, each other run written to its bucket's head after the block
/// under that head has been moved into the piece area (the next piece); no
/// copy back, no swap. `wide` (b): 11-bit first digit. `split` (c): a bucket
/// beyond twice the piece sorted again by `roller2_v` (its own min / max).
#[cfg(feature = "ab")]
fn roller2_v(keys: &mut [u32], no_copy: bool, wide: bool, split: bool) {
    roller2_w(keys, no_copy, wide, split, false);
}

/// Dev only (feature `ab`): one digit partition in place, as the loop of
/// ska_sort's in-place MSD (the idea, written our own way): for every bucket
/// not yet complete, each key of its remaining zone swapped to its digit's
/// head; repeated over the buckets left incomplete. `starts`: the exclusive
/// prefix sums of the digit over `a` (length nb + 1).
#[cfg(feature = "ab")]
fn ska_partition(a: &mut [u32], starts: &[usize], digit: &dyn Fn(u32) -> usize) {
    let nb = starts.len() - 1;
    let mut offs: Vec<usize> = starts[..nb].to_vec();
    let mut left: Vec<usize> = (0..nb).filter(|&b| starts[b] < starts[b + 1]).collect();
    while !left.is_empty() {
        for &b in &left {
            let (s, e) = (offs[b], starts[b + 1]);
            for i in s..e {
                let d = digit(a[i]);
                let t = offs[d];
                offs[d] += 1;
                a.swap(i, t);
            }
        }
        left.retain(|&b| offs[b] < starts[b + 1]);
    }
}

/// Dev only (feature `ab`): `roller2_v` with `in_place` (s): the piece
/// partitioned in place (`ska_partition`, no buffer), then its runs swapped
/// with the blocks under the heads.
#[cfg(feature = "ab")]
static R2_BITS: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
#[cfg(feature = "ab")]
static R2_PASS_ONLY: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
/// Dev only (feature `ab`): rollercoaster2's runs written from the buffer to
/// the heads by non-temporal stores (whole 64-byte lines; the ends of a run
/// by ordinary stores).
#[cfg(feature = "ab")]
static R2_NT: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Dev only (feature `ab`): `run` (in the piece, in the cache) and `head`
/// (at a bucket's head, in memory) swapped line by line: 16 keys of `head`
/// read aside, the run's line written there by non-temporal stores, the 16
/// keys put in the run's place; the partial lines at the ends by ordinary
/// swaps. In place (64 bytes aside).
#[cfg(feature = "ab")]
fn swap_streamed(run: &mut [u32], head: &mut [u32]) {
    let l = head.len();
    let addr = head.as_ptr() as usize;
    let lead = ((64 - addr % 64) % 64 / 4).min(l);
    run[..lead].swap_with_slice(&mut head[..lead]);
    let mut i = lead;
    while i + 16 <= l {
        let mut aside = [0u32; 16];
        aside.copy_from_slice(&head[i..i + 16]);
        // SAFETY: head[i..i + 16] is in bounds and 64-byte aligned.
        unsafe {
            v2::engines::lsd::stream_line(run.as_ptr().add(i) as *const u8, head.as_mut_ptr().add(i) as *mut u8)
        };
        run[i..i + 16].copy_from_slice(&aside);
        i += 16;
    }
    run[i..].swap_with_slice(&mut head[i..]);
}

/// Dev only (feature `ab`): `src` copied to `dst`, the whole 64-byte lines
/// of `dst` by non-temporal stores (`stream_line`), the partial lines at the
/// ends by ordinary copies.
#[cfg(feature = "ab")]
fn copy_streamed(dst: &mut [u32], src: &[u32]) {
    let l = dst.len();
    let addr = dst.as_ptr() as usize;
    let lead = ((64 - addr % 64) % 64 / 4).min(l);
    dst[..lead].copy_from_slice(&src[..lead]);
    let mut i = lead;
    while i + 16 <= l {
        // SAFETY: dst[i..i + 16] is in bounds and 64-byte aligned (lead
        // brought it to a line start), src[i..i + 16] readable.
        unsafe {
            v2::engines::lsd::stream_line(src.as_ptr().add(i) as *const u8, dst.as_mut_ptr().add(i) as *mut u8)
        };
        i += 16;
    }
    dst[i..].copy_from_slice(&src[i..]);
}

/// Dev only (feature `ab`): the current rollercoaster's first pass alone
/// with a `bits`-bit digit: min / max, histogram, the in-place key-by-key
/// permutation (`msd::permute`).
#[cfg(feature = "ab")]
fn first_pass_flag(keys: &mut [u32], bits: u32) {
    let (lo, hi) = keys.iter().fold((u32::MAX, 0u32), |(l, h), &k| (l.min(k), h.max(k)));
    if lo == hi {
        return;
    }
    let span_bits = 32 - (hi - lo).leading_zeros();
    let d_bits = bits.min(span_bits);
    let shift = span_bits - d_bits;
    let nb = 1usize << d_bits;
    let digit = |k: &u32| ((k - lo) >> shift) as usize;
    let mut counts = vec![0usize; nb];
    for k in keys.iter() {
        counts[digit(k)] += 1;
    }
    let mut heads = vec![0usize; nb];
    let mut ends = vec![0usize; nb];
    let mut sum = 0;
    for b in 0..nb {
        heads[b] = sum;
        sum += counts[b];
        ends[b] = sum;
    }
    v2::engines::msd::permute(keys, &mut heads, &ends, digit);
}

/// Dev only (feature `ab`): rollercoaster2's first pass by fixed blocks
/// (Axelle's cache-sized pieces, every move a whole block; the block
/// idea of the in-place block sorts, IPS²Ra). (1) The keys are read in order
/// and dealt to one buffer of `b` keys per bucket (all buffers within half
/// the largest cache); a full buffer is written as a whole block behind the
/// read front (non-temporal with `nt`). (2) The full blocks are grouped by
/// bucket by block swaps (each block written once in its slot). (3) Each
/// bucket's group is moved to its exact start, from the last bucket down,
/// and its buffer's rest appended (prototype: one move pass more than
/// buckets aligned on blocks would need).
#[cfg(feature = "ab")]
fn first_pass_blocks(keys: &mut [u32], bits: u32, nt: bool) {
    let n = keys.len();
    let (lo, hi) = keys.iter().fold((u32::MAX, 0u32), |(l, h), &k| (l.min(k), h.max(k)));
    if lo == hi {
        return;
    }
    let span_bits = 32 - (hi - lo).leading_zeros();
    let d_bits = bits.min(span_bits);
    let shift = span_bits - d_bits;
    let nb = 1usize << d_bits;
    let digit = |k: u32| ((k - lo) >> shift) as usize;
    // Block size from the cache: all buffers within half of it, whole lines.
    let half = v2::cache::largest_bytes() / 2;
    let b = (half / (nb * 4) / 16 * 16).max(16);
    // (1) Deal into the buffers, full buffers written as blocks.
    let mut buf = vec![0u32; nb * b];
    let mut len = vec![0usize; nb];
    let mut counts = vec![0usize; nb];
    let mut owner: Vec<u16> = Vec::with_capacity(n / b + 1);
    let mut w = 0;
    for r in 0..n {
        let k = keys[r];
        let d = digit(k);
        counts[d] += 1;
        let l = len[d];
        buf[d * b + l] = k;
        if l + 1 == b {
            let (dst, src) = (&mut keys[w..w + b], &buf[d * b..d * b + b]);
            if nt {
                copy_streamed(dst, src);
            } else {
                dst.copy_from_slice(src);
            }
            owner.push(d as u16);
            w += b;
            len[d] = 0;
        } else {
            len[d] = l + 1;
        }
    }
    // (2) Full blocks grouped by bucket: slot ranges by bucket.
    let m = owner.len();
    let mut full = vec![0usize; nb];
    for &o in owner.iter() {
        full[o as usize] += 1;
    }
    let mut next = vec![0usize; nb];
    let mut end = vec![0usize; nb];
    let mut s = 0;
    for d in 0..nb {
        next[d] = s;
        s += full[d];
        end[d] = s;
    }
    for d in 0..nb {
        while next[d] < end[d] {
            let i = next[d];
            let o = owner[i] as usize;
            if o == d {
                next[d] += 1;
                continue;
            }
            // Block i belongs to bucket o: swap it into o's next slot.
            let t = next[o];
            next[o] += 1;
            let (x, y) = if i < t { (i, t) } else { (t, i) };
            let (left, right) = keys.split_at_mut(y * b);
            let (bx, by) = (&mut left[x * b..x * b + b], &mut right[..b]);
            // The block bound for slot t goes there once (streamed).
            if nt {
                if i < t { swap_streamed(bx, by) } else { swap_streamed(by, bx) }
            } else {
                bx.swap_with_slice(by);
            }
            owner.swap(i, t);
        }
    }
    let _ = m;
    // (3) Each group to its exact start, from the last bucket down, then
    // the rest of its buffer.
    let mut start = vec![0usize; nb + 1];
    for d in 0..nb {
        start[d + 1] = start[d] + counts[d];
    }
    let mut slot = vec![0usize; nb + 1];
    for d in 0..nb {
        slot[d + 1] = slot[d] + full[d];
    }
    for d in (0..nb).rev() {
        let (from, cnt) = (slot[d] * b, full[d] * b);
        if from != start[d] {
            keys.copy_within(from..from + cnt, start[d]);
        }
        let rest = len[d];
        keys[start[d] + cnt..start[d] + cnt + rest].copy_from_slice(&buf[d * b..d * b + rest]);
    }
}

/// Dev only (feature `ab`): one out-of-place scatter pass alone on the low
/// `bits` bits (an LSD / DLSD pass): count, prefix sums, each key written to
/// a fresh buffer (allocated per call, as the library). Measure only: the
/// keys are left unchanged.
#[cfg(feature = "ab")]
fn one_scatter_pass(keys: &mut [u32], bits: u32) {
    let n = keys.len();
    let nb = 1usize << bits;
    let mask = (nb - 1) as u32;
    let mut counts = vec![0usize; nb];
    for &k in keys.iter() {
        counts[(k & mask) as usize] += 1;
    }
    let mut sum = 0;
    for c in counts.iter_mut() {
        let v = *c;
        *c = sum;
        sum += v;
    }
    let mut buf: Vec<std::mem::MaybeUninit<u32>> = Vec::with_capacity(n);
    // SAFETY: `MaybeUninit` needs no initialization.
    unsafe { buf.set_len(n) };
    for &k in keys.iter() {
        let d = (k & mask) as usize;
        // SAFETY: counts[d] < n (prefix sums over the n keys).
        unsafe { buf.get_unchecked_mut(counts[d]).write(k) };
        counts[d] += 1;
    }
    std::hint::black_box(&buf);
}

/// Dev only (feature `ab`): with `AB_CHECK_PASS` set, panics unless the keys
/// are grouped by their `bits`-bit first digit (digits non-decreasing).
#[cfg(feature = "ab")]
fn check_first_pass(keys: &[u32], bits: u32) {
    if std::env::var("AB_CHECK_PASS").is_err() {
        return;
    }
    let (lo, hi) = keys.iter().fold((u32::MAX, 0u32), |(l, h), &k| (l.min(k), h.max(k)));
    if lo == hi {
        return;
    }
    let span_bits = 32 - (hi - lo).leading_zeros();
    let shift = span_bits - bits.min(span_bits);
    assert!(keys.windows(2).all(|w| (w[0] - lo) >> shift <= (w[1] - lo) >> shift), "first pass");
}

#[cfg(feature = "ab")]
fn roller2_w(keys: &mut [u32], no_copy: bool, wide: bool, split: bool, in_place: bool) {
    let n = keys.len();
    let cache = v2::cache::largest_bytes();
    let piece = (cache / 2 / 4).max(1024);
    if n <= 2 * piece {
        devour_sort(keys);
        return;
    }
    let (lo, hi) = keys.iter().fold((u32::MAX, 0u32), |(l, h), &k| (l.min(k), h.max(k)));
    if lo == hi {
        return;
    }
    let span_bits = 32 - (hi - lo).leading_zeros();
    let need = (n * 4).div_ceil(cache).next_power_of_two().trailing_zeros();
    let forced = R2_BITS.load(std::sync::atomic::Ordering::Relaxed);
    let d_bits = if forced != 0 { forced } else if wide { 11 } else { need.clamp(8, 11) }.min(span_bits);
    let shift = span_bits - d_bits;
    let nb = 1usize << d_bits;
    let digit = |k: u32| ((k - lo) >> shift) as usize;
    let mut counts = vec![0usize; nb];
    for &k in keys.iter() {
        counts[digit(k)] += 1;
    }
    let mut start = vec![0usize; nb + 1];
    for b in 0..nb {
        start[b + 1] = start[b] + counts[b];
    }
    let mut head = start[..nb].to_vec();
    let mut buf: Vec<u32> = if in_place { Vec::new() } else { vec![0; piece] };
    let mut local = vec![0usize; nb + 1];
    let mut pos = vec![0usize; nb + 1];
    for b in 0..nb {
        let end = start[b + 1];
        while head[b] < end {
            let p0 = head[b];
            let p1 = (p0 + piece).min(end);
            let len = p1 - p0;
            local.iter_mut().for_each(|c| *c = 0);
            for &k in &keys[p0..p1] {
                local[digit(k) + 1] += 1;
            }
            for d in 0..nb {
                local[d + 1] += local[d];
            }
            if in_place {
                ska_partition(&mut keys[p0..p1], &local, &digit);
                let own = local[b + 1] - local[b];
                head[b] += own;
                for d in b + 1..nb {
                    let (r0, r1) = (local[d], local[d + 1]);
                    if r0 == r1 {
                        continue;
                    }
                    let l = r1 - r0;
                    let h = head[d];
                    let (left, right) = keys.split_at_mut(h);
                    if R2_NT.load(std::sync::atomic::Ordering::Relaxed) {
                        swap_streamed(&mut left[p0 + r0..p0 + r1], &mut right[..l]);
                    } else {
                        left[p0 + r0..p0 + r1].swap_with_slice(&mut right[..l]);
                    }
                    head[d] += l;
                }
                continue;
            }
            pos.copy_from_slice(&local);
            for &k in &keys[p0..p1] {
                let d = digit(k);
                buf[pos[d]] = k;
                pos[d] += 1;
            }
            let own = local[b + 1] - local[b];
            if no_copy {
                // The own run to its place; the displaced blocks gathered
                // right after it (the next piece), the runs to the heads.
                keys[p0..p0 + own].copy_from_slice(&buf[local[b]..local[b + 1]]);
                head[b] += own;
                let mut free = p0 + own;
                for d in b + 1..nb {
                    let (r0, r1) = (local[d], local[d + 1]);
                    if r0 == r1 {
                        continue;
                    }
                    let l = r1 - r0;
                    let h = head[d];
                    keys.copy_within(h..h + l, free);
                    free += l;
                    if R2_NT.load(std::sync::atomic::Ordering::Relaxed) {
                        copy_streamed(&mut keys[h..h + l], &buf[r0..r1]);
                    } else {
                        keys[h..h + l].copy_from_slice(&buf[r0..r1]);
                    }
                    head[d] += l;
                }
                debug_assert_eq!(free, p1);
            } else {
                keys[p0..p1].copy_from_slice(&buf[..len]);
                head[b] += own;
                for d in b + 1..nb {
                    let (r0, r1) = (local[d], local[d + 1]);
                    if r0 == r1 {
                        continue;
                    }
                    let l = r1 - r0;
                    let h = head[d];
                    let (left, right) = keys.split_at_mut(h);
                    left[p0 + r0..p0 + r1].swap_with_slice(&mut right[..l]);
                    head[d] += l;
                }
            }
        }
    }
    if R2_PASS_ONLY.load(std::sync::atomic::Ordering::Relaxed) {
        return;
    }
    for b in 0..nb {
        let r = &mut keys[start[b]..start[b + 1]];
        if split && r.len() > 2 * piece {
            roller2_w(r, no_copy, wide, split, in_place);
        } else if r.len() > 1 {
            v2::engines::dlsd::s32u::dlsd(r);
        }
    }
}

/// Dev only (feature `ab`): keys of the light LSD on the stack.
#[cfg(feature = "ab")]
const LIGHT_LSD_KEYS: usize = 4096;

/// Dev only (feature `ab`): a light LSD for small arrays (as blazing's
/// kernel: no digit planning): the 4 bytes of every key counted in one read
/// (tables on the stack), the constant bytes skipped, then straight passes
/// between the keys and a buffer on the stack. `flip` is xored into the sort
/// key only (0 for u32, the sign bit for i32), the stored values unchanged.
#[cfg(feature = "ab")]
fn lsd_light(keys: &mut [u32], flip: u32) {
    let n = keys.len();
    assert!(n <= LIGHT_LSD_KEYS);
    if n < 2 {
        return;
    }
    let mut counts = [[0u32; 256]; 4];
    for &k in keys.iter() {
        let x = k ^ flip;
        counts[0][(x & 255) as usize] += 1;
        counts[1][((x >> 8) & 255) as usize] += 1;
        counts[2][((x >> 16) & 255) as usize] += 1;
        counts[3][(x >> 24) as usize] += 1;
    }
    let first = keys[0] ^ flip;
    let mut buf = [0u32; LIGHT_LSD_KEYS];
    let mut in_keys = true;
    for d in 0..4 {
        let shift = 8 * d as u32;
        let table = &mut counts[d];
        if table[((first >> shift) & 255) as usize] as usize == n {
            continue;
        }
        let mut sum = 0u32;
        for c in table.iter_mut() {
            let v = *c;
            *c = sum;
            sum += v;
        }
        let (src, dst): (&[u32], &mut [u32]) = if in_keys {
            (&*keys, &mut buf[..n])
        } else {
            // SAFETY: `buf` and `keys` are distinct; the reborrow ends with
            // this pass.
            let b = unsafe { std::slice::from_raw_parts(buf.as_ptr(), n) };
            (b, &mut *keys)
        };
        for &k in src {
            let b = (((k ^ flip) >> shift) & 255) as usize;
            let at = table[b] as usize;
            table[b] += 1;
            // SAFETY: `at` < n: the prefix sums of this digit over the n keys.
            unsafe { *dst.get_unchecked_mut(at) = k };
        }
        in_keys = !in_keys;
    }
    if !in_keys {
        keys.copy_from_slice(&buf[..n]);
    }
}

/// Dev only (feature `ab`): i32 engines alone (see `ab_u32_engine`).
#[cfg(feature = "ab")]
#[doc(hidden)]
pub fn ab_i32_engine(name: &str, keys: &mut [i32]) {
    use v2::engines::{dlsd::di32, roller::ri32};
    let bits = v2::devour::keys::bits_of(keys);
    match name {
        // v2netd and its base at the same harness cost (the same stores,
        // all off for `v2off`): the per-call switch stores cost ~20 ns,
        // Asc / Equal at 500 read 1.1-1.3 against plain `v2`.
        // v2on + the DLSD's whole-key LSD handover up to <max> keys
        // (`v2onw<max>`), any 2-pass prefix (`v2onv<max>`), with the layout
        // printed (`v2onp<max>`).
        m if (m.starts_with("v2onw") || m.starts_with("v2onv") || m.starts_with("v2onp")) && m[5..].parse::<usize>().is_ok() => {
            use std::sync::atomic::Ordering::Relaxed;
            v2::devour::AB_WHOLE_MAX.store(m[5..].parse().unwrap(), Relaxed);
            v2::devour::AB_WHOLE_MODE.store(if m.starts_with("v2onw") { 1 } else { 2 }, Relaxed);
            v2::devour::AB_WHOLE_DEBUG.store(m.starts_with("v2onp"), Relaxed);
            v2::devour::AB_PREFIX_VAR.store(m.starts_with("v2onp"), Relaxed);
            v2::devour::AB_DOM_ASIDE.store(true, Relaxed);
            v2::devour::AB_SKIP_SCAN.store(true, Relaxed);
            v2::devour::AB_BOUNDS_FIX.store(true, Relaxed);
            v2::devour::AB_NET_NARROW.store(true, Relaxed);
            devour_sort(keys);
            v2::devour::AB_DOM_ASIDE.store(false, Relaxed);
            v2::devour::AB_SKIP_SCAN.store(false, Relaxed);
            v2::devour::AB_BOUNDS_FIX.store(false, Relaxed);
            v2::devour::AB_NET_NARROW.store(false, Relaxed);
            v2::devour::AB_WHOLE_MAX.store(0, Relaxed);
            v2::devour::AB_WHOLE_DEBUG.store(false, Relaxed);
            v2::devour::AB_PREFIX_VAR.store(false, Relaxed);
        },
        // v2on with the DLSD's 32-bit sample sorted by the network
        // (`v2onn`), and the wide all-equal test (`v2one`).
        m @ ("v2onn" | "v2one" | "v2one2" | "v2onv" | "v2onf" | "v2onc" | "v2best") => {
            let all = m == "v2best";
            use std::sync::atomic::Ordering::Relaxed;
            v2::devour::AB_NET_SAMPLE.store(all || m == "v2onn", Relaxed);
            v2::devour::AB_EQ_MODE.store(if all || m == "v2one" { 1 } else if m == "v2one2" { 2 } else { 0 }, Relaxed);
            v2::devour::AB_PREFIX_VAR.store(all || m == "v2onv", Relaxed);
            v2::devour::AB_FEW4_FAST.store(all || m == "v2onf", Relaxed);
            v2::devour::AB_COUNT4.store(all || m == "v2onc", Relaxed);
            v2::devour::AB_DOM_ASIDE.store(true, Relaxed);
            v2::devour::AB_SKIP_SCAN.store(true, Relaxed);
            v2::devour::AB_BOUNDS_FIX.store(true, Relaxed);
            v2::devour::AB_NET_NARROW.store(true, Relaxed);
            devour_sort(keys);
            v2::devour::AB_DOM_ASIDE.store(false, Relaxed);
            v2::devour::AB_SKIP_SCAN.store(false, Relaxed);
            v2::devour::AB_BOUNDS_FIX.store(false, Relaxed);
            v2::devour::AB_NET_NARROW.store(false, Relaxed);
            v2::devour::AB_NET_SAMPLE.store(false, Relaxed);
            v2::devour::AB_EQ_MODE.store(0, Relaxed);
            v2::devour::AB_PREFIX_VAR.store(false, Relaxed);
            v2::devour::AB_FEW4_FAST.store(false, Relaxed);
            v2::devour::AB_COUNT4.store(false, Relaxed);
        },
        // v2best + the DLSD's handover to the LSD when its prefix takes
        // three digits or more, up to 2048 keys (`AB_WHOLE_MODE` 3), and the
        // short LSD made faster (`AB_LSD_FAST`): v2bw0 = same stores, all
        // off; 1 = handover; 2 = + interleaved sums; 3 = + one lane; 4 =
        // fast LSD only.
        m if m.starts_with("v2bw") && m[4..].parse::<u8>().is_ok() => {
            let k: u8 = m[4..].parse().unwrap();
            use std::sync::atomic::Ordering::Relaxed;
            v2::devour::AB_WHOLE_MAX.store(if (1..=3).contains(&k) { 2048 } else { 0 }, Relaxed);
            v2::devour::AB_WHOLE_MODE.store(3, Relaxed);
            v2::devour::AB_LSD_FAST.store(match k { 2 => 1, 3 | 4 => 3, _ => 0 }, Relaxed);
            v2::devour::AB_NET_SAMPLE.store(true, Relaxed);
            v2::devour::AB_EQ_MODE.store(1, Relaxed);
            v2::devour::AB_PREFIX_VAR.store(true, Relaxed);
            v2::devour::AB_FEW4_FAST.store(true, Relaxed);
            v2::devour::AB_COUNT4.store(true, Relaxed);
            v2::devour::AB_DOM_ASIDE.store(true, Relaxed);
            v2::devour::AB_SKIP_SCAN.store(true, Relaxed);
            v2::devour::AB_BOUNDS_FIX.store(true, Relaxed);
            v2::devour::AB_NET_NARROW.store(true, Relaxed);
            devour_sort(keys);
            v2::devour::AB_DOM_ASIDE.store(false, Relaxed);
            v2::devour::AB_SKIP_SCAN.store(false, Relaxed);
            v2::devour::AB_BOUNDS_FIX.store(false, Relaxed);
            v2::devour::AB_NET_NARROW.store(false, Relaxed);
            v2::devour::AB_NET_SAMPLE.store(false, Relaxed);
            v2::devour::AB_EQ_MODE.store(0, Relaxed);
            v2::devour::AB_PREFIX_VAR.store(false, Relaxed);
            v2::devour::AB_FEW4_FAST.store(false, Relaxed);
            v2::devour::AB_COUNT4.store(false, Relaxed);
            v2::devour::AB_WHOLE_MAX.store(0, Relaxed);
            v2::devour::AB_WHOLE_MODE.store(1, Relaxed);
            v2::devour::AB_LSD_FAST.store(0, Relaxed);
        },
        // The short LSD on the stack, made faster (`lsd8sf<bits>`).
        m if m.starts_with("lsd8sf") && m[6..].parse::<u8>().is_ok() => {
            use std::sync::atomic::Ordering::Relaxed;
            v2::devour::AB_LSD_FAST.store(m[6..].parse().unwrap(), Relaxed);
            ab_i32_engine("lsd8s", keys);
            v2::devour::AB_LSD_FAST.store(0, Relaxed);
        },
        m @ ("v2off" | "v2on") => {
            use std::sync::atomic::Ordering::Relaxed;
            let on = m == "v2on";
            v2::devour::AB_DOM_ASIDE.store(on, Relaxed);
            v2::devour::AB_SKIP_SCAN.store(on, Relaxed);
            v2::devour::AB_BOUNDS_FIX.store(on, Relaxed);
            v2::devour::AB_NET_NARROW.store(on, Relaxed);
            devour_sort(keys);
            v2::devour::AB_DOM_ASIDE.store(false, Relaxed);
            v2::devour::AB_SKIP_SCAN.store(false, Relaxed);
            v2::devour::AB_BOUNDS_FIX.store(false, Relaxed);
            v2::devour::AB_NET_NARROW.store(false, Relaxed);
        },
        "v2skip" | "v2bound" | "v2both" | "v2net" | "v2net1" | "v2net2" | "v2net3" | "v2netl" | "v2netf"
        | "v2netc" | "v2netp" | "v2netlp" | "v2netd" => {
            use std::sync::atomic::Ordering::Relaxed;
            v2::devour::AB_DOM_ASIDE.store(name == "v2netd", Relaxed);
            v2::devour::AB_PREFIX_ILP.store(name == "v2netp" || name == "v2netlp", Relaxed);
            v2::devour::AB_COMP_SMALL.store(name == "v2netc", Relaxed);
            v2::devour::AB_FEW_GATE.store(name == "v2netf", Relaxed);
            v2::devour::AB_SHORT_LSD.store(name == "v2netl" || name == "v2netlp", Relaxed);
            v2::devour::AB_SKIP_SCAN.store(name != "v2bound", Relaxed);
            v2::devour::AB_BOUNDS_FIX.store(name != "v2skip", Relaxed);
            v2::devour::AB_NET_NARROW.store(name.starts_with("v2net"), Relaxed);
            v2::devour::AB_NET_MODE.store(name[5..].parse().unwrap_or(0), Relaxed);
            devour_sort(keys);
            v2::devour::AB_SKIP_SCAN.store(false, Relaxed);
            v2::devour::AB_BOUNDS_FIX.store(false, Relaxed);
            v2::devour::AB_NET_NARROW.store(false, Relaxed);
            v2::devour::AB_NET_MODE.store(0, Relaxed);
            v2::devour::AB_SHORT_LSD.store(false, Relaxed);
            v2::devour::AB_FEW_GATE.store(false, Relaxed);
            v2::devour::AB_COMP_SMALL.store(false, Relaxed);
            v2::devour::AB_PREFIX_ILP.store(false, Relaxed);
            v2::devour::AB_DOM_ASIDE.store(false, Relaxed);
        },
        d if d.starts_with("lsdv") => {
            use std::sync::atomic::Ordering::Relaxed;
            v2::engines::lsd::LV.store(d[4..].parse().unwrap_or(0), Relaxed);
            v2::engines::lsd::wi32::lsd(bits);
            v2::engines::lsd::LV.store(0, Relaxed);
        },
        "lsdlight" => {
            if bits.len() <= LIGHT_LSD_KEYS {
                lsd_light(bits, 0x8000_0000);
            } else {
                devour_sort(keys);
            }
        },
        "lsd8s" => {
            use std::sync::atomic::Ordering::Relaxed;
            v2::engines::lsd::FORCE_BYTES.store(true, Relaxed);
            v2::engines::lsd::wi32::lsd_stack(bits);
            v2::engines::lsd::FORCE_BYTES.store(false, Relaxed);
        },
        "lsd8" => {
            use std::sync::atomic::Ordering::Relaxed;
            v2::engines::lsd::FORCE_BYTES.store(true, Relaxed);
            v2::engines::lsd::wi32::lsd(bits);
            v2::engines::lsd::FORCE_BYTES.store(false, Relaxed);
        },
        "dlsd" => di32::dlsd(bits),
        "dlsdr" => SCRATCH32.with(|s| di32::dlsd_with(bits, &mut s.borrow_mut())),
        "dlsds" => v2::engines::dlsd::si32::dlsd(bits),
        "pack" => {
            bits.iter_mut().for_each(|k| *k ^= 1 << 31);
            v2::engines::lsd::ab_packed(bits);
            bits.iter_mut().for_each(|k| *k ^= 1 << 31);
        },
        d if d.starts_with("dv") => {
            use std::sync::atomic::Ordering::Relaxed;
            v2::engines::dlsd::si32x::DV.store(d[2..].parse().unwrap_or(0), Relaxed);
            v2::engines::dlsd::si32x::dlsd(bits);
            v2::engines::dlsd::si32x::DV.store(0, Relaxed);
        },
        "rollo" => v2::engines::roller_ab::oi32::roller(bits),
        "rb" | "rbf" => {
            bits.iter_mut().for_each(|k| *k ^= 1 << 31);
            let done = v2::engines::lsd::reduced_ab::sort_short_span(bits, name == "rb");
            bits.iter_mut().for_each(|k| *k ^= 1 << 31);
            if !done {
                devour_sort(keys);
            }
        },
        _ => ri32::roller(bits),
    }
}

/// Dev only (feature `ab`): u64 engines alone: `lsd` the library's LSD,
/// `pack` the packed-bits LSD trial, else the library's sort.
#[cfg(feature = "ab")]
#[doc(hidden)]
pub fn ab_u64_engine(name: &str, keys: &mut [u64]) {
    match name {
        "dv6" => v2::engines::dlsd::du64x::dlsd(keys),
        // The separate small sort, its detectors masked (`smcM`).
        d if d.starts_with("smc") => v2::devour::chain64::cu64::small_ab(
            keys,
            &|b| v2::engines::dlsd::mu64::dlsd(b),
            d[3..].parse().unwrap_or(0),
        ),
        _ => ab_bits64_engine(name, keys, false),
    }
}

/// The engines of `ab_u64_engine` on encoded bits (`signed`: i64 keys, the
/// roller and the LSD of i64 decode them themselves).
#[cfg(feature = "ab")]
fn ab_bits64_engine(name: &str, bits: &mut [u64], signed: bool) {
    use std::sync::atomic::Ordering::Relaxed;
    use v2::engines::{dlsd, lsd, roller};
    match (name, signed) {
        ("lsd", false) => lsd::wu64::lsd(bits),
        ("lsd", true) => lsd::wi64::lsd(bits),
        ("lsd8", _) => {
            lsd::FORCE_BYTES.store(true, Relaxed);
            ab_bits64_engine("lsd", bits, signed);
            lsd::FORCE_BYTES.store(false, Relaxed);
        },
        ("dlsd", false) => dlsd::du64::dlsd(bits),
        ("dlsd", true) => dlsd::di64::dlsd(bits),
        (d, false) if d.starts_with("dlsdw") => {
            dlsd::AB_MAX_DIGIT.store(d[5..].parse().unwrap_or(0), Relaxed);
            dlsd::du64::dlsd(bits);
            dlsd::AB_MAX_DIGIT.store(0, Relaxed);
        },
        // The 32-bit chain's DLSD (its measured decisions) on 64-bit keys.
        ("dlsd32p", false) => dlsd::s64u::dlsd(bits),
        ("dlsd32p", true) => dlsd::s64i::dlsd(bits),
        // The chain's candidate: the stack DLSD with the packed bits only.
        ("dlsdk", false) => dlsd::k64u::dlsd(bits),
        ("dlsdk", true) => dlsd::k64i::dlsd(bits),
        // The separate small sort's engine (`ab_set_small`).
        ("sm", false) => dlsd::mu64::dlsd(bits),
        ("sm", true) => dlsd::mi64::dlsd(bits),
        ("dlsds", false) => dlsd::su64::dlsd(bits),
        ("dlsds", true) => dlsd::si64::dlsd(bits),
        ("sr", _) => {
            v2::engines::small::short64::short_radix64(bits, if signed { 1 << 63 } else { 0 })
        },
        // The same on `key - min`, large groups to the DLSD (on the shifted
        // keys: unsigned, so the u64 DLSD for both).
        ("srm", _) => v2::engines::small::short64::short_radix64_min(
            bits,
            if signed { 1 << 63 } else { 0 },
            &dlsd::du64::dlsd,
        ),
        // The same, large groups to the DLSD.
        ("srd", false) => {
            v2::engines::small::short64::short_radix64_large(bits, 0, &dlsd::du64::dlsd)
        },
        ("srd", true) => {
            v2::engines::small::short64::short_radix64_large(bits, 1 << 63, &dlsd::di64::dlsd)
        },
        ("msn3", _) => {
            v2::engines::small::short64::msd_networks_t::<3>(bits, if signed { 1 << 63 } else { 0 })
        },
        ("msn4", _) => {
            v2::engines::small::short64::msd_networks_t::<4>(bits, if signed { 1 << 63 } else { 0 })
        },
        ("msn5", _) => {
            v2::engines::small::short64::msd_networks_t::<5>(bits, if signed { 1 << 63 } else { 0 })
        },
        ("msnb3", _) => {
            v2::engines::small::short64::msd_networks_b::<3>(bits, if signed { 1 << 63 } else { 0 })
        },
        ("msnb4", _) => {
            v2::engines::small::short64::msd_networks_b::<4>(bits, if signed { 1 << 63 } else { 0 })
        },
        ("sr2", _) => {
            v2::engines::small::short64::short_radix64_nets(bits, if signed { 1 << 63 } else { 0 })
        },
        // Network blocks of 32 + merges, up to 256 keys (the small sort's
        // `block_merge_sort` with a larger stack buffer).
        ("merge", _) => {
            let flip = if signed { 1u64 << 63 } else { 0 };
            bits.iter_mut().for_each(|k| *k ^= flip);
            v2::engines::small::block_merge_sort_m::<u64, 256>(bits);
            bits.iter_mut().for_each(|k| *k ^= flip);
        },
        ("std", false) => bits.sort_unstable(),
        ("std", true) => bits.sort_unstable_by_key(|&k| k ^ (1 << 63)),
        ("srx", _) => {
            v2::engines::small::short64::exact_or(bits, if signed { 1 << 63 } else { 0 }, |b| {
                if signed {
                    dlsd::si64::dlsd(b)
                } else {
                    dlsd::su64::dlsd(b)
                }
            })
        },
        // The rollercoaster with out-of-place MSD passes (`ab_set_oop`).
        ("rollo", false) => v2::engines::roller_ab::ou64::roller(bits),
        ("rollo", true) => v2::engines::roller_ab::oi64::roller(bits),
        ("roller", false) => roller::ru64::roller(bits),
        ("roller", true) => roller::ri64::roller(bits),
        // Range within 32 bits: narrowed in place, sorted by the u16 / u32
        // chain; else the DLSD.
        ("narrow", _) => {
            let flip = |k: u64| if signed { k ^ 1 << 63 } else { k };
            if !v2::devour::narrow64::narrow(bits, flip, flip) {
                ab_bits64_engine("dlsd", bits, signed);
            }
        },
        // Span within 32 bits: narrowed; within 40 bits: the reduced-buffer
        // LSD; else the DLSD.
        ("reduced", _) => {
            let flip = |k: u64| if signed { k ^ 1 << 63 } else { k };
            let bounds = v2::devour::narrow64::bounds(bits, flip);
            if !v2::devour::narrow64::narrow_known(bits, bounds, flip, flip)
                && !v2::devour::narrow64::reduced_lsd(bits, bounds, flip, flip)
            {
                ab_bits64_engine("dlsd", bits, signed);
            }
        },
        ("pack", false) => lsd::ab_packed64(bits),
        _ => bits.sort_unstable(),
    }
}

/// Dev only (feature `ab`): i64 engines alone (see `ab_u64_engine`).
#[cfg(feature = "ab")]
#[doc(hidden)]
pub fn ab_i64_engine(name: &str, keys: &mut [i64]) {
    if let Some(m) = name.strip_prefix("smc") {
        v2::devour::chain64::ci64::small_ab(
            keys,
            &|b| v2::engines::dlsd::mi64::dlsd(b),
            m.parse().unwrap_or(0),
        );
        return;
    }
    let bits = v2::devour::keys::bits_of(keys);
    match name {
        "dv6" => v2::engines::dlsd::di64x::dlsd(bits),
        "pack" => {
            bits.iter_mut().for_each(|k| *k ^= 1 << 63);
            v2::engines::lsd::ab_packed64(bits);
            bits.iter_mut().for_each(|k| *k ^= 1 << 63);
        },
        _ => ab_bits64_engine(name, bits, true),
    }
}

/// Dev only (feature `ab`): the nearly sorted repair without holes
/// (`AB_REPAIR_INPLACE`) for every key type (columns `v2rep0` / `v2rep1`).
#[cfg(feature = "ab")]
#[doc(hidden)]
pub fn ab_set_repair(on: bool) {
    v2::devour::AB_REPAIR_INPLACE.store(on, std::sync::atomic::Ordering::Relaxed);
}

/// Dev only (feature `ab`): the DLSD variant (`DV`) of the 32-bit A/B copies,
/// used by the copy chains too (columns `cdvN` of ab_u32).
#[cfg(feature = "ab")]
#[doc(hidden)]
pub fn ab_set_dv(v: u8) {
    use std::sync::atomic::Ordering::Relaxed;
    v2::engines::dlsd::su32x::DV.store(v, Relaxed);
    v2::engines::dlsd::si32x::DV.store(v, Relaxed);
}

/// Dev only (feature `ab`): the counting loops of the next sorts (0 the
/// library's, 1 eight keys per round on 4 lanes, 2 eight keys on 8 lanes;
/// 3: the DLSD histograms at 8 keys per round, the counting loops unchanged).
#[cfg(feature = "ab")]
#[doc(hidden)]
pub fn ab_set_unroll(v: u8) {
    v2::engines::counting::ab::UNROLL.store(v, std::sync::atomic::Ordering::Relaxed);
}

/// Dev only (feature `ab`): the engine choice of the char chain for the next
/// sorts (0 the chain's; 1, 2, 3 the LSD on 4096..262 144, 16 384..262 144,
/// 4096..2^20 keys).
#[cfg(feature = "ab")]
#[doc(hidden)]
pub fn ab_set_char_trial(v: u8) {
    v2::devour::char::CHAR_TRIAL.store(v, std::sync::atomic::Ordering::Relaxed);
}

/// Dev only (feature `ab`): the u32 chain of the A/B copy (`ab_copy32`).
#[cfg(feature = "ab")]
#[doc(hidden)]
pub fn ab_u32_copy(keys: &mut [u32]) { v2::devour::ab_copy32::cu32::sort(keys) }

/// Dev only (feature `ab`): the i32 chain of the A/B copy (`ab_copy32`).
#[cfg(feature = "ab")]
#[doc(hidden)]
pub fn ab_i32_copy(keys: &mut [i32]) { v2::devour::ab_copy32::ci32::sort(keys) }

/// Dev only (feature `ab`): the trial mask of the 16-bit copies for the next
/// sorts (`ab_copy`, `c16_N` columns).
#[cfg(feature = "ab")]
#[doc(hidden)]
pub fn ab_set_trial16(v: u32) {
    v2::devour::ab_copy::TRIAL16.store(v, std::sync::atomic::Ordering::Relaxed);
}

/// Dev only (feature `ab`): the trial mask of the 32-bit copies for the next
/// sorts (`ab_copy32`, `c32_N` columns).
#[cfg(feature = "ab")]
#[doc(hidden)]
pub fn ab_set_trial32(v: u32) {
    v2::devour::ab_copy32::TRIAL32.store(v, std::sync::atomic::Ordering::Relaxed);
}

/// Dev only (feature `ab`): the trial mask of the 64-bit copies for the next
/// sorts (`ab_copy64`).
#[cfg(feature = "ab")]
#[doc(hidden)]
pub fn ab_set_trial64(v: u64) {
    v2::devour::ab_copy64::TRIAL64.store(v, std::sync::atomic::Ordering::Relaxed);
}

/// Dev only (feature `ab`): the 64-bit chain's trend narrowing threshold of
/// the next sorts (0: the library's).
#[cfg(feature = "ab")]
#[doc(hidden)]
pub fn ab_set_trend_min(v: usize) {
    v2::devour::chain64::AB_TREND_MIN.store(v, std::sync::atomic::Ordering::Relaxed);
}

/// Dev only (feature `ab`): the 64-bit chain's heap DLSD on ARM too.
#[cfg(feature = "ab")]
#[doc(hidden)]
pub fn ab_set_no_stack(on: bool) {
    v2::devour::chain64::AB_NO_STACK.store(on, std::sync::atomic::Ordering::Relaxed);
}

/// Dev only (feature `ab`): no gapped DLSD digits in the next sorts.
#[cfg(feature = "ab")]
#[doc(hidden)]
pub fn ab_set_no_gapped(on: bool) {
    v2::engines::dlsd::AB_NO_GAPPED.store(on, std::sync::atomic::Ordering::Relaxed);
}

/// Dev only (feature `ab`): the DLSD's prefix sort compiled for AVX2 + BMI2
/// (x86-64, when the CPU has them).
#[cfg(feature = "ab")]
#[doc(hidden)]
pub fn ab_set_bmi2(on: bool) {
    v2::engines::dlsd::AB_BMI2.store(on, std::sync::atomic::Ordering::Relaxed);
}

/// Dev only (feature `ab`): widest DLSD digit of the next sorts (0: the
/// library's `MAX_DIGIT_BITS`).
#[cfg(feature = "ab")]
#[doc(hidden)]
pub fn ab_set_dlsd_digit(b: u32) {
    v2::engines::dlsd::AB_MAX_DIGIT.store(b, std::sync::atomic::Ordering::Relaxed);
}

/// Dev only (feature `ab`): widest rollercoaster MSD digit (0: the
/// library's).
#[cfg(feature = "ab")]
#[doc(hidden)]
pub fn ab_set_roller_bits(b: u32) {
    v2::engines::roller::AB_MAX_BITS.store(b, std::sync::atomic::Ordering::Relaxed);
}

/// Dev only (feature `ab`): the out-of-place rollercoaster's trial mode
/// (`roller_ab::AB_OOP`; 0: plain scatter, the width's own digit).
#[cfg(feature = "ab")]
#[doc(hidden)]
pub fn ab_set_oop(m: u32) {
    v2::engines::roller_ab::AB_OOP.store(m, std::sync::atomic::Ordering::Relaxed);
}

/// Dev only (feature `ab`): the light chain instead of the 64-bit separate
/// small sort.
#[cfg(feature = "ab")]
#[doc(hidden)]
pub fn ab_set_no_separate(on: bool) {
    v2::devour::chain64::AB_NO_SEPARATE.store(on, std::sync::atomic::Ordering::Relaxed);
}

/// Dev only (feature `ab`): the 32-bit chain's reduced-buffer trial mode (0:
/// off, see `reduced_trial`).
#[cfg(feature = "ab")]
#[doc(hidden)]
pub fn ab_set_rb32(m: u32) {
    v2::devour::chain32::AB_RB32.store(m, std::sync::atomic::Ordering::Relaxed);
}

/// Dev only (feature `ab`): L2 and largest cache forced to `bytes` (0: the
/// detected sizes).
#[cfg(feature = "ab")]
#[doc(hidden)]
pub fn ab_set_l2(bytes: usize) {
    v2::cache::AB_L2.store(bytes, std::sync::atomic::Ordering::Relaxed);
}

/// Dev only (feature `ab`): the 64-bit chain's mid-size trial mode (0: the
/// library's).
#[cfg(feature = "ab")]
#[doc(hidden)]
pub fn ab_set_mid(m: u32) {
    v2::devour::chain64::AB_MID.store(m, std::sync::atomic::Ordering::Relaxed);
}

/// Dev only (feature `ab`): the size from which the 64-bit chain's engine
/// step takes the rollercoaster (0: the library's).
#[cfg(feature = "ab")]
#[doc(hidden)]
pub fn ab_set_roller_from(n: usize) {
    v2::devour::chain64::AB_ROLLER_FROM.store(n, std::sync::atomic::Ordering::Relaxed);
}

/// Dev only (feature `ab`): the mode of the 64-bit small sort's engine
/// (`dlsd::mu64::AB_SMALL`; 0: the library's).
#[cfg(feature = "ab")]
#[doc(hidden)]
pub fn ab_set_small(m: u32) {
    use std::sync::atomic::Ordering::Relaxed;
    v2::engines::dlsd::mu64::AB_SMALL.store(m, Relaxed);
    v2::engines::dlsd::mi64::AB_SMALL.store(m, Relaxed);
}

/// Dev only (feature `ab`): the 64-bit separate small sort's trial mode.
#[cfg(feature = "ab")]
#[doc(hidden)]
pub fn ab_set_sep(m: u32) {
    v2::devour::chain64::AB_SEP.store(m, std::sync::atomic::Ordering::Relaxed);
}

/// Dev only (feature `ab`): no spread pass in the 64-bit rollercoaster.
#[cfg(feature = "ab")]
#[doc(hidden)]
pub fn ab_set_no_spread(on: bool) {
    v2::engines::roller::AB_NO_SPREAD.store(on, std::sync::atomic::Ordering::Relaxed);
}

/// Dev only (feature `ab`): most buckets per rollercoaster MSD pass (0: the
/// library's).
#[cfg(feature = "ab")]
#[doc(hidden)]
pub fn ab_set_roller_buckets(b: usize) {
    v2::engines::roller::AB_MAX_BUCKETS.store(b, std::sync::atomic::Ordering::Relaxed);
}

/// Dev only (feature `ab`): seconds in the u64 rollercoaster's encode,
/// histogram, permutation and leaves (top level).
#[cfg(feature = "ab")]
#[doc(hidden)]
pub fn ab_roller_prof(bits: &mut [u64]) -> [f64; 4] { v2::engines::roller::ru64::prof(bits) }

/// Dev only (feature `ab`): the u64 chain of the A/B copy (`ab_copy64`).
#[cfg(feature = "ab")]
#[doc(hidden)]
pub fn ab_u64_copy(keys: &mut [u64]) { v2::devour::ab_copy64::cu64::sort(keys) }

/// Dev only (feature `ab`): the i64 chain of the A/B copy (`ab_copy64`).
#[cfg(feature = "ab")]
#[doc(hidden)]
pub fn ab_i64_copy(keys: &mut [i64]) { v2::devour::ab_copy64::ci64::sort(keys) }

/// Dev only: one argsort engine alone (`fixed`, `window`, `fused`, `roller`,
/// `roller_pdq`, `words_pdq`, `words_devour`).
#[cfg(feature = "ab")]
pub fn ab_argsort(name: &str, bytes: &[u8]) -> Vec<u32> {
    use v2::gluttonous::WordSort as W;
    match name {
        "fixed" => v2::gluttonous::argsort_fixed(bytes),
        "window" => v2::gluttonous::argsort_window(bytes),
        "fused" => v2::gluttonous::argsort_fused(bytes),
        "roller" => v2::gluttonous::argsort_words(bytes, W::Roller { pdq: false }),
        "roller_pdq" => v2::gluttonous::argsort_words(bytes, W::Roller { pdq: true }),
        "words_pdq" => v2::gluttonous::argsort_words(bytes, W::Pdq),
        "words_devour" => v2::gluttonous::argsort_words(bytes, W::Devour),
        "words_local" => v2::gluttonous::argsort_words(bytes, W::DevourLocal),
        "words_ord" => v2::gluttonous::argsort_words(bytes, W::DevourLocalOrd),
        "words_inplace" => v2::gluttonous::argsort_words(bytes, W::DevourInPlace),
        "heads" => v2::gluttonous::argsort_words(bytes, W::Heads),
        "keys" => v2::gluttonous::argsort_words(bytes, W::Keys),
        "runs" => v2::gluttonous::argsort_words(bytes, W::Runs),
        o => panic!("unknown argsort engine {}", o),
    }
}

/// Dev only (features `ab` and `v2_trace`): the decision labels noted
/// since the last call.
#[cfg(all(feature = "ab", feature = "v2_trace"))]
#[doc(hidden)]
pub fn ab_trace_take() -> Vec<&'static str> { v2::dev::trace::take() }
