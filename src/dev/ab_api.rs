//! Dev only (feature `ab`): the A/B entry points that bench-vora's examples
//! call (engines alone, chain copies, the trials' switches), re-exported at
//! the crate root under the feature. Not part of the API; never compiled for
//! users.

#![allow(clippy::missing_safety_doc)]

#[allow(unused_imports)] use crate::pipelines::{devour::devour_sort, ravenous::ravenous_sort};

/// Dev only (feature `ab`, the measuring examples): the cache sizes read on
/// this machine (L2, largest level), in bytes.
#[doc(hidden)]
pub fn ab_cache() -> (usize, usize) { (crate::cache::l2_bytes(), crate::cache::largest_bytes()) }

/// Dev only (feature `ab`): the u16 chain (`narrow16`).
#[doc(hidden)]
pub fn ab_u16_gen(keys: &mut [u16]) { crate::pipelines::devour::narrow16::nu16::sort(keys) }

/// Dev only (feature `ab`): the i16 chain (`narrow16`).
#[doc(hidden)]
pub fn ab_i16_gen(keys: &mut [i16]) { crate::pipelines::devour::i16::sort(keys) }

/// Dev only (feature `ab`): the u32 LSD engine alone, no detector (the
/// floor of the chain's radix path).
#[doc(hidden)]
pub fn ab_u32_lsd(keys: &mut [u32]) { crate::engines::lsd::wu32::lsd(keys) }

/// Dev only (feature `ab`): gargantua (the slice-scrambled LSD, first
/// version) on u32 keys, default slot and buffer sizes.
#[doc(hidden)]
pub fn ab_gargantua_u32(keys: &mut [u32]) { crate::engines::gargantua::sort(keys) }

/// Dev only (feature `ab`): gargantua on u64 keys.
#[doc(hidden)]
pub fn ab_gargantua_u64(keys: &mut [u64]) { crate::engines::gargantua::sort(keys) }

/// Dev only (feature `ab`): gargantua's variant `name` on u32 keys: `u` (counts up front) or `a`
/// (the published workflow), then its letters (`Config::parse`); false (keys untouched) for an
/// unknown name.
#[doc(hidden)]
pub fn ab_gargantua_cfg_u32(name: &str, keys: &mut [u32]) -> bool {
    use crate::engines::gargantua::{sort_cfg, Config};
    Config::parse(name).map(|c| sort_cfg(keys, c)).is_some()
}

/// Dev only (feature `ab`): gargantua's variant `name` on u64 keys (as `ab_gargantua_cfg_u32`).
#[doc(hidden)]
pub fn ab_gargantua_cfg_u64(name: &str, keys: &mut [u64]) -> bool {
    use crate::engines::gargantua::{sort_cfg, Config};
    Config::parse(name).map(|c| sort_cfg(keys, c)).is_some()
}

/// Dev only (feature `ab`): leaves out, in the gargantua sorts this thread calls from now
/// on, the steps in front of the engine whose bits are in `mask`: 1 the look at the order,
/// 2 the values counted before the runs, 4 the runs, 8 the values counted after, 16 every
/// value of the span counted, 32 the digit of the magnitude; 0: all of them taken.
#[doc(hidden)]
pub fn ab_gargantua_steps_off(mask: u32) {
    crate::engines::gargantua::STEPS_OFF.with(|off| off.set(mask))
}

/// Dev only (feature `ab`): gargantua's steps since the last call, in order: the name
/// (`job`: a job of several tasks; `end`: the time since the last step), the nanoseconds
/// one thread worked alone before it, its duration, its tasks.
#[doc(hidden)]
pub fn ab_gargantua_steps() -> Vec<(&'static str, u64, u64, u64)> {
    crate::engines::gargantua::steps()
}

/// Dev only (feature `ab`): where the keys of gargantua's sorts went since the last call:
/// each route's name, its keys and the nanoseconds the threads spent on it.
#[doc(hidden)]
pub fn ab_gargantua_routes() -> Vec<(&'static str, u64, u64)> {
    crate::engines::gargantua::routes()
}

/// Dev only (feature `ab`): gives one of gargantua's measured sizes (`whole`,
/// `uneven`, `shares`: `engines::gargantua::tuned`) the value `value` for every sort of
/// the process, 0 its default again; false for another name.
#[doc(hidden)]
pub fn ab_gargantua_tune(name: &str, value: usize) -> bool {
    crate::engines::gargantua::tuned::set(name, value)
}

