//! Unit tests of the rule of the multithread sort: which way, and each way's sort.

use super::*;
use crate::engines::gargantua::float::{of_f32, of_f64, F32, F64};
use crate::testing::{ForcedCache, Rng};

/// `way`: the types without the paths of the small arrays always split; the others look
/// first up to `LOOKS_BYTES`, then take the regions, up to a share of the largest cache,
/// whatever it holds.
#[test]
fn mt_way_by_size() {
    let _forced = ForcedCache::new(24 << 20);
    for bytes in [0, 8 * ALONE_KEYS, LOOKS_BYTES, 8 << 20, 1 << 30] {
        assert_eq!(way(bytes, Small::No, false), Way::Split);
    }
    assert_eq!(way(4 * ALONE_KEYS, Small::Integers, false), Way::Looks);
    assert_eq!(way(LOOKS_BYTES, Small::Integers, false), Way::Looks);
    assert_eq!(way(LOOKS_BYTES + 1, Small::Integers, false), Way::Regions);
    assert_eq!(way(8 << 20, Small::Integers, false), Way::Regions);
    assert_eq!(way((8 << 20) + 1, Small::Integers, false), Way::Split);
    // The arrays of arrays: no looks by one thread.
    assert_eq!(way(1 << 20, Small::Arrays, false), Way::Regions);
    assert_eq!(way((8 << 20) + 1, Small::Arrays, false), Way::Split);
    // A small cache: no array takes the regions, those over its share are split.
    let _small = ForcedCache::new(3 << 20);
    assert_eq!(way(1 << 20, Small::Integers, false), Way::Looks);
    assert_eq!(way((1 << 20) + 1, Small::Integers, false), Way::Split);
}

/// The regions' limit: a third of the L3 of the machine, one of them at most; else a third of the
/// L2, a sixth of one that a cluster of cores has for itself.
#[test]
fn mt_way_regions_max() {
    let of_l2 = |largest, clusters| regions_max(largest, 0, clusters);
    assert_eq!([of_l2(24 << 20, false), of_l2(12 << 20, true)], [8 << 20, 2 << 20]);
    assert_eq!(of_l2(24 << 20, true), 4 << 20);
    // Never under the arrays looked at first, but where a third of the cache is.
    assert_eq!([of_l2(9 << 20, true), of_l2(3 << 20, true)], [2 << 20, 1 << 20]);
    // One L3, two, four, and too many to count.
    let of_l3 = |l3s| regions_max(24 << 20, l3s, false);
    let mib = |m: usize| m << 20;
    assert_eq!([1, 2, 4, usize::MAX].map(of_l3), [mib(8), mib(16), mib(24), mib(24)]);
    let largest = crate::cache::largest_bytes();
    let l3s = crate::cache::l3_count();
    let clusters = crate::cache::l2_cores() > 1 && l3s == 0;
    let (integers, low_memory) = ((Small::Integers, false), (Small::Integers, true));
    let cases = [(integers, clusters), (low_memory, false), ((Small::Floats, false), false)];
    for &((small, low), sooner) in &cases {
        let max = regions_max(largest, l3s, sooner);
        assert_eq!(way(max + 1, small, low), Way::Split);
        assert_ne!(way(max, small, low), Way::Split);
    }
    assert_eq!([Small::of(4, true), Small::of(8, false)], [Small::Floats, Small::Integers]);
    assert_eq!([Small::of(2, false), Small::of(16, false)], [Small::No, Small::No]);
}

/// `sort` against the standard sort: `input` on 2, 4 and 7 threads, both memory modes.
fn check<T: Key + std::fmt::Debug>(input: &[T], what: &str) {
    let mut want = input.to_vec();
    want.sort_unstable();
    let pool = rayon::ThreadPoolBuilder::new().num_threads(7).build().unwrap();
    for (threads, low) in [(2, false), (4, true), (7, false), (7, true)] {
        let mut got = input.to_vec();
        pool.install(|| sort(&mut got, Small::Integers, threads, low));
        let how = (what, input.len(), threads, low, way(size_of_val(input), Small::Integers, low));
        assert!(got == want, "{:?}", how);
    }
}

