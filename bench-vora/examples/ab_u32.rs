//! Dev only: the u32 / i32 chain against its own LSD engine and blazing-radix,
//! in a binary that builds in seconds (the test crate takes minutes).
//!
//! cargo run --release --example ab_u32 --features "bench ab"
//! Env: T=u32|i32|char (default u32); SORTS="v2,lsd,std,blz" (`v2` the library,
//! `lsd` the LSD engine alone, no detector (`dlsd`, `roller`: those engines alone): v2 - lsd on a cell whose path
//! ends in the LSD is what the chain's failed questions cost);
//! `copy` (f32 only) the u32 chain on the encoded keys;
//! DOM_SIZES="300,1000,..."; TOTAL (keys per measure, default 4M);
//! GEN=text (only the distributions containing text); GENS=a,b (only these, short names as printed); CHECK=1 (every sort
//! against `sort_unstable` first); FRESH=1 (new pages for every allocation
//! of 128 KiB or more: `common/fresh_pages.rs`).
//! TRACE build (feature `v2_trace`): the decision labels of v2 per cell.
//! Output: ns per key, each sort timed alone (its fresh copy outside the
//! timer), median of REPS (7), random order; the last column: the copy alone.

#[allow(dead_code, unused_imports)]
#[path = "../../src/generators/mod.rs"]
mod generators;

#[path = "common/fresh_pages.rs"] mod fresh_pages;
#[global_allocator]
static ALLOC: fresh_pages::Fresh = fresh_pages::Fresh;

use std::time::Instant;
use voracious_radix_sort::{ab_i32_engine, ab_i32_lsd, ab_u32_engine, ab_u32_lsd, devour_sort};

type Gens<T> = Vec<(&'static dyn Fn(usize) -> Vec<T>, &'static str)>;

trait Key: Copy + PartialEq + Send + Sync + std::fmt::Debug + 'static {
    /// The library's sort for this type.
    fn v2(w: &mut [Self]);
    /// The reference sort (std; total order for floats).
    fn reference(w: &mut [Self]);
    /// glidesort (32-bit keys; the library's sort for the others).
    fn glide(w: &mut [Self]);
    fn gens() -> Gens<Self>;
    fn lsd(w: &mut [Self]);
    fn blz(w: &mut [Self]);
    /// voracious 1.2.2 (the last v1 release, bug fixes only; external crate).
    fn v1(w: &mut [Self]);
    fn turbo(w: &mut [Self]);
    /// radsort (LSD radix sort crate; wired for u32, i32 and f32 only).
    fn rads(_w: &mut [Self]) { unimplemented!("radsort column: u32, i32 and f32 only") }
    /// std / glidesort at their best on floats: the keys encoded to u32 in
    /// one pass, sorted as integers, decoded (f32 only).
    fn std_enc(_w: &mut [Self]) { unimplemented!("std_enc column: f32 only") }
    fn glide_enc(_w: &mut [Self]) { unimplemented!("glide_enc column: f32 only") }
    /// std unstable by `partial_cmp` (the float comparison itself; panics
    /// on NaN, generators without NaN only; f32 only).
    fn std_pcmp(_w: &mut [Self]) { unimplemented!("std_pcmp column: f32 only") }
    fn engine(name: &str, w: &mut [Self]);
    /// An A/B copy of the chain (none at the moment: one is regenerated from
    /// the library's chain when a trial needs it; f32: the u32 chain on the
    /// encoded keys).
    fn copy(_w: &mut [Self]) { unimplemented!("copy column: no A/B copy (f32 only)") }
    fn enc(k: Self) -> u32;
}

impl Key for u32 {
    fn v2(w: &mut [u32]) { devour_sort(w) }
    fn glide(w: &mut [u32]) { glidesort::sort(w) }
    fn reference(w: &mut [u32]) { w.sort_unstable() }
    fn gens() -> Gens<u32> {
        let mut g = generators::unsigned_u32::generators_u32();
        g.extend(generators::int_extra::extra_u32::generators());
        g.extend(pack_gens::<u32>(|x| x));
        g.extend(dominant_adversary::<u32>(|x| x));
        g
    }
    fn lsd(w: &mut [u32]) { ab_u32_lsd(w) }
    fn blz(w: &mut [u32]) { blazing_radix::radix_sort::<u32>(w) }
    fn v1(w: &mut [u32]) { voracious_v1::RadixSort::voracious_sort(w) }
    fn turbo(w: &mut [u32]) { turbosort::sort(w) }
    fn rads(w: &mut [u32]) { radsort::sort(w) }
    fn engine(name: &str, w: &mut [u32]) { ab_u32_engine(name, w) }
    fn enc(k: u32) -> u32 { k }
}

impl Key for i32 {
    fn v2(w: &mut [i32]) { devour_sort(w) }
    fn glide(w: &mut [i32]) { glidesort::sort(w) }
    fn reference(w: &mut [i32]) { w.sort_unstable() }
    fn gens() -> Gens<i32> {
        let mut g = generators::signed_i32::generators_i32();
        g.extend(generators::int_extra::extra_i32::generators());
        g.extend(pack_gens::<i32>(|x| x as i32));
        g.extend(dominant_adversary::<i32>(|x| x as i32));
        g
    }
    fn lsd(w: &mut [i32]) { ab_i32_lsd(w) }
    fn blz(w: &mut [i32]) { blazing_radix::radix_sort::<i32>(w) }
    fn rads(w: &mut [i32]) { radsort::sort(w) }
    fn v1(w: &mut [i32]) { voracious_v1::RadixSort::voracious_sort(w) }
    fn turbo(w: &mut [i32]) { turbosort::sort(w) }
    fn engine(name: &str, w: &mut [i32]) { ab_i32_engine(name, w) }
    fn enc(k: i32) -> u32 { (k as u32) ^ 0x8000_0000 }
}

