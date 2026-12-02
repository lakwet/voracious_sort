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
pub use v2::ravenous::{ravenous_sort, RavenousSort};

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
        "dlsd" => du32::dlsd(keys),
        // Upper bound of a buffer that costs nothing: one scratch kept per
        // thread (measure only, never in the library).
        "dlsdr" => SCRATCH32.with(|s| du32::dlsd_with(keys, &mut s.borrow_mut())),
        "dlsds" => v2::engines::dlsd::su32::dlsd(keys),
        "pack" => v2::engines::lsd::ab_packed(keys),
        d if d.starts_with("dv") => {
            use std::sync::atomic::Ordering::Relaxed;
            v2::engines::dlsd::su32x::DV.store(d[2..].parse().unwrap_or(0), Relaxed);
            v2::engines::dlsd::su32x::dlsd(keys);
            v2::engines::dlsd::su32x::DV.store(0, Relaxed);
        },
        "rollo" => v2::engines::roller_ab::ou32::roller(keys),
        _ => ru32::roller(keys),
    }
}

/// Dev only (feature `ab`): i32 engines alone (see `ab_u32_engine`).
#[cfg(feature = "ab")]
#[doc(hidden)]
pub fn ab_i32_engine(name: &str, keys: &mut [i32]) {
    use v2::engines::{dlsd::di32, roller::ri32};
    let bits = v2::devour::keys::bits_of(keys);
    match name {
        d if d.starts_with("lsdv") => {
            use std::sync::atomic::Ordering::Relaxed;
            v2::engines::lsd::LV.store(d[4..].parse().unwrap_or(0), Relaxed);
            v2::engines::lsd::wi32::lsd(bits);
            v2::engines::lsd::LV.store(0, Relaxed);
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
        _ => ri32::roller(bits),
    }
}

/// Dev only (feature `ab`): u64 engines alone: `lsd` the library's LSD,
/// `pack` the packed-bits LSD trial, else the library's sort.
#[cfg(feature = "ab")]
#[doc(hidden)]
pub fn ab_u64_engine(name: &str, keys: &mut [u64]) {
    match name {
        "lsd" => v2::engines::lsd::wu64::lsd(keys),
        "pack" => v2::engines::lsd::ab_packed64(keys),
        "dlsd" => v2::engines::dlsd::du64::dlsd(keys),
        "dv6" => v2::engines::dlsd::du64x::dlsd(keys),
        _ => devour_sort(keys),
    }
}

/// Dev only (feature `ab`): i64 engines alone (see `ab_u64_engine`).
#[cfg(feature = "ab")]
#[doc(hidden)]
pub fn ab_i64_engine(name: &str, keys: &mut [i64]) {
    match name {
        "lsd" => v2::engines::lsd::wi64::lsd(v2::devour::keys::bits_of(keys)),
        "dlsd" => v2::engines::dlsd::di64::dlsd(v2::devour::keys::bits_of(keys)),
        "dv6" => v2::engines::dlsd::di64x::dlsd(v2::devour::keys::bits_of(keys)),
        "pack" => {
            let bits = v2::devour::keys::bits_of(keys);
            bits.iter_mut().for_each(|k| *k ^= 1 << 63);
            v2::engines::lsd::ab_packed64(bits);
            bits.iter_mut().for_each(|k| *k ^= 1 << 63);
        },
        _ => devour_sort(keys),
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

/// Dev only (features `ab` and `v2_trace`): the decision labels noted
/// since the last call.
#[cfg(all(feature = "ab", feature = "v2_trace"))]
#[doc(hidden)]
pub fn ab_trace_take() -> Vec<&'static str> { v2::dev::trace::take() }
