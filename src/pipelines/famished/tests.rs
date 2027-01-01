//! Unit tests of `v2/sorts/by_key/mod.rs` (a child module: sees its private items).

use std::mem::MaybeUninit;

use super::*;
use crate::detectors::records::{few, heavy, spread, Sample};
use crate::testing::*;

/// A record: its key, its first position (shows the stability) and a
/// payload of `N` bytes (small records, and records from 32 bytes for
/// the 4-way merges).
#[derive(Clone, Copy, Debug)]
struct Rec<const N: usize> {
    key: u64,
    pos: u32,
    pay: [u8; N],
}

fn enc<const N: usize>(r: &Rec<N>) -> u128 { r.key as u128 }

fn records<const N: usize>(keys: &[u64]) -> Vec<Rec<N>> {
    keys.iter().enumerate().map(|(i, &key)| Rec { key, pos: i as u32, pay: [i as u8; N] }).collect()
}

/// `got` is the stable sort of `a` by key, payloads intact.
fn stable<const N: usize>(what: &str, a: &[Rec<N>], got: &[Rec<N>]) {
    let mut expected = a.to_vec();
    expected.sort_by_key(|r| r.key);
    let same = got.len() == a.len()
        && got
            .iter()
            .zip(&expected)
            .all(|(x, y)| x.key == y.key && x.pos == y.pos && x.pay == y.pay);
    assert!(same, "{} n={}: not the stable order", what, a.len());
}

/// `got` holds the records of `a` (when a try gave up).
fn kept<const N: usize>(what: &str, a: &[Rec<N>], got: &[Rec<N>]) {
    let key = |r: &Rec<N>| (r.key, r.pos);
    let (x, y): (Vec<_>, Vec<_>) = (a.iter().map(key).collect(), got.iter().map(key).collect());
    assert!(same_values(&x, &y), "{} n={}: records lost", what, a.len());
}

/// Cuts `0..n` into about `runs` sorted segments: the bounds.
fn runs_of<const N: usize>(a: &mut [Rec<N>], runs: usize, r: &mut Rng) -> Vec<usize> {
    let n = a.len();
    let mut b: Vec<usize> = (1..runs).map(|_| (r.next() % (n as u64 + 1)) as usize).collect();
    b.push(0);
    b.push(n);
    b.sort_unstable();
    b.dedup();
    for w in b.windows(2) {
        a[w[0]..w[1]].sort_by_key(|x| x.key);
    }
    b
}

/// The two-run merges (branchy or not, with or without a given buffer,
/// the gap merge, ascending then descending) and the k-way merges, on
/// every shape, keys with and without repeats.
fn merges<const N: usize>() {
    let mut r = Rng(41);
    for_each_case::<u64>(|shape, keys| {
        let n = keys.len();
        for &distinct in [5u64, u64::MAX].iter() {
            let keys: Vec<u64> = keys.iter().map(|&k| k % distinct).collect();
            let a: Vec<Rec<N>> = records(&keys);
            let what = |w: &str| format!("{} {} {} distinct {}", w, N, shape, distinct);
            let m = (r.next() % (n as u64 + 1)) as usize;
            let mut two = a.clone();
            two[..m].sort_by_key(|x| x.key);
            two[m..].sort_by_key(|x| x.key);
            for &branchy in [false, true].iter() {
                let mut got = two.clone();
                merge::merge_two(&mut got, m, &enc, branchy);
                stable(&what("merge_two"), &a, &got);
                let mut buf: Vec<MaybeUninit<Rec<N>>> = Vec::with_capacity(n);
                let mut got = two.clone();
                merge::merge_two_with(&mut got, m, &enc, &mut buf, branchy);
                stable(&what("merge_two_with"), &a, &got);
            }
            // The small records' merge, called directly (Verge reaches it
            // beyond the cache only).
            let mut got = two.clone();
            small::merge::merge_two(&mut got, m, &enc);
            stable(&what("small merge_two"), &a, &got);
            let mut buf: Vec<MaybeUninit<Rec<N>>> = Vec::with_capacity(n);
            let mut got = two.clone();
            merge::merge_two_x(&mut got, m, &enc, &mut buf);
            stable(&what("merge_two_x"), &a, &got);
            // Ascending, then strictly descending (distinct keys only).
            if distinct == u64::MAX {
                let mut organ = two.clone();
                let mut keys2: Vec<u64> = organ[m..].iter().map(|x| x.key).collect();
                keys2.dedup();
                if keys2.len() == n - m {
                    organ[m..].reverse();
                    let mut got = organ.clone();
                    merge::merge_asc_desc(&mut got, m, &enc);
                    stable(&what("merge_asc_desc"), &organ, &got);
                }
            }
            for &runs in [2usize, 3, 5, 8, 33].iter() {
                let mut segs = a.clone();
                let bounds = runs_of(&mut segs, runs, &mut r);
                for &branchy in [false, true].iter() {
                    let mut got = segs.clone();
                    merge::merge_all_half(&mut got, &bounds, &enc, branchy);
                    stable(&what("merge_all_half"), &a, &got);
                    let mut got = segs.clone();
                    merge::merge_all_kway(&mut got, &bounds, &enc, branchy);
                    stable(&what("merge_all_kway"), &a, &got);
                }
            }
        }
    });
}

#[test]
fn merges_small_records() { merges::<4>(); }

#[test]
fn merges_large_records() { merges::<40>(); }

/// The tries of the chains (few keys, heavy keys, LSD on 11-bit
/// digits, packed sorts, verge, ends): sorted stably when they answer
/// `true` (or always, for the sorts), records kept when they give up.
/// From 64 records: the chains try them on no shorter array.
fn tries<const N: usize>() {
    let sort = |x: &mut [Rec<N>]| x.sort_by_key(|r| r.key);
    for_each_case::<u64>(|shape, keys| {
        let n = keys.len();
        if n < 64 {
            return;
        }
        let a: Vec<Rec<N>> = records(&keys);
        let what = |w: &str| format!("{} {} {}", w, N, shape);
        let check = |name: &str, done: bool, got: &[Rec<N>]| {
            if done {
                stable(&what(name), &a, got);
            } else {
                kept(&what(name), &a, got);
            }
        };
        let mut got = a.clone();
        let done = few::few_keys(&mut got, &enc, &Sample::new(), false);
        check("few_keys", done, &got);
        assert!(done || shape != "few" || n < 128, "{}: few keys missed", what("few_keys"));
        let mut got = a.clone();
        let done = few::few_keys_wide(&mut got, &enc);
        check("few_keys_wide", done, &got);
        let mut got = a.clone();
        let done = heavy::heavy_keys(&mut got, &enc, &Sample::new(), &sort);
        check("heavy_keys", done, &got);
        let lo = keys.iter().min().copied().unwrap();
        let mut got = a.clone();
        lsd::lsd11(&mut got, &enc, lo);
        stable(&what("lsd11"), &a, &got);
        let bits = 128 - ((keys.iter().max().unwrap() - lo) as u128).leading_zeros();
        let mut got = a.clone();
        let done = packed::sort_in_place(&mut got, &enc, lo as u128, bits);
        check("packed sort_in_place", done, &got);
        if 32 - (n as u32).leading_zeros() + bits <= 128 {
            let mut got = a.clone();
            packed_buffer(&mut got, &enc, lo as u128, bits);
            stable(&what("packed_buffer"), &a, &got);
        }
        let mut got = a.clone();
        std_fallback(&mut got, &enc);
        stable(&what("std_fallback"), &a, &got);
        let mut got = a.clone();
        let done = verge::verge(&mut got, &enc, &sort);
        check("verge", done, &got);
        for &only in [false, true].iter() {
            let mut got = a.clone();
            let done = verge::verge_if(&mut got, &enc, only, &sort);
            check("verge_if", done, &got);
        }
        let mut got = a.clone();
        let done = ends(&mut got, &enc, &mut (0, false), &sort);
        check("ends", done, &got);
        assert!(done || !sorted_by(&keys, |k| k), "{}: sorted array missed", what("ends"));
    });
}