/// Dev only (feature `ab`): starts (`true`) or stops counting the routes of gargantua's
/// sorts (off at first: counting costs the sorts whose parts are many and small).
#[doc(hidden)]
pub fn ab_gargantua_watch_routes(on: bool) { crate::engines::gargantua::watch_routes(on) }

/// Dev only (feature `ab`): nanoseconds over gargantua's jobs of several tasks since the
/// last call: spent in the tasks, the jobs' durations times their tasks, their durations,
/// from the jobs' starts to their tasks' starts.
#[doc(hidden)]
pub fn ab_gargantua_waits() -> [u64; 4] { crate::engines::gargantua::waits() }

/// Dev only (feature `ab`): gargantua's variant `name` (as `ab_gargantua_cfg_u32`) on `threads`
/// threads (0: the available parallelism); a name `leaf..` (`gargantua::sort_leaf`): that sort
/// alone on the calling thread; false (keys untouched) for an unknown name.
macro_rules! gargantua_mt {
    ($($name:ident: $t:ty, $keys:expr);*) => {$(
        #[doc(hidden)]
        pub fn $name(name: &str, keys: &mut [$t], threads: usize) -> bool {
            use crate::engines::gargantua::{sort_leaf, sort_mt_cfg, Config};
            let keys = $keys(keys);
            sort_leaf(keys, name)
                || Config::parse(name).map(|c| sort_mt_cfg(keys, threads, c)).is_some()
        }
    )*};
}
use crate::engines::gargantua::arrays::of_narrow;
use crate::engines::gargantua::float::{of_f32, of_f64};
use crate::engines::gargantua::words::of_arrays;
gargantua_mt!(
    ab_gargantua_mt_u32: u32, std::convert::identity;
    ab_gargantua_mt_u64: u64, std::convert::identity;
    ab_gargantua_mt_i32: i32, std::convert::identity;
    ab_gargantua_mt_i64: i64, std::convert::identity;
    ab_gargantua_mt_f32: f32, of_f32;
    ab_gargantua_mt_f64: f64, of_f64;
    ab_gargantua_mt_u8: u8, std::convert::identity;
    ab_gargantua_mt_i8: i8, std::convert::identity;
    ab_gargantua_mt_u16: u16, std::convert::identity;
    ab_gargantua_mt_i16: i16, std::convert::identity;
    ab_gargantua_mt_bool: bool, std::convert::identity;
    ab_gargantua_mt_char: char, std::convert::identity;
    ab_gargantua_mt_u128: u128, std::convert::identity;
    ab_gargantua_mt_i128: i128, std::convert::identity;
    ab_gargantua_mt_pair: [u64; 2], of_arrays;
    ab_gargantua_mt_three: [u64; 3], of_arrays;
    ab_gargantua_mt_four: [u64; 4], of_arrays;
    ab_gargantua_mt_u32x2: [u32; 2], of_narrow;
    ab_gargantua_mt_u32x4: [u32; 4], of_narrow;
    ab_gargantua_mt_u16x4: [u16; 4], of_narrow;
    ab_gargantua_mt_u8x16: [u8; 16], of_narrow
);

/// Dev only (feature `ab`): records sorted by `key`, stably, by gargantua's variant `name` on
/// `threads` threads; false (records untouched) for an unknown name, or keys too far apart to
/// be packed with an index in 128 bits.
#[doc(hidden)]
pub fn ab_gargantua_mt_by_key<T: Send + Sync, K: crate::SortKey, F: Fn(&T) -> K + Sync>(
    name: &str,
    records: &mut [T],
    key: F,
    threads: usize,
) -> bool {
    by_key(name, records, key, threads, crate::engines::gargantua::Move::Room)
}

/// Dev only (feature `ab`): as `ab_gargantua_mt_by_key`, the records moved with no room as
/// large as they are: dealt by the digits of their places.
#[doc(hidden)]
pub fn ab_gargantua_mt_by_key_in_place<T: Send + Sync, K: crate::SortKey, F: Fn(&T) -> K + Sync>(
    name: &str,
    records: &mut [T],
    key: F,
    threads: usize,
) -> bool {
    by_key(name, records, key, threads, crate::engines::gargantua::Move::Dealt)
}

fn by_key<T: Send + Sync, K: crate::SortKey, F: Fn(&T) -> K + Sync>(
    name: &str,
    records: &mut [T],
    key: F,
    threads: usize,
    how: crate::engines::gargantua::Move,
) -> bool {
    use crate::engines::gargantua::{sort_by_key_cfg, Config};
    let enc = |record: &T| key(record).encode();
    Config::parse(name).is_some_and(|c| sort_by_key_cfg(records, &enc, threads, c, how))
}

