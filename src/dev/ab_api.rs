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
/// (the published workflow), then any of `2` (two keys per step), `3` (rotated buffers), `4`
/// (four interleaved histograms); false (keys untouched) for an unknown name.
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

/// Dev only (feature `ab`): gives one of gargantua's measured sizes (`whole`, `again`,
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
/// threads (0: the available parallelism), the un-scramble on the threads if `par_un`, else on
/// the calling thread; a name `leaf..` (`gargantua::sort_leaf`): that sort alone on the calling
/// thread; false (keys untouched) for an unknown name.
macro_rules! gargantua_mt {
    ($($name:ident: $t:ty, $keys:expr);*) => {$(
        #[doc(hidden)]
        pub fn $name(name: &str, keys: &mut [$t], threads: usize, par_un: bool) -> bool {
            use crate::engines::gargantua::{sort_leaf, sort_mt_cfg, Config};
            let keys = $keys(keys);
            sort_leaf(keys, name)
                || Config::parse(name).map(|c| sort_mt_cfg(keys, threads, c, par_un)).is_some()
        }
    )*};
}
use crate::engines::gargantua::arrays::of_narrow;
use crate::engines::gargantua::float::{of_f32, of_f64};
use crate::engines::gargantua::sized::{of_isize, of_usize};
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
    ab_gargantua_mt_usize: usize, of_usize;
    ab_gargantua_mt_isize: isize, of_isize;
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
/// large as they are: along the cycles of their permutation (`along`), or dealt by the
/// digits of their places.
#[doc(hidden)]
pub fn ab_gargantua_mt_by_key_in_place<T: Send + Sync, K: crate::SortKey, F: Fn(&T) -> K + Sync>(
    name: &str,
    records: &mut [T],
    key: F,
    threads: usize,
    along: bool,
) -> bool {
    use crate::engines::gargantua::Move;
    by_key(name, records, key, threads, if along { Move::Along } else { Move::Dealt })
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

/// Dev only (feature `ab`): pantagruel alone on i32 keys.
#[doc(hidden)]
pub fn ab_pantagruel_i32(keys: &mut [i32]) {
    // SAFETY: `i32` and `u32` have the same size and alignment; same borrow.
    let bits = unsafe { &mut *(keys as *mut [i32] as *mut [u32]) };
    crate::engines::pantagruel::sort(bits, 1 << 31)
}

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
        // x86 generic builds: the library's sort without the BMI2 twins of
        // the 32-bit LSDs (`AB_NO_BMI2_LSD`).
        "nobmil" => {
            use std::sync::atomic::Ordering::Relaxed;
            crate::engines::lsd::AB_NO_BMI2_LSD.store(true, Relaxed);
            crate::pipelines::devour::chain32::cu32::sort(keys);
            crate::engines::lsd::AB_NO_BMI2_LSD.store(false, Relaxed);
        },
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
        // The byte-digit LSD with its passes beyond the largest cache
        // through per-bucket lines: `lsdnt1` non-temporal stores, `lsdnt2`
        // ordinary stores (`NT`).
        d if d.starts_with("lsdnt") => {
            use std::sync::atomic::Ordering::Relaxed;
            crate::engines::lsd::FORCE_BYTES.store(true, Relaxed);
            crate::engines::lsd::NT.store(d[5..].parse().unwrap_or(0), Relaxed);
            crate::engines::lsd::wu32::lsd(keys);
            crate::engines::lsd::NT.store(0, Relaxed);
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
        // rollercoaster2 (an MSD by cache-sized pieces, prototype).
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
                crate::engines::lsd::stream_fence();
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
                crate::engines::lsd::stream_fence();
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
        // The stack DLSD of the chain alone, interleaved prefix sums or not.
        "dlsd32" => crate::engines::dlsd::s32u::dlsd(keys),
        "dlsd32n" => {
            use std::sync::atomic::Ordering::Relaxed;
            crate::pipelines::devour::AB_NET_SAMPLE.store(true, Relaxed);
            crate::engines::dlsd::s32u::dlsd(keys);
            crate::pipelines::devour::AB_NET_SAMPLE.store(false, Relaxed);
        },
        // dlsd32 with its phases timed (marks summed; printed every 20000
        // calls): measure only.
        "dlsdprof" => {
            use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
            static CALLS: AtomicU64 = AtomicU64::new(0);
            crate::pipelines::devour::AB_PROF.store(true, Relaxed);
            crate::engines::dlsd::s32u::dlsd(keys);
            crate::pipelines::devour::AB_PROF.store(false, Relaxed);
            if CALLS.fetch_add(1, Relaxed) % 20000 == 19999 {
                eprintln!("PROF n {}{}", keys.len(), crate::pipelines::devour::ab_prof_dump());
            }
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
        "dlsds" => crate::engines::dlsd::su32::dlsd(keys),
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
        // x86 generic builds: the library's sort without the BMI2 twins of
        // the 32-bit LSDs (`AB_NO_BMI2_LSD`).
        "nobmil" => {
            use std::sync::atomic::Ordering::Relaxed;
            crate::engines::lsd::AB_NO_BMI2_LSD.store(true, Relaxed);
            ravenous_sort(keys);
            crate::engines::lsd::AB_NO_BMI2_LSD.store(false, Relaxed);
        },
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

/// Dev only (feature `ab`): rollercoaster2, an MSD by cache-sized
/// pieces (first prototype, u32): the global histogram of the first digit
/// (8 bits or more, so that each bucket fits the largest cache); the bucket
/// regions handled in order: the unplaced keys at the head of the current
/// region, at most half the largest cache, are sorted in the cache on the
/// first digit (counting into a buffer); the current bucket's run then
/// leads the piece (no key of an earlier, complete bucket remains) and stays;
/// every other run is swapped with the block under its bucket's head, the
/// displaced keys coming back into the piece, which starts again; then each
/// bucket (now within the cache) is sorted by the DLSD.
fn roller2(keys: &mut [u32]) {
    let n = keys.len();
    let cache = crate::cache::largest_bytes();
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
            crate::engines::dlsd::s32u::dlsd(r);
        }
    }
}

/// Dev only (feature `ab`): one digit partition in place, as the loop of
/// American flag sort's in-place MSD (McIlroy, Bostic & McIlroy 1993) with
/// ska_sort's swap loop (Skarupke, 2016): for every bucket
/// not yet complete, each key of its remaining zone swapped to its digit's
/// head; repeated over the buckets left incomplete. `starts`: the exclusive
/// prefix sums of the digit over `a` (length nb + 1).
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

/// Dev only (feature `ab`): rollercoaster2's first digit forced to this many
/// bits (`p_r2<m><bits>`; 0: from the cache).
static R2_BITS: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

/// Dev only (feature `ab`): rollercoaster2's first pass only (`p_r2*`).
static R2_PASS_ONLY: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Dev only (feature `ab`): rollercoaster2's runs written from the buffer to
/// the heads by non-temporal stores (whole 64-byte lines; the ends of a run
/// by ordinary stores).
static R2_NT: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Dev only (feature `ab`): `run` (in the piece, in the cache) and `head`
/// (at a bucket's head, in memory) swapped line by line: 16 keys of `head`
/// read aside, the run's line written there by non-temporal stores, the 16
/// keys put in the run's place; the partial lines at the ends by ordinary
/// swaps. In place (64 bytes aside).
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
            crate::engines::lsd::stream_line(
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
            crate::engines::lsd::stream_line(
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
    // SAFETY: the regions count the digits of these keys.
    unsafe { crate::engines::msd::permute(keys, &mut heads, &ends, digit) };
}

/// Dev only (feature `ab`): rollercoaster2's first pass by fixed blocks
/// (every move a whole block). (1) The keys are read in order
/// and dealt to one buffer of `b` keys per bucket (all buffers within half
/// the largest cache); a full buffer is written as a whole block behind the
/// read front (non-temporal with `nt`). (2) The full blocks are grouped by
/// bucket by block swaps (each block written once in its slot). (3) Each
/// bucket's group is moved to its exact start, from the last bucket down,
/// and its buffer's rest appended (prototype: one move pass more than
/// buckets aligned on blocks would need).
/// Idea: in-place distribution by blocks (IPS4o / IPS²Ra, Axtmann et al.,
/// ESA 2017 / TOPC 2022).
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
    let half = crate::cache::largest_bytes() / 2;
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

/// Dev only (feature `ab`): rollercoaster2 reshaped (`roller2_<letters>`):
/// `no_copy` (a): the piece sorted into the buffer, the current bucket's run
/// written to its place, each other run written to its bucket's head after
/// the block under that head has been moved into the piece area (the next
/// piece); no copy back, no swap. `wide` (b): 11-bit first digit. `split`
/// (c): a bucket beyond twice the piece sorted again (its own min / max).
/// `in_place` (s): the piece partitioned in place (`ska_partition`, no
/// buffer), then its runs swapped with the blocks under the heads.
fn roller2_w(keys: &mut [u32], no_copy: bool, wide: bool, split: bool, in_place: bool) {
    let n = keys.len();
    let cache = crate::cache::largest_bytes();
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
            crate::engines::dlsd::s32u::dlsd(r);
        }
    }
}