/// The three ways on the shapes that defeat each step: random keys, nearly in
/// order, runs with a stretch in disorder between them (the single-thread detectors then
/// call the engine on that piece), a few values, one value for most keys, one far key, keys
/// that all share a digit but a few; every key type of 32 and 64 bits.
#[test]
fn mt_way_sorted_on_each() {
    // The largest cache holds 12 MiB: the regions take up to 4 MiB of keys.
    let _forced = ForcedCache::new(12 << 20);
    let mut rng = Rng(601);
    for bytes in [8 * ALONE_KEYS, LOOKS_BYTES, LOOKS_BYTES + 64, 4 << 20, (4 << 20) + 64] {
        let n = bytes / 8;
        let mut make = |f: &dyn Fn(u64, usize) -> u64, n: usize| -> Vec<u64> {
            (0..n).map(|i| f(rng.next(), i)).collect()
        };
        let shapes: [(&str, &dyn Fn(u64, usize) -> u64); 9] = [
            ("random", &|r, _| r),
            ("nearly in order", &|r, i| if i % 97 > 0 { (i as u64) << 34 } else { r }),
            ("disorder between runs", &|r, i| match i / ALONE_KEYS {
                1 => r,
                _ => ((i % ALONE_KEYS) as u64) << 40,
            }),
            ("few values", &|r, _| (r % 11) << 59),
            ("one value for most", &|r, _| if r % 10 < 9 { 7 << 33 } else { r }),
            ("one far key", &|r, i| if i == 5 { u64::MAX } else { r >> 40 << 32 }),
            ("one digit", &|r, _| if r % 500 == 3 { r } else { (5 << 50) + r % (1 << 45) }),
            ("in order, a few negative", &|_, i| {
                let k = (i as u64) << 40;
                [k, k | 1 << 63][usize::from(i % (1 << 14) == 9)]
            }),
            ("both signs near 0", &|r, i| (r >> 30).wrapping_mul([1, u64::MAX][i % 2])),
        ];
        for (what, shape) in shapes {
            let keys = make(shape, n);
            check(&keys, what);
            check(&keys.iter().map(|&k| k as i64).collect::<Vec<_>>(), what);
            let mut floats: Vec<f64> = keys.iter().map(|&k| f64::from_bits(k)).collect();
            check(of_f64(&mut floats), what);
            let keys: Vec<u32> = make(shape, 2 * n).iter().map(|&k| (k >> 32) as u32).collect();
            check(&keys, what);
            check(&keys.iter().map(|&k| k as i32).collect::<Vec<_>>(), what);
            let mut floats: Vec<f32> = keys.iter().map(|&k| f32::from_bits(k)).collect();
            check(of_f32(&mut floats), what);
        }
    }
}

/// `in_disorder` on a piece of any length, too small for threads or not, of a caller with
/// 2 to 7 threads: random keys, by regions; keys mostly repeated, by pieces (where the CPU
/// has the vectorised quicksort).
#[test]
fn mt_way_pieces() {
    let mut rng = Rng(607);
    let pool = rayon::ThreadPoolBuilder::new().num_threads(7).build().unwrap();
    for n in [0, 1, 2, 1000, ALONE_KEYS - 1, ALONE_KEYS, 2 * ALONE_KEYS] {
        let random: Vec<u32> = (0..n).map(|_| rng.next() as u32).collect();
        let copies: Vec<u32> = random.iter().map(|&k| if k % 20 > 0 { 7 } else { k }).collect();
        for input in [random, copies] {
            let mut want = input.clone();
            want.sort_unstable();
            for (threads, low) in [(2, false), (7, false), (2, true), (7, true)] {
                let mut got = input.clone();
                pool.install(|| in_disorder(&mut got, threads, low));
                assert!(got == want, "{} keys, {} threads, low memory {}", n, threads, low);
            }
        }
    }
}