/// Dev only (feature `ab`): the un-scramble time of the last gargantua sort, in ns.
pub fn ab_gargantua_unscramble_ns() -> u64 {
    crate::engines::gargantua::UNSCRAMBLE_NS.load(std::sync::atomic::Ordering::Relaxed)
}

/// Dev only (feature `ab`): the i32 LSD engine alone.
#[doc(hidden)]
pub fn ab_i32_lsd(keys: &mut [i32]) {
    crate::engines::lsd::wi32::lsd(crate::pipelines::devour::keys::bits_of(keys))
}

thread_local! {
    static SCRATCH32: std::cell::RefCell<Vec<std::mem::MaybeUninit<u32>>> =
        const { std::cell::RefCell::new(Vec::new()) };
}

/// Dev only (feature `ab`): the small sorts alone on unsigned keys (the
/// smoke test of our sorting networks against blazing-radix's): `nw_net` the
/// scalar network (at most `NETWORK_MAX` keys), `nw_merge` the merge sort (at
/// most `MERGE_MAX`). False for another name; a size out of the sort's range
/// panics (the column would time another sort).
fn ab_small<K: Copy + Ord>(name: &str, keys: &mut [K]) -> bool {
    use crate::engines::small::{merge_sort, network_sort, MERGE_MAX, NETWORK_MAX};
    let n = keys.len();
    match name {
        "nw_net" => {
            assert!(n <= NETWORK_MAX, "nw_net: at most {} keys", NETWORK_MAX);
            network_sort(keys, |k| k, |k| k);
        },
        "nw_merge" => {
            assert!(n <= MERGE_MAX, "nw_merge: at most {} keys", MERGE_MAX);
            merge_sort(keys, |k| k, |k| k);
        },
        _ => return false,
    }
    true
}

/// Dev only (feature `ab`): `ab_small` on u8 keys, plus `nw_rank` (the rank
/// sort, from `RANK_MIN` to `rank_max()` keys).
#[doc(hidden)]
pub fn ab_small_u8(name: &str, keys: &mut [u8]) {
    use crate::engines::small::rank;
    if name == "nw_rank" {
        let n = keys.len();
        assert!((rank::RANK_MIN..=rank::rank_max()).contains(&n), "nw_rank: {} keys", n);
        rank::rank_sort(keys, 0);
    } else {
        assert!(ab_small(name, keys), "unknown small sort {}", name);
    }
}

/// Dev only (feature `ab`): `ab_small` on u16 keys.
#[doc(hidden)]
pub fn ab_small_u16(name: &str, keys: &mut [u16]) {
    assert!(ab_small(name, keys), "unknown small sort {}", name);
}

/// Dev only (feature `ab`): the vectorised quicksort alone on u32 keys (the standard sort
/// where the CPU has no such registers).
#[doc(hidden)]
pub fn ab_vquick_u32(keys: &mut [u32]) { crate::engines::vquick::sort(keys, 0) }

/// Dev only (feature `ab`): the vectorised quicksort alone on i32 keys.
#[doc(hidden)]
pub fn ab_vquick_i32(keys: &mut [i32]) {
    // SAFETY: `i32` and `u32` have the same size and alignment; same borrow.
    let bits = unsafe { &mut *(keys as *mut [i32] as *mut [u32]) };
    crate::engines::vquick::sort(bits, 1 << 31)
}

/// Dev only (feature `ab`): the vectorised quicksort alone on f32 keys (`total_cmp` order).
#[doc(hidden)]
pub fn ab_vquick_f32(keys: &mut [f32]) {
    // SAFETY: `f32` and `u32` have the same size and alignment, every bit pattern is a
    // value of both; same borrow.
    let bits = unsafe { &mut *(keys as *mut [f32] as *mut [u32]) };
    crate::engines::vquick::sort_floats(bits)
}

/// Dev only (feature `ab`): the vectorised quicksort alone on f64 keys (`total_cmp` order).
#[doc(hidden)]
pub fn ab_vquick_f64(keys: &mut [f64]) {
    // SAFETY: `f64` and `u64` have the same size and alignment, every bit pattern is a
    // value of both; same borrow.
    let bits = unsafe { &mut *(keys as *mut [f64] as *mut [u64]) };
    crate::engines::vquick64::sort_floats(bits)
}

