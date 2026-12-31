//! Unit tests of `v2/api/mt.rs` (a child module: sees its private items).

use std::convert::{TryFrom, TryInto};

use super::*;
use crate::pipelines::gargantua::{
    Small, ALONE_KEYS, SPLIT_ALONE_BYTES, SPLIT_THREAD_BYTES, THREAD_KEYS,
};
use crate::testing::Rng;
use crate::Voracious;

/// Keys of `n` bytes worth of `T` or so, from `make`.
fn keys<T>(bytes: usize, r: &mut Rng, make: fn(u64) -> T) -> Vec<T> {
    (0..bytes / size_of::<T>()).map(|_| make(r.next())).collect()
}

/// The sizes around the limits of `threads_for` and of `way`: no key, one, a few, just under
/// and at `ALONE_KEYS` for 32-bit and 64-bit keys, a few threads' worth, more (over
/// `LOOKS_BYTES`).
const BYTES: [usize; 9] = [
    0,
    16,
    4000,
    4 * ALONE_KEYS - 64,
    4 * ALONE_KEYS,
    8 * ALONE_KEYS - 64,
    8 * ALONE_KEYS,
    24 * ALONE_KEYS + 48,
    96 * ALONE_KEYS,
];

/// Sorts copies of `input` by every entry (default, 1 / 2 / 5 threads, in a rayon pool of
/// 3 threads given or called from) and compares each with `want`.
fn check<T: MtSortable + PartialEq + std::fmt::Debug>(input: &[T], want: &[T], what: &str) {
    let same = |got: &[T], entry: &str| {
        assert!(got == want, "{} {} keys: {}", input.len(), what, entry);
    };
    let mut got = input.to_vec();
    got.voracious_mt().sort();
    same(&got, "default");
    for t in [0, 1, 2, 5] {
        let mut got = input.to_vec();
        got.voracious_mt().threads(t).sort();
        same(&got, "threads");
    }
    let pool = rayon::ThreadPoolBuilder::new().num_threads(3).build().unwrap();
    let mut got = input.to_vec();
    got.voracious_mt().with_pool(&pool).sort();
    same(&got, "pool given");
    let mut got = input.to_vec();
    pool.install(|| got.voracious_mt().threads(8).sort());
    same(&got, "called in a pool of 3");
}

macro_rules! sorted_as_std {
    ($($name:ident: $t:ty, $make:expr);*) => {$(
        /// Every entry of the multithread sort against the standard sort.
        #[test]
        fn $name() {
            let mut r = Rng(211);
            for bytes in BYTES {
                let input: Vec<$t> = keys(bytes, &mut r, $make);
                let mut want = input.clone();
                want.sort_unstable();
                check(&input, &want, stringify!($t));
                let mut got = input.clone();
                got.voracious_mt().threads(4).low_memory(true).sort();
                assert!(got == want, "{} {} keys: low memory", input.len(), stringify!($t));
            }
        }
    )*};
}
sorted_as_std!(
    mt_api_u8: u8, |x| x as u8;
    mt_api_i8: i8, |x| x as i8;
    mt_api_u16: u16, |x| x as u16;
    mt_api_i16: i16, |x| x as i16;
    mt_api_u32: u32, |x| x as u32;
    mt_api_i32: i32, |x| x as i32;
    mt_api_u64: u64, |x| x;
    mt_api_i64: i64, |x| x as i64;
    mt_api_u128: u128, |x| u128::from(x) << 64 | u128::from(x.rotate_left(29));
    mt_api_i128: i128, |x| (u128::from(x) << 64 | u128::from(x.rotate_left(29))) as i128;
    mt_api_usize: usize, |x| x as usize;
    mt_api_isize: isize, |x| x as isize;
    mt_api_bool: bool, |x| x % 3 == 0;
    mt_api_char: char, |x| char::from_u32((x % 0xD000) as u32).unwrap()
);

macro_rules! floats_as_total_cmp {
    ($($name:ident: $t:ty, $bits:ty);*) => {$(
        /// The floats in `total_cmp` order: signed zeros, infinities and NaN of both signs
        /// among the keys.
        #[test]
        fn $name() {
            let mut r = Rng(223);
            for bytes in BYTES {
                let make = |x: u64| match x % 16 {
                    0 => 0.0,
                    1 => -0.0,
                    2 => <$t>::NAN,
                    3 => -<$t>::NAN,
                    4 => <$t>::INFINITY,
                    5 => <$t>::NEG_INFINITY,
                    _ => <$t>::from_bits((x >> 7) as $bits),
                };
                let input: Vec<$t> = keys(bytes, &mut r, make);
                let mut want = input.clone();
                want.sort_unstable_by(|a, b| a.total_cmp(b));
                let bits = |v: &[$t]| v.iter().map(|x| x.to_bits()).collect::<Vec<_>>();
                let mut got = input.clone();
                got.voracious_mt().sort();
                assert!(bits(&got) == bits(&want), "{} keys: default", input.len());
                let mut got = input.clone();
                got.voracious_mt().threads(3).sort();
                assert!(bits(&got) == bits(&want), "{} keys: threads", input.len());
                let pool = rayon::ThreadPoolBuilder::new().num_threads(2).build().unwrap();
                let mut got = input.clone();
                got.voracious_mt().with_pool(&pool).sort();
                assert!(bits(&got) == bits(&want), "{} keys: pool", input.len());
                let mut got = input.clone();
                got.voracious_mt().threads(0).low_memory(true).sort();
                assert!(bits(&got) == bits(&want), "{} keys: low memory", input.len());
            }
        }
    )*};
}
floats_as_total_cmp!(mt_api_f32: f32, u32; mt_api_f64: f64, u64);