#[test]
fn tries_small_records() { tries::<4>(); }

#[test]
fn tries_large_records() { tries::<40>(); }

/// The entry points on every key type: stable (positions kept among
/// equal keys) and unstable (records kept, keys in order).
macro_rules! entries {
    ($($k:ty),*) => {$(
        for_each_case::<u64>(|shape, keys| {
            let a: Vec<($k, u32)> =
                keys.iter().enumerate().map(|(i, &x)| (x as $k, i as u32)).collect();
            let what = format!("{} {} n={}", stringify!($k), shape, a.len());
            let mut got = a.clone();
            famished_sort_by_key(&mut got, |x| x.0);
            let mut expected = a.clone();
            expected.sort_by_key(|x| x.0);
            assert!(got == expected, "stable {}", what);
            let mut got = a.clone();
            famished_sort_unstable_by_key(&mut got, |x| x.0);
            assert!(sorted_by(&got, |x| x.0) && same_values(&got, &a), "unstable {}", what);
        });
    )*};
}

#[test]
fn entry_points() {
    entries!(u8, i8, u16, i16, u32, i32, u64, i64, u128, i128, usize, isize);
    for_each_case::<u64>(|shape, keys| {
        let a: Vec<(bool, u32)> =
            keys.iter().enumerate().map(|(i, &x)| (x & 1 == 1, i as u32)).collect();
        let mut got = a.clone();
        famished_sort_by_key(&mut got, |x| x.0);
        let mut expected = a.clone();
        expected.sort_by_key(|x| x.0);
        assert!(got == expected, "bool {} n={}", shape, a.len());
    });
    // Floats: by `total_cmp` (NaN and -0.0 included), via their bits.
    for_each_case::<u64>(|shape, keys| {
        let a: Vec<(f64, u32)> =
            keys.iter().enumerate().map(|(i, &x)| (f64::from_bits(x), i as u32)).collect();
        let mut got = a.clone();
        famished_sort_by_key(&mut got, |x| x.0);
        let mut expected = a.clone();
        expected.sort_by(|x, y| x.0.total_cmp(&y.0));
        let same =
            got.iter().zip(&expected).all(|(x, y)| x.0.to_bits() == y.0.to_bits() && x.1 == y.1);
        assert!(same, "f64 {} n={}", shape, a.len());
        let b: Vec<(f32, u32)> =
            keys.iter().enumerate().map(|(i, &x)| (f32::from_bits(x as u32), i as u32)).collect();
        let mut got = b.clone();
        famished_sort_by_key(&mut got, |x| x.0);
        let mut expected = b.clone();
        expected.sort_by(|x, y| x.0.total_cmp(&y.0));
        let same =
            got.iter().zip(&expected).all(|(x, y)| x.0.to_bits() == y.0.to_bits() && x.1 == y.1);
        assert!(same, "f32 {} n={}", shape, b.len());
        let c: Vec<(char, u32)> = keys
            .iter()
            .enumerate()
            .map(|(i, &x)| (std::char::from_u32((x % 0x11_0000) as u32).unwrap_or('a'), i as u32))
            .collect();
        let mut got = c.clone();
        famished_sort_by_key(&mut got, |x| x.0);
        let mut expected = c.clone();
        expected.sort_by_key(|x| x.0);
        assert!(got == expected, "char {} n={}", shape, c.len());
    });
}

// Key functions that change their mind or panic: never undefined
// behaviour. The aborts of `safety` run as panics here (`NoAbort`), on
// records whose copies may be dropped twice (plain data, or `Counted`,
// which frees nothing); the real aborts: `tests/correctness/records.rs`.

use std::cell::{Cell, RefCell};
use std::panic::{catch_unwind, AssertUnwindSafe};

use super::safety::{ABORTED, NO_ABORT};

/// A record whose drops are counted by `id` (`DROPS`). It frees nothing:
/// a copy dropped twice is seen, not undefined.
#[derive(Debug)]
pub(crate) struct Counted<K> {
    key: K,
    id: u32,
}

std::thread_local! {
    static DROPS: RefCell<Vec<u32>> = const { RefCell::new(Vec::new()) };
}

impl<K> Drop for Counted<K> {
    fn drop(&mut self) {
        DROPS.with(|d| {
            if let Some(c) = d.borrow_mut().get_mut(self.id as usize) {
                *c += 1;
            }
        });
    }
}

/// The records of these tests: built from a key and an id, read back.
pub(crate) trait Record: Sized {
    fn make(key: u64, id: u32) -> Self;
    fn key(&self) -> u64;
    fn id(&self) -> u32;
}

impl Record for Counted<u32> {
    fn make(key: u64, id: u32) -> Self { Counted { key: key as u32, id } }
    fn key(&self) -> u64 { self.key as u64 }
    fn id(&self) -> u32 { self.id }
}

impl Record for Counted<u64> {
    fn make(key: u64, id: u32) -> Self { Counted { key, id } }
    fn key(&self) -> u64 { self.key }
    fn id(&self) -> u32 { self.id }
}

impl Record for (u32, u16) {
    fn make(key: u64, id: u32) -> Self { (key as u32, id as u16) }
    fn key(&self) -> u64 { self.0 as u64 }
    fn id(&self) -> u32 { self.1 as u32 }
}

impl Record for (u64, u64) {
    fn make(key: u64, id: u32) -> Self { (key, id as u64) }
    fn key(&self) -> u64 { self.0 }
    fn id(&self) -> u32 { self.1 as u32 }
}

/// 64 bytes: the unstable sort's in-place MSD.
impl Record for ([u64; 7], u32) {
    fn make(key: u64, id: u32) -> Self { ([key; 7], id) }
    fn key(&self) -> u64 { self.0[0] }
    fn id(&self) -> u32 { self.1 }
}