/// f32 engines on the encoded keys (`ab_f32_engine`), by name prefix and
/// by name.
const F32_PREFIXES: [&str; 8] =
    ["u_", "raw_e_", "step_", "roller2_", "p_flag", "p_scat", "p_r2", "p_blk"];
const F32_NAMES: [&str; 5] = ["v2onn", "v2onv", "v2onf", "v2onc", "v2best"];

/// The `char` as its code points (`u32`, same order).
fn codes(w: &mut [char]) -> &mut [u32] {
    // SAFETY: `char` has the size and alignment of `u32`, every `char` is a valid `u32`.
    unsafe { std::slice::from_raw_parts_mut(w.as_mut_ptr() as *mut u32, w.len()) }
}

/// The `char` distributions of the official bench (the 5 basic ones, then the text ones).
fn char_gens() -> Gens<char> {
    let mut g = generators::char::generators_char();
    g.extend(generators::narrow_extra::extra_char::generators());
    g
}

impl Key for char {
    fn v2(w: &mut [char]) { devour_sort(w) }
    fn glide(w: &mut [char]) { glidesort::sort(w) }
    fn reference(w: &mut [char]) { w.sort_unstable() }
    fn gens() -> Gens<char> { char_gens() }
    fn lsd(w: &mut [char]) { ab_u32_lsd(codes(w)) }
    fn blz(w: &mut [char]) { blazing_radix::radix_sort::<u32>(codes(w)) }
    fn v1(w: &mut [char]) { voracious_v1::RadixSort::voracious_sort(w) }
    fn turbo(w: &mut [char]) { turbosort::sort(codes(w)) }
    fn engine(name: &str, w: &mut [char]) { ab_u32_engine(name, codes(w)) }
    fn enc(k: char) -> u32 { k as u32 }
}

/// Dev distributions with bits equal in every key that do not fill whole
/// digits (the packed-bits trial): multiples of 8 over 2^25, two bit fields
/// (6 bits at 20, 12 bits at 0), multiples of 24 over 2^24, two wide fields
/// (8 bits at 24, 18 bits at 0: 26 varying bits, the DLSD's prefix inexact).
fn pack_gens<T: 'static>(f: fn(u32) -> T) -> Gens<T> {
    fn mk<T>(n: usize, f: fn(u32) -> T, g: fn(u32) -> u32) -> Vec<T> {
        let mut s = 0x2545_F491_4F6C_DD1Du64 ^ n as u64;
        (0..n).map(|_| f(g(rng(&mut s) as u32))).collect()
    }
    let b: [Box<dyn Fn(usize) -> Vec<T>>; 4] = [
        Box::new(move |n| mk(n, f, |r| (r & 0x3F_FFFF) << 3)),
        Box::new(move |n| mk(n, f, |r| ((r >> 26) << 20) | (r & 0xFFF))),
        Box::new(move |n| mk(n, f, |r| (r & 0xA_FFFF) * 24)),
        Box::new(move |n| mk(n, f, |r| (r & 0xFF00_0000) | ((r >> 6) & 0x3_FFFF))),
    ];
    let [a, c, d, e] = b;
    vec![
        (Box::leak(a), "-- Mult 8:"),
        (Box::leak(c), "-- Bitfield:"),
        (Box::leak(d), "-- Mult 24:"),
        (Box::leak(e), "-- Bitfield 26:"),
    ]
}

/// Dev only: the adversary of the dominant-value step of the 32-bit chain
/// (`DOM_ASIDE`): one value at the 8 probes of `short32` (i * n / 8) and at
/// the 16 first positions of the spread sample (golden ratio), every other
/// key random and distinct from it, so that the value looks dominant but
/// holds a few keys only (the set-aside pass then saves nothing).
fn dominant_adversary<T: 'static>(f: fn(u32) -> T) -> Gens<T> {
    let g: Box<dyn Fn(usize) -> Vec<T>> = Box::new(move |n: usize| {
        let mut s = 0x9E37_79B9_7F4A_7C15u64 ^ n as u64;
        let mut v: Vec<u32> = (0..n).map(|_| (rng(&mut s) as u32) | 1).collect();
        for i in 0..8 {
            v[i * n / 8] = 0;
        }
        for i in 0..16u64 {
            let at = ((((i.wrapping_mul(0x9E37_79B9_7F4A_7C15)) >> 32) * n as u64) >> 32) as usize;
            v[at.min(n - 1)] = 0;
        }
        v.into_iter().map(f).collect()
    });
    vec![(Box::leak(g), "-- Dom probes :")]
}

/// Other key types (the refactor's A/B of the shared engines): only `v2`
/// (the library) and `std` are meaningful; the 32-bit sorts map to `v2`.
macro_rules! other_key {
    ($t:ty, $gens:expr, $v2:expr, $reference:expr) => {
        impl Key for $t {
            fn v2(w: &mut [$t]) { $v2(w) }
            fn reference(w: &mut [$t]) { $reference(w) }
            fn glide(_: &mut [$t]) { panic!("ab_u32: no glide column for this key type") }
            fn gens() -> Gens<$t> { $gens }
            fn lsd(_: &mut [$t]) { panic!("ab_u32: no lsd column for this key type") }
            fn blz(_: &mut [$t]) { panic!("ab_u32: no blz column for this key type") }
            fn v1(_: &mut [$t]) { panic!("ab_u32: no v1 column for this key type") }
            fn turbo(_: &mut [$t]) { panic!("ab_u32: no turbo column for this key type") }
            fn engine(name: &str, _: &mut [$t]) {
                panic!("ab_u32: no engine column {} for this key type", name)
            }
            fn enc(_: $t) -> u32 { 0 }
        }
    };
}