/// The arrays of words in their own order: pairs and longer arrays of 64-bit words, pairs
/// of `usize`, arrays of 8, 16 and 32-bit words, of one word, and arrays of no word (left
/// as they are).
#[test]
fn mt_api_arrays() {
    let mut r = Rng(227);
    for bytes in BYTES {
        let input: Vec<[u64; 2]> = keys(bytes, &mut r, |x| [x % 16, x.rotate_left(17)]);
        let mut want = input.clone();
        want.sort_unstable();
        check(&input, &want, "[u64; 2]");
        let input: Vec<[u64; 3]> = keys(bytes, &mut r, |x| [x % 3, x % 5, x]);
        let mut want = input.clone();
        want.sort_unstable();
        check(&input, &want, "[u64; 3]");
        let input: Vec<[usize; 2]> = keys(bytes, &mut r, |x| [(x % 1000) as usize, x as usize]);
        let mut want = input.clone();
        want.sort_unstable();
        check(&input, &want, "[usize; 2]");
        let input: Vec<[u64; 1]> = keys(bytes, &mut r, |x| [x]);
        let mut want = input.clone();
        want.sort_unstable();
        check(&input, &want, "[u64; 1]");
        let input: Vec<[u32; 4]> = keys(bytes, &mut r, |x| [1, (x % 7) as u32, x as u32, 9]);
        let mut want = input.clone();
        want.sort_unstable();
        check(&input, &want, "[u32; 4]");
        let input: Vec<[u16; 3]> = keys(bytes, &mut r, |x| [(x % 9) as u16, x as u16, 3]);
        let mut want = input.clone();
        want.sort_unstable();
        check(&input, &want, "[u16; 3]");
        let input: Vec<[u8; 16]> =
            keys(bytes, &mut r, |x| u128::from(x.wrapping_mul(x)).to_be_bytes());
        let mut want = input.clone();
        want.sort_unstable();
        check(&input, &want, "[u8; 16]");
    }
    let mut none = [[0f64; 0]; 1000];
    none.voracious_mt().threads(4).sort();
    let mut none = [[0u64; 0]; 1000];
    none.voracious_mt().threads(4).sort();
    assert_eq!(none.len(), 1000);
}

/// The arrays of signed integers and of floats: the first element first, each in its type's
/// order (the floats': `total_cmp`, NaN and both zeros included).
#[test]
fn mt_api_arrays_signed() {
    let mut r = Rng(229);
    fn sorted<E: Copy, const N: usize>(input: &[[E; N]], bits: fn(E) -> u64, name: &str)
    where
        [E; N]: MtSortable,
    {
        // The standard sort on the elements' bits set in their order.
        let as_bits =
            |keys: &[[E; N]]| -> Vec<[u64; N]> { keys.iter().map(|k| k.map(bits)).collect() };
        let mut want = as_bits(input);
        want.sort_unstable();
        for (threads, low) in [(0, false), (4, false), (4, true), (1, false)] {
            let mut got = input.to_vec();
            got.voracious_mt().threads(threads).low_memory(low).sort();
            assert!(as_bits(&got) == want, "{} {} keys, t {}", name, input.len(), threads);
        }
    }
    fn float(k: f64) -> u64 { k.to_bits() ^ ((k.to_bits() as i64 >> 63) as u64 | 1 << 63) }
    fn single(k: f32) -> u64 {
        u64::from(k.to_bits() ^ ((k.to_bits() as i32 >> 31) as u32 | 1 << 31))
    }
    for bytes in BYTES {
        let input: Vec<[i32; 4]> =
            keys(bytes, &mut r, |x| [(x % 3) as i32 - 1, -((x % 7) as i32), x as i32, 9]);
        sorted(&input, |k| (i64::from(k) - i64::from(i32::MIN)) as u64, "[i32; 4]");
        let input: Vec<[i64; 2]> = keys(bytes, &mut r, |x| [x as i64 >> 50, x as i64]);
        sorted(&input, |k| (k as u64) ^ 1 << 63, "[i64; 2]");
        let input: Vec<[isize; 2]> = keys(bytes, &mut r, |x| [x as isize % 9, x as isize]);
        sorted(&input, |k| (k as i64 as u64) ^ 1 << 63, "[isize; 2]");
        let input: Vec<[f64; 3]> = keys(bytes, &mut r, |x| {
            let first = [0.0, -0.0, f64::NAN, -f64::NAN, -1.0][x as usize % 5];
            [first, (x >> 32) as f64 - 2e9, f64::from_bits(x)]
        });
        sorted(&input, float, "[f64; 3]");
        // Even between two bounds: split on their magnitude.
        let input: Vec<[f64; 3]> =
            keys(bytes, &mut r, |x| [x as f64 / 1e19 - 0.7, (x % 5) as f64, -(x as f64)]);
        sorted(&input, float, "[f64; 3], even");
        let input: Vec<[f32; 2]> =
            keys(bytes, &mut r, |x| [f32::from_bits((x >> 32) as u32), x as i32 as f32]);
        sorted(&input, single, "[f32; 2]");
    }
}