/// How a key function changes its mind: a random key on every call
/// (`Draw`); the key plus the calls so far / n (`Drift`: moves between
/// passes); the key plus one on every third call (`Third`); the key for the
/// first 2n calls, then random keys (`Late`: after the first reads); the
/// key, with a panic at call `k` (`PanicAt`).
#[derive(Clone, Copy, Debug)]
pub(crate) enum Liar {
    Draw,
    Drift,
    Third,
    Late,
    PanicAt(u64),
}

/// A key function of a `Liar` kind, counting its calls.
struct KeyFn {
    liar: Liar,
    n: u64,
    calls: Cell<u64>,
    seed: Cell<u64>,
}

impl KeyFn {
    fn new(liar: Liar, n: usize) -> Self {
        let seed = Cell::new(0x9E37_79B9_7F4A_7C15);
        KeyFn { liar, n: n.max(1) as u64, calls: Cell::new(0), seed }
    }

    fn key(&self, k: u64) -> u64 {
        let c = self.calls.get();
        self.calls.set(c + 1);
        let draw = || {
            let mut r = Rng(self.seed.get());
            let v = r.next();
            self.seed.set(r.0);
            v
        };
        match self.liar {
            Liar::Draw => draw(),
            Liar::Drift => k.wrapping_add(c / self.n),
            Liar::Third => k.wrapping_add(c.is_multiple_of(3) as u64),
            Liar::Late if c < 2 * self.n => k,
            Liar::Late => draw(),
            Liar::PanicAt(p) => {
                if c == p {
                    panic!("key function: panic at call {}", c);
                }
                k
            },
        }
    }
}

/// The aborts of `safety` as panics until dropped (this thread).
pub(crate) struct NoAbort;

impl NoAbort {
    pub(crate) fn new() -> Self {
        NO_ABORT.with(|c| c.set(true));
        ABORTED.with(|c| c.set(false));
        NoAbort
    }
}

impl Drop for NoAbort {
    fn drop(&mut self) {
        NO_ABORT.with(|c| c.set(false));
        ABORTED.with(|c| c.set(false));
    }
}

/// Runs `sort` on records `R` of `keys` with a key function of kind `liar`,
/// a panic caught (`NoAbort` held by the caller). True when the sort would
/// have aborted; else checks that every record is there once (and dropped
/// once), and with `ordered` in order when the key function told the truth
/// to the end.
pub(crate) fn check_liar<R: Record>(
    what: &str,
    keys: &[u64],
    liar: Liar,
    ordered: bool,
    sort: impl FnOnce(&mut [R], &dyn Fn(&R) -> u64),
) -> bool {
    let n = keys.len();
    DROPS.with(|d| *d.borrow_mut() = vec![0; n]);
    let mut v: Vec<R> = keys.iter().enumerate().map(|(i, &k)| R::make(k, i as u32)).collect();
    let kf = KeyFn::new(liar, n);
    let key = |r: &R| kf.key(r.key());
    let done = catch_unwind(AssertUnwindSafe(|| sort(&mut v, &key))).is_ok();
    if ABORTED.with(|c| c.replace(false)) {
        // Copies may be dropped twice, or never: counted, nothing freed.
        return true;
    }
    let mut ids: Vec<u32> = v.iter().map(|r| r.id()).collect();
    ids.sort_unstable();
    let all = ids.iter().enumerate().all(|(i, &d)| d == i as u32);
    assert!(all, "{}: records lost or duplicated", what);
    if ordered && done && matches!(liar, Liar::PanicAt(_)) {
        assert!(v.windows(2).all(|w| w[0].key() <= w[1].key()), "{}: not in order", what);
    }
    drop(v);
    if std::mem::needs_drop::<R>() {
        let once = DROPS.with(|d| d.borrow().iter().all(|&c| c == 1));
        assert!(once, "{}: a record dropped twice or never", what);
    }
    false
}

/// Shapes for these tests: some of `testing::shapes`, one heavy key (60 %),
/// two heavy keys, a sorted array with a random tail, five sorted runs.
pub(crate) fn liar_shapes(n: usize) -> Vec<(&'static str, Vec<u64>)> {
    let keep = |s: &str| matches!(s, "random" | "few" | "asc" | "desc" | "saw" | "dense");
    let mut v: Vec<_> = shapes(n, n as u64).into_iter().filter(|(s, _)| keep(s)).collect();
    let mut r = Rng(n as u64 | 1);
    let heavy: Vec<u64> =
        (0..n).map(|_| if r.next() % 10 < 6 { 7 } else { r.next() % 1000 }).collect();
    v.push(("heavy", heavy));
    let heavy2: Vec<u64> = (0..n)
        .map(|_| match r.next() % 10 {
            0..=3 => 7,
            4..=7 => 900,
            _ => r.next() % 1000,
        })
        .collect();
    v.push(("heavy2", heavy2));
    let mut tail: Vec<u64> = (0..n as u64).map(|i| i * 3).collect();
    for x in tail.iter_mut().skip(n * 7 / 8) {
        *x = r.next() % (3 * n as u64 + 1);
    }
    v.push(("tail", tail));
    let run = n / 5 + 1;
    v.push(("runs", (0..n).map(|i| ((i % run) * 11 + i / run) as u64).collect()));
    v
}

/// The entry points, stable and unstable, with the key functions of
/// `liars(n)`, on records `R`, at sizes that reach the chains' engines in
/// the cache and beyond it (a 16 KiB cache forced): (sorts, aborts).
pub(crate) fn entries_with<R: Record>(
    name: &str,
    sizes: &[usize],
    liars: impl Fn(usize) -> Vec<Liar>,
) -> (usize, usize) {
    let _no_abort = NoAbort::new();
    let (mut sorts, mut aborts) = (0, 0);
    for cache in [0usize, 16 << 10] {
        let _cache = (cache > 0).then(|| ForcedCache::new(cache));
        for &n in sizes {
            for (shape, keys) in liar_shapes(n) {
                for liar in liars(n) {
                    for unstable in [false, true] {
                        let what = format!(
                            "{} {} n={} {:?} cache {} unstable {}",
                            name, shape, n, liar, cache, unstable
                        );
                        let sort = |v: &mut [R], key: &dyn Fn(&R) -> u64| {
                            if unstable {
                                famished_sort_unstable_by_key(v, key)
                            } else {
                                famished_sort_by_key(v, key)
                            }
                        };
                        aborts += check_liar(&what, &keys, liar, true, sort) as usize;
                        sorts += 1;
                    }
                }
            }
        }
    }
    (sorts, aborts)
}

/// Key functions that change their mind: a random draw, a drift, one call
/// in three off by one, lying after the first reads.
pub(crate) fn inconsistent(_n: usize) -> Vec<Liar> {
    vec![Liar::Draw, Liar::Drift, Liar::Third, Liar::Late]
}