/// 8-bit keys: the library, the rivals (`blz`, `glide`, `turbo`, `rdst`,
/// `v1`) and the distributions of the type plus `narrow_extra`.
/// Dev only: the adversaries of the 8-bit few-values histogram (its guess is
/// the values of the first 64 keys): those keys on 3 values, then every value
/// (`Few64_all`), or then 8 other values (`Few64_8`); the spread sample's
/// positions on 3 values, the rest random (`Spread64`); the first 8192 keys
/// on 3 values, the rest random (`Prefix8k`).
fn adversary8<T: Copy + 'static>(conv: fn(u8) -> T) -> Gens<T> {
    fn make<T: Copy>(n: usize, conv: fn(u8) -> T, rest: &dyn Fn(u64) -> u8) -> Vec<T> {
        let mut x = 0x9E37_79B9_7F4A_7C15u64;
        (0..n)
            .map(|i| {
                x = x.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
                let r = x >> 33;
                let v = if i < 64 { [7u8, 99, 200][(r % 3) as usize] } else { rest(r) };
                conv(v)
            })
            .collect()
    }
    let all: &'static dyn Fn(usize) -> Vec<T> = Box::leak(Box::new(move |n| make(n, conv, &|r| r as u8)));
    let eight: &'static dyn Fn(usize) -> Vec<T> =
        Box::leak(Box::new(move |n| {
        make(n, conv, &|r| [1u8, 40, 77, 120, 150, 180, 230, 250][(r % 8) as usize])
    }));
    // The spread sample's own positions (frac(i x golden ratio) x n, as
    // `special::spread`) on 3 values, every other key random: the adversary
    // of a sample taken there.
    let spread: &'static dyn Fn(usize) -> Vec<T> = Box::leak(Box::new(move |n: usize| {
        let mut v: Vec<T> = make(n, conv, &|r| r as u8);
        for i in 0..64u64 {
            let at = ((((i.wrapping_mul(0x9E37_79B9_7F4A_7C15)) >> 32) * n as u64) >> 32) as usize;
            if at < n {
                v[at] = conv([7u8, 99, 200][(i % 3) as usize]);
            }
        }
        v
    }));
    // The prefix the sample may be spread over (64 cache lines of up to 128
    // bytes) on 3 values, every key after it random: the adversary of a
    // sample taken in the first lines.
    let prefix: &'static dyn Fn(usize) -> Vec<T> = Box::leak(Box::new(move |n: usize| {
        let mut v: Vec<T> = make(n, conv, &|r| r as u8);
        for (i, k) in v.iter_mut().enumerate().take(64 * 128) {
            *k = conv([7u8, 99, 200][i % 3]);
        }
        v
    }));
    vec![
        (all, "-- Few64 all   :"),
        (eight, "-- Few64 8     :"),
        (spread, "-- Spread64    :"),
        (prefix, "-- Prefix8k    :"),
    ]
}

macro_rules! key8 {
    ($t:ty, $gens:expr, $extra:expr) => {
        key8!($t, $gens, $extra, |_: &str, _: &mut [$t]| panic!("nw_ columns: unsigned keys"));
    };
    ($t:ty, $gens:expr, $extra:expr, $small:expr) => {
        impl Key for $t {
            fn v2(w: &mut [$t]) { devour_sort(w) }
            fn reference(w: &mut [$t]) { w.sort_unstable() }
            fn glide(w: &mut [$t]) { glidesort::sort(w) }
            fn gens() -> Gens<$t> {
                let mut g = $gens;
                g.extend($extra);
                g.extend(adversary8::<$t>(|v| v as $t));
                g
            }
            fn lsd(w: &mut [$t]) { devour_sort(w) }
            fn blz(w: &mut [$t]) { blazing_radix::radix_sort::<$t>(w) }
            fn v1(w: &mut [$t]) { voracious_v1::RadixSort::voracious_sort(w) }
            fn turbo(w: &mut [$t]) { turbosort::sort(w) }
            fn engine(name: &str, w: &mut [$t]) {
                if name == "rdst" {
                    use rdst::RadixSort as _;
                    w.radix_sort_unstable();
                } else if name.starts_with("nw_") {
                    $small(name, w)
                } else {
                    panic!("ab_u32: no engine column {} for 8-bit keys", name)
                }
            }
            fn enc(_: $t) -> u32 { 0 }
        }
    };
}

key8!(
    u8,
    generators::unsigned_u8::generators_u8(),
    generators::narrow_extra::extra_u8::generators(),
    voracious_radix_sort::ab_small_u8
);
// Dev only: u16 here for the small sorts' smoke test (`nw_` columns); the
// u16 chain's own A/B is `ab_u16`.
key8!(
    u16,
    generators::unsigned_u16::generators_u16(),
    generators::narrow_extra::extra_u16::generators(),
    voracious_radix_sort::ab_small_u16
);
key8!(i8, generators::signed_i8::generators_i8(), generators::narrow_extra::extra_i8::generators());
/// 64-bit keys: their engines alone (`lsd`, `lsd8`, `dlsd`, `roller`,
/// `pack`, `dv6`), the rivals (`blz`, `glide`, `turbo`, `rdst`) and
/// the 64-bit distributions (`wide64_extra`).
macro_rules! key64 {
    ($t:ty, $gens:expr, $extra:expr, $wide:expr, $engine:path) => {
        impl Key for $t {
            fn v2(w: &mut [$t]) { devour_sort(w) }
            fn reference(w: &mut [$t]) { w.sort_unstable() }
            fn glide(w: &mut [$t]) { glidesort::sort(w) }
            fn gens() -> Gens<$t> {
                let mut g = $gens;
                g.extend($extra);
                g.extend($wide);
                g.extend(adversarial64::gens::<$t>());
                g
            }
            fn lsd(w: &mut [$t]) { $engine("lsd", w) }
            fn blz(w: &mut [$t]) { blazing_radix::radix_sort::<$t>(w) }
            fn v1(w: &mut [$t]) { voracious_v1::RadixSort::voracious_sort(w) }
            fn turbo(w: &mut [$t]) { turbosort::sort(w) }
            fn engine(name: &str, w: &mut [$t]) {
                if name == "rdst" {
                    use rdst::RadixSort as _;
                    w.radix_sort_unstable();
                } else {
                    $engine(name, w)
                }
            }
            fn enc(_: $t) -> u32 { 0 }
        }
    };
}