/// Dev only (feature `ab`): pantagruel alone on u32 keys.
#[doc(hidden)]
pub fn ab_pantagruel_u32(keys: &mut [u32]) { crate::engines::pantagruel::sort(keys, 0) }

/// Dev only (feature `ab`): the vectorised quicksort alone on u64 keys (the standard sort
/// where the CPU has no such registers).
#[doc(hidden)]
pub fn ab_vquick_u64(keys: &mut [u64]) { crate::engines::vquick64::sort(keys, 0) }

/// Dev only (feature `ab`): the vectorised quicksort alone on i64 keys.
#[doc(hidden)]
pub fn ab_vquick_i64(keys: &mut [i64]) {
    // SAFETY: `i64` and `u64` have the same size and alignment; same borrow.
    let bits = unsafe { &mut *(keys as *mut [i64] as *mut [u64]) };
    crate::engines::vquick64::sort(bits, 1 << 63)
}

/// Dev only (feature `ab`): u32 engines alone, by name (`dlsd`, `roller`;
/// i32 through their signed codec).
#[doc(hidden)]
pub fn ab_u32_engine(name: &str, keys: &mut [u32]) {
    use crate::engines::{dlsd::du32, roller::ru32};
    match name {
        // The small sorts alone (`ab_small`), and `nw_simd` the SIMD
        // networks (AVX2 / NEON, at most `SIMD_MAX` keys).
        "nw_simd" => {
            use crate::engines::simd32;
            assert!(simd32::available() && keys.len() <= simd32::SIMD_MAX, "nw_simd");
            simd32::sort(keys, 0);
        },
        // The library with the NEON networks on columns in `sort_or_range` (trial).
        // `v2col`: inside `sort_or_range` only; `v2col2`: every array of 128 keys or fewer.
        c @ ("v2col" | "v2col2") => {
            use std::sync::atomic::Ordering::Relaxed;
            crate::engines::simd32::TRIAL_COLUMNS.store(1 + u8::from(c == "v2col2"), Relaxed);
            devour_sort(keys);
            crate::engines::simd32::TRIAL_COLUMNS.store(0, Relaxed);
        },
        // pantagruel alone.
        "panta" => crate::engines::pantagruel::sort(keys, 0),
        // The multithread engine's passes on one thread (buckets as chains of slots, no
        // count before a pass): its default form, and the splitter of the multithread sort.
        "garg" => crate::engines::gargantua::sort(keys),
        "gargl" => {
            use crate::engines::gargantua::{sort_cfg, Config};
            sort_cfg(keys, Config::parse("a24slmgbonew").expect("ab: a form of the engine"));
        },
        // The AVX-512 networks on columns alone (`WIDE_MAX` keys at most).
        "nw_col512" => {
            use crate::engines::simd32;
            assert!(simd32::sort_columns_wide(keys, 0), "nw_col512");
        },
        // The networks on columns alone (`COLUMNS_MAX` keys at most).
        "nw_col" => {
            use crate::engines::simd32;
            assert!(simd32::sort_columns(keys, 0), "nw_col");
        },
        nw if nw.starts_with("nw_") => assert!(ab_small(nw, keys), "unknown small sort {}", nw),
        // The LSD with the wide-core trials (`lsdw1` scatter by 8, `lsdw2` 4 tables for the
        // 11-bit count, `lsdw3` both).
        w if w.starts_with("lsdw") => {
            use std::sync::atomic::Ordering::Relaxed;
            crate::engines::lsd::WIDE.store(w[4..].parse().unwrap_or(0), Relaxed);
            crate::engines::lsd::wu32::lsd(keys);
            crate::engines::lsd::WIDE.store(0, Relaxed);
        },
        "lsd8" => {
            use std::sync::atomic::Ordering::Relaxed;
            crate::engines::lsd::FORCE_BYTES.store(true, Relaxed);
            crate::engines::lsd::wu32::lsd(keys);
            crate::engines::lsd::FORCE_BYTES.store(false, Relaxed);
        },
        // The library with the DLSD's 32-bit sample sorted by the network
        // (`v2onn`), the lengthened prefix (`v2onv`), few4 in 32-bit lanes
        // (`v2onf`), the count's write-back by blocks (`v2onc`), or all four
        // (`v2best`).
        m @ ("v2onn" | "v2onv" | "v2onf" | "v2onc" | "v2best") => {
            let all = m == "v2best";
            use std::sync::atomic::Ordering::Relaxed;
            crate::pipelines::devour::AB_NET_SAMPLE.store(all || m == "v2onn", Relaxed);
            crate::pipelines::devour::AB_PREFIX_VAR.store(all || m == "v2onv", Relaxed);
            crate::pipelines::devour::AB_FEW4_FAST.store(all || m == "v2onf", Relaxed);
            crate::pipelines::devour::AB_COUNT4.store(all || m == "v2onc", Relaxed);
            devour_sort(keys);
            crate::pipelines::devour::AB_NET_SAMPLE.store(false, Relaxed);
            crate::pipelines::devour::AB_PREFIX_VAR.store(false, Relaxed);
            crate::pipelines::devour::AB_FEW4_FAST.store(false, Relaxed);
            crate::pipelines::devour::AB_COUNT4.store(false, Relaxed);
        },
        // One test of the chain alone (`step_<test>`, `chain32::ab_step`).
        st if st.starts_with("step_") => {
            crate::pipelines::devour::chain32::cu32::ab_step(&st[5..], keys)
        },
        "dlsd" => du32::dlsd(keys),
        // Upper bound of a buffer that costs nothing: one scratch kept per
        // thread (measure only, never in the library).
        "dlsdr" => SCRATCH32.with(|s| du32::dlsd_with(keys, &mut s.borrow_mut())),
        // The stack DLSD of the chain alone, interleaved prefix sums or not.
        "dlsd32" => crate::engines::dlsd::s32u::dlsd(keys),
        "dlsd32n" => {
            use std::sync::atomic::Ordering::Relaxed;
            crate::pipelines::devour::AB_NET_SAMPLE.store(true, Relaxed);
            crate::engines::dlsd::s32u::dlsd(keys);
            crate::pipelines::devour::AB_NET_SAMPLE.store(false, Relaxed);
        },
        // The byte LSD with its buffer on the stack (up to 1024 keys).
        "lsd8s" => {
            use std::sync::atomic::Ordering::Relaxed;
            crate::engines::lsd::FORCE_BYTES.store(true, Relaxed);
            crate::engines::lsd::wu32::lsd_stack(keys);
            crate::engines::lsd::FORCE_BYTES.store(false, Relaxed);
        },
        // The byte LSD with its buffer kept between calls: the upper bound of
        // what a buffer on the stack could save (measure only).
        "lsd8r" => {
            use std::sync::atomic::Ordering::Relaxed;
            crate::engines::lsd::FORCE_BYTES.store(true, Relaxed);
            SCRATCH32.with(|s| crate::engines::lsd::wu32::lsd_encoded(keys, &mut s.borrow_mut()));
            crate::engines::lsd::FORCE_BYTES.store(false, Relaxed);
        },
        "pack" => crate::engines::lsd::ab_packed(keys),
        "roller" => ru32::roller(keys),
        other => panic!("ab_u32_engine: unknown engine {}", other),
    }
}

