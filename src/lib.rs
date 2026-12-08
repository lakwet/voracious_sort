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
        m if (m.starts_with("v2onw") || m.starts_with("v2onv") || m.starts_with("v2onp"))
            && m[5..].parse::<usize>().is_ok() =>
        {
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
            v2::devour::AB_EQ_MODE.store(
                if all || m == "v2one" {
                    1
                } else if m == "v2one2" {
                    2
                } else {
                    0
                },
                Relaxed,
            );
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
            v2::devour::AB_LSD_FAST.store(
                match k {
                    2 => 1,
                    3 | 4 => 3,
                    _ => 0,
                },
                Relaxed,
            );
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
        "v2skip" | "v2bound" | "v2both" | "v2net" | "v2net1" | "v2net2" | "v2net3" | "v2netl"
        | "v2netf" | "v2netc" | "v2netp" | "v2netlp" | "v2netd" => {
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
        // An i32 engine alone on the raw bits (no chain, no encoding), the
        // negative block reversed after: `raw_e_<engine>` (ab_i32_engine).
        e if e.starts_with("raw_e_") => {
            // SAFETY: u32 and i32 have the same size and alignment.
            let s =
                unsafe { std::slice::from_raw_parts_mut(b.as_mut_ptr().cast::<i32>(), b.len()) };
            ab_i32_engine(&e[6..], s);
            let neg = s.partition_point(|&x| x < 0);
            s[..neg].reverse();
        },
        // The i32 library chain on the raw bits, the negatives' block then
        // reversed (its length by a binary search): the f32 base before the
        // float profile.
        "raw_i32b" => {
            // SAFETY: u32 and i32 have the same size and alignment.
            let s =
                unsafe { std::slice::from_raw_parts_mut(b.as_mut_ptr().cast::<i32>(), b.len()) };
            devour_sort(s);
            let neg = s.partition_point(|&x| x < 0);
            s[..neg].reverse();
        },
        // A u32 engine (or the chain) on the encoded keys: `u_<engine>`.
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
#[allow(dead_code)]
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
            v2::engines::lsd::stream_line(
                run.as_ptr().add(i) as *const u8,
                head.as_mut_ptr().add(i) as *mut u8,
            )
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
            v2::engines::lsd::stream_line(
                src.as_ptr().add(i) as *const u8,
                dst.as_mut_ptr().add(i) as *mut u8,
            )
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
                if i < t {
                    swap_streamed(bx, by)
                } else {
                    swap_streamed(by, bx)
                }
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
    let d_bits = if forced != 0 {
        forced
    } else if wide {
        11
    } else {
        need.clamp(8, 11)
    }
    .min(span_bits);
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
        m if (m.starts_with("v2onw") || m.starts_with("v2onv") || m.starts_with("v2onp"))
            && m[5..].parse::<usize>().is_ok() =>
        {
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
            v2::devour::AB_EQ_MODE.store(
                if all || m == "v2one" {
                    1
                } else if m == "v2one2" {
                    2
                } else {
                    0
                },
                Relaxed,
            );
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
            v2::devour::AB_LSD_FAST.store(
                match k {
                    2 => 1,
                    3 | 4 => 3,
                    _ => 0,
                },
                Relaxed,
            );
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
        "v2skip" | "v2bound" | "v2both" | "v2net" | "v2net1" | "v2net2" | "v2net3" | "v2netl"
        | "v2netf" | "v2netc" | "v2netp" | "v2netlp" | "v2netd" => {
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