/// Dev only: the inputs built against the small 64-bit engine's gapped
/// bytes (trial 128 of the finish switch), measured next to the target
/// cells (never in the official benches).
mod adversarial64 {
    use std::sync::atomic::{AtomicU64, Ordering::Relaxed};

    static SEED: AtomicU64 = AtomicU64::new(0x9E37_79B9_7F4A_7C15);

    fn rng() -> impl FnMut() -> u64 {
        let mut s = SEED.fetch_add(0x2545_F491_4F6C_DD1D, Relaxed) | 1;
        move || {
            s ^= s << 13;
            s ^= s >> 7;
            s ^= s << 17;
            s
        }
    }

    /// Snowflake ids (a constant run at bits 17-21), but one key in 500
    /// (at least one) with random bits in the run: the sample sees the run,
    /// the keys do not have it (the full read is paid for nothing).
    pub fn gap_filled(n: usize) -> Vec<u64> {
        let mut r = rng();
        let base = 1_700_000_000_000u64;
        let mut v: Vec<u64> = (0..n)
            .map(|i| ((base + i as u64 / 4) << 22) | ((r() & 31) << 12) | (r() & 4095))
            .collect();
        for _ in 0..(n / 500).max(1) {
            let at = (r() % n as u64) as usize;
            v[at] |= (r() % 31 + 1) << 17;
        }
        v
    }

    /// A range across 2^40 with a constant run at bits 17-21: the raw keys
    /// vary on every bit from 22 to 40, `key - min` on 29 (the guard).
    pub fn straddle_gap(n: usize) -> Vec<u64> {
        let mut r = rng();
        let base = (1u64 << 40) - (1 << 28);
        (0..n).map(|_| base + (((r() & 127) << 22) | (r() & 0x1_FFFF))).collect()
    }

    /// The same with a constant run of 8 bits (14-21): the library's
    /// gapped digits (`GAP_BITS`) take it, without a guard on the range.
    pub fn straddle_gap8(n: usize) -> Vec<u64> {
        let mut r = rng();
        let base = (1u64 << 40) - (1 << 28);
        (0..n).map(|_| base + (((r() & 127) << 22) | (r() & 0x3FFF))).collect()
    }

    /// 4 random values, but a fifth as the very last key: the sample sees
    /// at most 4, the few values' count reads every key before giving up
    /// (its whole pass paid for nothing).
    pub fn few4_late(n: usize) -> Vec<u64> {
        let mut r = rng();
        let values = [r(), r(), r(), r()];
        let mut v: Vec<u64> = (0..n).map(|_| values[(r() % 4) as usize]).collect();
        if let Some(last) = v.last_mut() {
            *last = r();
        }
        v
    }

    pub trait From64: Sized {
        fn from64(v: Vec<u64>) -> Vec<Self>;
    }
    impl From64 for u64 {
        fn from64(v: Vec<u64>) -> Vec<u64> { v }
    }
    /// i64: around zero (the encoded keys across 2^63).
    impl From64 for i64 {
        fn from64(v: Vec<u64>) -> Vec<i64> {
            v.into_iter().map(|x| (x as i64).wrapping_sub(1 << 40)).collect()
        }
    }

    fn gap_filled_t<T: From64>(n: usize) -> Vec<T> { T::from64(gap_filled(n)) }
    fn straddle_gap_t<T: From64>(n: usize) -> Vec<T> { T::from64(straddle_gap(n)) }
    fn straddle_gap8_t<T: From64>(n: usize) -> Vec<T> { T::from64(straddle_gap8(n)) }
    fn few4_late_t<T: From64>(n: usize) -> Vec<T> { T::from64(few4_late(n)) }

    pub fn gens<T: From64 + 'static>() -> super::Gens<T> {
        vec![
            (&gap_filled_t::<T>, "-- Adv gap filled :"),
            (&straddle_gap_t::<T>, "-- Adv straddle gap :"),
            (&straddle_gap8_t::<T>, "-- Adv straddle gap8 :"),
            (&few4_late_t::<T>, "-- Adv few4 late :"),
        ]
    }
}

key64!(
    u64,
    generators::unsigned_u64::generators_u64(),
    generators::int_extra::extra_u64::generators(),
    generators::wide64_extra::generators_u64(),
    voracious_radix_sort::ab_u64_engine
);
key64!(
    i64,
    generators::signed_i64::generators_i64(),
    generators::int_extra::extra_i64::generators(),
    generators::wide64_extra::generators_i64(),
    voracious_radix_sort::ab_i64_engine
);

other_key!(
    u128,
    generators::unsigned_u128::generators_u128(),
    devour_sort,
    <[u128]>::sort_unstable
);
other_key!(i128, generators::signed_i128::generators_i128(), devour_sort, <[i128]>::sort_unstable);
// f32: the library against its rivals (blazing sorts f32 natively; glidesort
// with the total order), unlike the other keys of `other_key`.
/// f32 keys encoded in place to u32 in the float total order, sorted by
/// `sort` as integers, decoded: how a user who knows the trick calls a
/// comparison sort on floats.
fn f32_as_u32(w: &mut [f32], sort: impl Fn(&mut [u32])) {
    // SAFETY: f32 and u32 have the same size and alignment.
    let u = unsafe { std::slice::from_raw_parts_mut(w.as_mut_ptr().cast::<u32>(), w.len()) };
    u.iter_mut().for_each(|k| *k ^= (((*k as i32) >> 31) as u32) | 0x8000_0000);
    sort(u);
    u.iter_mut().for_each(|k| *k ^= ((!*k as i32 >> 31) as u32) | 0x8000_0000);
}