/// `threads_for`, on each way: one thread under its least keys (bytes for the split) whatever
/// is asked; a number asked for is taken, the pool's threads at most; with none asked, one per
/// so many keys (bytes) up to the cores and to the pool's threads. The largest array, 1 GiB of
/// keys, is one that a 32-bit target may hold.
#[test]
fn mt_api_threads_for() {
    for (way, alone, each) in [
        (Way::Looks, ALONE_KEYS, THREAD_KEYS),
        (Way::Regions, ALONE_KEYS, THREAD_KEYS),
        (Way::Split, SPLIT_ALONE_BYTES / 4, SPLIT_THREAD_BYTES / 4),
    ] {
        let threads = |keys, asked, pool, cores| threads_for(keys, 4, way, asked, pool, cores);
        for asked in [0, 1, 16] {
            assert_eq!(threads(0, asked, 22, 8), 1);
            assert_eq!(threads(alone - 1, asked, 22, 8), 1);
        }
        assert_eq!(threads(alone, 0, 22, 8), alone / each);
        assert_eq!(threads(5 * each + 7, 0, 22, 8), 5);
        assert_eq!(threads(8 * each, 0, 22, 8), 8);
        assert_eq!(threads(1 << 28, 0, 22, 8), 8);
        assert_eq!(threads(1 << 28, 0, 3, 8), 3);
        assert_eq!(threads(1 << 28, 0, 22, 1), 1);
        assert_eq!(threads(alone, 16, 22, 8), 16);
        assert_eq!(threads(alone, 16, 8, 8), 8);
        assert_eq!(threads(alone, 3, 8, 16), 3);
        assert_eq!(threads(1 << 28, 1, 22, 8), 1);
    }
    // Keys of 64 bits: the groups stay under the buffers that come fresh from the system.
    let threads = |keys| threads_for(keys, 8, Way::Looks, 0, 22, 16);
    assert_eq!([threads(ALONE_KEYS), threads(8 * 12_288), threads(1 << 20)], [5, 8, 16]);
    // Elements of 64 bytes: several threads from 1 MiB on.
    let wide = |keys| threads_for(keys, 64, Way::Regions, 0, 22, 16);
    assert_eq!([wide(16_383), wide(16_384)], [1, 10]);
}

/// The types with the paths of the small arrays: the primitive ones of 32 and 64 bits, the
/// arrays of a fixed length.
#[test]
fn mt_api_small_types() {
    fn small<T: MtSortable>(_: T) -> Small { T::SMALL }
    let integers = [small(1u32), small(1i32), small('a'), small(1u64), small(1i64), small(1usize)];
    assert_eq!((integers, small(1isize)), ([Small::Integers; 6], Small::Integers));
    assert_eq!([small(1f32), small(1f64)], [Small::Floats; 2]);
    let narrow = [small(true), small(1u8), small(1i8), small(1u16), small(1i16)];
    assert_eq!((narrow, small(1u128), small(1i128)), ([Small::No; 5], Small::No, Small::No));
    let arrays = [small([1u64]), small([1i32; 2]), small([1f64; 4]), small([1usize; 1])];
    assert_eq!(arrays, [Small::Arrays; 4]);
}

/// `Config::MT`, `Config::mt` and `Config::small`: the multithread variants by their letters,
/// in the caller's pool; the low memory one caps the gathered buckets.
#[test]
fn mt_api_variant() {
    assert_eq!(Some(Config::MT), Config::parse("a24slmgbonewARU"));
    assert_eq!(Config::mt(false), Config::MT);
    assert_eq!(Some(Config::mt(true)), Config::parse("a24slmgbonewARM"));
    assert_eq!(Some(Config::small(false)), Config::parse("a24slmgbonewARUEG"));
    assert_eq!(Some(Config::small(true)), Config::parse("a24slmgbonewARMEG"));
}

