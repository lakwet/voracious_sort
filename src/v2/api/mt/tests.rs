//! Unit tests of `v2/api/mt.rs` (a child module: sees its private items).

// `voracious_mt_sort`, deprecated since 2.2, is still called here on purpose.
#![allow(deprecated)]

use super::*;
use crate::v2::testing::Rng;
use crate::RadixSort;

/// Keys of `n` bytes worth of `T` or so, from `make`.
fn keys<T>(bytes: usize, r: &mut Rng, make: fn(u64) -> T) -> Vec<T> {
    (0..bytes / size_of::<T>()).map(|_| make(r.next())).collect()
}

/// The sizes around the limits of `threads_for`: no key, one, a few, just under and at
/// `ALONE_BYTES`, a few threads' worth, more.
const BYTES: [usize; 7] = [0, 16, 4000, ALONE_BYTES - 64, ALONE_BYTES, 3 * ALONE_BYTES + 48,
                           12 * ALONE_BYTES];

/// Sorts copies of `input` by every entry (default, 1 / 2 / 5 threads, in a rayon pool of
/// 3 threads given or called from) and compares each with `want`.
fn check<T: MtSortable + PartialEq + std::fmt::Debug>(input: &[T], want: &[T], what: &str)
where
    [T]: RadixSortMt<T>,
{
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
    got.voracious_mt().pool(&pool).sort();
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
                got.voracious_mt_sort(4);
                assert!(got == want, "{} {} keys: voracious_mt_sort", input.len(), stringify!($t));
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
                got.voracious_mt().pool(&pool).sort();
                assert!(bits(&got) == bits(&want), "{} keys: pool", input.len());
                let mut got = input.clone();
                got.voracious_mt_sort(0);
                assert!(bits(&got) == bits(&want), "{} keys: voracious_mt_sort", input.len());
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
        let input: Vec<[u8; 16]> = keys(bytes, &mut r, |x| u128::from(x * x).to_be_bytes());
        let mut want = input.clone();
        want.sort_unstable();
        check(&input, &want, "[u8; 16]");
    }
    let mut none = [[0u64; 0]; 1000];
    none.voracious_mt().threads(4).sort();
    assert_eq!(none.len(), 1000);
}

/// `threads_for`: one thread under `ALONE_BYTES` whatever is asked; a number asked for is
/// taken, the pool's threads at most; with none asked, one per `THREAD_BYTES` up to the
/// cores and to the pool's threads.
#[test]
fn mt_api_threads_for() {
    for asked in [0, 1, 16] {
        assert_eq!(threads_for(0, asked, 22, 8), 1);
        assert_eq!(threads_for(ALONE_BYTES - 1, asked, 22, 8), 1);
    }
    assert_eq!(threads_for(ALONE_BYTES, 0, 22, 8), 2);
    assert_eq!(threads_for(5 * THREAD_BYTES + 7, 0, 22, 8), 5);
    assert_eq!(threads_for(8 * THREAD_BYTES, 0, 22, 8), 8);
    assert_eq!(threads_for(1 << 30, 0, 22, 8), 8);
    assert_eq!(threads_for(1 << 30, 0, 3, 8), 3);
    assert_eq!(threads_for(1 << 30, 0, 22, 1), 1);
    assert_eq!(threads_for(ALONE_BYTES, 16, 22, 8), 16);
    assert_eq!(threads_for(ALONE_BYTES, 16, 8, 8), 8);
    assert_eq!(threads_for(ALONE_BYTES, 3, 8, 16), 3);
    assert_eq!(threads_for(1 << 30, 1, 22, 8), 1);
}

/// `Config::MT` and `Config::mt`: the multithread variants by their letters, in the
/// caller's pool; the low memory one caps the gathered buckets.
#[test]
fn mt_api_variant() {
    assert_eq!(Some(Config::MT), Config::parse("a24slmgbonewARU"));
    assert_eq!(Config::mt(false), Config::MT);
    assert_eq!(Some(Config::mt(true)), Config::parse("a24slmgbonewARM"));
}

/// `low_memory`: off by default, set and unset by the builder; on in the entry kept
/// from 1.x; both modes sort.
#[test]
fn mt_api_low_memory() {
    let mix = |i: u64| i.wrapping_mul(0x9E37_79B9_7F4A_7C15);
    let input: Vec<u64> = (0..(3 * ALONE_BYTES / 8) as u64).map(mix).collect();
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
    use crate::RadixSort;
    let mut got = input.clone();
    got.voracious_mt_sort(4);
    assert!(got == want, "voracious_mt_sort");
}