impl Key for f32 {
    fn v2(w: &mut [f32]) { voracious_radix_sort::ravenous_sort(w) }
    // std as the official bench calls it (unstable, total_cmp); same
    // output as the stable sort (total_cmp is a total order on the bits).
    fn reference(w: &mut [f32]) { w.sort_unstable_by(f32::total_cmp) }
    fn glide(w: &mut [f32]) { glidesort::sort_by(w, f32::total_cmp) }
    fn gens() -> Gens<f32> { generators::float_32::generators_f32() }
    fn lsd(w: &mut [f32]) { voracious_radix_sort::ab_f32_engine("lsd", w) }
    fn blz(w: &mut [f32]) { blazing_radix::radix_sort::<f32>(w) }
    fn v1(w: &mut [f32]) { voracious_v1::RadixSort::voracious_sort(w) }
    fn turbo(w: &mut [f32]) { turbosort::sort(w) }
    fn rads(w: &mut [f32]) { radsort::sort(w) }
    fn std_enc(w: &mut [f32]) { f32_as_u32(w, |u| u.sort_unstable()) }
    fn glide_enc(w: &mut [f32]) { f32_as_u32(w, glidesort::sort) }
    fn std_pcmp(w: &mut [f32]) { w.sort_unstable_by(|a, b| a.partial_cmp(b).unwrap()) }
    fn engine(name: &str, w: &mut [f32]) { voracious_radix_sort::ab_f32_engine(name, w) }
    // The whole u32 chain on the encoded keys.
    fn copy(w: &mut [f32]) { voracious_radix_sort::ab_f32_engine("u_chain", w) }
    fn enc(k: f32) -> u32 {
        let b = k.to_bits();
        b ^ ((((b as i32) >> 31) as u32) | 0x8000_0000)
    }
}
other_key!(
    f64,
    generators::float_64::generators_f64(),
    voracious_radix_sort::ravenous_sort,
    // The unstable std sort (the "std" column; the stable one is not std at its
    // best); the total order separates every bit pattern, so it is also the
    // reference of the checks.
    |w: &mut [f64]| w.sort_unstable_by(f64::total_cmp)
);

/// A column's sort, called on each work array.
type SortFn<T> = Box<dyn Fn(&mut [T])>;

/// The sort a column names, resolved once before the timed loops. Matching
/// the name inside the timer cost the ~150 string tests of `run` on every
/// sort (a few ns, more than the tie rule's 2 ns at 500 keys), and that cost
/// changed with the column's place in `run` and whenever a column was added,
/// so two versions of this example did not time the same work. Plain names
/// map to their function; the others keep `run`, whose prefixes set a trial
/// switch around the sort.
fn resolve<T: Key>(name: &str) -> SortFn<T> {
    if name.starts_with("v2eq") {
        // Its 8-bit switches are set outside the timer (`bytes8_mask`).
        return Box::new(T::v2);
    }
    match name {
        "v2" => Box::new(T::v2),
        "std" => Box::new(T::reference),
        "blz" => Box::new(T::blz),
        "rads" => Box::new(T::rads),
        "std_enc" => Box::new(T::std_enc),
        "glide_enc" => Box::new(T::glide_enc),
        "std_pcmp" => Box::new(T::std_pcmp),
        "v1" => Box::new(T::v1),
        "turbo" => Box::new(T::turbo),
        "glide" => Box::new(T::glide),
        "lsd" => Box::new(T::lsd),
        "copy" => Box::new(T::copy),
        other => {
            let other = other.to_string();
            Box::new(move |w: &mut [T]| run(&other, w))
        },
    }
}

/// The 8-bit switches a column runs with (`v2eq<mask>`; 0 for the others),
/// stored before each sort, outside the timer.
fn bytes8_mask(name: &str) -> u32 {
    name.strip_prefix("v2eq").map_or(0, |v| v.parse().unwrap())
}