/// `low_memory`: off by default, set and unset by the builder; both modes sort.
#[test]
fn mt_api_low_memory() {
    let mix = |i: u64| i.wrapping_mul(0x9E37_79B9_7F4A_7C15);
    let input: Vec<u64> = (0..(3 * ALONE_KEYS) as u64).map(mix).collect();
    let mut want = input.clone();
    want.sort_unstable();
    let mut keys = input.clone();
    assert!(!keys.voracious_mt().low_memory);
    assert!(keys.voracious_mt().low_memory(true).low_memory);
    assert!(!keys.voracious_mt().low_memory(true).low_memory(false).low_memory);
    assert!(keys.voracious_mt().low_memory(true).threads(2).low_memory);
    for low in [false, true] {
        let mut got = input.clone();
        got.voracious_mt().low_memory(low).threads(4).sort();
        assert!(got == want, "low memory {}", low);
    }
}

/// Keys counted where some places between them are no key's, and a few keys apart from them:
/// two blocks of `char` on both sides of the surrogates and a letter; four floats, the
/// infinities among them, a negative NaN and a small value. (The letter came between the
/// blocks, the NaN and the small value before the infinities.)
#[test]
fn mt_api_counted_across_holes() {
    let mut r = Rng(9);
    let of = |k: u64| if k < 0x800 { 0xD000 + k as u32 } else { 0xD800 + k as u32 };
    for n in [300_000usize, 1_000_000] {
        let mut chars: Vec<char> =
            (0..n).map(|_| char::from_u32(of(r.next() % 0x1000)).unwrap()).collect();
        (chars[1], chars[n - 1]) = ('a', char::MAX);
        let four = [-1.0f64, 1.0, f64::NEG_INFINITY, f64::INFINITY];
        let mut f64s: Vec<f64> = (0..n).map(|_| four[r.next() as usize % 4]).collect();
        let mut f32s: Vec<f32> = f64s.iter().map(|&k| k as f32).collect();
        (f64s[1], f64s[2]) = (f64::from_bits(0xFFF8 << 48), -0.3);
        (f32s[1], f32s[2]) = (f32::from_bits(0xFFC0_0000), -0.3);
        for threads in [1, 2, 4] {
            for low in [false, true] {
                let what = format!("{} keys, {} threads, low memory {}", n, threads, low);
                let (mut got, mut want) = (chars.clone(), chars.clone());
                want.sort_unstable();
                got.voracious_mt().threads(threads).low_memory(low).sort();
                assert!(got == want, "char, {}", what);
                let (mut got, mut want) = (f32s.clone(), f32s.clone());
                want.sort_unstable_by(f32::total_cmp);
                got.voracious_mt().threads(threads).low_memory(low).sort();
                let same = got.iter().zip(&want).all(|(a, b)| a.to_bits() == b.to_bits());
                assert!(same, "f32, {}", what);
                let (mut got, mut want) = (f64s.clone(), f64s.clone());
                want.sort_unstable_by(f64::total_cmp);
                got.voracious_mt().threads(threads).low_memory(low).sort();
                let same = got.iter().zip(&want).all(|(a, b)| a.to_bits() == b.to_bits());
                assert!(same, "f64, {}", what);
            }
        }
    }
}

/// Floats of two or three values that have few bits set (2.0 has one), with keys apart from
/// them: the largest negative ones came last, or the sort panicked, a key lost.
#[test]
fn mt_api_counted_floats_of_few_bits() {
    let mut r = Rng(11);
    let nan = f64::from_bits(0xFFF8 << 48);
    let values: [&[f64]; 4] =
        [&[-2.0, 2.0], &[-2.0, 0.0, 2.0], &[-1.0, 1.0, f64::MIN_POSITIVE], &[0.0, 2.0]];
    let apart = [vec![-3.0], vec![-3.0, -1.0], vec![f64::NEG_INFINITY, 1.5], vec![nan, 3.0]];
    for n in [300_000usize, 1_000_000] {
        for (values, apart) in values.iter().flat_map(|&v| apart.iter().map(move |a| (v, a))) {
            let mut keys: Vec<f64> =
                (0..n).map(|_| values[r.next() as usize % values.len()]).collect();
            keys[1..1 + apart.len()].copy_from_slice(apart);
            let mut want = keys.clone();
            want.sort_unstable_by(f64::total_cmp);
            for (threads, low) in [(1, true), (2, false), (2, true), (4, false), (4, true)] {
                let mut got = keys.clone();
                got.voracious_mt().threads(threads).low_memory(low).sort();
                let same = got.iter().zip(&want).all(|(a, b)| a.to_bits() == b.to_bits());
                assert!(same, "{} keys, {:?}, {:?}, {:?}", n, values, apart, (threads, low));
            }
        }
    }
}