/// `repeated`: one value for most keys, a few values; not random keys, one value for half of
/// them, a value per few keys, no key.
#[test]
fn mt_way_repeated() {
    let mut rng = Rng(613);
    let mut of = |f: fn(u64) -> u64| (0..100_000).map(|_| f(rng.next())).collect::<Vec<u64>>();
    assert!(repeated(&of(|r| if r % 40 > 0 { 5 } else { r })));
    assert!(repeated(&of(|r| if r % 10 > 0 { 5 } else { r })));
    assert!(repeated(&of(|r| r % 16)) && repeated(&[3u32; 1000]));
    assert!(!repeated(&of(|r| r)) && !repeated(&of(|r| if r % 2 > 0 { 5 } else { r })));
    assert!(!repeated(&of(|r| r % 20_000)));
    assert!(repeated::<u32>(&[]), "no sample: nothing to lose");
}

/// `thread_keys`: `THREAD_KEYS`, fewer for keys whose even group would need fresh pages
/// (`FRESH_BUFFER`).
#[test]
fn mt_way_thread_keys() {
    assert_eq!([1, 4, 8, 16].map(thread_keys), [THREAD_KEYS, THREAD_KEYS, 12_288, 6_144]);
    assert!(8 * thread_keys(8) < crate::cache::FRESH_BUFFER && thread_keys(1 << 20) == 1);
}

/// The small cores join from `SMALL_CORE_KEYS` keys per core on, and always for the split
/// through slots; a number of threads asked for is taken as it is; cores alike: all of them.
#[test]
fn mt_way_fast_cores() {
    // The array below is split in place, whatever this machine's cache holds.
    let _forced = ForcedCache::new(24 << 20);
    let (cores, limit) = (Cores { all: 8, fast: 4 }, 8 * SMALL_CORE_KEYS);
    for way in [Way::Looks, Way::Regions] {
        assert_eq!(cores_for(limit - 1, way, cores), 4);
        assert_eq!(cores_for(limit, way, cores), 8);
        assert_eq!(cores_for(limit - 1, way, Cores { all: 8, fast: 8 }), 8);
    }
    assert_eq!(cores_for(1, Way::Split, cores), 8);
    let keys = vec![0u32; limit];
    assert_eq!(threads_of(&keys[1..], Small::Integers, false, 0, 8, cores), 4);
    assert_eq!(threads_of(&keys[1..], Small::Integers, false, 6, 8, cores), 6);
    assert_eq!(threads_of(&keys[1..], Small::Integers, false, 0, 2, cores), 2);
    assert_eq!(threads_of(&keys, Small::Integers, false, 0, 8, cores), 8);
    let here = Cores::here();
    assert!((1..=here.all).contains(&here.fast));
}

/// `piece_threads`: a thread per `THREAD_KEYS` from `ALONE_KEYS` on, the caller's at most; on
/// cores of two kinds, which no AMD CPU of today says it has, one up to `UNEVEN` times as many.
#[test]
fn mt_way_piece_threads() {
    for uneven in [false, true] {
        let alone = if uneven { UNEVEN * ALONE_KEYS } else { ALONE_KEYS };
        assert_eq!(piece_threads(alone - 1, 64, uneven), 1);
        assert_eq!(piece_threads(alone, 64, uneven), alone / THREAD_KEYS);
        assert_eq!(piece_threads(100 * ALONE_KEYS, 8, uneven), 8);
    }
    #[cfg(target_arch = "x86_64")]
    assert!(!(uneven_cores() && crate::engines::vendor::amd()));
    #[cfg(not(target_arch = "x86_64"))]
    assert!(!uneven_cores());
}

/// `alone`: the floats, under `UNEVEN` times `ALONE_KEYS`, on cores of two kinds.
#[test]
fn mt_way_alone() {
    use crate::engines::gargantua::float::F32;
    let limit = UNEVEN * ALONE_KEYS;
    assert!(alone::<F32>(limit - 1, true));
    assert!(!alone::<F32>(limit, true) && !alone::<F32>(1000, false) && !alone::<u32>(1000, true));
}