fn run<T: Key>(name: &str, w: &mut [T]) {
    // `v2eq<mask>`: the library with the 8-bit trials of `mask`
    // (`ab_set_bytes8`; 0 the library itself, same switch stores).
    if let Some(v) = name.strip_prefix("v2eq") {
        voracious_radix_sort::ab_set_bytes8(v.parse().unwrap());
        T::v2(w);
        voracious_radix_sort::ab_set_bytes8(0);
        return;
    }
    // `sepN_<sort>`: <sort> with the 64-bit separate small sort's mode N.
    if let Some(rest) = name.strip_prefix("sep") {
        if let Some((v, sort)) = rest.split_once('_') {
            voracious_radix_sort::ab_set_sep(v.parse().unwrap());
            run(sort, w);
            voracious_radix_sort::ab_set_sep(0);
            return;
        }
    }
    // `l2mN_<sort>`: <sort> with the L2 and largest cache forced to N MiB.
    if let Some(rest) = name.strip_prefix("l2m") {
        if let Some((v, sort)) = rest.split_once('_') {
            voracious_radix_sort::ab_set_l2(v.parse::<usize>().unwrap() << 20);
            run(sort, w);
            voracious_radix_sort::ab_set_l2(0);
            return;
        }
    }
    // `finN_<sort>`: <sort> with the DLSD's finish trial mode N.
    if let Some(rest) = name.strip_prefix("fin") {
        if let Some((v, sort)) = rest.split_once('_') {
            voracious_radix_sort::ab_set_finish(v.parse().unwrap());
            run(sort, w);
            voracious_radix_sort::ab_set_finish(0);
            return;
        }
    }
    // `midN_<sort>`: <sort> with the 64-bit chain's mid-size trial mode N.
    if let Some(rest) = name.strip_prefix("mid") {
        if let Some((v, sort)) = rest.split_once('_') {
            voracious_radix_sort::ab_set_mid(v.parse().unwrap());
            run(sort, w);
            voracious_radix_sort::ab_set_mid(0);
            return;
        }
    }
    match name {
        "std" => T::reference(w),
        "blz" => T::blz(w),
        "rads" => T::rads(w),
        "std_enc" => T::std_enc(w),
        "glide_enc" => T::glide_enc(w),
        "std_pcmp" => T::std_pcmp(w),
        "v1" => T::v1(w),
        "turbo" => T::turbo(w),
        "glide" => T::glide(w),
        "lsd" => T::lsd(w),
        "copy" => T::copy(w),
        "dlsd" | "dlsdr" | "dlsds" | "sm" | "dlsd32p" | "dlsdk"
        | "roller" | "lsd8" | "lsd8r" | "lsd8s" | "dlsd32" | "dlsdprof" | "dlsd32n" | "lsdlight" | "roller2" | "pack" | "rdst" => {
            T::engine(name, w)
        },
        d if d.starts_with("dv") || d.starts_with("nw_") => T::engine(name, w),
        // f32: a u32 engine on the encoded keys (`ab_f32_engine`).
        d if F32_PREFIXES.iter().any(|p| d.starts_with(p)) || F32_NAMES.contains(&d) => {
            T::engine(name, w)
        },
        "raw_split" | "raw_whole" | "raw_i32" | "raw_split2" => T::engine(name, w),
        a if a == "nobmil" || a == "nop_first" || a == "nop_last" || a == "raw_chain_xr" || a == "raw_chain_xs" || a.starts_with("raw_chain_xz") || a.starts_with("f32t") || a.starts_with("f32prof") || a == "raw_eqw" || a == "raw_chain_cand" || a == "raw_chain_xt" || a.starts_with("raw_chain_xe") || a.starts_with("raw_chain_xl") || a.starts_with("raw_chain_xm") || a.starts_with("raw_auto") || a.starts_with("rawb_auto") || a.starts_with("rawc_cut") || a.starts_with("rawd_cut") => T::engine(a, w),
        "raw_i32b" | "raw_int" | "raw_eq" | "raw_combo" | "raw_hook" | "raw_hook0" | "raw_hook2"
        | "raw_chain" | "raw_chain_eq" | "raw_chain_sp" | "hk_all" | "hk_allf" | "hk_alll" | "hk_tops" | "hk_stat" | "hk_sp" | "hk_int" | "hk_intf" | "raw_chain_xf" | "raw_chain_x" | "raw_chain_y" | "raw_chain_xh" | "raw_chain_yh" | "raw_chain_xc" | "raw_chain_xk" | "raw_chain_s1" | "raw_chain_s2"
        | "raw_chain_s3" => {
            T::engine(name, w)
        },
        d if d.starts_with("lsdnt") => {
            T::engine(name, w)
        },
        "v2" => T::v2(w),
        // An unknown name used to run another sort silently (a run of new
        // columns measured the library; `raw_e_lsd` was the rollercoaster).
        other => panic!("ab_u32: unknown sort column {}", other),
    }
}

fn rng(seed: &mut u64) -> u64 {
    *seed ^= *seed << 13;
    *seed ^= *seed >> 7;
    *seed ^= *seed << 17;
    *seed
}

fn order(rep: usize, j: usize, k: usize) -> usize {
    let mut p: Vec<usize> = (0..k).collect();
    let mut seed = 0x9E37_79B9_7F4A_7C15u64 ^ (rep as u64).wrapping_mul(0xD1B5_4A32_D192_ED03);
    for i in (1..k).rev() {
        let r = rng(&mut seed) as usize % (i + 1);
        p.swap(i, r);
    }
    p[j]
}

fn name_of(title: &str) -> String {
    title.trim_start_matches("--").trim_end_matches(':').trim().replace(' ', "_")
}

fn gens_wanted<T: Key>() -> Gens<T> {
    let want = std::env::var("GEN").ok();
    // GENS=a,b,c: only the distributions whose short name (as printed,
    // `_` for spaces) is in the list.
    let list: Option<Vec<String>> = std::env::var("GENS")
        .ok()
        .filter(|v| !v.is_empty())
        .map(|v| v.split(',').map(String::from).collect());
    T::gens()
        .into_iter()
        .filter(|(_, t)| want.as_ref().is_none_or(|w| t.contains(w.as_str())))
        .filter(|(_, t)| list.as_ref().is_none_or(|l| l.iter().any(|x| *x == name_of(t))))
        .collect()
}

/// The same keys bit for bit (floats: NaN equals itself, -0.0 differs from
/// +0.0, as the total order sorts them); every key type here is a primitive
/// without padding.
fn same_bits<T: Copy>(a: &[T], b: &[T]) -> bool {
    let bytes = |s: &[T]| {
        // SAFETY: primitive keys without padding, every byte initialised.
        unsafe { std::slice::from_raw_parts(s.as_ptr() as *const u8, std::mem::size_of_val(s)) }
    };
    a.len() == b.len() && bytes(a) == bytes(b)
}

fn check<T: Key>(sorts: &[String], sizes: &[usize]) {
    for &n in sizes {
        for (gen, title) in gens_wanted::<T>().iter() {
            let a = gen(n);
            let mut r = a.clone();
            T::reference(&mut r);
            for s in sorts {
                let mut w = a.clone();
                run(s, &mut w);
                assert!(same_bits(&w, &r), "n {} {} sort {}", n, title, s);
            }
        }
    }
    println!("check ok");
}

#[cfg(feature = "v2_trace")]
fn trace<T: Key>(sizes: &[usize]) {
    // The same keys at every run (traces diffed cell by cell): one seed per
    // cell, generated on a pool of one thread (as the reference traces).
    struct Shared<G>(G);
    unsafe impl<G> Send for Shared<G> {}
    let pool = rayon::ThreadPoolBuilder::new().num_threads(1).build().unwrap();
    for &n in sizes {
        for (gen, title) in gens_wanted::<T>().iter() {
            let seed = format!("{} {}", n, title).bytes().fold(0xcbf2_9ce4_8422_2325u64, |h, b| {
                (h ^ b as u64).wrapping_mul(0x100_0000_01b3)
            });
            let g = Shared(*gen);
            let mut w = pool.install(move || {
                let g = g;
                generators::seed(seed);
                (g.0)(n)
            });
            let _ = voracious_radix_sort::ab_trace_take();
            // TRACE_SORT: the sort traced (default v2).
            run::<T>(&std::env::var("TRACE_SORT").unwrap_or("v2".into()), &mut w);
            let t = voracious_radix_sort::ab_trace_take();
            println!("{:>9} {:14} {}", n, name_of(title), t.join(" "));
        }
    }
}