/// One thread in low memory mode: the one-thread sort while a copy of the slice stays within
/// 8 MiB, the engine on that thread over it; every width of key, with
/// `threads(1)` and in a pool of one thread.
#[test]
fn mt_api_low_memory_on_one_thread() {
    assert!(!copy_too_large(&[0u8; 100]) && !copy_too_large(&vec![0u32; COPIED / 4]));
    assert!(copy_too_large(&vec![0u32; COPIED / 4 + 1]));
    assert!(!copy_too_large(&vec![[0u64; 9]; COPIED / 64]), "elements over a cache line");
    let mix = |i: usize| (i as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ (i as u64 >> 3);
    let alone = rayon::ThreadPoolBuilder::new().num_threads(1).build().unwrap();
    macro_rules! check {
        ($t:ty, $key:expr, $order:expr) => {{
            let limit = COPIED / size_of::<$t>();
            for n in [limit, limit + 1, limit / 4 * 5 + 3] {
                let input: Vec<$t> = (0..n).map(|i| $key(mix(i))).collect();
                let mut want = input.clone();
                want.sort_unstable_by($order);
                let same = |a: &$t, b: &$t| $order(a, b).is_eq();
                let mut got = input.clone();
                got.voracious_mt().threads(1).low_memory(true).sort();
                assert!(
                    got.iter().zip(&want).all(|(a, b)| same(a, b)),
                    "{} x {}",
                    stringify!($t),
                    n
                );
                got.copy_from_slice(&input);
                got.voracious_mt().low_memory(true).with_pool(&alone).sort();
                assert!(
                    got.iter().zip(&want).all(|(a, b)| same(a, b)),
                    "{} x {}",
                    stringify!($t),
                    n
                );
            }
        }};
    }
    check!(u32, |k| k as u32, Ord::cmp);
    check!(i64, |k| k as i64, Ord::cmp);
    check!(f32, |k| k as u32 as f32 - 2e9, f32::total_cmp);
    check!([u64; 2], |k| [k >> 40, k], Ord::cmp);
    check!([u64; 3], |k| [k >> 60, k >> 40, k], Ord::cmp);
}

/// A record of the sorts by key: its key, and where it was (what tells equal keys apart).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Row {
    key: u32,
    at: u32,
    more: [u64; 2],
}

/// `n` records whose keys take about `values` values.
fn rows(n: usize, values: u64, r: &mut Rng) -> Vec<Row> {
    (0..n)
        .map(|at| Row { key: (r.next() % values) as u32, at: at as u32, more: [r.next(); 2] })
        .collect()
}

/// `voracious_mt().sort_by_key`: the order of the standard stable sort (equal keys in their
/// order), on arrays left to one thread and on arrays sorted by several, few and many
/// values, every number of threads, a pool given, both memory modes; without `stable()`,
/// the keys in order and the same rows.
#[test]
fn mt_api_sort_by_key() {
    const ALONE: usize = SPLIT_ALONE_BYTES;
    let mut r = Rng(307);
    let pool = rayon::ThreadPoolBuilder::new().num_threads(3).build().unwrap();
    for n in [0, 1, 2, 1000, ALONE / size_of::<Row>() - 1, ALONE / size_of::<Row>(), 200_000] {
        for values in [3, 1000, 1 << 32] {
            let input = rows(n, values, &mut r);
            let mut want = input.clone();
            want.sort_by_key(|row| row.key);
            for (threads, low) in [(0, false), (1, false), (2, true), (5, false), (5, true)] {
                let mut got = input.clone();
                got.voracious_mt()
                    .threads(threads)
                    .low_memory(low)
                    .stable()
                    .sort_by_key(|row| row.key);
                assert!(got == want, "{} rows {} values t{} low {}", n, values, threads, low);
            }
            let mut got = input.clone();
            got.voracious_mt().stable().with_pool(&pool).sort_by_key(|row| row.key);
            assert!(got == want, "{} rows {} values: pool given", n, values);
            let mut got = input.clone();
            got.voracious_mt().threads(4).sort_by_key(|row| row.key);
            assert!(got.is_sorted_by_key(|row| row.key), "{} rows {} values: in order", n, values);
            got.sort_by_key(|row| (row.key, row.at));
            assert!(got == want, "{} rows {} values: the same rows", n, values);
            let mut got = input.clone();
            pool.install(|| got.voracious_mt().threads(8).stable().sort_by_key(|row| row.key));
            assert!(got == want, "{} rows {} values: called in a pool", n, values);
        }
    }
}