/// Dev only (feature `ab`): f32 engines alone, by name, in the total order:
/// the float-codec engines (`lsd`, `dlsd`, `roller`: the codec fused into
/// their passes), or `u_<name>` the u32 code on the encoded keys (one pass
/// each way): `u_chain` the whole u32 chain, `u_<engine>` a u32 engine
/// (`ab_u32_engine`). Anything else: the library.
#[doc(hidden)]
pub fn ab_f32_engine(name: &str, keys: &mut [f32]) {
    use crate::engines::{dlsd::d32, lsd::w32, roller::r32};
    use crate::pipelines::ravenous::f32_bits::{bits, decode, encode};
    let b = bits(keys);
    match name {
        // The library's sort (`f32t`: the name used by the f32 trials' runs).
        "f32t" => ravenous_sort(keys),
        // Dispatch cost (measure only): first arm / last arm.
        "nop_first" => {
            std::hint::black_box(&b);
        },
        "lsd" => w32::lsd(b),
        "dlsd" => d32::dlsd(b),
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
        other => panic!("ab_f32_engine: unknown engine {}", other),
    }
}

/// Dev only (feature `ab`): i32 engines alone (see `ab_u32_engine`).
#[doc(hidden)]
pub fn ab_i32_engine(name: &str, keys: &mut [i32]) {
    use crate::engines::{dlsd::di32, roller::ri32};
    let bits = crate::pipelines::devour::keys::bits_of(keys);
    match name {
        // v2on with the DLSD's 32-bit sample sorted by the network
        // (`v2onn`) and the other pending switches (as u32).
        m @ ("v2onn" | "v2onv" | "v2onf" | "v2onc" | "v2best") => {
            let all = m == "v2best";
            use std::sync::atomic::Ordering::Relaxed;
            crate::pipelines::devour::AB_NET_SAMPLE.store(all || m == "v2onn", Relaxed);
            crate::pipelines::devour::AB_PREFIX_VAR.store(all || m == "v2onv", Relaxed);
            crate::pipelines::devour::AB_FEW4_FAST.store(all || m == "v2onf", Relaxed);
            crate::pipelines::devour::AB_COUNT4.store(all || m == "v2onc", Relaxed);
            devour_sort(keys);
            crate::pipelines::devour::AB_NET_SAMPLE.store(false, Relaxed);
            crate::pipelines::devour::AB_PREFIX_VAR.store(false, Relaxed);
            crate::pipelines::devour::AB_FEW4_FAST.store(false, Relaxed);
            crate::pipelines::devour::AB_COUNT4.store(false, Relaxed);
        },
        "lsd8s" => {
            use std::sync::atomic::Ordering::Relaxed;
            crate::engines::lsd::FORCE_BYTES.store(true, Relaxed);
            crate::engines::lsd::wi32::lsd_stack(bits);
            crate::engines::lsd::FORCE_BYTES.store(false, Relaxed);
        },
        "lsd8" => {
            use std::sync::atomic::Ordering::Relaxed;
            crate::engines::lsd::FORCE_BYTES.store(true, Relaxed);
            crate::engines::lsd::wi32::lsd(bits);
            crate::engines::lsd::FORCE_BYTES.store(false, Relaxed);
        },
        "dlsd" => di32::dlsd(bits),
        "dlsdr" => SCRATCH32.with(|s| di32::dlsd_with(bits, &mut s.borrow_mut())),
        "pack" => {
            bits.iter_mut().for_each(|k| *k ^= 1 << 31);
            crate::engines::lsd::ab_packed(bits);
            bits.iter_mut().for_each(|k| *k ^= 1 << 31);
        },
        "roller" => ri32::roller(bits),
        // The i32 LSD alone (the `raw_e_lsd` f32 column used to fall to the
        // rollercoaster: no `lsd` arm).
        "lsd" => crate::engines::lsd::wi32::lsd(bits),
        other => panic!("ab_i32_engine: unknown engine {}", other),
    }
}