fn bench<T: Key>(sorts: &[String], sizes: &[usize]) {
    // COLD=1: below 1M keys every sort on a fresh copy (allocated, page
    // faults paid, outside the timer), 32M keys per measure by default
    // (inputs far beyond the last cache); from 1M keys the work arrays are
    // reused (already out of cache). As `ab_u16`.
    let cold = std::env::var("COLD").is_ok();
    let reps: usize = std::env::var("REPS").ok().map_or(7, |v| v.parse().unwrap());
    let total: usize = std::env::var("TOTAL")
        .ok()
        .map_or(if cold { 32_000_000 } else { 4_000_000 }, |v| v.parse().unwrap());
    let head: String = sorts.iter().map(|s| format!(" {:>8}", s)).collect();
    println!("{:>9} {:14}{} {:>8}", "size", "gen", head, "memcpy");
    // CSV=path: a bench file for the bench viewer (CPU=name, LABEL=type).
    let label = std::env::var("T").unwrap_or("u32".into());
    let mut csv = std::env::var("CSV").ok().map(|p| std::fs::File::create(p).unwrap());
    if let Some(f) = csv.as_mut() {
        use std::io::Write;
        let cpu = std::env::var("CPU").unwrap_or("unknown".into());
        writeln!(
            f,
            "== machine
cpu,{}
settings,ab_u32 example: median of {} interleaved, random order, each sort timed alone, {} keys per \
             measure{}",
            cpu,
            reps,
            total,
            if cold { ", cold (fresh copies, inputs beyond the caches)" } else { "" }
        )
        .unwrap();
        // Readable names for the viewer.
        let names: Vec<&str> = sorts
            .iter()
            .map(|s| match s.as_str() {
                "v2" => "voracious",
                "std" => "std",
                "blz" => "blazing",
                "rads" => "radsort",
                "std_enc" => "std on encoded u32",
                "glide_enc" => "glidesort on encoded u32",
                "std_pcmp" => "std unstable by partial_cmp",
                "v1" => "voracious v1",
                "turbo" => "turbosort",
                "glide" => "glidesort",
                "copy" => "voracious copy",
                o => o,
            })
            .collect();
        writeln!(
            f,
            "== {} (ab_u32 example; ns per key)
cols,{},size,gen,{}",
            label,
            label,
            names.join(",")
        )
        .unwrap();
    }
    for &n in sizes {
        for (gen, title) in gens_wanted::<T>().iter() {
            let count = (total / n).max(1);
            let arrays: Vec<Vec<T>> = (0..count).map(|_| gen(n)).collect();
            let mut work = arrays.clone();
            // Each sort timed on its own, the fresh copy of its array made
            // just before it, outside the timer (as the official bench since
            // 2.1.7: subtracting a copy timed apart read 0.00 or less on
            // sorts as fast as a copy). The last column times the copy
            // alone, for reference.
            let k = sorts.len() + 1;
            let fns: Vec<SortFn<T>> = sorts.iter().map(|s| resolve::<T>(s)).collect();
            let masks: Vec<u32> = sorts.iter().map(|s| bytes8_mask(s)).collect();
            let mut times = vec![Vec::new(); k];
            for rep in 0..reps {
                for j in 0..k {
                    let v = order(rep, j, k);
                    let mut ns = 0u128;
                    if cold && n < 1_000_000 {
                        for (i, a) in arrays.iter().enumerate() {
                            if v < sorts.len() {
                                let mut w = a.clone();
                                let w = std::hint::black_box(&mut w[..]);
                                voracious_radix_sort::ab_set_bytes8(masks[v]);
                                let t = Instant::now();
                                fns[v](w);
                                ns += t.elapsed().as_nanos();
                                std::hint::black_box(&w);
                                // Cold too: the first array checked (outside the timer).
                                // (`step_` names time one test of the chain
                                // alone: they do not sort.)
                                if rep == 0 && i == 0 && !sorts[v].contains("step_") {
                                    let mut r = a.clone();
                                    T::reference(&mut r);
                                    assert!(same_bits(w, &r), "{} {} {}", sorts[v], n, title);
                                }
                            } else {
                                let t = Instant::now();
                                let w = a.clone();
                                ns += t.elapsed().as_nanos();
                                std::hint::black_box(&w);
                            }
                        }
                    } else {
                        for (w, a) in work.iter_mut().zip(arrays.iter()) {
                            if v < sorts.len() {
                                w.copy_from_slice(a);
                                let w = std::hint::black_box(&mut w[..]);
                                voracious_radix_sort::ab_set_bytes8(masks[v]);
                                let t = Instant::now();
                                fns[v](w);
                                ns += t.elapsed().as_nanos();
                                std::hint::black_box(&w);
                            } else {
                                let t = Instant::now();
                                w.copy_from_slice(a);
                                ns += t.elapsed().as_nanos();
                                std::hint::black_box(&w);
                            }
                        }
                    }
                    times[v].push(ns as f64 / (count * n) as f64);
                    if !(cold && n < 1_000_000) && rep == 0 && v < sorts.len() {
                        let mut r = arrays[0].clone();
                        T::reference(&mut r);
                        assert!(same_bits(&work[0], &r), "{} {} {}", sorts[v], n, title);
                    }
                }
            }
            let med = |x: &Vec<f64>| -> f64 {
                let mut x = x.clone();
                x.sort_by(|a, b| a.total_cmp(b));
                x[x.len() / 2]
            };
            let copy = med(&times[k - 1]);
            let cells: String =
                (0..sorts.len()).map(|v| format!(" {:8.3}", med(&times[v]))).collect();
            println!("{:>9} {:14}{} {:8.3}", n, name_of(title), cells, copy);
            if let Some(f) = csv.as_mut() {
                use std::io::Write;
                let vals: Vec<String> = (0..sorts.len())
                    .map(|v| format!("{:.4}", med(&times[v])))
                    .collect();
                let gen_name = title.trim_start_matches("--").trim_end_matches(':').trim();
                writeln!(f, "row,{},{},{},{}", label, n, gen_name, vals.join(",")).unwrap();
            }
        }
    }
}