/// `voracious_mt().sort_by_key` on keys too far apart to be packed with an index in 128
/// bits (random `u128`), on signed and float keys: still the standard stable sort's order.
#[test]
fn mt_api_sort_by_key_wide_and_signed() {
    let mut r = Rng(311);
    let input = rows(150_000, 1 << 32, &mut r);
    let wide = |row: &Row| (row.more[0] as u128) << 64 | row.more[1] as u128 >> (row.key % 2 * 60);
    let signed = |row: &Row| row.key as i32 % 1000;
    let float = |row: &Row| (row.key % 500) as f32 - 250.5;
    for low in [false, true] {
        let (mut got, mut want) = (input.clone(), input.clone());
        got.voracious_mt().threads(4).low_memory(low).stable().sort_by_key(wide);
        want.sort_by_key(wide);
        assert!(got == want, "u128 keys, low {}", low);
        let (mut got, mut want) = (input.clone(), input.clone());
        got.voracious_mt().threads(4).low_memory(low).stable().sort_by_key(signed);
        want.sort_by_key(signed);
        assert!(got == want, "i32 keys, low {}", low);
        let (mut got, mut want) = (input.clone(), input.clone());
        got.voracious_mt().threads(4).low_memory(low).stable().sort_by_key(float);
        want.sort_by(|a, b| float(a).total_cmp(&float(b)));
        assert!(got == want, "f32 keys, low {}", low);
    }
}

/// `with_pool`: the sort runs on the threads of the pool given, never more of them than it
/// has, whatever `threads` asks.
#[test]
fn mt_api_with_pool_threads() {
    use std::collections::HashSet;
    use std::sync::Mutex;
    let pool = rayon::ThreadPoolBuilder::new().num_threads(2).build().unwrap();
    let mut r = Rng(313);
    let mut input = rows(300_000, 1 << 20, &mut r);
    let seen = Mutex::new(HashSet::new());
    let caller = std::thread::current().id();
    input.voracious_mt().threads(8).with_pool(&pool).stable().sort_by_key(|row| {
        seen.lock().unwrap().insert(std::thread::current().id());
        row.key
    });
    let seen = seen.into_inner().unwrap();
    assert!(!seen.is_empty() && seen.len() <= 2 && !seen.contains(&caller), "{:?}", seen);
    assert!(input.windows(2).all(|w| (w[0].key, w[0].at) < (w[1].key, w[1].at)));
}

/// Runs `work` on a thread whose stack is `kib` KiB (1024: the main thread's on Windows).
fn on_stack(kib: usize, work: impl FnOnce() + Send + 'static) {
    let thread = std::thread::Builder::new().stack_size(kib << 10).spawn(work).unwrap();
    thread.join().expect("the sort panicked");
}