/// A key function panicking at call k, k from 0 to 6n.
pub(crate) fn panicking(n: usize) -> Vec<Liar> {
    [0, n / 2, n, 3 * n / 2, 2 * n, 3 * n, 4 * n, 6 * n]
        .iter()
        .map(|&k| Liar::PanicAt(k as u64))
        .collect()
}

/// Sizes of the entry tests: the small sorts, the thresholds of the tries,
/// the in-cache counting and LSD (32768).
const LIAR_SIZES: &[usize] = &[100, 1000, 5000, 40_000];

/// Key functions that change their mind, through the entry points: the
/// records all there once, or an abort (some must happen: the checks are
/// reached).
#[test]
fn inconsistent_keys_entries() {
    let mut aborts = 0;
    for (sorts, a) in [
        entries_with::<(u32, u16)>("8 B", LIAR_SIZES, inconsistent),
        entries_with::<Counted<u32>>("counted 8 B", LIAR_SIZES, inconsistent),
        entries_with::<(u64, u64)>("16 B", LIAR_SIZES, inconsistent),
        entries_with::<Counted<u64>>("counted 16 B", LIAR_SIZES, inconsistent),
        entries_with::<([u64; 7], u32)>("64 B", LIAR_SIZES, inconsistent),
    ] {
        println!("inconsistent keys: {} sorts, {} aborts", sorts, a);
        aborts += a;
    }
    assert!(aborts > 0, "no inconsistent key caught");
}

/// A key function that panics at call k, through the entry points, on
/// records counting their drops: each record there and dropped once (in
/// order when no panic came), or an abort.
#[test]
fn panicking_keys_entries() {
    for (sorts, a) in [
        entries_with::<Counted<u32>>("counted 8 B", LIAR_SIZES, panicking),
        entries_with::<Counted<u64>>("counted 16 B", LIAR_SIZES, panicking),
    ] {
        println!("panicking keys: {} sorts, {} aborts", sorts, a);
    }
}