/// `by_pieces`: the 32-bit keys on a CPU with the vectorised quicksort, never for a low memory.
#[test]
fn mt_way_by_pieces() {
    let vectorised = crate::engines::vquick::available();
    assert_eq!(by_pieces::<u32>(false), vectorised);
    assert_eq!(by_pieces::<i32>(false), vectorised);
    assert_eq!(by_pieces::<F32>(false), vectorised);
    assert!(!by_pieces::<u32>(true) && !by_pieces::<F32>(true));
    assert!(!by_pieces::<u64>(false) && !by_pieces::<F64>(false) && !by_pieces::<u16>(false));
}

/// `Key::looks_with` before the sort by pieces: orders, long runs of equal keys, ranges that a
/// table counts, few values and few runs settled with no call of the engine; one value for
/// half the keys, many runs and disorder left to it, whole; sorted in each case.
#[test]
fn mt_way_looks_before_pieces() {
    const N: usize = 100_000;
    let mut rng = Rng(617);
    let mut make = |f: &dyn Fn(u32, usize) -> u32| -> Vec<u32> {
        (0..N).map(|i| f(rng.next() as u32, i)).collect()
    };
    let shapes = [
        ("in order", 0, make(&|_, i| 7 * i as u32)),
        ("reversed", 0, make(&|_, i| 7 * (N - i) as u32)),
        ("equal", 0, make(&|_, _| 9)),
        ("a range", 0, make(&|r, _| r % 100)),
        ("runs of equal keys", 0, make(&|_, i| (i as u32 / 500).wrapping_mul(0x9E37_79B9))),
        ("4 runs", 0, make(&|_, i| (i % (N / 4)) as u32 * 40_000 + i as u32)),
        ("8 runs", 0, make(&|_, i| (i % (N / 8)) as u32 * 40_000 + i as u32)),
        ("16 runs", N, make(&|_, i| (i % (N / 16)) as u32 * 600_000 + i as u32)),
        ("32 runs", N, make(&|_, i| (i % (N / 32)) as u32 * 600_000 + i as u32)),
        ("16 far values", 0, make(&|r, _| (r % 16) << 27)),
        ("one value for most", 0, make(&|r, _| if r % 10 < 9 { 7 << 20 } else { r })),
        ("one value for half", N, make(&|r, _| if r % 2 < 1 { 7 << 20 } else { r })),
        ("both ends of the domain", N, make(&|r, _| (r % 30_000) ^ (r >> 31).wrapping_neg())),
        ("random", N, make(&|r, _| r)),
    ];
    for (what, left, input) in shapes {
        let mut want = input.clone();
        want.sort_unstable();
        let (mut got, given) = (input, std::cell::Cell::new(0));
        Key::looks_with(&mut got, true, &|piece| {
            given.set(given.get() + piece.len());
            piece.sort_unstable()
        });
        assert!(got == want, "{}", what);
        assert_eq!(given.get(), left, "{}: keys left to the engine", what);
    }
}

/// `Key::looks_with` of the 64-bit keys: 8 runs merged with no call of the engine, 16 left to it;
/// all merged by the sort on one thread, which has no such limit.
#[test]
fn mt_way_looks_wide_runs() {
    const N: usize = 100_000;
    for (runs, left) in [(4, 0), (8, 0), (16, N), (64, N)] {
        let input: Vec<u64> = (0..N as u64)
            .map(|i| ((i % (N as u64 / runs) * 9973 + i) << 20) | (i * i % 9973))
            .collect();
        let mut want = input.clone();
        want.sort_unstable();
        let (mut got, given) = (input.clone(), std::cell::Cell::new(0));
        Key::looks_with(&mut got, true, &|piece: &mut [u64]| {
            given.set(given.get() + piece.len());
            piece.sort_unstable()
        });
        assert!(got == want && given.get() == left, "{} runs: {} left", runs, given.get());
    }
}