fn on_small_stack(work: impl FnOnce() + Send + 'static) { on_stack(1024, work) }

/// Elements wider than a cache line (up to 8 KiB each) are sorted, from a 1 MiB stack and
/// in a pool: the calling thread sorts them (`WIDEST`), where the crew's tables of 256
/// keys overflowed the stack. Just under and over the limit too.
#[test]
fn mt_api_wide_elements() {
    use crate::pipelines::gargantua::{threads_of, Cores, WIDEST};
    let cores = Cores { all: 8, fast: 8 };
    assert_eq!(WIDEST, 64);
    assert_eq!(threads_of(&[[0u64; 8]; 40_000], Small::No, false, 4, 8, cores), 4);
    assert_eq!(threads_of(&vec![[0u64; 9]; 40_000][..], Small::No, false, 4, 8, cores), 1);
    assert_eq!(threads_of(&vec![[0u8; 65]; 40_000][..], Small::No, false, 0, 8, cores), 1);
    assert_eq!(threads_of(&[[0u8; 64]; 10], Small::No, false, 4, 8, cores), 1);
    on_small_stack(|| {
        let mut r = Rng(331);
        macro_rules! wide {
            ($t:ty, $n:expr, $make:expr) => {{
                let input: Vec<$t> = (0..$n).map(|_| $make(&mut r)).collect();
                let mut want = input.clone();
                want.sort_unstable();
                let mut got = input.clone();
                got.voracious_mt().threads(4).sort();
                assert!(got == want, "{} threads(4)", stringify!($t));
                let pool = rayon::ThreadPoolBuilder::new().num_threads(3).build().unwrap();
                let mut got = input.clone();
                got.voracious_mt().with_pool(&pool).low_memory(true).sort();
                assert!(got == want, "{} in a pool", stringify!($t));
            }};
        }
        wide!([u8; 8192], 200, |r: &mut Rng| {
            let mut e = [0u8; 8192];
            e[..8].copy_from_slice(&(r.next() % 50).to_be_bytes());
            e[8191] = r.next() as u8;
            e
        });
        wide!([u64; 1024], 200, |r: &mut Rng| {
            let mut e = [0u64; 1024];
            (e[0], e[1023]) = (r.next() % 9, r.next());
            e
        });
        wide!([u64; 9], 40_000, |r: &mut Rng| [r.next() % 7, 0, 0, 0, 0, 0, 0, 0, r.next()]);
        wide!([u8; 65], 60_000, |r: &mut Rng| {
            let mut e = [0u8; 65];
            (e[0], e[64]) = (r.next() as u8 % 5, r.next() as u8);
            e
        });
        wide!([u64; 8], 60_000, |r: &mut Rng| [
            r.next() % 7,
            0,
            0,
            0,
            0,
            0,
            r.next() % 3,
            r.next()
        ]);
        wide!([u8; 64], 60_000, |r: &mut Rng| {
            let mut e = [0u8; 64];
            (e[0], e[40], e[63]) = (r.next() as u8 % 5, r.next() as u8, r.next() as u8);
            e
        });
    });
}

/// Keys of 8 to 64 bytes whose values nest (most keys share the top byte, most of these
/// the next one, and so on down the key; the shared byte 0, which the digit of the
/// magnitude takes in one pass, or another): the sort stops going down a level per byte
/// (`LEVEL_MAX`) and holds in a stack of 512 KiB, several threads, both memory modes.
#[test]
fn mt_api_nested_keys_on_a_small_stack() {
    for shared in [0u8, 0x55] {
        on_stack(512, move || {
            let mut r = Rng(337 + u64::from(shared));
            // A key of `bytes` bytes: the shared byte down to a depth that 49 keys in 50
            // pass at each byte, then random bytes.
            let mut nested = |bytes: usize| {
                let mut key = vec![shared; bytes];
                let mut depth = 0;
                while depth < bytes - 1 && !r.next().is_multiple_of(50) {
                    depth += 1;
                }
                key[depth..].iter_mut().for_each(|b| *b = r.next() as u8 | 1);
                key
            };
            macro_rules! deep {
                ($t:ty, $n:expr, $of:expr) => {{
                    let input: Vec<$t> = (0..$n).map(|_| $of(nested(size_of::<$t>()))).collect();
                    let mut want = input.clone();
                    want.sort_unstable();
                    for low in [false, true] {
                        let mut got = input.clone();
                        got.voracious_mt().threads(4).low_memory(low).sort();
                        assert!(got == want, "{} shared {} low {}", stringify!($t), shared, low);
                    }
                }};
            }
            let words = |key: Vec<u8>| -> Vec<u64> {
                key.chunks(8).map(|w| u64::from_be_bytes(w.try_into().unwrap())).collect()
            };
            deep!(u64, 400_000, |k: Vec<u8>| u64::from_be_bytes(k.try_into().unwrap()));
            deep!(u128, 400_000, |k: Vec<u8>| u128::from_be_bytes(k.try_into().unwrap()));
            deep!([u8; 16], 400_000, |k: Vec<u8>| <[u8; 16]>::try_from(k).unwrap());
            deep!([u64; 2], 400_000, |k: Vec<u8>| <[u64; 2]>::try_from(words(k)).unwrap());
            deep!([u64; 3], 300_000, |k: Vec<u8>| <[u64; 3]>::try_from(words(k)).unwrap());
            deep!([u64; 4], 300_000, |k: Vec<u8>| <[u64; 4]>::try_from(words(k)).unwrap());
            deep!([u8; 32], 300_000, |k: Vec<u8>| <[u8; 32]>::try_from(k).unwrap());
            deep!([u8; 64], 300_000, |k: Vec<u8>| <[u8; 64]>::try_from(k).unwrap());
            deep!([u64; 8], 300_000, |k: Vec<u8>| <[u64; 8]>::try_from(words(k)).unwrap());
        });
    }
}

/// Floats whose exponents nest, level after level, with the sampled keys under or over
/// the others (`float_exponents_nested`): the digit of their magnitude puts the keys out
/// of its window in one bucket, split again on a sample of its own; sorted all the same,
/// from a 1 MiB stack, on 1 and 4 threads, both memory modes, in the floats' total order.
#[test]
fn mt_api_floats_exponents_nested() {
    on_small_stack(|| {
        let n = 600_000;
        for (name, bits) in crate::adversarial::float_exponents_nested(n, 32, 11) {
            let input: Vec<f32> = bits.iter().map(|&b| f32::from_bits(b as u32)).collect();
            let mut want: Vec<u32> = input.iter().map(|k| k.to_bits()).collect();
            want.sort_unstable_by(|a, b| f32::from_bits(*a).total_cmp(&f32::from_bits(*b)));
            for (t, low) in [(1, false), (4, false), (4, true)] {
                let mut got = input.clone();
                got.voracious_mt().threads(t).low_memory(low).sort();
                let got: Vec<u32> = got.iter().map(|k| k.to_bits()).collect();
                assert!(got == want, "f32 {} t {} low {}", name, t, low);
            }
        }
        for (name, bits) in crate::adversarial::float_exponents_nested(n, 64, 11) {
            let input: Vec<f64> = bits.iter().map(|&b| f64::from_bits(b as u64)).collect();
            let mut want: Vec<u64> = input.iter().map(|k| k.to_bits()).collect();
            want.sort_unstable_by(|a, b| f64::from_bits(*a).total_cmp(&f64::from_bits(*b)));
            for (t, low) in [(1, false), (4, false), (4, true)] {
                let mut got = input.clone();
                got.voracious_mt().threads(t).low_memory(low).sort();
                let got: Vec<u64> = got.iter().map(|k| k.to_bits()).collect();
                assert!(got == want, "f64 {} t {} low {}", name, t, low);
            }
        }
    });
}

/// Arrays of 1 to 2 MiB with one top byte for all the keys but 255, 8 and 16 threads asked,
/// both memory modes, 50 times each: sorted, and the sort ends (the threads that gather
/// the buckets wait for vacant slots).
#[test]
fn mt_api_one_bucket_many_threads() {
    let mut r = Rng(431);
    for round in 0..50usize {
        let n = 150_000 + 2000 * round;
        let mut wide: Vec<u64> = (0..n).map(|_| 0x40 << 56 | r.next() >> 8).collect();
        let mut narrow: Vec<u32> = (0..2 * n).map(|_| 0x40 << 24 | r.next() as u32 >> 8).collect();
        for top in (0..256usize).filter(|&top| top != 0x40) {
            wide[r.next() as usize % n] = (top as u64) << 56 | 7;
            narrow[r.next() as usize % (2 * n)] = (top as u32) << 24 | 7;
        }
        let (mut want, mut want_narrow) = (wide.clone(), narrow.clone());
        want.sort_unstable();
        want_narrow.sort_unstable();
        for (t, low) in [(8, false), (16, false), (8, true), (16, true)] {
            let (mut got, mut got_narrow) = (wide.clone(), narrow.clone());
            got.voracious_mt().threads(t).low_memory(low).sort();
            got_narrow.voracious_mt().threads(t).low_memory(low).sort();
            assert!(got == want, "u64 round {} t {} low {}", round, t, low);
            assert!(got_narrow == want_narrow, "u32 round {} t {} low {}", round, t, low);
        }
    }
}

/// With a pool given, a slice too small for threads is sorted on the calling thread, not
/// on one of the pool's: the key function tells where.
#[test]
fn mt_api_small_slices_on_the_calling_thread() {
    use std::collections::HashSet;
    use std::sync::Mutex;
    let pool = rayon::ThreadPoolBuilder::new().num_threads(3).build().unwrap();
    let mut r = Rng(347);
    let mut input = rows(1000, 1 << 20, &mut r);
    let seen = Mutex::new(HashSet::new());
    input.voracious_mt().threads(8).with_pool(&pool).stable().sort_by_key(|row| {
        seen.lock().unwrap().insert(std::thread::current().id());
        row.key
    });
    let seen = seen.into_inner().unwrap();
    assert_eq!(seen, HashSet::from([std::thread::current().id()]));
    assert!(input.is_sorted_by_key(|row| row.key));
}

/// `MtSortable::compared`: the numbers and the arrays that digits sort faster are left alone, the
/// wider ones sorted, the arrays of `usize` as those of its words; sorted as well when fewer
/// threads are asked for than the pool has (then without it).
#[test]
fn mt_api_arrays_compared() {
    let mut r = Rng(359);
    let numbers: Vec<u32> = (0..70_000).map(|_| r.next() as u32).collect();
    let mut kept = numbers.clone();
    assert!(!u32::compared(&mut kept, 4, false) && kept == numbers);
    let mut pairs: Vec<[u32; 2]> = numbers.as_chunks::<2>().0.to_vec();
    let want = pairs.clone();
    assert!(!<[u32; 2]>::compared(&mut pairs, 4, false) && pairs == want);
    let sized: Vec<[usize; 3]> =
        (0..70_000).map(|_| [(); 3].map(|_| r.next() as usize % 50)).collect();
    let words: Vec<[SizedWords; 3]> = sized.iter().map(|a| a.map(|x| x as SizedWords)).collect();
    for low in [false, true] {
        let (mut a, mut b) = (sized.clone(), words.clone());
        let done = [<[usize; 3]>::compared(&mut a, 4, low), <[_; 3]>::compared(&mut b, 4, low)];
        // 12 bytes with 32-bit words: as the machine's largest cache says.
        assert!(done[0] == done[1] && (done[0] || size_of::<usize>() < 8));
        assert!(!done[0] || a.is_sorted() && b.is_sorted());
    }
    let mut want = sized.clone();
    want.sort_unstable();
    let pool = rayon::ThreadPoolBuilder::new().num_threads(4).build().unwrap();
    for threads in [0, 2, 4] {
        let mut got = sized.clone();
        got.voracious_mt().with_pool(&pool).threads(threads).sort();
        assert!(got == want, "{} threads", threads);
    }
}

/// `whole_pool`: no number asked for, as many threads as the pool has or more; not fewer.
#[test]
fn mt_api_whole_pool() {
    assert!([0, 8, 9].iter().all(|&threads| whole_pool(threads, 8)));
    assert!(!whole_pool(7, 8) && !whole_pool(1, 2) && whole_pool(1, 1));
}

/// The words of `usize` on this target.
#[cfg(target_pointer_width = "64")]
type SizedWords = u64;
#[cfg(not(target_pointer_width = "64"))]
type SizedWords = u32;