/// An engine of the chains called alone with a key function.
type Engine<R> = (&'static str, fn(&mut [R], &dyn Fn(&R) -> u64));

/// Sorts `parts` equal segments of `v` by the true key: their bounds.
fn segments<R: Record>(v: &mut [R], parts: usize) -> Vec<usize> {
    let n = v.len();
    let bounds: Vec<usize> = (0..=parts).map(|i| i * n / parts).collect();
    for w in bounds.windows(2) {
        v[w[0]..w[1]].sort_by_key(|r| r.key());
    }
    bounds
}

/// The smallest true key and the bits of the true range.
fn lo_bits<R: Record>(v: &[R]) -> (u128, u32) {
    let lo = v.iter().map(|r| r.key()).min().unwrap_or(0);
    let hi = v.iter().map(|r| r.key()).max().unwrap_or(0);
    (lo as u128, 64 - (hi - lo).leading_zeros())
}

/// The engines of the chains, each alone. The merges get runs sorted by the
/// true key; the nested sorts are the entry point, with the same key.
fn engines<R: Record>() -> [Engine<R>; 18] {
    [
        ("few_keys", |v, k| {
            few::few_keys(v, &|r: &R| k(r) as u128, &Sample::new(), false);
        }),
        ("few_keys_wide", |v, k| {
            few::few_keys_wide(v, &|r: &R| k(r) as u128);
        }),
        ("heavy_keys", |v, k| {
            let again = |a: &mut [R]| famished_sort_by_key(a, k);
            heavy::heavy_keys(v, &|r: &R| k(r) as u128, &Sample::new(), &again);
        }),
        ("lsd11", |v, k| {
            let lo = lo_bits(v).0 as u64;
            lsd::lsd11(v, &|r: &R| k(r) as u128, lo);
        }),
        ("small lsd", |v, k| {
            let enc = |r: &R| k(r) as u128;
            let mut hist = vec![[0usize; 256]; 8];
            small::scan::<R, _, false, true>(v, &enc, &mut hist);
            small::lsd::lsd(v, &enc, &hist);
        }),
        ("packed in place", |v, k| {
            let (lo, bits) = lo_bits(v);
            packed::sort_in_place(v, &|r: &R| k(r) as u128, lo, bits);
        }),
        ("packed buffer", |v, k| {
            let (lo, bits) = lo_bits(v);
            packed_buffer(v, &|r: &R| k(r) as u128, lo, bits);
        }),
        ("verge", |v, k| {
            let again = |a: &mut [R]| famished_sort_by_key(a, k);
            verge::verge(v, &|r: &R| k(r) as u128, &again);
        }),
        ("verge_if", |v, k| {
            let again = |a: &mut [R]| famished_sort_by_key(a, k);
            verge::verge_if(v, &|r: &R| k(r) as u128, true, &again);
        }),
        ("small verge", |v, k| {
            let again = |a: &mut [R]| famished_sort_by_key(a, k);
            small::verge::verge(v, &|r: &R| k(r) as u128, &again);
        }),
        ("ends", |v, k| {
            let again = |a: &mut [R]| famished_sort_by_key(a, k);
            ends(v, &|r: &R| k(r) as u128, &mut (0, false), &again);
        }),
        ("merge_two", |v, k| {
            let b = segments(v, 2);
            merge::merge_two(v, b[1], &|r: &R| k(r) as u128, false);
        }),
        ("merge_two branchy", |v, k| {
            let b = segments(v, 2);
            merge::merge_two(v, b[1], &|r: &R| k(r) as u128, true);
        }),
        ("merge_two_x", |v, k| {
            let b = segments(v, 2);
            let mut buf: Vec<MaybeUninit<R>> = Vec::with_capacity(v.len());
            merge::merge_two_x(v, b[1], &|r: &R| k(r) as u128, &mut buf);
        }),
        ("merge_asc_desc", |v, k| {
            let b = segments(v, 2);
            v[b[1]..].reverse();
            merge::merge_asc_desc(v, b[1], &|r: &R| k(r) as u128);
        }),
        ("merge_all_kway", |v, k| {
            let b = segments(v, 5);
            merge::merge_all_kway(v, &b, &|r: &R| k(r) as u128, false);
        }),
        ("merge_all_kway branchy", |v, k| {
            let b = segments(v, 9);
            merge::merge_all_kway(v, &b, &|r: &R| k(r) as u128, true);
        }),
        ("merge_all_half", |v, k| {
            let b = segments(v, 5);
            merge::merge_all_half(v, &b, &|r: &R| k(r) as u128, true);
        }),
    ]
}

/// Each engine alone with each key function, records `R`: (calls, aborts).
/// No order check: an engine that gives up leaves the records as they were.
fn engines_with<R: Record>(name: &str) -> (usize, usize) {
    let _no_abort = NoAbort::new();
    let (mut calls, mut aborts) = (0, 0);
    for n in [100usize, 1000, 5000] {
        for (shape, keys) in liar_shapes(n) {
            for liar in inconsistent(n).into_iter().chain(panicking(n)) {
                for &(engine, run) in engines::<R>().iter() {
                    let what = format!("{} {} {} n={} {:?}", name, engine, shape, n, liar);
                    let sort = |v: &mut [R], k: &dyn Fn(&R) -> u64| run(v, k);
                    aborts += check_liar(&what, &keys, liar, false, sort) as usize;
                    calls += 1;
                }
            }
        }
    }
    (calls, aborts)
}

/// The engines alone with key functions that change their mind or panic:
/// the records all there once (and dropped once), or an abort.
#[test]
fn liar_keys_engines() {
    for (calls, a) in [
        engines_with::<(u32, u16)>("8 B"),
        engines_with::<Counted<u32>>("counted 8 B"),
        engines_with::<(u64, u64)>("16 B"),
        engines_with::<Counted<u64>>("counted 16 B"),
        engines_with::<([u64; 7], u32)>("64 B"),
    ] {
        println!("engines: {} calls, {} aborts", calls, a);
    }
}

/// A stable sort called from the key function of an unstable one, on the
/// same thread: the outer sort's unstable flag must not reach it (it took
/// the unstable steps: `sort_unstable_by_key` on 65 536 small records or
/// more with few keys, equal keys out of order).
#[test]
fn stable_sort_inside_an_unstable_key_function() {
    use std::cell::{Cell, RefCell};
    let mut r = Rng(47);
    let n = 70_000;
    let inner: Vec<(u32, u32)> = (0..n as u32).map(|id| ((r.next() % 4) as u32, id)).collect();
    let inner = RefCell::new(inner);
    let done = Cell::new(false);
    let mut outer: Vec<u32> = (0..100).rev().collect();
    famished_sort_unstable_by_key(&mut outer, |&x| {
        if !done.replace(true) {
            famished_sort_by_key(&mut inner.borrow_mut()[..], |p| p.0);
        }
        x
    });
    let inner = inner.into_inner();
    assert!(inner.windows(2).all(|w| w[0].0 < w[1].0 || (w[0].0 == w[1].0 && w[0].1 < w[1].1)));
    assert!(outer.windows(2).all(|w| w[0] <= w[1]));
}

/// The same with records of more than 8 bytes (`records::large`, its own
/// unstable steps for few distinct keys).
#[test]
fn stable_large_records_inside_an_unstable_key_function() {
    use std::cell::{Cell, RefCell};
    let mut r = Rng(53);
    let n = 70_000;
    let inner: Vec<(u64, u64, u32)> =
        (0..n as u64).map(|id| (r.next() % 4, id, id as u32)).collect();
    let inner = RefCell::new(inner);
    let done = Cell::new(false);
    let mut outer: Vec<u32> = (0..100).rev().collect();
    famished_sort_unstable_by_key(&mut outer, |&x| {
        if !done.replace(true) {
            famished_sort_by_key(&mut inner.borrow_mut()[..], |p| p.0);
        }
        x
    });
    let inner = inner.into_inner();
    assert!(inner.windows(2).all(|w| w[0].0 < w[1].0 || (w[0].0 == w[1].0 && w[0].1 < w[1].1)));
    assert!(outer.windows(2).all(|w| w[0] <= w[1]));
}

/// Records of size 0: all equal, returned at once (the key function is not
/// called; the merges' pointer differences would divide by the size).
#[test]
fn zero_sized_records() {
    let mut a = vec![(); 100_000];
    famished_sort_by_key(&mut a, |_| -> u32 { panic!("key function called") });
    famished_sort_unstable_by_key(&mut a, |_| -> u64 { panic!("key function called") });
    assert_eq!(a.len(), 100_000);
}

/// The merges' hard check: a buffer shorter than the shorter run panics
/// before any move (records intact); the exact length is taken.
#[test]
fn merges_check_their_buffer() {
    let keys = [3u64, 4, 5, 1, 2, 6];
    for branchy in [true, false] {
        let a = records::<4>(&keys);
        let mut got = a.clone();
        let mut buf: Vec<MaybeUninit<Rec<4>>> = Vec::with_capacity(3);
        merge::merge_two_with(&mut got, 3, &enc, &mut buf, branchy);
        stable("merge_two_with, exact buffer", &a, &got);
        let mut got = a.clone();
        let mut short: Vec<MaybeUninit<Rec<4>>> = Vec::with_capacity(2);
        let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            merge::merge_two_with(&mut got, 3, &enc, &mut short, branchy)
        }));
        // With branches the whole shorter run goes to the buffer: the check
        // fires. Without, balanced runs take `merge_two_x`, which trims
        // them first ([3, 4, 5] and [1, 2]): two slots are enough there.
        match r {
            Err(_) => kept("merge_two_with, short buffer", &a, &got),
            Ok(()) => {
                assert!(!branchy, "merge_two_with: short buffer taken");
                stable("merge_two_with, trimmed runs", &a, &got);
            },
        }
    }
    // merge_two_x trims the runs first: [3, 4, 5] and [1, 2] remain.
    let a = records::<4>(&keys);
    let mut got = a.clone();
    let mut buf: Vec<MaybeUninit<Rec<4>>> = Vec::with_capacity(2);
    merge::merge_two_x(&mut got, 3, &enc, &mut buf);
    stable("merge_two_x, exact buffer", &a, &got);
    let mut got = a.clone();
    let mut short: Vec<MaybeUninit<Rec<4>>> = Vec::with_capacity(1);
    let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        merge::merge_two_x(&mut got, 3, &enc, &mut short)
    }));
    assert!(r.is_err() || short.capacity() >= 2, "merge_two_x: short buffer taken");
    kept("merge_two_x, short buffer", &a, &got);
}

/// The first scan's hard check: with the turns counted, fewer than
/// `DROPS_MAX + 1` slots panic; that many are taken.
#[test]
fn scan_checks_its_slots() {
    let a = records::<4>(&[5, 1, 4, 2, 3, 0, 9, 8]);
    let mut drops = vec![0usize; DROPS_MAX + 1];
    let mut turns = vec![0usize; DROPS_MAX + 1];
    let s = scan::<_, _, true>(&a, &enc, &mut drops, &mut turns, (0, false));
    assert!(!s.ascending && s.drops > 0);
    let mut short = vec![0usize; DROPS_MAX];
    let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        scan::<_, _, true>(&a, &enc, &mut short, &mut turns, (0, false));
    }));
    assert!(r.is_err(), "scan: too few slots taken");
}

/// `spread` at the sizes where `i * n` overflows a 32-bit usize, and at the
/// ends of the array.
#[test]
fn spread_without_overflow() {
    assert_eq!(spread(0, 64, 1000), 0);
    assert_eq!(spread(64, 64, 1000), 1000);
    assert_eq!(spread(63, 64, 70_000_000), 68_906_250);
    assert_eq!(spread(31, 32, usize::MAX), (usize::MAX as u128 * 31 / 32) as usize);
}