/// Dev only (feature `ab`): u64 engines alone (`ab_bits64_engine`): `lsd` the
/// library's LSD, `dlsd`, `dlsds`, `sm`, `roller`, `std`.
#[doc(hidden)]
pub fn ab_u64_engine(name: &str, keys: &mut [u64]) { ab_bits64_engine(name, keys, false) }

/// The engines of `ab_u64_engine` on encoded bits (`signed`: i64 keys, the
/// roller and the LSD of i64 decode them themselves).
fn ab_bits64_engine(name: &str, bits: &mut [u64], signed: bool) {
    use crate::engines::{dlsd, lsd, roller};
    use std::sync::atomic::Ordering::Relaxed;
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
        // The separate small sort's engine (`dlsd::mu64` / `mi64`).
        ("sm", false) => dlsd::mu64::dlsd(bits),
        ("sm", true) => dlsd::mi64::dlsd(bits),
        ("dlsds", false) => dlsd::su64::dlsd(bits),
        ("dlsds", true) => dlsd::si64::dlsd(bits),
        ("std", false) => bits.sort_unstable(),
        ("std", true) => bits.sort_unstable_by_key(|&k| k ^ (1 << 63)),
        ("roller", false) => roller::ru64::roller(bits),
        ("roller", true) => roller::ri64::roller(bits),
        (other, _) => panic!("ab_bits64_engine: unknown engine {}", other),
    }
}

/// Dev only (feature `ab`): i64 engines alone (see `ab_u64_engine`).
#[doc(hidden)]
pub fn ab_i64_engine(name: &str, keys: &mut [i64]) {
    let bits = crate::pipelines::devour::keys::bits_of(keys);
    ab_bits64_engine(name, bits, true)
}

/// Dev only (feature `ab`): L2 and largest cache forced to `bytes` (0: the
/// detected sizes).
#[doc(hidden)]
pub fn ab_set_l2(bytes: usize) {
    crate::cache::AB_L2.store(bytes, std::sync::atomic::Ordering::Relaxed);
}