/// `Key::looks_with` of the floats before several threads: keys of both signs whose sides are
/// narrow (halves of small integers), which the floats' own split by sign would sort on one
/// thread, are left to the engine, whole.
#[test]
fn mt_way_float_sides_left() {
    let mut rng = Rng(631);
    let mut make = || (rng.next() % 60_000) as f32 * 0.5 - 15_000.0;
    let input: Vec<f32> = (0..200_000).map(|_| make()).collect();
    let mut want = input.clone();
    want.sort_unstable_by(f32::total_cmp);
    for quick in [false, true] {
        let (mut got, given) = (input.clone(), std::cell::Cell::new(0));
        Key::looks_with(of_f32(&mut got), quick, &|piece| {
            given.set(given.get() + piece.len());
            piece.sort_unstable()
        });
        assert!(got == want, "quick {}", quick);
        assert_eq!(given.get(), input.len(), "quick {}: keys left to the engine", quick);
    }
}

/// `Key::looks_with` before the sort by pieces, on inputs whose sample lies: one value at every
/// place of the sample and random keys elsewhere, or a few values there; sorted all the same.
#[test]
fn mt_way_sample_lies() {
    use crate::detectors::special::{spread_at, SAMPLE};
    let mut rng = Rng(619);
    for values in [1, 16] {
        let mut input: Vec<u32> = (0..100_000).map(|_| rng.next() as u32).collect();
        let n = input.len();
        (0..SAMPLE).for_each(|i| input[spread_at(i, n)] = (i as u32 % values) << 27);
        check(&input, "a sample of few values");
        check(&input.iter().map(|&k| k as i32).collect::<Vec<_>>(), "a sample of few values");
        let mut floats: Vec<f32> = input.iter().map(|&k| f32::from_bits(k)).collect();
        check(of_f32(&mut floats), "a sample of few values");
    }
}

/// `Key::chain_with` and `Key::looks_with` (before both engines) of the floats: no negative
/// key, some, a few NaN and zeros of both signs, an order across zero: sorted, and the engine
/// always gets keys of the array, never encoded ones; keys in order never reach it.
#[test]
fn mt_way_float_looks() {
    macro_rules! floats {
        ($t:ty, $of:ident) => {{
            let mut rng = Rng(613);
            let random: Vec<$t> = (0..60_000).map(|_| (rng.next() >> 12) as $t * 1e-9).collect();
            let mut signed = random.clone();
            signed.iter_mut().step_by(3).for_each(|k| *k = -*k);
            let mut ordered = random.clone();
            ordered.sort_unstable_by(|a, b| a.total_cmp(b));
            let bits = |v: &[$t]| v.iter().map(|k| k.to_bits()).collect::<Vec<_>>();
            let mut special = signed.clone();
            let rare = [<$t>::NAN, -<$t>::NAN, 0.0, -0.0, <$t>::INFINITY, <$t>::NEG_INFINITY];
            special.iter_mut().step_by(50).zip(rare.iter().cycle()).for_each(|(k, &r)| *k = r);
            let mut across = signed.clone();
            across.sort_unstable_by(|a, b| a.total_cmp(b));
            let looks: [fn(&mut [_], &dyn Fn(&mut [_])); 3] = [
                Key::chain_with,
                |keys, engine| Key::looks_with(keys, false, engine),
                |keys, engine| Key::looks_with(keys, true, engine),
            ];
            for (what, input) in [
                ("positive", random),
                ("signed", signed),
                ("special", special),
                ("ordered", ordered),
                ("ordered across zero", across),
            ] {
                let mut want = input.clone();
                want.sort_unstable_by(|a, b| a.total_cmp(b));
                for (way, look) in looks.iter().enumerate() {
                    let (mut got, calls) = (input.clone(), std::cell::Cell::new(0));
                    let how = (stringify!($t), what, way);
                    look($of(&mut got), &|piece| {
                        calls.set(calls.get() + 1);
                        let known = |k: &_| $of(&mut want.clone()).binary_search(k).is_ok();
                        assert!(piece.iter().step_by(997).all(known), "{:?}: other keys", how);
                        piece.sort_unstable()
                    });
                    assert!(bits(&got) == bits(&want), "{:?}", how);
                    assert_eq!(calls.get() == 0, what.starts_with("ordered"), "{:?}", how);
                }
            }
        }};
    }
    floats!(f32, of_f32);
    floats!(f64, of_f64);
}