/// Runs nested at the end (`adversarial::nested_tail_runs`) on records of
/// 8 bytes beyond a small L2 (their Verge sorts each gap by the same path,
/// one level per run), on a thread with a 1 MiB stack: sorted, stable.
/// The time is printed next to the same records shuffled.
#[test]
fn small_records_verge_nested_runs() {
    for n in [1usize << 16, 1 << 18, 1 << 20] {
        std::thread::Builder::new()
            .stack_size(1 << 20)
            .spawn(move || {
                let _cache = ForcedCache::new(64 << 10);
                let raw = crate::adversarial::nested_tail_runs(n, 32, 7);
                let a: Vec<(u32, u32)> =
                    raw.iter().enumerate().map(|(i, &x)| (x as u32, i as u32)).collect();
                let mut e = a.clone();
                e.sort_by_key(|x| x.0);
                let mut got = a.clone();
                let t = std::time::Instant::now();
                famished_sort_by_key(&mut got, |x| x.0);
                let nested = t.elapsed();
                assert!(got == e, "n={}", n);
                let mut shuffled = a.clone();
                let mut r = Rng(11);
                for i in (1..n).rev() {
                    shuffled.swap(i, r.next() as usize % (i + 1));
                }
                let t = std::time::Instant::now();
                famished_sort_by_key(&mut shuffled, |x| x.0);
                eprintln!("verge nested n={}: {:?} (shuffled {:?})", n, nested, t.elapsed());
            })
            .unwrap()
            .join()
            .unwrap();
    }
}

/// Keys whose hashes all fall in one slot of the few-keys tables
/// (`adversarial::hash_collide`): 256 values (the small table) and 4096
/// (the wide one), records of 64-bit keys, sorted and stable; the time is
/// printed next to as many values that do not collide.
#[test]
fn few_keys_hash_collisions() {
    use crate::adversarial::{draw, hash_collide};
    for (d, bits, n) in [(256usize, 9u32, 1usize << 20), (4096, 13, 1 << 20)] {
        let collide = hash_collide(d, 64, bits, 5);
        let mut r = crate::adversarial::Rng(13);
        let plain: Vec<u128> = (0..d).map(|_| r.next() as u128).collect();
        for (what, values) in [("colliding", collide), ("plain", plain)] {
            let keys = draw(&values, n, 9);
            let a: Vec<(u64, u32)> =
                keys.iter().enumerate().map(|(i, &x)| (x as u64, i as u32)).collect();
            let mut e = a.clone();
            e.sort_by_key(|x| x.0);
            let mut got = a.clone();
            let t = std::time::Instant::now();
            famished_sort_by_key(&mut got, |x| x.0);
            eprintln!("few keys {} d={} n={}: {:?}", what, d, n, t.elapsed());
            assert!(got == e, "{} d={}", what, d);
        }
    }
}

/// The probe budget of the records' few-keys counts: keys whose hashes
/// fall in one slot (64 for `few_keys`, 4096 for `few_keys_wide`) make
/// them give up, records untouched; as many keys whose hashes spread are
/// counted, sorted and stable.
#[test]
fn few_keys_give_up_on_colliding_hashes() {
    use crate::adversarial::{draw, hash_collide, Rng as ARng};
    let n = 1 << 16;
    // `few_keys` samples first (at most half the sample distinct): 64 keys.
    for (d, bits) in [(64usize, crate::detectors::special::FEW_TABLE_BITS), (4096, 13)] {
        let mut r = ARng(3);
        let spread_values: Vec<u128> = (0..d).map(|_| r.next() as u128).collect();
        let collide = hash_collide(d, 64, bits, 5);
        for (what, values, counted) in
            [("colliding", collide, false), ("spread", spread_values, true)]
        {
            let keys: Vec<u64> = draw(&values, n, 7).iter().map(|&x| x as u64).collect();
            let a = records::<4>(&keys);
            let mut got = a.clone();
            let done = if d == 64 {
                few::few_keys(&mut got, &enc, &Sample::new(), false)
            } else {
                few::few_keys_wide(&mut got, &enc)
            };
            assert_eq!(done, counted, "d={} {}", d, what);
            if done {
                stable(&format!("d={} {}", d, what), &a, &got);
            } else {
                kept(&format!("d={} {}", d, what), &a, &got);
            }
        }
    }
}

/// The calls of an honest key function stay within `n * (2 log2 n + 40)`
/// on every adversarial shape (`adversarial::cases`), through the stable
/// and unstable entries, in the cache and beyond a small one: a path that
/// reads the keys again per level or per lookup (quadratic) goes past it
/// at these sizes. The largest ratio is printed.
#[test]
fn honest_key_calls_bounded() {
    let mut worst = (0.0f64, String::new());
    for cache in [0usize, 16 << 10] {
        let _cache = (cache > 0).then(|| ForcedCache::new(cache));
        for n in [1000usize, 5000, 40_000, 200_000] {
            let log = (usize::BITS - n.leading_zeros()) as usize;
            let bound = n * (2 * log + 40);
            for (shape, raw) in crate::adversarial::cases(n, 64, n as u64) {
                for unstable in [false, true] {
                    let mut v: Vec<(u64, u64)> =
                        raw.iter().enumerate().map(|(i, &x)| (x as u64, i as u64)).collect();
                    let calls = Cell::new(0usize);
                    let key = |r: &(u64, u64)| {
                        calls.set(calls.get() + 1);
                        r.0
                    };
                    if unstable {
                        famished_sort_unstable_by_key(&mut v, key);
                    } else {
                        famished_sort_by_key(&mut v, key);
                    }
                    let c = calls.get();
                    let what = format!("{} n={} cache {} unstable {}", shape, n, cache, unstable);
                    assert!(v.windows(2).all(|w| w[0].0 <= w[1].0), "{}: not sorted", what);
                    assert!(c <= bound, "{}: {} key calls, bound {}", what, c, bound);
                    let ratio = c as f64 / n as f64;
                    if ratio > worst.0 {
                        worst = (ratio, what);
                    }
                }
            }
        }
    }
    println!("key calls per record, worst: {:.1} ({})", worst.0, worst.1);
}

/// `few_keys` on a heavy-hitter shape (one key for 4 records of 5, the
/// others distinct): refused on the sample (the family's rule,
/// `special::few_sample`), the records untouched; the stable and unstable
/// sorts of small records still sort it (the heavy step after the count).
#[test]
fn few_keys_refuses_keys_foreseen_by_the_singletons() {
    for n in [8192usize, 100_000] {
        let mut r = Rng(n as u64 + 1);
        let keys: Vec<u64> =
            (0..n).map(|_| if r.next().is_multiple_of(5) { r.next() | 1 } else { 0 }).collect();
        let a = records::<4>(&keys);
        let mut got = a.clone();
        assert!(!few::few_keys(&mut got, &enc, &Sample::new(), false), "n={}", n);
        kept(&format!("n={}", n), &a, &got);
        let small: Vec<(u32, u32)> =
            keys.iter().enumerate().map(|(i, &k)| (k as u32, i as u32)).collect();
        let mut expected = small.clone();
        expected.sort();
        let mut got = small.clone();
        crate::pipelines::famished::famished_sort_by_key(&mut got, |x| x.0);
        assert!(got == expected, "n={}: stable sort of small records", n);
        let mut got = small.clone();
        crate::pipelines::famished::famished_sort_unstable_by_key(&mut got, |x| x.0);
        got.sort();
        assert!(got == expected, "n={}: unstable sort of small records", n);
    }
}