/// Dev only (feature `ab`): keys of the light LSD on the stack.
const LIGHT_LSD_KEYS: usize = 4096;

/// Dev only (feature `ab`): a light LSD for small arrays (no digit
/// planning): the 4 bytes of every key counted in one read
/// (tables on the stack), the constant bytes skipped, then straight passes
/// between the keys and a buffer on the stack. `flip` is xored into the sort
/// key only (0 for u32, the sign bit for i32), the stored values unchanged.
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
    for (d, table) in counts.iter_mut().enumerate() {
        let shift = 8 * d as u32;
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
#[doc(hidden)]
pub fn ab_i32_engine(name: &str, keys: &mut [i32]) {
    use crate::engines::{dlsd::di32, roller::ri32};
    let bits = crate::pipelines::devour::keys::bits_of(keys);
    match name {
        // x86 generic builds: the library's sort without the BMI2 twins of
        // the 32-bit LSDs (`AB_NO_BMI2_LSD`).
        "nobmil" => {
            use std::sync::atomic::Ordering::Relaxed;
            crate::engines::lsd::AB_NO_BMI2_LSD.store(true, Relaxed);
            crate::pipelines::devour::chain32::ci32::sort(keys);
            crate::engines::lsd::AB_NO_BMI2_LSD.store(false, Relaxed);
        },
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
        "lsdlight" => {
            if bits.len() <= LIGHT_LSD_KEYS {
                lsd_light(bits, 0x8000_0000);
            } else {
                devour_sort(keys);
            }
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
        "dlsds" => crate::engines::dlsd::si32::dlsd(bits),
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

/// Dev only (feature `ab`): u64 engines alone: `lsd` the library's LSD,
/// `pack` the packed-bits LSD trial, else the library's sort.
#[doc(hidden)]
pub fn ab_u64_engine(name: &str, keys: &mut [u64]) {
    match name {
        "dv6" => crate::engines::dlsd::du64x::dlsd(keys),
        _ => ab_bits64_engine(name, keys, false),
    }
}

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
        // The separate small sort's engine with its phases timed (m0 sample,
        // m1 min / max, m2 two bytes; printed every 20000 calls).
        ("smprof", _) => {
            use std::sync::atomic::AtomicU64;
            static CALLS: AtomicU64 = AtomicU64::new(0);
            crate::pipelines::devour::AB_PROF.store(true, Relaxed);
            ab_bits64_engine("sm", bits, signed);
            crate::pipelines::devour::AB_PROF.store(false, Relaxed);
            if CALLS.fetch_add(1, Relaxed) % 20000 == 19999 {
                eprintln!("PROF n {}{}", bits.len(), crate::pipelines::devour::ab_prof_dump());
            }
        },
        // The DLSD with its phases timed (marks summed, printed every 20000
        // calls): measure only.
        ("dlsdprof", _) => {
            use std::sync::atomic::AtomicU64;
            static CALLS: AtomicU64 = AtomicU64::new(0);
            crate::pipelines::devour::AB_PROF.store(true, Relaxed);
            ab_bits64_engine("dlsd", bits, signed);
            crate::pipelines::devour::AB_PROF.store(false, Relaxed);
            if CALLS.fetch_add(1, Relaxed) % 20000 == 19999 {
                eprintln!("PROF n {}{}", bits.len(), crate::pipelines::devour::ab_prof_dump());
            }
        },
        // The 32-bit chain's DLSD (its measured decisions) on 64-bit keys.
        ("dlsd32p", false) => dlsd::s64u::dlsd(bits),
        ("dlsd32p", true) => dlsd::s64i::dlsd(bits),
        // The chain's candidate: the stack DLSD with the packed bits only.
        ("dlsdk", false) => dlsd::k64u::dlsd(bits),
        ("dlsdk", true) => dlsd::k64i::dlsd(bits),
        // The separate small sort's engine (`dlsd::mu64` / `mi64`).
        ("sm", false) => dlsd::mu64::dlsd(bits),
        ("sm", true) => dlsd::mi64::dlsd(bits),
        ("dlsds", false) => dlsd::su64::dlsd(bits),
        ("dlsds", true) => dlsd::si64::dlsd(bits),
        ("std", false) => bits.sort_unstable(),
        ("std", true) => bits.sort_unstable_by_key(|&k| k ^ (1 << 63)),
        ("roller", false) => roller::ru64::roller(bits),
        ("roller", true) => roller::ri64::roller(bits),
        ("pack", false) => lsd::ab_packed64(bits),
        (other, _) => panic!("ab_bits64_engine: unknown engine {}", other),
    }
}

/// Dev only (feature `ab`): i64 engines alone (see `ab_u64_engine`).
#[doc(hidden)]
pub fn ab_i64_engine(name: &str, keys: &mut [i64]) {
    let bits = crate::pipelines::devour::keys::bits_of(keys);
    match name {
        "dv6" => crate::engines::dlsd::di64x::dlsd(bits),
        "pack" => {
            bits.iter_mut().for_each(|k| *k ^= 1 << 63);
            crate::engines::lsd::ab_packed64(bits);
            bits.iter_mut().for_each(|k| *k ^= 1 << 63);
        },
        _ => ab_bits64_engine(name, bits, true),
    }
}

/// Dev only (feature `ab`): L2 and largest cache forced to `bytes` (0: the
/// detected sizes).
#[doc(hidden)]
pub fn ab_set_l2(bytes: usize) {
    crate::cache::AB_L2.store(bytes, std::sync::atomic::Ordering::Relaxed);
}

/// Dev only (feature `ab`): the 64-bit chain's mid-size trial mode (0: the
/// library's).
#[doc(hidden)]
pub fn ab_set_mid(m: u32) {
    crate::pipelines::devour::chain64::AB_MID.store(m, std::sync::atomic::Ordering::Relaxed);
}

/// Dev only (feature `ab`): the profiling marks on (`ab_prof`) or off.
#[doc(hidden)]
pub fn ab_set_prof(on: bool) {
    crate::pipelines::devour::AB_PROF.store(on, std::sync::atomic::Ordering::Relaxed);
}

/// Dev only (feature `ab`): the profiling marks' means since the last call.
#[doc(hidden)]
pub fn ab_prof_report() -> String { crate::pipelines::devour::ab_prof_dump() }

/// Dev only (feature `ab`): the DLSD's finish trial mode (0: the library's).
#[doc(hidden)]
pub fn ab_set_finish(m: u32) {
    crate::pipelines::devour::AB_FINISH.store(m, std::sync::atomic::Ordering::Relaxed);
}

/// Dev only (feature `ab`): the 64-bit separate small sort's trial mode.
#[doc(hidden)]
pub fn ab_set_sep(m: u32) {
    crate::pipelines::devour::chain64::AB_SEP.store(m, std::sync::atomic::Ordering::Relaxed);
}

/// Dev only (feature `ab`): seconds in the u64 rollercoaster's encode,
/// histogram, permutation and leaves (top level).
#[doc(hidden)]
pub fn ab_roller_prof(bits: &mut [u64]) -> [f64; 4] { crate::engines::roller::ru64::prof(bits) }

/// Dev only: one argsort variant alone (`words_pdq`, `words_devour`,
/// `words_local`, `words_ord`, `words_inplace`, `heads`, `keys`, `runs`).
pub fn ab_argsort(name: &str, bytes: &[u8]) -> Vec<u32> {
    use crate::pipelines::gluttonous::WordSort as W;
    match name {
        "words_pdq" => crate::pipelines::gluttonous::argsort_words(bytes, W::Pdq),
        "words_devour" => crate::pipelines::gluttonous::argsort_words(bytes, W::Devour),
        "words_local" => crate::pipelines::gluttonous::argsort_words(bytes, W::DevourLocal),
        "words_ord" => crate::pipelines::gluttonous::argsort_words(bytes, W::DevourLocalOrd),
        "words_inplace" => crate::pipelines::gluttonous::argsort_words(bytes, W::DevourInPlace),
        "heads" => crate::pipelines::gluttonous::argsort_words(bytes, W::Heads),
        "keys" => crate::pipelines::gluttonous::argsort_words(bytes, W::Keys),
        "runs" => crate::pipelines::gluttonous::argsort_words(bytes, W::Runs),
        o => panic!("unknown argsort engine {}", o),
    }
}

/// Dev only (feature `ab`): the 8-bit trials still pending from a mask (bits
/// 9-11, `AB_HIST8`: 2 the byte loads, 6 / 7 copies of the vector counters).
/// The other bits of the older masks (487: the fill, equal and order trials;
/// 15-22: the rank sort, the few-values count's sample) were written into the
/// library and are ignored; 4 / 5 (the few-values count) are the library now.
/// Bits 12-19 (2.1.10's small-array batch) are the library now (spread
/// probes for the 16-bit dominant value, the x86 short sort's dominant value,
/// the 32-bit light chain's range first, the window count's table on the
/// stack) or were rejected (the guard, the spread repetition probes, the
/// window's single lane), and are ignored.
#[doc(hidden)]
pub fn ab_set_bytes8(k: u32) {
    use crate::pipelines::devour as d;
    use std::sync::atomic::Ordering::Relaxed;
    d::AB_HIST8.store(((k >> 9) & 7) as u8, Relaxed);
}