/// PROF=sort: only that sort, on PROF_GEN (default Unif) arrays of PROF_N
/// keys (default 1000), for ~PROF_SECS seconds (default 4), for `perf`.
fn prof<T: Key>(which: &str) {
    let n: usize = std::env::var("PROF_N").ok().map_or(1000, |v| v.parse().unwrap());
    let want = std::env::var("PROF_GEN").unwrap_or("Unif".into());
    let secs: f64 = std::env::var("PROF_SECS").ok().map_or(4.0, |v| v.parse().unwrap());
    let gen = T::gens().into_iter().find(|(_, t)| name_of(t) == want).expect("PROF_GEN").0;
    let count = (2_000_000 / n).max(1);
    let arrays: Vec<Vec<T>> = (0..count).map(|_| gen(n)).collect();
    let mut work = arrays.clone();
    let sort = resolve::<T>(which);
    voracious_radix_sort::ab_set_bytes8(bytes8_mask(which));
    let t = Instant::now();
    let mut sorts = 0usize;
    while t.elapsed().as_secs_f64() < secs {
        for (w, a) in work.iter_mut().zip(arrays.iter()) {
            w.copy_from_slice(a);
            sort(w);
        }
        sorts += count;
    }
    let ns = t.elapsed().as_nanos() as f64 / (sorts * n) as f64;
    println!("{} {} n={} : {:.3} ns/key (copy included)", which, want, n, ns);
}

/// BITS=1: per distribution and size, the bits that vary (OR of key XOR the
/// first, keys in sort order: i32 sign bit flipped), their contiguous pieces,
/// and the radix passes over whole 8 / 11-bit digits (constant digits skipped)
/// against the passes over the varying bits only, packed.
fn bits<T: Key>(sizes: &[usize]) {
    for &n in sizes {
        for (gen, title) in gens_wanted::<T>().iter() {
            let w = gen(n);
            let enc: Vec<u32> = w.iter().map(|k| T::enc(*k)).collect();
            let (lo, hi) = (*enc.iter().min().unwrap(), *enc.iter().max().unwrap());
            let mask = enc.iter().fold(0u32, |a, &k| a | (k ^ enc[0]));
            let pieces = (mask & !(mask << 1)).count_ones();
            let pop = mask.count_ones();
            let digits = |m: u32, step: u32| {
                (0..32)
                    .step_by(step as usize)
                    .filter(|&s| (m >> s) & ((1u64 << step) - 1) as u32 != 0)
                    .count()
            };
            let range = 32 - (hi - lo).leading_zeros();
            let (d8, d11) = (digits(mask, 8), digits(mask, 11));
            let (p8, p11) = (pop.div_ceil(8) as usize, pop.div_ceil(11) as usize);
            let (r8, r11) = (range.div_ceil(8) as usize, range.div_ceil(11) as usize);
            println!(
                "{:>9} {:14} mask {:08x} varying {:2} pieces {:2} range {:2} | 8-bit {} -> packed \
                 {} (k-min {}) | 11-bit {} -> packed {} (k-min {}) {}",
                n,
                name_of(title),
                mask,
                pop,
                pieces,
                range,
                d8,
                p8,
                r8,
                d11,
                p11,
                r11,
                if p8 < d8.min(r8) || p11 < d11.min(r11) { "GAIN" } else { "" }
            );
        }
    }
}

fn go<T: Key>() {
    let sorts: Vec<String> = std::env::var("SORTS")
        .unwrap_or("v2,lsd,std,blz".into())
        .split(',')
        .map(String::from)
        .collect();
    let sizes: Vec<usize> = std::env::var("DOM_SIZES")
        .ok()
        .map(|v| v.split(',').map(|x| x.parse().unwrap()).collect())
        .unwrap_or(vec![300, 500, 1000, 2000, 5000, 10_000, 50_000, 100_000, 1_000_000]);
    if std::env::var("CHECK").is_ok() {
        check::<T>(&sorts, &sizes);
    }
    if std::env::var("BITS").is_ok() {
        bits::<T>(&sizes);
        return;
    }
    if let Ok(which) = std::env::var("PROF") {
        prof::<T>(&which);
        return;
    }
    #[cfg(feature = "v2_trace")]
    {
        trace::<T>(&sizes);
        return;
    }
    #[allow(unreachable_code)]
    bench::<T>(&sorts, &sizes);
}

fn main() {
    // STACK_KB: everything in a thread with this stack (the stack the sorts
    // need; default: the main thread's).
    if let Some(kb) = std::env::var("STACK_KB").ok().and_then(|v| v.parse::<usize>().ok()) {
        std::thread::Builder::new().stack_size(kb * 1024).spawn(main2).unwrap().join().unwrap();
    } else {
        main2();
    }
}

fn main2() {
    fresh_pages::init();
    match std::env::var("T").as_deref() {
        Ok("i32") => go::<i32>(),
        Ok("char") => go::<char>(),
        Ok("u8") => go::<u8>(),
        Ok("u16") => go::<u16>(),
        Ok("i8") => go::<i8>(),
        Ok("u64") => go::<u64>(),
        Ok("i64") => go::<i64>(),
        Ok("u128") => go::<u128>(),
        Ok("i128") => go::<i128>(),
        Ok("f32") => go::<f32>(),
        Ok("f64") => go::<f64>(),
        Ok("u32") | Err(_) => go::<u32>(),
        Ok(other) => panic!("ab_u32: unknown key type T={}", other),
    }
}