/// Small records with few keys (the count tried before the heavy step):
/// sorted and stable at each size around the steps' limits, with 2, 16 and
/// 200 keys.
#[test]
fn small_records_few_keys_first() {
    for n in [127usize, 128, 129, 1000, 4095, 4096, 10_000, 65_535, 65_536, 100_000] {
        for d in [2u64, 16, 200] {
            let mut r = Rng(n as u64 * 31 + d);
            let values: Vec<u32> = (0..d).map(|_| r.next() as u32).collect();
            let a: Vec<(u32, u32)> =
                (0..n).map(|i| (values[(r.next() % d) as usize], i as u32)).collect();
            let mut expected = a.clone();
            expected.sort();
            let mut got = a.clone();
            crate::pipelines::famished::famished_sort_by_key(&mut got, |x| x.0);
            assert!(got == expected, "n={} d={}: stable", n, d);
            let mut got = a.clone();
            crate::pipelines::famished::famished_sort_unstable_by_key(&mut got, |x| x.0);
            got.sort();
            assert!(got == expected, "n={} d={}: unstable", n, d);
        }
    }
}

/// `few_keys` with `dominant_aside`: one key for 3 records of 4 (and 4
/// others) is declined, untouched, and counted without the flag; one key
/// for half of them is counted either way. The stable sort of small
/// records sorts both (the heavy step after the declined count).
#[test]
fn few_keys_leaves_a_dominant_key_to_the_heavy_step() {
    for n in [4096usize, 100_000] {
        for (share, aside) in [(75u64, true), (50, false)] {
            let mut r = Rng(n as u64 + share);
            let keys: Vec<u64> =
                (0..n).map(|_| if r.next() % 100 < share { 0 } else { 1 + r.next() % 4 }).collect();
            let a = records::<4>(&keys);
            let mut got = a.clone();
            let done = few::few_keys(&mut got, &enc, &Sample::new(), true);
            assert_eq!(done, !aside, "n={} share={}", n, share);
            if done {
                stable(&format!("n={} share={}", n, share), &a, &got);
            } else {
                kept(&format!("n={} share={}", n, share), &a, &got);
            }
            let mut got = a.clone();
            assert!(few::few_keys(&mut got, &enc, &Sample::new(), false));
            stable(&format!("n={} share={} counted", n, share), &a, &got);
            let small: Vec<(u32, u32)> =
                keys.iter().enumerate().map(|(i, &k)| (k as u32, i as u32)).collect();
            let mut expected = small.clone();
            expected.sort();
            let mut got = small.clone();
            crate::pipelines::famished::famished_sort_by_key(&mut got, |x| x.0);
            assert!(got == expected, "n={} share={}: small records", n, share);
        }
    }
}

/// The small records' `chain` and `small_path` called directly (stable):
/// few keys, random keys, a key dominant in the sample only
/// (`adversarial::dominant_sample`); `small_path` with and without its
/// few-keys count (`try_few`).
#[test]
fn small_records_chain_and_path_called_directly() {
    use crate::pipelines::famished::records::small::{chain, small_path};
    let enc = |x: &(u32, u32)| x.0 as u128;
    let mut r = Rng(17);
    for n in [300usize, 4096, 30_000] {
        let few: Vec<u32> = (0..n).map(|_| (r.next() % 16) as u32 * 1000).collect();
        let random: Vec<u32> = (0..n).map(|_| r.next() as u32).collect();
        let mut sets = vec![("few", few), ("random", random)];
        for (name, raw) in crate::adversarial::dominant_sample(n, 32, 7) {
            sets.push((name, raw.iter().map(|&x| x as u32).collect()));
        }
        for (name, keys) in sets {
            let a: Vec<(u32, u32)> = keys.iter().enumerate().map(|(i, &k)| (k, i as u32)).collect();
            let mut expected = a.clone();
            expected.sort();
            let mut got = a.clone();
            chain(&mut got, &enc);
            assert!(got == expected, "chain {} n={}", name, n);
            for try_few in [true, false] {
                let mut got = a.clone();
                small_path(&mut got, &enc, &Sample::new(), try_few);
                assert!(got == expected, "small_path {} n={} try_few={}", name, n, try_few);
            }
        }
    }
}

/// The records' key sample and shape tests (moved to `detectors::records`):
/// `Sample::at` / `first` read the spread positions, each once;
/// `sample_distinct` counts the distinct keys of 512 of them;
/// `locally_sorted` holds on sorted keys and not on random ones.
#[test]
fn records_sample_and_shape() {
    use crate::detectors::records::{locally_sorted, sample_distinct};
    let n = 10_000usize;
    let a: Vec<(u32, u32)> = (0..n as u32).map(|i| (i, i)).collect();
    let reads = std::cell::Cell::new(0usize);
    let enc = |x: &(u32, u32)| {
        reads.set(reads.get() + 1);
        x.0 as u128
    };
    let sample = Sample::new();
    let at = |i: u64| (((i.wrapping_mul(0x9E37_79B9_7F4A_7C15) >> 32) * n as u64) >> 32) as u128;
    assert_eq!(sample.at(&a, &enc, 5), at(5));
    assert_eq!(reads.get(), 6);
    let first = sample.first(&a, &enc, 64);
    assert_eq!(reads.get(), 64, "keys already read are not read again");
    assert!(first.iter().enumerate().all(|(i, &k)| k == at(i as u64)));
    assert_eq!(sample_distinct(&a, &enc, &sample), 512);
    assert_eq!(reads.get(), 512);
    assert_eq!(sample_distinct(&a, &enc, &sample), 512);
    assert_eq!(reads.get(), 512, "the count is kept");
    let few: Vec<(u32, u32)> = (0..n as u32).map(|i| (i % 16, i)).collect();
    assert_eq!(sample_distinct(&few, &|x: &(u32, u32)| x.0 as u128, &Sample::new()), 16);
    assert!(locally_sorted(&a, &|x: &(u32, u32)| x.0 as u128));
    let mut r = Rng(3);
    let random: Vec<(u32, u32)> = (0..n as u32).map(|i| (r.next() as u32, i)).collect();
    assert!(!locally_sorted(&random, &|x: &(u32, u32)| x.0 as u128));
}

/// `short_end`: under an eighth of the records, without wrapping on a
/// 32-bit usize (8 x 2^29 = 2^32).
#[test]
fn short_end_does_not_wrap_on_32_bits() {
    assert!(!super::short_end(1 << 29, (1 << 30) + 2));
    assert!(!super::short_end((1 << 29) + 5, (1 << 31) + 100));
    assert!(super::short_end(7, 64));
    assert!(!super::short_end(8, 64));
    assert!(super::short_end(0, 1));
}

/// `dominant_votes`: a key on two thirds of the first 16 sampled keys and
/// of the whole sample is found; on the first 16 only, or on the rest
/// only, it is not (the rule of `few_keys` then decides on its table).
#[test]
fn dominant_votes_on_both_samples() {
    use crate::detectors::records::few::dominant_votes;
    let two_thirds = |i: usize| if i % 3 == 2 { 100 + i as u128 } else { 7 };
    assert!(dominant_votes(256, two_thirds));
    assert!(dominant_votes(16, two_thirds));
    assert!(dominant_votes(64, |_| 7));
    let head_only = |i: usize| if i < 16 { 7 } else { 100 + i as u128 };
    assert!(!dominant_votes(256, head_only));
    let tail_only = |i: usize| if i < 16 { 100 + i as u128 } else { 7 };
    assert!(!dominant_votes(256, tail_only));
    assert!(!dominant_votes(256, |i| i as u128));
    // Just under two thirds of the first 16 (10 of 16).
    assert!(!dominant_votes(256, |i| if i % 16 < 10 { 7 } else { 100 + i as u128 }));
}

/// `nearly_sorted` of the records. Few breaks: true when at least half are
/// one key out of place (first, middle and last positions), false on two
/// long runs; no break: true. Past `DROPS_MAX` breaks: the keys 64 apart,
/// in order on jittered keys, not on random or descending ones.
#[test]
fn nearly_sorted_on_isolated_keys_and_on_jitter() {
    use crate::detectors::records::nearly_sorted;
    use crate::pipelines::famished::{Scan, DROPS_MAX};
    let enc = |x: &u32| *x as u128;
    let answer = |a: &[u32], forced: Option<usize>| {
        let drops: Vec<usize> = (1..a.len()).filter(|&j| a[j] < a[j - 1]).collect();
        let s = Scan {
            lo: 0,
            hi: 0,
            ascending: drops.is_empty(),
            strictly_descending: false,
            turns: 0,
            drops: forced.unwrap_or(drops.len()),
        };
        nearly_sorted(a, &enc, &s, &drops)
    };
    let n = 10_000usize;
    let sorted: Vec<u32> = (0..n as u32).map(|i| 100 + 10 * i).collect();
    assert!(answer(&sorted, None), "no break");
    for at in [1usize, n / 2, n - 1] {
        let mut a = sorted.clone();
        // One key out of place, its neighbours in order around it.
        a[at] = a[at - 1] - 5;
        assert!(answer(&a, None), "isolated key at {}", at);
    }
    let runs: Vec<u32> = (0..n as u32).map(|i| i % (n as u32 / 2)).collect();
    assert!(!answer(&runs, None), "two long runs");
    // Past the limit of breaks: the sample of keys 64 apart.
    let jitter: Vec<u32> = (0..n as u32).map(|i| 10 * (i ^ 1)).collect();
    assert!(answer(&jitter, Some(DROPS_MAX + 1)), "local disorder");
    let mut r = Rng(9);
    let random: Vec<u32> = (0..n).map(|_| r.next() as u32).collect();
    assert!(!answer(&random, Some(DROPS_MAX + 1)), "random keys");
    let desc: Vec<u32> = (0..n as u32).rev().collect();
    assert!(!answer(&desc, Some(DROPS_MAX + 1)), "descending keys");
}

/// `ends` takes the array when its two sorted ends hold three quarters of
/// it, and leaves it (untouched) one record below.
#[test]
fn ends_takes_three_quarters_in_sorted_ends() {
    let n = 1000usize;
    let enc = |x: &(u32, u32)| x.0 as u128;
    let sort = |x: &mut [(u32, u32)]| x.sort_by_key(|r| r.0);
    for (front, back, taken) in [(375usize, 375usize, true), (375, 374, false), (374, 375, false)] {
        let middle = n - front - back;
        // The middle starts below the front run and ends above the back one.
        let keys = (0..front as u32)
            .map(|i| 1000 + i)
            .chain((0..middle as u32).map(|i| if i % 2 == 0 { i } else { 9000 - i }))
            .enumerate()
            .map(|(at, k)| if at == front + middle - 1 { 9999 } else { k })
            .chain((0..back as u32).map(|i| 2000 + i));
        let a: Vec<(u32, u32)> = keys.enumerate().map(|(i, k)| (k, i as u32)).collect();
        assert_eq!(a.len(), n);
        let mut got = a.clone();
        let done = ends(&mut got, &enc, &mut (0, false), &sort);
        assert_eq!(done, taken, "front {} back {}", front, back);
        if done {
            let mut expected = a.clone();
            expected.sort_by_key(|r| r.0);
            assert!(got == expected, "front {} back {}: not sorted", front, back);
        } else {
            assert!(got == a, "front {} back {}: touched", front, back);
        }
    }
}

/// `heavy_keys` counts before it moves anything: a key on every sampled
/// position is taken when it holds 30 % of the records, and refused (the
/// records untouched) one record below.
#[test]
fn heavy_keys_counts_three_tenths() {
    use crate::detectors::records::{heavy::heavy_keys, spread, Sample};
    use crate::detectors::special::spread_at;
    let n = 10_000usize;
    let enc = |x: &(u32, u32)| x.0 as u128;
    let sort = |x: &mut [(u32, u32)]| x.sort_by_key(|r| r.0);
    for (copies, taken) in [(3000usize, true), (2999, false)] {
        // Distinct keys, descending; the key 7 on the sampled positions, then
        // on the first other positions up to `copies`.
        let mut a: Vec<(u32, u32)> = (0..n as u32).map(|i| (100_000 - i, i)).collect();
        let sampled = (0..512).map(|i| spread_at(i, n)).chain((0..32).map(|i| spread(i, 32, n)));
        for at in sampled {
            a[at].0 = 7;
        }
        let mut have = a.iter().filter(|r| r.0 == 7).count();
        for r in a.iter_mut() {
            if have < copies && r.0 != 7 {
                r.0 = 7;
                have += 1;
            }
        }
        assert_eq!(a.iter().filter(|r| r.0 == 7).count(), copies);
        let mut got = a.clone();
        let done = heavy_keys(&mut got, &enc, &Sample::new(), &sort);
        assert_eq!(done, taken, "{} copies", copies);
        if done {
            let mut expected = a.clone();
            expected.sort_by_key(|r| r.0);
            assert!(got == expected, "{} copies: not a stable sort", copies);
        } else {
            assert!(got == a, "{} copies: touched", copies);
        }
    }
}
