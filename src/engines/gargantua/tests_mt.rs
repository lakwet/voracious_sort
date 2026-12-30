//! Tests of the multithread version: the batches, the pool's balance after
//! each pass, the shared output slices, the parallel un-scramble, end to end.

use super::apart::Bucket;
use super::batch::{batch, batch_start, locate, At};
use super::crew::{with, with_pool, Crew};
use super::digits::{active_digits, histograms, Hist, Key, BUCKETS};
use super::mt::{
    a0, aux_again, aux_gather, aux_mt, matrix_offsets, shared_slices, sort_mt_audited, sort_mt_with,
};
use super::scatter::Scatter;
use super::slots::Slots;
use super::split::{split_pass, Chains};
use super::tests::{shapes, unscramble_case, unscramble_head, Rng};
use super::unscramble::unscramble;
use super::unscramble_mt::{paths, plan, unscramble_mt, Path, Segment};
use super::{slot_keys, sort_mt_cfg, wc_keys, Config, AUX_MAX};

/// Thread counts tested.
const THREADS: [usize; 6] = [1, 2, 3, 4, 7, 12];

/// Variants tested end to end (`Config::parse` names).
const MT_VARIANTS: [&str; 39] = [
    "a24",
    "a234",
    "u",
    "u23x",
    "a24s",
    "us",
    "a24p",
    "a24sp",
    "a24f",
    "a24c",
    "a24sxc",
    "ud",
    "a24scd",
    "a24sl",
    "a24sld",
    "um",
    "a24slm",
    "ur",
    "a24slr",
    "umg",
    "a24slmg",
    "umgb",
    "a24slmgb",
    "a24slpv",
    "a24slmgbpv",
    "a24slo",
    "a24slmgbi",
    "umgn",
    "a24slmgbn",
    "uy",
    "a24slmgbny",
    "a24e",
    "a24slde",
    "umge",
    "a24slmgbe",
    "a24slmgbR",
    "a24slmgbonewR",
    "umgeA",
    "a24slmgbonewA",
];

// ---- crew ----

/// Job after job on one crew: each task done once and before `run` returns,
/// whatever the threads (more than the cores too) and the tasks (none, one,
/// as many as the threads).
fn check_jobs(crew: &Crew, tasks: &[usize], jobs: usize) -> usize {
    use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};
    let t = crew.threads();
    for job in 0..jobs {
        let n = tasks[job % tasks.len()].min(t);
        let calls: Vec<AtomicUsize> = (0..n).map(|_| AtomicUsize::new(0)).collect();
        crew.run(n, &|i| {
            calls[i].fetch_add(1, Relaxed);
        });
        assert!(calls.iter().all(|c| c.load(Relaxed) == 1), "t {} job {}", t, job);
    }
    t
}

fn check_crew(threads: &[usize], tasks: &[usize], jobs: usize) {
    for &t in threads {
        assert_eq!(with(t, |crew| check_jobs(crew, tasks, jobs)), t.max(1));
    }
}

/// The same on a rayon pool's threads: as many, more than it has, from
/// outside and from one of its own threads, two sorts at once.
#[test]
fn gargantua_crew_pool() {
    let pool = rayon::ThreadPoolBuilder::new().num_threads(4).build().unwrap();
    for t in [1, 2, 4, 9] {
        let run = || with_pool(t, |crew| check_jobs(crew, &[0, 1, 9, 3], 200));
        assert_eq!((run(), pool.install(run)), (t, t));
        assert_eq!(pool.install(|| rayon::join(run, run)), (t, t));
    }
}

#[test]
fn gargantua_crew_tasks() { check_crew(&[0, 1, 2, 3, 8, 40], &[0, 1, 40, 2, 7, 3], 600); }

/// The helpers are created by the first job with a task for them, each once: none for
/// a job of one task, no more than the tasks, on new threads and on a pool's.
#[test]
fn gargantua_crew_on_demand() {
    use std::collections::HashSet;
    use std::sync::Mutex;
    let check = |crew: &Crew| {
        let mut most = 1;
        for tasks in [0, 1, 3, 2, 1, 5, 4, 8, 1] {
            most = most.max(tasks);
            crew.run(tasks, &|_| ());
            assert_eq!(crew.there(), most, "{} tasks", tasks);
        }
    };
    with(8, check);
    with_pool(8, check);
    // A job of one task: on the calling thread.
    with(8, |crew| {
        let seen = Mutex::new(HashSet::new());
        crew.run(1, &|_| {
            seen.lock().unwrap().insert(std::thread::current().id());
        });
        assert_eq!(seen.into_inner().unwrap(), HashSet::from([std::thread::current().id()]));
    });
}

/// `top::even`: on keys in a bell among a few far ones, or in two bells, buckets in the
/// keys' order that each hold about their share, with the bit from which each one's keys
/// are equal; none on even keys, on few keys, on wide keys, nor when one value or two
/// narrow clusters far apart hold the keys (a cell is never cut).
#[test]
fn gargantua_even() {
    use super::top::{even, Digit, Span};
    let bit = 64;
    let mut rng = Rng(29);
    let n = 400_000;
    let most = 4 * n / BUCKETS;
    let of = |keys: &[u64]| {
        let (lo, hi) = (*keys.iter().min().unwrap(), *keys.iter().max().unwrap());
        Digit::of_span(Span::of(lo, hi)).unwrap()
    };
    // A bell (the sum of 8 numbers of 36 bits) in a span 30 times as wide (one key in
    // 100 anywhere on 44 bits); two clusters and a few keys anywhere.
    let bell: Vec<u64> = (0..n)
        .map(|_| match rng.next() % 100 {
            0 => rng.next() >> 20,
            _ => (0..8).map(|_| rng.next() >> 28).sum(),
        })
        .collect();
    let narrow = |r: u64| (0..8u32).map(|i| r.rotate_left(7 * i) >> 30).sum::<u64>();
    let bells: Vec<u64> = (0..n)
        .map(|_| match rng.next() % 100 {
            0 => rng.next() >> 8,
            r if r < 50 => (1 << 40) + narrow(rng.next()),
            _ => (3 << 39) + 2 * narrow(rng.next()),
        })
        .collect();
    let clusters: Vec<u64> = (0..n)
        .map(|_| match rng.next() % 2 {
            0 => (1 << 50) + (rng.next() >> 40),
            _ => (3 << 44) + (rng.next() >> 34),
        })
        .collect();
    assert!(even(&clusters, of(&clusters), bit, most, false, false).is_none());
    for keys in [&bell, &bells] {
        let top = of(keys);
        let got = even(keys, top, bit, most, false, false).expect("evened");
        let mut sorted = keys.clone();
        sorted.sort_unstable();
        let buckets: Vec<usize> = sorted.iter().map(|&k| got.even.bucket(k)).collect();
        assert!(buckets.is_sorted(), "buckets out of the keys' order");
        let mut counts = [0usize; BUCKETS];
        buckets.iter().for_each(|&b| counts[b] += 1);
        let large: usize = counts.iter().filter(|&&c| c > most).sum();
        let mut plain = [0usize; BUCKETS];
        keys.iter().for_each(|k| plain[k.digit(top.shift)] += 1);
        let before: usize = plain.iter().filter(|&&c| c > most).sum();
        assert!(2 * large <= before && before * 16 >= n, "{} large, {} before", large, before);
        for group in sorted.chunk_by(|a, b| got.even.bucket(*a) == got.even.bucket(*b)) {
            let bit = got.bits[got.even.bucket(group[0])];
            let apart = group[0].apart(group[group.len() - 1]);
            assert!(apart <= bit, "keys apart from bit {} in a bucket of bit {}", apart, bit);
        }
    }
    let top = of(&bell);
    let flat: Vec<u64> = (0..n).map(|_| rng.next() >> 20).collect();
    assert!(even(&flat, of(&flat), bit, most, false, false).is_none());
    assert!(even(&bell[..10_000], top, bit, most, false, false).is_none());
    let wide: Vec<u128> = bell.iter().map(|&k| u128::from(k)).collect();
    assert!(even(&wide, top, 128, most, true, false).is_none());
    let same = |i: u64| if i.is_multiple_of(997) { i << 30 } else { 5 << 40 };
    let same: Vec<u64> = (0..n as u64).map(same).collect();
    assert!(even(&same, of(&same), bit, most, true, false).is_none());
    // An even share of the keys (12.5 KiB) over a bucket sorted whole (2 KiB here).
    let _l2 = crate::testing::ForcedCache::new(1 << 10);
    assert!(even(&bell, top, bit, most, false, false).is_none());
    assert!(even(&bell, top, bit, most, false, true).is_some(), "large: evened all the same");
}

/// `evened::even_wide`: on pairs of words whose first ones are in a bell, or some come back often
/// (one of them 0, one the largest), buckets in the keys' order, under their number, that hold
/// about their share but for a frequent value's; every key of a bucket equal from the bit
/// said, those of a frequent value from the second word on; none on even keys, on few keys, on
/// keys of 64 bits, nor when each bucket of the digit already holds one value.
#[test]
fn gargantua_even_wide() {
    use super::evened::even_wide;
    use super::top::{Digit, Span};
    let mut rng = Rng(590);
    let n = 400_000;
    let mut make = |first: &mut dyn FnMut(u64, u64) -> u64| -> Vec<[u64; 2]> {
        (0..n).map(|_| [first(rng.next(), rng.next()), rng.next()]).collect()
    };
    let bell = make(&mut |a, b| (0..8).map(|i| a.rotate_left(8 * i) >> 6).sum::<u64>() ^ (b & 1));
    // Half of the keys anywhere, so that no value is alone in its bucket of the digit; the
    // others of a few values, that of rank r once in r (r + 1): the two ends of the words, then
    // anywhere.
    let often = make(&mut |a, b| match u64::MAX / (a | 1) {
        _ if b % 2 == 0 => b,
        1 => 0,
        2 => u64::MAX,
        rank => rank.wrapping_mul(0x9E37_79B9_7F4A_7C15),
    });
    let even = make(&mut |a, _| a);
    let few = make(&mut |a, _| a % 100);
    for buckets in [256usize, 1024] {
        let most = 4 * n / buckets;
        let made = |keys: &[[u64; 2]]| {
            let mut keys = keys.to_vec();
            let keys = super::words::of_arrays(&mut keys);
            let (lo, hi) = Key::extremes(keys).unwrap();
            let span = Span::of(lo, hi);
            let top = Digit::of_span_in(span, buckets).unwrap();
            even_wide(keys, top, span, 128, most, buckets)
        };
        assert!(made(&even).is_none() && made(&few).is_none() && made(&bell[..50_000]).is_none());
        for (keys, own) in [(&bell, 0), (&often, 10)] {
            let got = made(keys).expect("evened");
            let mut sorted = keys.clone();
            // Keys the sample did not show, within the span: the buckets hold for those only.
            sorted.extend([[0, 1], [1, 0]]);
            if keys.iter().any(|k| k[0] == u64::MAX) {
                sorted.extend([[u64::MAX - 1, 7], [u64::MAX, 7]]);
            }
            sorted.sort_unstable();
            let sorted = super::words::of_arrays(&mut sorted);
            let bucket = |k: super::words::Words<2>| got.even.bucket(got.even.bits(k));
            assert!(sorted.is_sorted_by_key(|&k| bucket(k)), "buckets out of the keys' order");
            assert!(got.bits.len() == buckets && sorted.iter().all(|&k| bucket(k) < buckets));
            let (mut large, mut single) = (0, 0);
            for group in sorted.chunk_by(|&a, &b| bucket(a) == bucket(b)) {
                let (bit, apart) =
                    (got.bits[bucket(group[0])], group[0].apart(group[group.len() - 1]));
                assert!(apart <= bit, "keys apart from bit {} in a bucket of bit {}", apart, bit);
                single += usize::from(bit == 64);
                large += if group.len() > most && bit > 64 { group.len() } else { 0 };
            }
            assert!(16 * large < n && single >= own, "{} large, {} of a value", large, single);
        }
    }
    let narrow: Vec<u64> = bell.iter().map(|k| k[0]).collect();
    let span = Span::of(*narrow.iter().min().unwrap(), *narrow.iter().max().unwrap());
    let top = Digit::of_span(span).unwrap();
    assert!(even_wide(&narrow, top, span, 64, 4 * n / BUCKETS, BUCKETS).is_none());
}

/// Wide keys whose first split is evened, end to end: pairs and triples of words in a bell or
/// with frequent first words, 128-bit integers, on 1, 4 and 9 threads.
#[test]
fn gargantua_even_wide_sorted() {
    let mut rng = Rng(591);
    for n in [70_000usize, 700_000] {
        let word = |a: u64, b: u64, shape: usize| match (shape, u64::MAX / (a | 1)) {
            (0, _) => (0..8).map(|i| a.rotate_left(8 * i) >> 6).sum::<u64>(),
            (_, rank) if !b.is_multiple_of(2) => rank.wrapping_mul(0x9E37_79B9_7F4A_7C15),
            _ => b,
        };
        for shape in 0..2 {
            let pairs: Vec<[u64; 2]> =
                (0..n).map(|_| [word(rng.next(), rng.next(), shape), rng.next() >> 20]).collect();
            let triples: Vec<[u64; 3]> = pairs.iter().map(|&[a, b]| [a, b % 7, b]).collect();
            let whole: Vec<u128> =
                pairs.iter().map(|&[a, b]| u128::from(a) << 64 | u128::from(b)).collect();
            for t in [1, 4, 9] {
                for low in [false, true] {
                    fn check<T: Key + Ord>(keys: &mut [T], t: usize, low: bool) {
                        let mut want = keys.to_vec();
                        want.sort_unstable();
                        sort_mt_cfg(keys, t, Config::mt(low), true);
                        assert!(keys == want, "{} keys, {} threads, low {}", want.len(), t, low);
                    }
                    check(super::words::of_arrays(&mut pairs.clone()), t, low);
                    check(super::words::of_arrays(&mut triples.clone()), t, low);
                    check(&mut whole.clone(), t, low);
                }
            }
        }
    }
}

/// `top::even` with cut cells: keys in two narrow clusters far apart, in 16 of them, and made
/// of two fields get buckets in the keys' order that hold about their share (none without
/// the cuts); the bit from which each bucket's keys are equal holds for any key, those of a
/// cut cell outside its clusters too; a cell of one value is left whole; `cut_of`: one
/// bucket or one value give no cut, the last part takes the largest key.
#[test]
fn gargantua_even_cut() {
    use super::scatter::Cut;
    use super::top::{cut_of, even, Digit, Span};
    let bit = 64;
    let mut rng = Rng(37);
    let n = 400_000;
    let most = 4 * n / BUCKETS;
    let of = |keys: &[u64]| {
        let (lo, hi) = (*keys.iter().min().unwrap(), *keys.iter().max().unwrap());
        Digit::of_span(Span::of(lo, hi)).unwrap()
    };
    let mut make = |f: &mut dyn FnMut(u64, u64) -> u64| -> Vec<u64> {
        (0..n).map(|_| f(rng.next(), rng.next())).collect()
    };
    let two = make(&mut |a, b| match b % 2 {
        0 => (1 << 50) + (a >> 40),
        _ => (3 << 44) + (a >> 34),
    });
    let many = make(&mut |a, b| ((b % 16) << 56) + (5 << 30) + (a >> 40));
    let fields = make(&mut |a, b| ((b % 64) << 40) + (a >> 34));
    // A few keys far under and far over the clusters: the first and the last cell take
    // them, and are cut between the clusters' keys all the same.
    let ends = make(&mut |a, b| match b % 1000 {
        0 => a >> 30,
        1 => u64::MAX - (a >> 30),
        r if r < 500 => (1 << 50) + (a >> 40),
        _ => (3 << 50) + (a >> 46),
    });
    for keys in [&two, &many, &fields, &ends] {
        let top = of(keys);
        assert!(even(keys, top, bit, most, false, false).is_none(), "evened without a cut");
        let got = even(keys, top, bit, most, true, false).expect("evened");
        // Keys of the cells that the sample did not show: around every key, near and far.
        let mut all = keys.clone();
        for &k in keys.iter().step_by(97) {
            for d in [1u64, 1 << 20, 1 << 36, 1 << 45, 1 << 52] {
                all.extend([k.saturating_sub(d), k.saturating_add(d)]);
            }
        }
        all.extend([0, u64::MAX]);
        all.sort_unstable();
        let buckets: Vec<usize> = all.iter().map(|&k| got.even.bucket(k)).collect();
        assert!(buckets.is_sorted(), "buckets out of the keys' order");
        assert!(buckets.iter().all(|&b| b < BUCKETS));
        for group in all.chunk_by(|a, b| got.even.bucket(*a) == got.even.bucket(*b)) {
            let bit = got.bits[got.even.bucket(group[0])];
            let apart = group[0].apart(group[group.len() - 1]);
            assert!(apart <= bit, "keys apart from bit {} in a bucket of bit {}", apart, bit);
        }
        let mut counts = [0usize; BUCKETS];
        keys.iter().for_each(|&k| counts[got.even.bucket(k)] += 1);
        let large: usize = counts.iter().filter(|&&c| c > most).sum();
        let mut plain = [0usize; BUCKETS];
        keys.iter().for_each(|k| plain[k.digit(top.shift)] += 1);
        let before: usize = plain.iter().filter(|&&c| c > most).sum();
        assert!(2 * large <= before && before * 16 >= n, "{} large, {} before", large, before);
    }
    // One value for most keys: its cell is not cut.
    let same = make(&mut |a, b| if b % 997 == 0 { a >> 20 } else { 5 << 40 });
    assert!(even(&same, of(&same), bit, most, true, false).is_none());
    assert_eq!(cut_of(100, 100, 5), None);
    assert_eq!(cut_of(100, 900, 0), None);
    assert_eq!(cut_of(100, 103, 3), Some(Cut { lo: 100, shift: 0, last: 3 }));
    assert_eq!(cut_of(100, 104, 3), Some(Cut { lo: 100, shift: 1, last: 3 }));
    assert_eq!(cut_of(0, u64::MAX, 255), Some(Cut { lo: 0, shift: 56, last: 255 }));
    assert_eq!(cut_of(0, u64::MAX, 1), Some(Cut { lo: 0, shift: 63, last: 1 }));
}

/// The evened digit end to end (variants `Z` and `ZC`), against the standard sort: a bell, keys dense
/// in a small part of their span with a few on both sides; the adversaries of the sample:
/// every sampled place dense and all the other keys far under or far over, in one cell or
/// spread; dense keys at the very top and at 0; 32 and 64-bit keys, signed ones, slots
/// audited.
#[test]
fn gargantua_even_sorted() {
    use crate::detectors::special::spread_at;
    let mut rng = Rng(31);
    for (n, t) in [(5_000usize, 2usize), (70_000, 1), (70_000, 4), (600_000, 5)] {
        let sampled: std::collections::HashSet<usize> =
            (0..4096).map(|i| spread_at(i, n)).collect();
        let dense = |r: u64| (3u64 << 50) + (r >> 46);
        let mut inputs: Vec<(&str, Vec<u64>)> = Vec::new();
        let mut make = |name, f: &mut dyn FnMut(usize, u64) -> u64| {
            inputs.push((name, (0..n).map(|i| f(i, rng.next())).collect()));
        };
        make("a bell", &mut |_, r| (0..6u32).map(|i| r.rotate_left(11 * i) >> 30).sum());
        make("outliers on both sides", &mut |_, r| match r % 200 {
            0 => r >> 30,
            1 => u64::MAX - (r >> 30),
            _ => dense(r),
        });
        make("sample dense, the rest under", &mut |i, r| {
            if sampled.contains(&i) {
                dense(r)
            } else {
                r >> 20
            }
        });
        make("sample dense, the rest over", &mut |i, r| {
            if sampled.contains(&i) {
                dense(r)
            } else {
                u64::MAX - (r >> 20)
            }
        });
        make("sample a bell, the rest one value", &mut |i, r| match sampled.contains(&i) {
            true => (0..6u32).map(|i| r.rotate_left(11 * i) >> 30).sum(),
            false => 77,
        });
        make("keys around the dense ones", &mut |_, r| match r % 50 {
            0 => dense(r) + (((r >> 8) % 4096) << 26),
            1 => dense(r).wrapping_sub(((r >> 8) % 4096) << 26),
            _ => dense(r),
        });
        make("window at the top", &mut |_, r| match r % 300 {
            0 => r >> 3,
            _ => u64::MAX - (r >> 44),
        });
        make("window at 0", &mut |_, r| if r % 300 == 0 { r } else { r >> 44 });
        // Clusters far apart (cells that are cut), keys of their cells on both sides of
        // them, and the same with the sampled keys alone in the clusters.
        let cluster = |r: u64| ((r % 5) << 58) + (7 << 40) + (r >> 44);
        make("clusters far apart", &mut |_, r| cluster(r));
        make("clusters, keys around them", &mut |_, r| match r % 40 {
            0 => cluster(r) - (r >> 30) % (7 << 40),
            1 => cluster(r) + ((r >> 12) % (1 << 44)),
            _ => cluster(r),
        });
        make("sample in clusters, the rest around", &mut |i, r| match sampled.contains(&i) {
            true => cluster(r),
            false => ((r % 5) << 58) + (r >> 8) % (1 << 50),
        });
        make("two fields", &mut |_, r| ((r % 16) << 48) + ((r >> 8) % (1 << 30)));
        for (name, keys) in &inputs {
            let mut want = keys.clone();
            want.sort_unstable();
            for variant in ["a24slmgbonewAZ", "a24slmgbonewAZC"] {
                let cfg = Config::parse(variant).unwrap();
                let mut got = keys.clone();
                let (_, errors) = sort_mt_audited(&mut got, 16, 4, t, cfg);
                let at = (variant, name, n, t);
                assert!(errors.is_empty() && got == want, "{:?}: {:?}", at, errors);
                let mut got = keys.clone();
                sort_mt_cfg(&mut got, t, cfg, true);
                assert!(got == want, "{:?}", at);
                let mut signed: Vec<i64> = keys.iter().map(|&k| k as i64).collect();
                let mut narrow: Vec<u32> = keys.iter().map(|&k| (k >> 28) as u32).collect();
                let (mut want_signed, mut want_narrow) = (signed.clone(), narrow.clone());
                want_signed.sort_unstable();
                want_narrow.sort_unstable();
                sort_mt_cfg(&mut signed, t, cfg, true);
                sort_mt_cfg(&mut narrow, t, cfg, true);
                assert!(signed == want_signed && narrow == want_narrow, "{:?}", at);
            }
        }
    }
}

/// A value for most keys, the others on both sides of it (nearly in order as a whole, too
/// many out of place to be repaired), and no key of the order's sample over the next one,
/// so that the values are not counted before the look at the runs: the whole array came
/// back to the sort as one stretch, for ever (a stack overflow). On a 1 MiB stack, with
/// and without the step that counts the values first.
#[test]
fn gargantua_whole_stretch_once() {
    use crate::detectors::special::spread_at;
    use crate::pipelines::gargantua::chain::STEPS_OFF;
    let sorted = |n: usize, one_in: u64, mask: u32| {
        // The keys that first showed it (a bench generator): splitmix64 from the seed
        // `one_in`.
        let mut state = one_in;
        let mut next = || {
            state = state.wrapping_add(0x9E37_79B9_7F4A_7C15);
            let z = (state ^ (state >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
            let z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
            z ^ (z >> 31)
        };
        let heavy = 0x7654_3210_7654_3210u64;
        let mut keys: Vec<u64> =
            (0..n).map(|_| if next() % one_in == 0 { next() } else { heavy }).collect();
        let mut signed: Vec<i64> = keys.iter().map(|&k| k as i64).collect();
        // No descent where the sample looks, in either order.
        for p in (0..256).map(|i| spread_at(i, n)).filter(|&p| p + 1 < n) {
            if keys[p + 1] < keys[p] {
                keys.swap(p, p + 1);
            }
            if signed[p + 1] < signed[p] {
                signed.swap(p, p + 1);
            }
        }
        let (mut want, mut want_signed) = (keys.clone(), signed.clone());
        want.sort_unstable();
        want_signed.sort_unstable();
        STEPS_OFF.with(|off| off.set(mask));
        let cfg = Config::parse("a24slmgbonewA").unwrap();
        sort_mt_cfg(&mut keys, 4, cfg, true);
        sort_mt_cfg(&mut signed, 4, cfg, true);
        keys == want && signed == want_signed
    };
    for (n, one_in, mask) in [
        (1_000_000, 40, 0),
        (1_000_000, 40, 2),
        (300_000, 35, 0),
        (300_000, 200, 2),
        (1_000_000, 20, 2),
        (100_000, 33, 0),
    ] {
        let run = move || sorted(n, one_in, mask);
        let thread = std::thread::Builder::new().stack_size(1 << 20).spawn(run).unwrap();
        assert!(thread.join().expect("stack"), "n {} one in {} mask {}", n, one_in, mask);
    }
}

/// `STEPS_OFF` (dev builds): with any step in front of the engine left out, and with all
/// of them, the keys are sorted all the same; the mask is this thread's only.
#[test]
fn gargantua_steps_off() {
    use crate::pipelines::gargantua::chain::STEPS_OFF;
    let inputs: Vec<Vec<u64>> = super::tests::shapes(40_000, 64, 17);
    for mask in [1, 2, 4, 8, 16, 32, 63] {
        STEPS_OFF.with(|off| off.set(mask));
        for keys in &inputs {
            let mut want = keys.clone();
            want.sort_unstable();
            let mut wide = keys.clone();
            let mut narrow: Vec<u32> = keys.iter().map(|&k| k as u32).collect();
            let best = Config::parse("a24slmgbonewA").unwrap();
            sort_mt_cfg(&mut wide, 3, best, true);
            sort_mt_cfg(&mut narrow, 3, best, true);
            assert!(wide == want && narrow.is_sorted(), "mask {}", mask);
        }
        let other = std::thread::spawn(|| STEPS_OFF.with(|off| off.get())).join().unwrap();
        assert_eq!(other, 0);
    }
    STEPS_OFF.with(|off| off.set(0));
}

/// `Crew::timed` (dev builds): a job of several tasks adds the time spent in its tasks,
/// its duration times its tasks (no less) and its duration; a job of one task adds
/// nothing. Other tests add to the same counters: only lower bounds are checked.
#[test]
fn gargantua_crew_waits() {
    let nap = std::time::Duration::from_millis(20);
    let ns = nap.as_nanos() as u64;
    with(2, |crew| {
        super::crew::waits();
        crew.run(1, &|_| std::thread::sleep(nap));
        crew.run(2, &|i| std::thread::sleep(nap * (1 + 2 * i as u32)));
    });
    // `steps`: other tests' jobs may be listed too; the last row is the time alone.
    super::crew::mark("marked");
    let steps = super::crew::steps();
    assert_eq!(steps.last().map(|s| (s.0, s.2, s.3)), Some(("end", 0, 0)));
    assert!(steps.iter().any(|s| s.0 == "marked" && s.2 == 0));
    // The job of two tasks: 60 ms, whatever one thread did before it.
    assert!(steps.iter().any(|s| s.0 == "job" && s.2 >= 3 * ns && s.3 == 2), "{:?}", steps);
    assert_eq!(super::crew::steps().last().map(|s| s.0), Some("end"));
    let [busy, span, jobs, coming] = super::crew::waits();
    // A task cannot start after its job's end.
    assert!(coming <= span, "{} {}", coming, span);
    // The tasks sleep 20 and 60 ms: the job lasts 60 ms, one thread waits 40.
    assert!(busy >= 4 * ns && jobs >= 3 * ns && span >= 6 * ns, "{} {} {}", busy, span, jobs);
}

/// `crew::halved`: started by one another, each helper comes once, after a few starts in
/// a row at most.
#[test]
fn gargantua_crew_halved() {
    use super::crew::halved;
    fn starts(helpers: std::ops::Range<usize>, before: u32, seen: &mut Vec<(usize, u32)>) {
        for ((me, others), rank) in halved(helpers).zip(1..) {
            seen.push((me, before + rank));
            starts(others, before + rank, seen);
        }
    }
    for t in 1..40usize {
        let mut seen = Vec::new();
        starts(1..t, 0, &mut seen);
        let last = seen.iter().map(|&(_, rank)| rank).max().unwrap_or(0);
        assert_eq!(last, t.next_power_of_two().ilog2(), "{} threads", t);
        seen.sort_unstable();
        assert!(seen.iter().map(|&(me, _)| me).eq(1..t), "{} threads", t);
    }
    assert_eq!(halved(5..5).count(), 0);
}

/// `Crew::light`: one thread for little work, more as it grows, never more than the
/// crew's; those that are there, whatever the work.
#[test]
fn gargantua_crew_light() {
    with(8, |crew| {
        let light = |kib: usize| crew.light(kib << 10);
        assert_eq!([0, 1, 512, 2047].map(light), [1; 4]);
        assert_eq!([2048, 4607, 4608, 8 << 10].map(light), [2, 2, 3, 4]);
        assert_eq!([32 << 10, 1 << 20].map(light), [8, 8]);
        let with = |own: usize| crew.light_with(32 << 20, own << 10);
        assert_eq!([0, 512, 2048, 4608, 32 << 10, 33 << 10].map(with), [8, 8, 4, 2, 1, 1]);
        crew.run(5, &|_| ());
        assert_eq!([0, 2048, 32 << 10].map(|kib: usize| crew.light(kib << 10)), [5, 5, 8]);
    });
    with(1, |crew| assert_eq!(crew.light(usize::MAX), 1));
}

/// Tasks that use the pool themselves, as the key function of a sort by key may: while one waits
/// for a job of its own, its thread takes others of the pool, the helpers of this very crew that
/// have not started among them. They must not wait there for the crew's end, which waits for the
/// task under them.
#[test]
fn gargantua_crew_tasks_in_pool() {
    let (done, end) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        for threads in [1, 2, 4] {
            let pool = rayon::ThreadPoolBuilder::new().num_threads(threads).build().unwrap();
            for t in [2, 3, 9] {
                let task = |_: usize| while rayon::yield_now() == Some(rayon::Yield::Executed) {};
                pool.install(|| with_pool(t, |crew| (0..20).for_each(|_| crew.run(t, &task))));
                let split = |_: usize| {
                    rayon::join(std::thread::yield_now, std::thread::yield_now);
                };
                pool.install(|| with_pool(t, |crew| (0..20).for_each(|_| crew.run(t, &split))));
            }
        }
        done.send(()).unwrap();
    });
    let ended = end.recv_timeout(std::time::Duration::from_secs(60));
    assert!(ended.is_ok(), "a task waits for its own crew");
}

/// A helper without a job leaves after a while; the next job calls as many again.
#[test]
fn gargantua_crew_tired() {
    use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};
    let run = |crew: &Crew| {
        // Each task waits for the three others: four threads, or none ends.
        let here = AtomicUsize::new(0);
        crew.run(4, &|_| {
            here.fetch_add(1, Relaxed);
            while here.load(Relaxed) < 4 {
                std::thread::yield_now();
            }
        });
    };
    with(4, |crew| {
        run(crew);
        assert_eq!(crew.there(), 4);
        let start = std::time::Instant::now();
        while crew.there() > 1 {
            assert!(start.elapsed().as_secs() < 60, "{} threads still there", crew.there());
            std::thread::yield_now();
        }
        run(crew);
        assert!(crew.there() > 1);
    });
}

/// A part of a task, taken by a thread of the pool that is not in a task: there it may take a
/// helper of the very crew, asleep until the crew's end, which waits for that part. The helper
/// leaves after a while (`PATIENCE`). Four threads: the calling one; two that take a helper each,
/// one of them with the third helper left in its queue; one kept busy until the part is there to
/// take, which takes it or that helper, by chance.
#[test]
fn gargantua_crew_parts_in_pool() {
    use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
    let until = |flag: &AtomicBool, ms: u128| {
        let start = std::time::Instant::now();
        while !flag.load(SeqCst) && start.elapsed().as_millis() < ms {
            std::thread::yield_now();
        }
    };
    let (done, end) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let pool = rayon::ThreadPoolBuilder::new().num_threads(4).build().unwrap();
        for _ in 0..40 {
            let [busy, there, taken] = [(); 3].map(|_| AtomicBool::new(false));
            let part = || {
                taken.store(true, SeqCst);
                while rayon::yield_now() == Some(rayon::Yield::Executed) {}
            };
            let task = |i: usize| {
                if i == 0 {
                    // The time for the two others to come.
                    std::thread::sleep(std::time::Duration::from_millis(2));
                    let wait = || {
                        there.store(true, SeqCst);
                        until(&taken, 5);
                    };
                    rayon::join(wait, part);
                }
            };
            let sort = || {
                until(&busy, 1000);
                with_pool(4, |crew| crew.run(4, &task));
            };
            let keep = || {
                busy.store(true, SeqCst);
                until(&there, 1000);
            };
            pool.install(|| rayon::join(sort, keep));
        }
        done.send(()).unwrap();
    });
    let ended = end.recv_timeout(std::time::Duration::from_secs(60));
    assert!(ended.is_ok(), "a part of a task waits for its own crew");
}

/// A panic while the helpers are called: it comes out once the job is done.
#[test]
fn gargantua_crew_call_panics() {
    use std::panic::{catch_unwind, AssertUnwindSafe};
    use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};
    let done = AtomicUsize::new(0);
    let desk = super::crew::Desk::new(4);
    let work = |_: usize| {
        done.fetch_add(1, Relaxed);
    };
    let ran = catch_unwind(AssertUnwindSafe(|| desk.run(4, &work, || panic!("no thread"))));
    assert_eq!(*ran.unwrap_err().downcast::<&str>().unwrap(), "no thread");
    assert_eq!(done.into_inner(), 4);
}

/// `Desk::linger`: no helper came, nothing to wait for; one that came and does not leave is
/// waited for a while only; one that left, no more.
#[test]
fn gargantua_crew_linger() {
    let desk = &super::crew::Desk::new(4);
    assert!(desk.linger());
    std::thread::scope(|scope| {
        scope.spawn(|| desk.helper(1));
        while desk.linger() {
            std::thread::yield_now();
        }
        desk.end();
        while !desk.linger() {
            std::thread::yield_now();
        }
    });
}

/// More tasks than threads: refused.
#[test]
#[should_panic(expected = "3 tasks for 2 threads")]
fn gargantua_crew_too_many_tasks() { with(2, |crew| crew.run(3, &|_| ())) }

/// Pauses between two jobs, long enough for the helpers to sleep.
#[test]
fn gargantua_crew_sleep() {
    use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};
    let done = AtomicUsize::new(0);
    with(4, |crew| {
        for _ in 0..20 {
            std::thread::sleep(std::time::Duration::from_millis(2));
            crew.run(4, &|_| {
                done.fetch_add(1, Relaxed);
            });
        }
    });
    assert_eq!(done.into_inner(), 80);
}

/// The tasks not begun are done by the threads that are there: the one with
/// task 1 held until every other task is done, whatever thread has it.
#[test]
fn gargantua_crew_late_thread() {
    use std::sync::atomic::{AtomicUsize, Ordering::*};
    for t in [2, 3, 10] {
        let others = AtomicUsize::new(0);
        with(t, |crew| {
            crew.run(t, &|i| {
                if i == 1 {
                    while others.load(Acquire) < t - 1 {
                        std::thread::yield_now();
                    }
                } else {
                    others.fetch_add(1, AcqRel);
                }
            })
        });
        assert_eq!(others.into_inner(), t - 1);
    }
}

/// A task's panic comes out of `run` once the other tasks are done, and the
/// crew still works; a panic between two jobs frees the helpers.
#[test]
fn gargantua_crew_panic() {
    use std::panic::{catch_unwind, AssertUnwindSafe};
    use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};
    for t in [1, 2, 4] {
        let done = AtomicUsize::new(0);
        with(t, |crew| {
            let bad = catch_unwind(AssertUnwindSafe(|| {
                crew.run(t, &|i| {
                    assert!(i != t - 1, "the last task");
                    done.fetch_add(1, Relaxed);
                })
            }));
            assert!(bad.is_err() && done.load(Relaxed) == t - 1, "t {}", t);
            crew.run(t, &|_| {
                done.fetch_add(1, Relaxed);
            });
        });
        assert_eq!(done.into_inner(), 2 * t - 1);
        assert!(catch_unwind(|| with(t, |_| panic!("between two jobs"))).is_err());
    }
}

#[test]
fn miri_gargantua_crew() { check_crew(&[1, 2, 3], &[3, 0, 5], 4); }

// ---- batches ----

/// The chains and counts of a matrix, by thread then row.
type Matrix = (Vec<Vec<Vec<u32>>>, Vec<Vec<usize>>);

/// A random matrix of `t` threads and `rows` rows (empty sub-buckets
/// included), slots of 4 keys with distinct ids.
fn matrix(t: usize, rows: usize, rng: &mut Rng) -> Matrix {
    let mut next = 0;
    let mut chains = vec![vec![Vec::new(); rows]; t];
    let mut counts = vec![vec![0; rows]; t];
    for j in 0..t {
        for d in 0..rows {
            let c = match rng.next() % 4 {
                0 => 0,
                1 => (rng.next() % 4) as usize,
                _ => (rng.next() % 40) as usize,
            };
            counts[j][d] = c;
            chains[j][d] = (next..next + c.div_ceil(4) as u32).collect();
            next += c.div_ceil(4) as u32;
        }
    }
    (chains, counts)
}

#[test]
fn gargantua_mt_locate() {
    // Thread 0's rows hold 3 and 5 keys, thread 1's 0 and 9; slots of 4.
    let counts: [&[usize]; 2] = [&[3, 5], &[0, 9]];
    assert_eq!(locate(&counts, 0, 2), At { row: 0, th: 0, slot: 0 });
    assert_eq!(locate(&counts, 3, 2), At { row: 1, th: 0, slot: 0 });
    assert_eq!(locate(&counts, 7, 2), At { row: 1, th: 0, slot: 1 });
    assert_eq!(locate(&counts, 8, 2), At { row: 1, th: 1, slot: 0 });
    assert_eq!(locate(&counts, 16, 2), At { row: 1, th: 1, slot: 2 });
    assert_eq!(locate(&counts, 17, 2), At { row: 2, th: 0, slot: 0 });
    assert_eq!((batch_start(17, 3, 0), batch_start(17, 3, 1), batch_start(17, 3, 3)), (0, 5, 17));
}

#[test]
fn gargantua_mt_batches_partition() {
    let mut rng = Rng(41);
    for _ in 0..300 {
        let t = 1 + (rng.next() % 5) as usize;
        let rows = 1 + (rng.next() % 6) as usize;
        let (chains, counts) = matrix(t, rows, &mut rng);
        let ch: Vec<&[Vec<u32>]> = chains.iter().map(Vec::as_slice).collect();
        let co: Vec<&[usize]> = counts.iter().map(Vec::as_slice).collect();
        let n: usize = counts.iter().flatten().sum();
        let mut want = Vec::new();
        for d in 0..rows {
            chains.iter().for_each(|c| want.extend_from_slice(&c[d]));
        }
        for parts in 1..=8 {
            let (mut got, mut keys) = (Vec::new(), 0);
            for p in 0..parts {
                let mine = batch(&ch, &co, parts, p, 2);
                let k: usize = mine.iter().map(|x| x.1).sum();
                let ideal = batch_start(n, parts, p + 1) - batch_start(n, parts, p);
                assert!(k.abs_diff(ideal) < 4, "batch {} of {}: {} for {}", p, parts, k, ideal);
                assert!(mine.iter().all(|&(s, c)| c > 0 && s.len() == c.div_ceil(4)));
                got.extend(mine.iter().flat_map(|x| x.0.iter().copied()));
                keys += k;
            }
            assert_eq!((keys, &got), (n, &want), "parts {}", parts);
        }
    }
}

// ---- the pool ----

#[test]
fn gargantua_mt_pool_bound() {
    assert_eq!(a0(1 << 20, BUCKETS), BUCKETS + 1);
    assert_eq!(aux_mt(1 << 20, 1), AUX_MAX);
    assert_eq!(aux_mt(1 << 20, 4), 4 * AUX_MAX);
    assert_eq!(aux_mt(10, 3), 3 * 11 + 2 * 10);
    assert_eq!([aux_gather(1 << 20, 6, BUCKETS, 8), aux_gather(10, 3, BUCKETS, 5)], [
        6 * 256 + 6 + 32 + 5,
        4 * 10 + 3 + 20 + 5
    ]);
    // 256 stretches written by each thread, each of them begun on a slot's last key.
    let slots = |keys: usize, k: usize| (k - 1 + keys).div_ceil(k);
    assert!((1..100).all(|keys| slots(keys, 16) <= keys / 16 + 2));
    assert_eq!(aux_again(3), 3 * 256 * 2);
}

/// The gather with the fewest vacant slots: every bucket of the split one key
/// over whole slots, on 1 to 8 threads, the array on a slot's boundary or not.
#[test]
fn gargantua_gather_few_vacant() {
    let mut rng = Rng(67);
    let (k, cfg) = (slot_keys::<u64>(), Config::parse("a24slmgbonewA").unwrap());
    for slots in [1, 3] {
        for skip in [0, 1, 5] {
            let mut keys: Vec<u64> = vec![0; skip];
            for d in 0..256u64 {
                keys.extend((0..slots * k + 1).map(|_| d << 56 | rng.next() >> 8));
            }
            for i in (skip + 1..keys.len()).rev() {
                keys.swap(i, skip + rng.next() as usize % (i + 1 - skip));
            }
            let mut want = keys.clone();
            want.sort_unstable();
            for t in [1, 2, 3, 8] {
                let mut got = keys.clone();
                sort_mt_cfg(&mut got[skip..], t, cfg, true);
                assert!(got == want, "{} slots, {} keys skipped, {} threads", slots, skip, t);
            }
        }
    }
}

/// The gather with more threads than lots: arrays of 1 to 2 MiB on 8 and 16 threads of
/// the engine's own (not a pool's, which gives fewer), one top byte for all the keys but
/// 255: uniform under it, most of them one more byte equal and so on (parts that are not
/// sorted where they are gathered), or all equal; both memory modes, 50 times each. Sorted,
/// and the sort ends: a thread that waits for a vacant slot gets one.
#[test]
fn gargantua_gather_more_threads_than_lots() {
    let (sent, done) = std::sync::mpsc::channel();
    let work = std::thread::spawn(move || {
        let mut rng = Rng(433);
        for round in 0..50usize {
            let n = 140_000 + 2500 * round;
            // The top byte in 1 to 7 of the bytes from the top, 7 for three keys in four.
            let nested = |r: u64| {
                let low = 8 * (1 + ((r as u16).trailing_ones() / 2).min(6));
                (0x4040_4040_4040_4040u64 >> low << low) | (r >> 16) & ((1 << low) - 1)
            };
            let shapes: [(&str, &dyn Fn(u64) -> u64); 3] = [
                ("uniform", &|r| 0x40 << 56 | r >> 8),
                ("nested", &nested),
                ("equal", &|_| 0x40 << 56 | 99),
            ];
            for (shape, key) in shapes {
                let mut keys: Vec<u64> = (0..n).map(|_| key(rng.next())).collect();
                for top in (0..256u64).filter(|&top| top != 0x40) {
                    keys[rng.next() as usize % n] = top << 56 | 7;
                }
                let narrow: Vec<u32> =
                    keys.iter().map(|&k| (k >> 32) as u32 ^ k as u32 >> 8).collect();
                let narrow: Vec<u32> = narrow.iter().chain(&narrow).copied().collect();
                let (mut want, mut want_narrow) = (keys.clone(), narrow.clone());
                want.sort_unstable();
                want_narrow.sort_unstable();
                for low in [false, true] {
                    let cfg = Config { pool: false, ..Config::mt(low) };
                    for t in [8, 16] {
                        let (mut got, mut got_narrow) = (keys.clone(), narrow.clone());
                        sort_mt_cfg(&mut got, t, cfg, true);
                        sort_mt_cfg(&mut got_narrow, t, cfg, true);
                        let what = (shape, round, t, low);
                        assert!(got == want && got_narrow == want_narrow, "{:?}", what);
                    }
                }
            }
        }
        sent.send(()).unwrap();
    });
    // Ten minutes: far over the seconds these sorts take, a hang told apart from a slow run.
    let ended = done.recv_timeout(std::time::Duration::from_secs(600));
    if ended.is_err() && work.is_finished() {
        std::panic::resume_unwind(work.join().unwrap_err());
    }
    assert!(ended.is_ok(), "the sort did not end");
    work.join().unwrap();
}

/// Sorts `keys` on t threads with every pass's slots checked (one check
/// per digit sorted, no error), then the result.
fn audited<T: Key + Ord + std::fmt::Debug>(keys: &[T], t: usize, name: &str) {
    let digits = match name.as_bytes()[0] {
        b'u' if keys.len() > 1 => active_digits(&histograms(keys), keys.len()).len(),
        b'a' if keys.len() > 1 => T::BYTES,
        _ => 0,
    };
    audited_passes(keys, t, name, digits);
}

/// As `audited`, for a variant that makes `passes` passes.
fn audited_passes<T: Key + Ord + std::fmt::Debug>(keys: &[T], t: usize, name: &str, passes: usize) {
    // The array anywhere on its line: with and without a head.
    let at = t % 8;
    let mut buf = keys.repeat(2);
    buf.splice(..keys.len(), std::iter::repeat_n(T::default(), at));
    let got = &mut buf[at..];
    let (checks, errors) = sort_mt_audited(got, 16, 4, t, Config::parse(name).unwrap());
    assert!(errors.is_empty(), "t {} {}: {:?}", t, name, errors);
    assert_eq!(checks, passes, "t {} {}", t, name);
    let mut want = keys.to_vec();
    want.sort_unstable();
    assert!(got == &want[..], "t {} {}", t, name);
}

/// The gather mode's pass, whose lots take their batches as they go
/// (`Shared::taken`): no slot lost nor held twice, whatever share each lot
/// took; then its buckets gathered, or placed by a second pass on that digit
/// when one is too large.
#[test]
fn gargantua_mt_batches_taken() {
    let mut rng = Rng(83);
    for t in THREADS {
        for n in [2, 1000, 20_000, 70_001] {
            let keys: Vec<u32> = (0..n).map(|_| rng.next() as u32).collect();
            let large: Vec<u32> =
                keys.iter().map(|k| if k % 8 > 0 { k >> 8 } else { *k }).collect();
            audited_passes(&keys, t, "a24slmgbe", 1);
            audited_passes(&large, t, "a24slmgbe", if n < 1000 { 1 } else { 2 });
        }
    }
}

#[test]
fn gargantua_mt_slots_balanced_each_pass() {
    for t in THREADS {
        for n in [0, 5, 1000, 3001, 20_000] {
            for keys in shapes(n, 32, (n + t) as u64) {
                let keys: Vec<u32> = keys.iter().map(|&v| v as u32).collect();
                audited(&keys, t, "a24");
                audited(&keys, t, "u3");
            }
            for keys in shapes(n, 64, (n + t) as u64 + 1) {
                audited(&keys, t, "a234");
            }
        }
    }
}

// ---- the last pass's shared slices ----

/// The output slices of slots of k keys touched by two sub-buckets or more,
/// by brute force.
fn shared_brute(hists: &[Hist], first: usize, k: usize) -> Vec<usize> {
    let offs = matrix_offsets(hists, first);
    let n: usize = first + hists.iter().flatten().sum::<usize>();
    let mut owners: Vec<Vec<(usize, usize)>> = vec![Vec::new(); n.div_ceil(k)];
    for d in 0..BUCKETS {
        for (p, h) in hists.iter().enumerate() {
            for pos in offs[p][d]..offs[p][d] + h[d] {
                if !owners[pos / k].contains(&(d, p)) {
                    owners[pos / k].push((d, p));
                }
            }
        }
    }
    (0..owners.len()).filter(|&j| owners[j].len() > 1 || j == 0 && first > 0 && n > first).collect()
}

#[test]
fn gargantua_mt_offsets_and_shared_slices() {
    // Bucket 0: 3 keys of thread 0, 2 of thread 1; bucket 5: 6 of thread 1.
    let (mut h0, mut h1): (Hist, Hist) = ([0; BUCKETS], [0; BUCKETS]);
    (h0[0], h1[0], h1[5]) = (3, 2, 6);
    let offs = matrix_offsets(&[h0, h1], 0);
    assert_eq!(matrix_offsets(&[h0, h1], 3)[1][5], 8);
    assert_eq!((offs[0][0], offs[1][0], offs[0][5], offs[1][5], offs[0][6]), (0, 3, 5, 5, 11));
    // Ranges [0, 3), [3, 5), [5, 11) in slots of 4: slices 0 and 1 shared.
    assert_eq!(shared_slices(&[h0, h1], 0, 2), vec![0, 1]);
    let mut rng = Rng(47);
    for _ in 0..300 {
        let t = 1 + (rng.next() % 4) as usize;
        let mut hists = vec![[0usize; BUCKETS]; t];
        for h in hists.iter_mut() {
            for _ in 0..rng.next() % 12 {
                h[(rng.next() % 8) as usize * 31] += (rng.next() % 11) as usize;
            }
        }
        for k_log in [0, 1, 2, 3] {
            let first = (rng.next() % (1 << k_log)) as usize;
            let want = shared_brute(&hists, first, 1 << k_log);
            assert_eq!(shared_slices(&hists, first, k_log), want);
        }
    }
}

// ---- parallel un-scramble ----

#[test]
fn gargantua_unscramble_mt_paths() {
    let chain = Path { dst: vec![1, 0], end: Some(5) };
    assert_eq!(paths(&[5, 0, 2, 3]), (vec![chain], vec![]));
    let cycles = vec![Path { dst: vec![0, 1, 2], end: None }, Path { dst: vec![3, 4], end: None }];
    assert_eq!(paths(&[1, 2, 0, 4, 3]), (vec![], cycles));
}

#[test]
fn gargantua_unscramble_mt_plan() {
    // A cycle of 10 on 3 threads: three segments, each saving its first
    // slot; each one's last copy reads the next one's temporary.
    let cycle = Path { dst: (0..10).collect(), end: None };
    let mut temps = vec![100, 101, 102, 103];
    let p = plan(std::slice::from_ref(&cycle), 3, &mut temps);
    let seg = |a: u32, b: u32, save, last| Segment { dst: (a..b).collect(), save, last };
    assert_eq!(p[0], vec![seg(0, 4, Some(101), Some(102))]);
    assert_eq!(p[1], vec![seg(4, 8, Some(102), Some(103))]);
    assert_eq!(p[2], vec![seg(8, 10, Some(103), Some(101))]);
    assert_eq!(temps, vec![100]);
    // No temporary: the cycle whole, through thread 0's private one.
    let p = plan(&[cycle], 3, &mut Vec::new());
    assert_eq!((p[0].clone(), p[1].len(), p[2].len()), (vec![seg(0, 10, None, None)], 0, 0));
    // A chain of 7 to auxiliary slot 50 on 2 threads: one cut, one temporary.
    let chain = Path { dst: (0..7).collect(), end: Some(50) };
    let p = plan(&[chain], 2, &mut vec![9]);
    assert_eq!(p[0], vec![seg(0, 4, None, Some(9))]);
    assert_eq!(p[1], vec![seg(4, 7, Some(9), Some(50))]);
}

/// The parallel un-scramble on t threads, as `unscramble_case` takes it.
fn un_mt(t: usize) -> impl Fn(&mut Slots<'_, u32>, &mut [u32]) {
    move |s, src| with(t, |c| unscramble_mt(s, src, c))
}

#[test]
fn gargantua_unscramble_mt_crafted() {
    for t in [1, 2, 3, 5] {
        // One long cycle, one long chain, both cut.
        let cycle: Vec<u32> = (0..30).map(|j| (j + 1) % 30).collect();
        unscramble_case(120, 8, &cycle, un_mt(t));
        let chain: Vec<u32> = (1..=30).collect();
        unscramble_case(120, 8, &chain, un_mt(t));
        // Cycles, chains, the tail in an array slot; a single auxiliary slot.
        unscramble_case(18, 3, &[6, 2, 1, 5, 0], un_mt(t));
        unscramble_case(20, 1, &[1, 2, 0, 4, 3], un_mt(t));
        unscramble_case(3, 2, &[1], un_mt(t));
    }
}

#[test]
fn gargantua_unscramble_mt_random_maps() {
    let mut rng = Rng(53);
    for _ in 0..300 {
        let full = (rng.next() % 40) as usize;
        let tail = (rng.next() % 4) as usize;
        let head = (rng.next() % 4) as usize;
        let ends = (tail > 0) as usize + (head > 0) as usize;
        let aux = 1 + (rng.next() % 8) as usize + ends;
        let n = head + 4 * full + tail;
        let outs = full + ends;
        let mut ids: Vec<u32> = (0..(full + aux) as u32).collect();
        for i in (1..ids.len()).rev() {
            ids.swap(i, (rng.next() % (i as u64 + 1)) as usize);
        }
        if n == 0 {
            continue;
        }
        unscramble_head(head, n, aux, &ids[..outs], |s, src| unscramble(s, src));
        for t in [1, 2, 3, 5, 8] {
            unscramble_head(head, n, aux, &ids[..outs], un_mt(t));
        }
    }
}

// ---- end to end ----

/// Sorts a copy of `keys` on t threads, slots of k, buffers of w, every
/// variant of `MT_VARIANTS`, both un-scrambles; checks against
/// `sort_unstable`.
fn check_mt<T: Key + Ord + std::fmt::Debug>(keys: &[T], k: usize, w: usize, t: usize) {
    let mut want = keys.to_vec();
    want.sort_unstable();
    for name in MT_VARIANTS {
        for par_un in [false, true] {
            let mut got = keys.to_vec();
            sort_mt_with(&mut got, k, w, t, Config::parse(name).unwrap(), par_un);
            assert!(got == want, "n {} k {} w {} t {} {} {}", keys.len(), k, w, t, name, par_un);
        }
    }
}

/// Every shape at every size of `sizes` on every thread count, u32 and u64.
fn check_mt_all(sizes: &[usize], k: usize, w: usize, k64: usize, w64: usize) {
    for t in THREADS {
        for &n in sizes {
            for keys in shapes(n, 32, (n + t) as u64) {
                check_mt(&keys.iter().map(|&v| v as u32).collect::<Vec<_>>(), k, w, t);
            }
            for keys in shapes(n, 64, (n + t) as u64 + 1) {
                check_mt(&keys, k64, w64, t);
            }
        }
    }
}

#[test]
fn gargantua_mt_e2e_tiny_slots() {
    let (k, w) = (16, 4);
    let sizes = [0, 1, 2, 3, k - 1, k, k + 1, 5 * k + 3, 300 * k + 7, 2000, 4099];
    check_mt_all(&sizes, k, w, k, w);
    check_mt_all(&[0, 1, 9, 77, 1000], 8, 2, 8, 2);
}

#[test]
fn gargantua_mt_e2e_defaults() {
    let (k, w) = (slot_keys::<u32>(), wc_keys::<u32>());
    let (k64, w64) = (slot_keys::<u64>(), wc_keys::<u64>());
    check_mt_all(&[k - 1, 7 * k + 5, 300_000, 1_500_000], k, w, k64, w64);
}

/// The threads by default: one per core, no more than the caller's pool when it is
/// the one they come from; the sort inside such a pool.
#[test]
fn gargantua_default_threads() {
    use super::crew::default_threads;
    let cores = crate::cache::core_threads();
    let mut rng = Rng(61);
    let mut keys: Vec<u64> = (0..200_000).map(|_| rng.next()).collect();
    for threads in [1, 2, cores + 3] {
        let pool = rayon::ThreadPoolBuilder::new().num_threads(threads).build().unwrap();
        let cfg = Config::parse("a24slmgbonewAR").unwrap();
        pool.install(|| {
            assert_eq!(
                (default_threads(true), default_threads(false)),
                (cores.min(threads), cores)
            );
            keys.rotate_left(7);
            sort_mt_cfg(&mut keys, 0, cfg, true);
        });
        assert!(keys.is_sorted());
    }
}

#[test]
fn gargantua_mt_entry() {
    let mut rng = Rng(59);
    let keys: Vec<u64> = (0..200_000).map(|_| rng.next()).collect();
    let mut want = keys.clone();
    want.sort_unstable();
    for par_un in [false, true] {
        let mut got = keys.clone();
        sort_mt_cfg(&mut got, 0, Config::parse("a24").unwrap(), par_un);
        assert_eq!(got, want);
    }
}

/// `slot_keys_mt`: the plain slots without `t`; with it, at most the share of
/// a bucket and a thread, a power of two between the buffer and the slot.
#[test]
fn gargantua_fitted_slots() {
    use super::{slot_keys_mt, wc_keys_cfg};
    let cfg = |name| Config::parse(name).unwrap();
    let k = slot_keys::<u32>();
    assert_eq!(slot_keys_mt::<u32>(cfg("a24slmgbo"), 1000, 32), k);
    // The least slot: a buffer, or a page when the buckets are gathered.
    let w = wc_keys_cfg::<u32>(cfg("a24slot"));
    for (whole, quarter, w) in [("a24slot", "a24slow", w), ("a24slmgbot", "a24slmgbow", 1024)] {
        for (n, t, want) in [
            (0, 1, w),
            (1, 32, w),
            (256 * 32 * w, 32, w),
            (256 * 32 * 2 * w - 1, 32, w),
            (256 * 32 * 2 * w, 32, 2 * w),
            (256 * 8 * k - 1, 8, k / 2),
            (256 * 8 * k, 8, k),
            (usize::MAX / 8, 8, k),
        ] {
            assert_eq!(slot_keys_mt::<u32>(cfg(whole), n, t), want, "{} n {} t {}", whole, n, t);
            assert_eq!(slot_keys_mt::<u32>(cfg(quarter), 4 * n, t), want, "{} n {}", quarter, n);
        }
    }
    assert_eq!(slot_keys_mt::<u64>(cfg("a24slmgbow"), 1, 1), 512);
}

/// `lots`: the threads without `t` / `w`; with them, a page of keys per
/// bucket and lot at least, one lot at least, the threads at most.
#[test]
fn gargantua_lots() {
    use super::lots;
    let (plain, fitted) = (Config::parse("a24sl").unwrap(), Config::parse("a24slw").unwrap());
    let mib = 1 << 18; // u32 keys: 256 buckets of a 4 KiB page
    for (n, t, want) in [
        (0, 8, 1),
        (mib - 1, 8, 1),
        (mib, 8, 1),
        (3 * mib - 1, 8, 2),
        (3 * mib, 8, 3),
        (8 * mib, 8, 8),
        (100 * mib, 8, 8),
        (100 * mib, 1, 1),
    ] {
        assert_eq!(lots::<u32>(fitted, n, t), want, "n {} t {}", n, t);
        assert_eq!(lots::<u32>(plain, n, t), t);
        assert_eq!(lots::<u64>(fitted, n / 2, t), want, "u64 n {} t {}", n, t);
    }
}

/// The fitted slots sort: every clamp of the slot's size, 1 to 8 threads.
#[test]
fn gargantua_fitted_sorts() {
    let mut rng = Rng(67);
    for v in
        ["a24slt", "a24slmgbet", "a24slmgbonet", "a24slrt", "a24slow", "a24slmgbonew", "a24slrw"]
    {
        let cfg = Config::parse(v).unwrap();
        for (n, t) in [(2, 2), (3000, 4), (100_000, 8), (300_000, 3), (600_000, 1), (600_000, 8)] {
            let keys: Vec<u32> = (0..n).map(|_| rng.next() as u32).collect();
            let (mut got, mut want) = (keys.clone(), keys);
            want.sort_unstable();
            sort_mt_cfg(&mut got, t, cfg, true);
            assert!(got == want, "{} n {} t {}", v, n, t);
        }
    }
}

// ---- Miri ----

#[test]
fn miri_gargantua_mt() {
    let mut rng = Rng(61);
    let keys: Vec<u32> = (0..90).map(|_| rng.next() as u32).collect();
    for t in [2, 3] {
        let mut want = keys.clone();
        want.sort_unstable();
        let mut got = keys.clone();
        sort_mt_with(&mut got, 8, 2, t, Config::parse("a24").unwrap(), true);
        assert_eq!(got, want);
    }
    unscramble_case(18, 3, &[6, 2, 1, 5, 0], un_mt(2));
}

// ---- un-scramble merged with the bucket sorts (gather.rs) ----

/// Ranges of random keys, each range above the one before, written into
/// random slots (the tail's slice anywhere), come home sorted: few and many
/// ranges, empty ones, ranges sharing a slice, a head and a tail or not, 1
/// to 6 threads, one auxiliary slot more than the ranges, the head and the
/// tail.
#[test]
fn gargantua_gather_random_maps() { check_gather(300, &[1, 2, 3, 6], |k| k, |k| k.sort_unstable()) }

/// The same under Miri: the locks, the slices moved, the homes written.
#[test]
fn miri_gargantua_gather() { check_gather(6, &[1, 3], |k| k, |k| k.sort_unstable()) }

/// The same with keys that are not plain integers (two words): each thread makes
/// its own buffer, or takes its part of the one made for large pages.
#[test]
fn gargantua_gather_buffers() {
    use super::words::Words;
    let wide = |k: u32| Words([0, k as u64]);
    check_gather(120, &[1, 2, 3, 6], wide, |k| k.sort_unstable_by_key(|w| w.0));
    check_gather(60, &[2, 5], |k| k as u128, |k| k.sort_unstable());
}

fn check_gather<T: Key + std::fmt::Debug>(
    rounds: usize,
    threads: &[usize],
    key: fn(u32) -> T,
    order: fn(&mut [T]),
) {
    use super::gather::{sort_home, Below, Source};
    let mut rng = Rng(61);
    for round in 0..rounds {
        let n = 1 + (rng.next() % 200) as usize;
        let ranges = 1 + (rng.next() % 12) as usize;
        let mut ends: Vec<usize> =
            (1..ranges).map(|_| (rng.next() % (n as u64 + 1)) as usize).collect();
        ends.push(n);
        ends.sort_unstable();
        let mut placed: Vec<T> = Vec::new();
        for (d, &e) in ends.iter().enumerate() {
            while placed.len() < e {
                placed.push(key((d as u32) << 16 | (rng.next() as u32 & 0xFFFF)));
            }
        }
        let mut want = placed.clone();
        order(&mut want);
        let aux = ranges + 3;
        let head = (rng.next() as usize % 4).min(n);
        for &t in threads {
            let mut keys = vec![key(u32::MAX); n];
            {
                let mut slots = Slots::new(&mut keys, head, 2, aux);
                let mut ids: Vec<u32> = (0..slots.total() as u32).collect();
                for i in (1..ids.len()).rev() {
                    ids.swap(i, (rng.next() % (i as u64 + 1)) as usize);
                }
                let src = &ids[..slots.out_slots()];
                let mut left = placed.as_slice();
                for (j, &s) in src.iter().enumerate() {
                    let r = slots.space().slice(j);
                    let (slice, rest) = left.split_at(r.len());
                    slots.write(s, r.start, slice);
                    left = rest;
                }
                let below =
                    Below { bit: 16, split: round % 2 > 0, huge: round % 3 > 0, known: false };
                let source = Source::placed(&slots.space(), src, &ends);
                with(t, |c| sort_home(slots.space(), source, &[], c, below, order));
            }
            assert_eq!(keys, want, "round {} n {} ends {:?} t {}", round, n, ends, t);
        }
    }
}

/// The buckets of a split pass's chains (random sizes, some empty, 1 to 4
/// rows, slots anywhere, the last one of each chain partial) come home
/// sorted; a head and a tail or not.
#[test]
fn gargantua_gather_chained() {
    use super::gather::{sort_home, Below, Source};
    let mut rng = Rng(79);
    for round in 0..300 {
        let rows = 1 + round % 4;
        let used = 1 + (rng.next() % 40) as u32;
        let mut buckets: Vec<Vec<Vec<u32>>> = (0..rows)
            .map(|_| {
                (0..BUCKETS as u32)
                    .map(|d| {
                        let len =
                            if d % 7 < used % 8 && d < 8 * used { rng.next() % 11 } else { 0 };
                        (0..len).map(|_| d << 24 | (rng.next() as u32 & 0xFF_FFFF)).collect()
                    })
                    .collect()
            })
            .collect();
        buckets[0][0].push(5);
        let mut want: Vec<u32> = buckets.iter().flatten().flatten().copied().collect();
        // In every other round, a value of some buckets' own counted, not in the slots.
        let counted: Vec<usize> =
            (0..BUCKETS).map(|_| (rng.next() % 9 * (round as u64 % 2)) as usize / 4 * 5).collect();
        let value = |d: usize| (d as u32) << 24 | 0x80_0000;
        for (d, &times) in counted.iter().enumerate() {
            want.extend(std::iter::repeat_n(value(d), times));
        }
        want.sort_unstable();
        let n = want.len();
        let head = (rng.next() as usize % 4).min(n);
        for t in [1, 3] {
            let mut keys = vec![u32::MAX; n];
            let mut end = 0;
            let places: Vec<_> = (0..BUCKETS)
                .map(|d| {
                    let moved = buckets.iter().map(|row| row[d].len()).sum::<usize>();
                    let home = end;
                    end += moved + counted[d];
                    Bucket::new(home, moved, value(d), counted[d])
                })
                .collect();
            {
                let mut slots = Slots::new(&mut keys, head, 2, n + BUCKETS + 8);
                let mut ids: Vec<u32> = (0..slots.total() as u32).collect();
                for i in (1..ids.len()).rev() {
                    ids.swap(i, (rng.next() % (i as u64 + 1)) as usize);
                }
                let mut chains: Vec<(Vec<Vec<u32>>, Vec<usize>)> = Vec::new();
                for row in &buckets {
                    let mut lists = Vec::new();
                    for keys in row {
                        let chain: Vec<u32> = keys
                            .chunks(4)
                            .map(|c| {
                                let s = ids.pop().unwrap();
                                slots.write(s, 0, c);
                                s
                            })
                            .collect();
                        lists.push(chain);
                    }
                    chains.push((lists, row.iter().map(Vec::len).collect()));
                }
                let rows: Vec<_> =
                    chains.iter().map(|(c, n)| (c.as_slice(), n.as_slice())).collect();
                let top = super::top::Digit { shift: 24, first: 0 };
                let source = Source::chained(&slots.space(), &rows, &places, top, usize::MAX, None);
                let below = Below { bit: 24, split: false, huge: false, known: false };
                with(t, |c| {
                    sort_home(slots.space(), source, &places, c, below, |k| k.sort_unstable())
                });
            }
            with(t, |c| super::apart::fill(&mut keys, &places, usize::MAX, c));
            assert_eq!(keys, want, "round {} n {} t {}", round, n, t);
        }
    }
}

/// `Source::chained_again` and `Homes::split_home`: the buckets over `most` keys that
/// `again` accepts come home sorted, split again on their way (keys spread on 24 bits,
/// on 8, in two far clusters, all equal; up to a few thousand keys in slots of 4), their
/// sub-buckets over the caches (forced small) given to `alone` with the bit from which
/// their keys are equal; the other large buckets come home as they are; the small ones
/// sorted as ever; counted keys get their gap after; a head or not, 1 and 3 threads.
#[test]
fn gargantua_gather_split_home() {
    use super::gather::{sort_home_again, Below, Source};
    use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};
    let mut rng = Rng(83);
    for round in 0..60 {
        let rows = 1 + round % 3;
        let most = 16 + round % 5;
        // A small cache every third round: sub-buckets of more than 512 keys go to `alone`
        // (on the calling thread: the other threads see the machine's).
        let _l2 = (round % 3 == 0).then(|| crate::testing::ForcedCache::new(1 << 10));
        let low = |d: u32, r: u64| match d % 5 {
            0 => r as u32 & 0xFF_FFFF,
            1 => 0x12_3400 | (r as u32 & 0xFF),
            2 => {
                if r.is_multiple_of(2) {
                    7 + (r >> 8) as u32 % 3
                } else {
                    0xFF_0000 | ((r >> 8) as u32 % 900)
                }
            },
            3 => 0x55_5555,
            _ => r as u32 & 0xFFFF,
        };
        let mut buckets: Vec<Vec<Vec<u32>>> = (0..rows)
            .map(|_| {
                (0..BUCKETS as u32)
                    .map(|d| {
                        let len = match d % 16 {
                            // The bucket of two clusters: one of them over 512 keys.
                            0 if d == 32 => 3000 + rng.next() % 1000,
                            0 if d < 96 => 200 + rng.next() % 3000,
                            1 => rng.next() % 12,
                            2 if d < 40 => 20 + rng.next() % 60,
                            _ => 0,
                        };
                        (0..len).map(|_| d << 24 | low(d, rng.next())).collect()
                    })
                    .collect()
            })
            .collect();
        buckets[0][0].push(5);
        let mut want: Vec<u32> = buckets.iter().flatten().flatten().copied().collect();
        let counted: Vec<usize> =
            (0..BUCKETS).map(|d| if round % 2 == 1 && d % 32 == 0 { 5 } else { 0 }).collect();
        let value = |d: usize| (d as u32) << 24 | 0x80_0000;
        for (d, &times) in counted.iter().enumerate() {
            want.extend(std::iter::repeat_n(value(d), times));
        }
        want.sort_unstable();
        let n = want.len();
        let head = (rng.next() as usize % 4).min(n);
        for t in [1, 3] {
            let mut keys = vec![u32::MAX; n];
            let mut end = 0;
            let places: Vec<_> = (0..BUCKETS)
                .map(|d| {
                    let moved = buckets.iter().map(|row| row[d].len()).sum::<usize>();
                    let home = end;
                    end += moved + counted[d];
                    Bucket::new(home, moved, value(d), counted[d])
                })
                .collect();
            // Every other large bucket in the rounds of 3 rows, all of them else.
            let again = |len: usize| rows < 3 || len.is_multiple_of(2);
            let (given, split) = (AtomicUsize::new(0), AtomicUsize::new(0));
            {
                let mut slots = Slots::new(&mut keys, head, 2, n + (t + 1) * BUCKETS + 8);
                let mut ids: Vec<u32> = (0..slots.total() as u32).collect();
                for i in (1..ids.len()).rev() {
                    ids.swap(i, (rng.next() % (i as u64 + 1)) as usize);
                }
                let mut chains: Vec<(Vec<Vec<u32>>, Vec<usize>)> = Vec::new();
                for row in &buckets {
                    let mut lists = Vec::new();
                    for keys in row {
                        let chain: Vec<u32> = keys
                            .chunks(4)
                            .map(|c| {
                                let s = ids.pop().unwrap();
                                slots.write(s, 0, c);
                                s
                            })
                            .collect();
                        lists.push(chain);
                    }
                    chains.push((lists, row.iter().map(Vec::len).collect()));
                }
                let rows: Vec<_> =
                    chains.iter().map(|(c, n)| (c.as_slice(), n.as_slice())).collect();
                let top = super::top::Digit { shift: 24, first: 0 };
                let sp = slots.space();
                let source = Source::chained_again(&sp, &rows, &places, top, most, None, &again);
                let below =
                    Below { bit: 24, split: round % 2 > 0, huge: false, known: round % 4 > 1 };
                let work = |k: &mut [u32]| {
                    split.fetch_add(1, Relaxed);
                    k.sort_unstable()
                };
                let alone = |k: &mut [u32], bit: u32| {
                    assert!(size_of_val(k) > super::gather::whole_bytes(), "in the caches");
                    assert!(bit < 24 && k.iter().all(|x| x >> bit == k[0] >> bit), "bit {}", bit);
                    given.fetch_add(1, Relaxed);
                    k.sort_unstable()
                };
                with(t, |c| sort_home_again(sp, source, &places, c, below, &work, &alone));
            }
            // The large buckets left as they came: all their keys, to be sorted.
            for b in places.iter().filter(|b| b.moved > most && !again(b.moved)) {
                keys[b.home..b.home + b.moved].sort_unstable();
            }
            with(t, |c| super::apart::fill(&mut keys, &places, most, c));
            assert_eq!(keys, want, "round {} n {} t {}", round, n, t);
            assert!(split.load(Relaxed) > 0, "round {}: no sort in the caches", round);
            // The forced cache is the calling thread's, which works alone when t is 1.
            if round % 3 == 0 && t == 1 {
                assert!(given.load(Relaxed) > 0, "round {}: nothing over the caches", round);
            }
        }
    }
}

/// `Homes::equal_from`: a gathered bucket whose keys share 8 bits under its digit is split
/// on the bits that tell them apart (two groups of about half of it, not one of all its
/// keys); one whose sample shares them, a late key not, is read whole and split
/// on its digit's bits as ever; even keys are not read twice; everything comes home sorted.
#[test]
fn gargantua_gather_own_bit() {
    use super::gather::{sort_home, Below, Source};
    use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};
    // Parts over 2 KiB are split (the calling thread's cache), in groups of 64 KiB.
    let _l2 = crate::testing::ForcedCache::new(1 << 10);
    let mut rng = Rng(89);
    let n = 20_000;
    // Bucket 0: even on 24 bits; 1: 8 bits shared; 2: the sample shares them, the last key
    // (of a slice that is not looked at) does not; 3: all equal.
    let low = |d: u32, i: usize, r: u64| match d {
        0 => r as u32 & 0xFF_FFFF,
        1 => 0xAB_0000 | (r as u32 & 0xFFFF),
        2 if i == n - 1 => 0x12_3456,
        2 => 0xAB_0000 | (r as u32 & 0xFFFF),
        _ => 0x77_7777,
    };
    let buckets: Vec<Vec<u32>> =
        (0..4u32).map(|d| (0..n).map(|i| d << 24 | low(d, i, rng.next())).collect()).collect();
    let mut want: Vec<u32> = buckets.iter().flatten().copied().collect();
    want.sort_unstable();
    let mut keys = vec![u32::MAX; want.len()];
    let largest: Vec<AtomicUsize> = (0..4).map(|_| AtomicUsize::new(0)).collect();
    {
        let mut slots = Slots::new(&mut keys, 0, 2, want.len() + BUCKETS + 8);
        let mut ids: Vec<u32> = (0..slots.total() as u32).rev().collect();
        let mut lists = vec![Vec::new(); BUCKETS];
        let mut counts = vec![0; BUCKETS];
        let mut places = Vec::new();
        let mut end = 0;
        for d in 0..BUCKETS {
            let of = buckets.get(d).map_or(&[][..], |b| b.as_slice());
            lists[d] = of
                .chunks(4)
                .map(|c| {
                    let s = ids.pop().unwrap();
                    slots.write(s, 0, c);
                    s
                })
                .collect();
            counts[d] = of.len();
            places.push(Bucket::new(end, of.len(), 0, 0));
            end += of.len();
        }
        let rows = [(lists.as_slice(), counts.as_slice())];
        let top = super::top::Digit { shift: 24, first: 0 };
        let source = Source::chained(&slots.space(), &rows, &places, top, usize::MAX, None);
        let below = Below { bit: 24, split: true, huge: false, known: false };
        with(1, |c| {
            sort_home(slots.space(), source, &places, c, below, |k: &mut [u32]| {
                largest[(k[0] >> 24) as usize].fetch_max(k.len(), Relaxed);
                k.sort_unstable()
            })
        });
    }
    assert_eq!(keys, want);
    let largest: Vec<usize> = largest.iter().map(|l| l.load(Relaxed)).collect();
    // 80 KiB of keys: two groups. Even keys and the bucket of the late key: on bit 23.
    assert!(largest[0] < 6 * n / 10 && largest[0] > 4 * n / 10, "even: {}", largest[0]);
    assert!(largest[1] < 6 * n / 10 && largest[1] > 4 * n / 10, "shared bits: {}", largest[1]);
    assert_eq!(largest[2], n - 1, "the late key's bucket: split on its digit's bit");
    assert_eq!(largest[3], 0, "equal keys are not sorted");
}

/// `gather::fits`: even buckets do, one bucket past four even shares does
/// not, small arrays do up to a slot.
#[test]
fn gargantua_gather_fits() {
    use super::gather::fits;
    let even: Vec<usize> = (1..=256).map(|d| 100 * d).collect();
    assert!(fits(&even, 64));
    let skewed = |big: usize| vec![big, 25_600];
    assert!(!fits(&skewed(0), 64) && !fits(&skewed(401), 64) && !fits(&[25_199, 25_600], 64));
    let mut four = even.clone();
    four.iter_mut().skip(1).take(3).for_each(|e| *e = 100);
    assert!(fits(&four, 64), "four even shares: 100 to 500");
    four[4] = 100;
    assert!(!fits(&four, 64), "five even shares: 100 to 600");
    assert!(fits(&[64], 64) && !fits(&[65], 64) && fits(&[], 64));
}

/// A stock of vacant slots alone: every slot once, the array's first,
/// whatever the batch; an empty list; the slots put come back.
#[test]
fn gargantua_vacant_stock() {
    use super::vacant::{Vacant, CLASSES};
    for (array, total, threads) in [(0, 0, 1), (5, 5, 2), (0, 7, 1), (3, 10, 4), (400, 1000, 3)] {
        // The class of slot s: s modulo their number. For a slice read in class 2: classes 3 and
        // up, the auxiliary slots in use, classes 2 to 0, the new auxiliary slots.
        let class = (0..array).map(|s| (s as usize % CLASSES) as u8).collect();
        let all = Vacant::new((0..total).rev(), array as usize, class, threads);
        let mut stock = all.stock();
        let mut out: Vec<u32> = std::iter::from_fn(|| stock.take(2)).collect();
        let rank = |s: u32, aux: usize| match s as usize % CLASSES {
            _ if s >= array => aux,
            c if c > 2 => c,
            c => 2 * CLASSES - c,
        };
        assert!(out.iter().map(|&s| rank(s, 3 * CLASSES)).is_sorted());
        out.iter().for_each(|&s| stock.put(s));
        out = std::iter::from_fn(|| stock.take(2)).collect();
        assert!(out.iter().map(|&s| rank(s, CLASSES)).is_sorted());
        for &s in &out {
            stock.put(s);
        }
        drop(stock);
        let mut stock = all.stock();
        let mut again: Vec<u32> = std::iter::from_fn(|| stock.take(0)).collect();
        out.sort_unstable();
        again.sort_unstable();
        assert!(out == again && out == (0..total).collect::<Vec<_>>(), "{} of {}", array, total);
    }
}

/// A thread's stock keeps less than two batches of a kind (here a batch of
/// 1000 / (4 x 10 x 5) = 5): the rest is there for the others, and all
/// of it once the stock is dropped, by a panic too.
#[test]
fn gargantua_vacant_shared() {
    use super::vacant::Vacant;
    let all = Vacant::new(0..1000, 1000, vec![0; 1000], 5);
    let mut mine = all.stock();
    let taken: Vec<u32> = std::iter::from_fn(|| mine.take(0)).collect();
    taken.iter().for_each(|&s| mine.put(s));
    let mut other = all.stock();
    let left = std::iter::from_fn(|| other.take(0)).count();
    assert!(left > 1000 - 10 && left < 1000, "{} for the others", left);
    let panic = std::panic::AssertUnwindSafe(|| {
        let _mine = mine;
        panic!("a sort's panic");
    });
    assert!(std::panic::catch_unwind(panic).is_err());
    assert_eq!(left + std::iter::from_fn(|| other.take(0)).count(), 1000);
}

/// Without classes: the array's slots first, the last one left before the others, then the
/// auxiliary ones in use, then the new ones.
#[test]
fn gargantua_vacant_last_left() {
    use super::vacant::Vacant;
    let all = Vacant::new(0..30, 10, Vec::new(), 1);
    let mut stock = all.stock();
    let mut out: Vec<u32> = std::iter::from_fn(|| stock.take(5)).collect();
    assert!(out[..10].iter().all(|&s| s < 10) && out[10..].iter().all(|&s| s >= 10));
    assert_eq!(out.len(), 30);
    [25, 3, 12, 7].iter().for_each(|&s| stock.put(s));
    out = std::iter::from_fn(|| stock.take(5)).collect();
    assert_eq!(out, [7, 3, 12, 25]);
}

/// Whole sorts of arrays large for a small cache, whose evicted slices go by classes: even keys,
/// keys gathered on some values, nested ones (parts split again), few values; doubles.
#[test]
fn gargantua_gather_by_class() {
    let _cache = crate::testing::ForcedCache::new(64 << 10);
    let mut rng = Rng(665);
    let n = 400_003;
    assert!(super::vacant::by_class(n * size_of::<u64>()));
    let mut make = |f: &dyn Fn(u64) -> u64| -> Vec<u64> { (0..n).map(|_| f(rng.next())).collect() };
    let shapes = [
        make(&|r| r),
        make(&|r| r >> (r % 40)),
        make(&|r| if r % 5 > 0 { (0x55 << 56) | (r >> 9) } else { r }),
        make(&|r| (r % 300) << 50),
    ];
    for (i, keys) in shapes.iter().enumerate() {
        let mut want = keys.clone();
        want.sort_unstable();
        for t in [2, 5, 16] {
            for low in [false, true] {
                let mut got = keys.clone();
                sort_mt_cfg(&mut got, t, Config::mt(low), true);
                assert!(got == want, "shape {}, {} threads, low {}", i, t, low);
            }
            let floats = |keys: &[u64]| -> Vec<super::float::F64> {
                keys.iter().map(|&k| super::float::F64(k)).collect()
            };
            let (mut got, mut want) = (floats(keys), floats(keys));
            sort_mt_cfg(&mut got, t, Config::mt(false), true);
            want.sort_unstable();
            assert!(got == want, "doubles, shape {}, {} threads", i, t);
        }
    }
}

/// `vacant::by_class`: from 16 times the largest cache on.
#[test]
fn gargantua_vacant_by_class() {
    use super::vacant::by_class;
    let large = 16 * crate::cache::largest_bytes();
    assert!(by_class(large) && by_class(2 * large) && !by_class(large - 1) && !by_class(0));
}

/// `Source::classes`: sixteen buckets of 5 slots of 16 keys (the last one ends in no full slot),
/// taken the last first, two a class; a slot shared by two of them is claimed by the first
/// taken; with keys before the first slot, and without.
#[test]
fn gargantua_vacant_classes() {
    use super::gather::Source;
    for head in [0, 3] {
        let mut keys: Vec<u64> = (0..16 * 80 - 3).collect();
        let slots = Slots::new(&mut keys, head, 4, 4);
        let (sp, heads) = (slots.space(), slots.space().heads());
        let ends: Vec<usize> = (1..=16).map(|i| (80 * i + i % 3).min(sp.len())).collect();
        // Any slots: the classes are those of the slices, whatever slots they lie in.
        let source = Source::placed(&sp, &vec![0; sp.out_slots()], &ends);
        let taken: Vec<usize> = source.taken().iter().map(|&(home, ..)| home).collect();
        let (read, claimed) = source.classes(&sp, &[]);
        assert_eq!((read.len(), claimed.len()), (sp.out_slots(), sp.full()));
        let end = |home: usize| ends.iter().map(|&e| e + sp.first()).find(|&e| e > home).unwrap();
        for (s, &class) in claimed.iter().enumerate() {
            let at = 16 * (s + heads);
            let of = |&home: &usize| home < at + 16 && end(home) > at;
            let (first, last) = (taken.iter().position(of), taken.iter().rposition(of));
            assert_eq!(class as usize, first.unwrap() / 2, "slot {}, head {}", s, head);
            // Slice s of the output ends in full slot s, but for the head's.
            assert_eq!(read[s + heads] as usize, last.unwrap() / 2, "slice {}, head {}", s, head);
        }
    }
}

/// Threads taking and putting at once: no slot lost, none held twice.
#[test]
fn gargantua_vacant_threads() { check_vacant_threads(20_000) }

#[test]
fn miri_gargantua_vacant() { check_vacant_threads(60) }

fn check_vacant_threads(turns: usize) {
    check_vacant_threads_of(turns, Vec::new());
    check_vacant_threads_of(turns, (0..20).map(|s| s % 8).collect());
}

fn check_vacant_threads_of(turns: usize, class: Vec<u8>) {
    use super::vacant::Vacant;
    use std::sync::atomic::{AtomicBool, Ordering::*};
    let all = Vacant::new(0..64, 20, class, 4);
    let held: Vec<_> = (0..64).map(|_| AtomicBool::new(false)).collect();
    std::thread::scope(|scope| {
        for me in 0..4 {
            let (all, held) = (&all, &held);
            scope.spawn(move || {
                let (mut stock, mut mine) = (all.stock(), Vec::new());
                for i in 0..turns {
                    if (i / 7 + me) % 2 == 0 {
                        let Some(s) = stock.take(i % 8) else { continue };
                        assert!(!held[s as usize].swap(true, AcqRel), "slot {} twice", s);
                        mine.push(s);
                    } else if let Some(s) = mine.pop() {
                        held[s as usize].store(false, Release);
                        stock.put(s);
                    }
                }
                for s in mine {
                    held[s as usize].store(false, Release);
                    stock.put(s);
                }
            });
        }
    });
    let mut stock = all.stock();
    let mut left: Vec<u32> = std::iter::from_fn(|| stock.take(7)).collect();
    left.sort_unstable();
    assert_eq!(left, (0..64).collect::<Vec<_>>());
}

/// Buckets sorted straight from their slots (`Homes::gather_known`): sizes
/// around the least the two passes take, bits that vary everywhere, only
/// below the passes' digits or nowhere (then a third pass or the digits placed
/// again); the given sort called for the smallest ones alone; u32 and u64, one
/// thread and several.
#[test]
fn gargantua_gather_known() {
    use super::gather::{sort_home, Below, Source};
    use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};
    fn case<T: Key + std::fmt::Debug>(from: impl Fn(u64, u64) -> T, bit: u32) {
        let mut rng = Rng(79);
        let small = T::small_max();
        for (n, low, passes) in [
            (small, !0, false),
            (small + 1, !0, true),
            (5000, !0, true),
            (70_000, !0, true),
            (5000, 1, true),
            (5000, 0, true),
        ] {
            for t in [1, 3] {
                let mut keys: Vec<T> =
                    (0..3 * n).map(|i| from((i / n) as u64, rng.next() & low)).collect();
                let mut want = keys.clone();
                want.sort_unstable();
                let sorts = AtomicUsize::new(0);
                {
                    let slots = Slots::new(&mut keys, 0, 10, 4);
                    let src = slots.first_chain();
                    let source = Source::placed(&slots.space(), &src, &[n, 2 * n, 3 * n]);
                    let below = Below { bit, split: false, huge: false, known: true };
                    with(t, |c| {
                        sort_home(slots.space(), source, &[], c, below, |k| {
                            sorts.fetch_add(1, Relaxed);
                            k.sort_unstable()
                        })
                    });
                }
                assert_eq!(keys, want, "{} keys, low {:x}, t {}", n, low, t);
                assert_eq!(sorts.into_inner() == 0, passes, "{} keys, low {:x}", n, low);
            }
        }
    }
    case(|b, x| (b << 24 | x & 0xFF_FFFF) as u32, 24);
    case(|b, x| b << 56 | x & (u64::MAX >> 8), 56);
}

/// A bucket larger than `whole_bytes` split on its way to the buffer: the
/// sorts get groups of the split only (the largest far below the bucket),
/// and the array ends sorted; random keys, keys that share bits under the bucket's (split
/// on those that vary), one key value (not sorted); u32 and u64, a bucket's top digit at
/// 24 and 56.
#[test]
fn gargantua_gather_split() {
    use super::gather::{sort_home, split_bits, whole_bytes, Below, Source};
    use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};
    // An L2 of 64 KiB: buckets split from 128 KiB up.
    let _l2 = crate::testing::ForcedCache::new(64 << 10);
    fn case<T: Key + std::fmt::Debug>(from: impl Fn(u64) -> T, shift: u32, name: &str) -> usize {
        let mut rng = Rng(67);
        let n = 100_000;
        let mut keys: Vec<T> = (0..2 * n).map(|i| from((i / n) as u64 | rng.next() << 8)).collect();
        let mut want = keys.clone();
        want.sort_unstable();
        let largest = AtomicUsize::new(0);
        {
            let slots = Slots::new(&mut keys, 0, 10, 4);
            // The input's own chain as the placement's output: each slice home.
            let src = slots.first_chain();
            let source = Source::placed(&slots.space(), &src, &[n, 2 * n]);
            let below = Below { bit: shift, split: true, huge: true, known: false };
            with(2, |c| {
                sort_home(slots.space(), source, &[], c, below, |k| {
                    largest.fetch_max(k.len(), Relaxed);
                    k.sort_unstable()
                })
            });
        }
        assert_eq!(keys, want, "{}", name);
        assert!(split_bits(n * size_of::<T>(), whole_bytes()) > 0);
        largest.into_inner()
    }
    // Key: the bucket (0 or 1) in the top byte, random bits below.
    let g = case(|x| ((x & 1) << 24 | x >> 8 & 0xFF_FFFF) as u32, 24, "u32");
    assert!(g < 15_000, "8 groups of about 12 500: {}", g);
    let g = case(|x| (x & 1) << 56 | x >> 8, 56, "u64");
    assert!(g < 8_000, "16 groups of about 6 250: {}", g);
    // Keys that share 8 bits under the bucket's are split on those that vary; equal keys
    // are not sorted at all (`Homes::equal_from`).
    let g = case(|x| ((x & 1) << 24 | x >> 8 & 0xFFFF) as u32, 24, "16 bits vary");
    assert!(g < 15_000, "8 groups of about 12 500: {}", g);
    assert_eq!(case(|x| ((x & 1) << 24) as u32, 24, "one value"), 0);
}

/// `groups::Groups` alone: each group's keys in the input's order, whatever
/// the pieces, the sizes around a chunk (256 u32 keys), keys all in one
/// group, one bucket after another in the same buffer of `capacity` keys.
#[test]
fn gargantua_groups() {
    use super::groups::{capacity, Groups};
    let (mut rng, mut groups) = (Rng(89), Groups::new());
    for bits in [1, 3, 8] {
        for n in [1, 255, 256, 257, 5000, 1 << 16] {
            for one in [false, true] {
                let keys: Vec<u32> = (0..n)
                    .map(|i| 0xAB00_0000 | if one { 5 } else { rng.next() as u32 & 0xFF } << 16 | i)
                    .collect();
                let mut buf = vec![0; capacity::<u32>(keys.len(), bits)];
                groups.start::<u32>(16, bits);
                let (a, b) = keys.split_at(keys.len() / 3);
                groups.add(a, &mut buf);
                groups.add(b, &mut buf);
                assert_eq!(groups.count(), 1 << bits);
                for g in 0..groups.count() {
                    let mut got = Vec::new();
                    groups.read(g, &buf, &mut |piece| got.extend_from_slice(piece));
                    let of = |k: &u32| (k >> 16) as usize & (groups.count() - 1) == g;
                    let want: Vec<u32> = keys.iter().copied().filter(of).collect();
                    assert!(got == want && groups.len::<u32>(g) == want.len(), "{} {}", n, g);
                }
            }
        }
    }
    assert_eq!((capacity::<u32>(0, 3), capacity::<u64>(129, 3)), (8 * 256, 10 * 128));
}

/// `groups::Groups` on keys whose size is no power of two (three words): chunks of a power of
/// two of keys, every key in its group, in the input's order, within the buffer's capacity
/// (a chunk of 42 keys was told full by the low bits of a position: writes past the buffer).
#[test]
fn gargantua_groups_three_words() {
    use super::groups::{capacity, Groups};
    use super::words::Words;
    let (mut rng, mut groups) = (Rng(91), Groups::new());
    for bits in [1, 4, 8] {
        for n in [1usize, 31, 32, 33, 42, 43, 5000, 1 << 16] {
            let keys: Vec<Words<3>> =
                (0..n as u64).map(|i| Words([7, rng.next() & 0xFF, i])).collect();
            let mut buf = vec![Words::default(); capacity::<Words<3>>(n, bits)];
            assert_eq!(buf.len() % 32, 0);
            groups.start::<Words<3>>(64, bits);
            let (a, b) = keys.split_at(n / 3);
            groups.add(a, &mut buf);
            groups.add(b, &mut buf);
            for g in 0..groups.count() {
                let mut got = Vec::new();
                groups.read(g, &buf, &mut |piece| got.extend_from_slice(piece));
                let of = |k: &Words<3>| k.high(64) as usize & (groups.count() - 1) == g;
                let want: Vec<_> = keys.iter().copied().filter(of).collect();
                assert!(got == want && groups.len::<Words<3>>(g) == want.len(), "{} {}", n, g);
            }
        }
    }
}

/// `gather::split_bits`: none up to the largest bucket kept whole, then the
/// fewest bits that bring the groups to `SPLIT_BYTES`, 8 at most.
#[test]
fn gargantua_split_bits() {
    use super::gather::{split_bits, SPLIT_BYTES as G};
    for (bytes, whole, want) in [
        (0, 0, 0),
        (8 * G, 8 * G, 0),
        (8 * G + 1, 8 * G, 4),
        (G + 1, G, 1),
        (16 * G, 8 * G, 4),
        (16 * G + 1, 16 * G, 5),
        (256 * G, 16 * G, 8),
        (1000 * G, 16 * G, 8),
        (1000 * G, usize::MAX, 0),
    ] {
        assert_eq!(split_bits(bytes, whole), want, "{} bytes, whole {}", bytes, whole);
    }
}

/// `gather::whole_bytes`: twice the L2, 1 MiB at most.
#[test]
fn gargantua_whole_bytes() {
    use super::gather::whole_bytes;
    use crate::testing::ForcedCache;
    for (l2, want) in [(256, 512), (512, 1024), (513, 1024), (2048, 1024)] {
        let _l2 = ForcedCache::new(l2 << 10);
        assert_eq!(whole_bytes(), want << 10, "L2 of {} KiB", l2);
    }
}

// ---- keys of a narrow range (letter A) ----

/// The sample defeated: one key out of the range, at a place it never reads.
#[test]
fn gargantua_top_late_key() {
    let n = 100_000;
    for at in [1, n / 2 + 1, n - 1] {
        for bit in [31, 24, 20] {
            let mut keys: Vec<u32> = (0..n as u32).map(|i| i % 1000).collect();
            keys[at] |= 1 << bit;
            assert_eq!(with(4, |crew| digit(&keys, 32, crew).map(|d| d.shift)), Some(bit - 7));
            let mut want = keys.clone();
            want.sort_unstable();
            sort_mt_cfg(&mut keys, 4, Config::parse("a24slmgbonewA").unwrap(), true);
            assert_eq!(keys, want);
        }
    }
}

/// Narrow ranges at the default sizes, buckets split on fewer bits than a
/// digit's (few are left) included: 0 to 30 bits, in place of the domain's 32 or 64.
#[test]
fn gargantua_top_narrow_e2e() {
    let mut rng = Rng(67);
    for width in [0, 1, 3, 7, 8, 9, 10, 12, 15, 16, 17, 20, 23, 25, 30] {
        let keys: Vec<u32> = (0..700_000).map(|_| rng.next() as u32 & ((1 << width) - 1)).collect();
        let mut want = keys.clone();
        want.sort_unstable();
        for name in ["a24slmgbewAR", "a24slmgbonewA"] {
            let cfg = Config::parse(name).unwrap();
            let mut got = keys.clone();
            sort_mt_cfg(&mut got, 4, cfg, true);
            assert!(got == want, "{} width {}", name, width);
            let mut got: Vec<u64> = keys.iter().map(|&k| u64::from(k) | 7 << 40).collect();
            sort_mt_cfg(&mut got, 4, cfg, true);
            let same = got.iter().zip(&want).all(|(&g, &w)| g == u64::from(w) | 7 << 40);
            assert!(same, "{} u64, width {}", name, width);
        }
    }
}

// ---- positions shared by the threads ----

/// `share::each_range`: the positions covered once, whatever the threads.
#[test]
fn gargantua_each_range() {
    use std::sync::atomic::{AtomicU32, Ordering::Relaxed};
    for n in [0, 1, 7, 8, 9, 64, 1000] {
        for t in [1, 3, 8] {
            let seen: Vec<AtomicU32> = (0..n).map(|_| AtomicU32::new(0)).collect();
            with(t, |crew| {
                super::share::each_range(n, crew, |r| {
                    seen[r].iter().for_each(|s| {
                        s.fetch_add(1, Relaxed);
                    });
                })
            });
            assert!(seen.iter().all(|s| s.load(Relaxed) == 1), "n {} t {}", n, t);
        }
    }
}

// ---- nearly sorted keys ----

/// The sorted runs of `keys`, as stretches.
fn sorted_stretches(keys: &[u32]) -> Vec<super::near::Stretch> {
    let ends = (1..=keys.len()).filter(|&i| i == keys.len() || keys[i] < keys[i - 1]);
    ends.scan(0, |start, end| Some((std::mem::replace(start, end)..end, true))).collect()
}

/// Repairs copies of `keys` by parts of `part` keys, as one nearly sorted
/// stretch then as its sorted runs: sorted when it says so, a permutation
/// otherwise. Whether the first was repaired.
fn check_repair(keys: &[u32], part: usize, t: usize, what: &str) -> bool {
    let mut want = keys.to_vec();
    want.sort_unstable();
    let both = [vec![(0..keys.len(), false)], sorted_stretches(keys)].map(|stretches| {
        let mut got = keys.to_vec();
        let done = with(t, |crew| super::near::repair(&mut got, &stretches, part, crew));
        if !done {
            got.sort_unstable();
        }
        assert!(
            got == want,
            "{} n {} part {} t {} stretches {} repaired {}",
            what,
            keys.len(),
            part,
            t,
            stretches.len(),
            done
        );
        done
    });
    both[0]
}

/// `near::clash`: the rest in order, no more keys than the shorter side, and
/// one of each at most when the two next to the limit are misplaced.
#[test]
fn gargantua_repair_clash() {
    use super::near::clash;
    assert_eq!(clash::<u32>(&[], &[1]), (0, 0));
    assert_eq!(clash::<u32>(&[1, 2, 3], &[3, 4]), (0, 0));
    assert_eq!(clash::<u32>(&[1, 2, 9], &[3, 4]), (1, 0));
    assert_eq!(clash::<u32>(&[5, 6, 7], &[0, 8, 9]), (0, 1));
    assert_eq!(clash::<u32>(&[5, 6, 7, 50], &[0, 8, 9, 10]), (1, 1));
    let mut rng = Rng(127);
    for _ in 0..2000 {
        let [a, b] = [0, 1].map(|_| {
            let mut keys: Vec<u32> =
                (0..1 + rng.next() % 12).map(|_| (rng.next() % 30) as u32).collect();
            keys.sort_unstable();
            keys
        });
        let (over, under) = clash(&a, &b);
        let (before, after) = (&a[..a.len() - over], &b[under..]);
        assert!(over + under <= a.len().min(b.len()));
        assert!(before.is_empty() || after.is_empty() || before[before.len() - 1] <= after[0]);
    }
}

/// Ascending keys with `moves` keys replaced by a random one.
fn disturbed(n: usize, moves: usize, rng: &mut Rng) -> Vec<u32> {
    let mut keys: Vec<u32> = (0..n as u32).map(|i| 10 + i * 3).collect();
    for _ in 0..moves {
        let at = rng.next() as usize % n;
        keys[at] = (rng.next() % (3 * n as u64 + 20)) as u32;
    }
    keys
}

/// Few misplaced keys anywhere: repaired, whatever the parts.
#[test]
fn gargantua_repair_few() {
    let mut rng = Rng(89);
    for round in 0..400 {
        let n = 200 + rng.next() as usize % 3000;
        let keys = disturbed(n, round % 6, &mut rng);
        for (part, t) in [(64, 1), (100, 4), (1000, 3), (n, 2), (n + 1, 4)] {
            check_repair(&keys, part, t, "few");
        }
        assert!(check_repair(&keys, 500, 3, "few, parts of 500"), "round {}", round);
    }
}

/// One key moved: from each limit of the parts to each, the array's ends too.
#[test]
fn gargantua_repair_one_moved() {
    let (n, part) = (1000usize, 128);
    let places = [0, 1, 2, 126, 127, 128, 129, 130, 500, 895, 896, 897, 998, 999];
    for from in places {
        for to in places {
            let mut keys: Vec<u32> = (0..n as u32).collect();
            let k = keys.remove(from);
            keys.insert(to, k);
            assert!(check_repair(&keys, part, 4, "one moved"), "{} to {}", from, to);
            let mut keys: Vec<u32> = (0..n as u32).collect();
            keys.swap(from, to);
            assert!(check_repair(&keys, part, 4, "two swapped"), "{} and {}", from, to);
        }
    }
}

/// Too many misplaced keys, in one part or between parts: a permutation left.
#[test]
fn gargantua_repair_gives_up() {
    let mut rng = Rng(97);
    let n = 4096;
    let up: Vec<u32> = (0..n as u32).collect();
    let random: Vec<u32> = up.iter().map(|_| rng.next() as u32).collect();
    let mut tail = up.clone();
    tail[4000..].copy_from_slice(&random[4000..]);
    let saw: Vec<u32> = up.iter().map(|i| i % 512).collect();
    let halves: Vec<u32> = up.iter().map(|i| (i + 2048) % 4096).collect();
    for (what, keys) in [("random", random), ("tail", tail), ("saw", saw), ("halves", halves)] {
        for (part, t) in [(256, 1), (256, 4), (512, 3)] {
            assert!(!check_repair(&keys, part, t, what), "{} part {}", what, part);
        }
    }
    // Every number of misplaced keys, up to far too many.
    for moves in (0..3000).step_by(37) {
        check_repair(&disturbed(n, moves, &mut rng), 200, 4, "more and more");
    }
}

/// The adversaries of the order checks (`adversarial::order`), whole sorts.
#[test]
fn gargantua_near_adversaries() {
    use crate::adversarial::{desc_broken_at_block, late_give_up, one_breaks, probe_plants};
    for n in [200, 5000, 100_000] {
        for cases in [one_breaks, desc_broken_at_block, late_give_up, probe_plants] {
            for (name, keys) in cases(n, 32, 7) {
                let keys: Vec<u32> = keys.iter().map(|&k| k as u32).collect();
                let mut want = keys.clone();
                want.sort_unstable();
                let mut got = keys.clone();
                sort_mt_cfg(&mut got, 4, Config::parse("a24slmgbonewA").unwrap(), true);
                assert!(got == want, "{} n {}", name, n);
            }
        }
    }
}

/// `share::share_with`: each part met once, with its own companion.
#[test]
fn gargantua_share_with() {
    let mut keys = vec![0u32; 100];
    let cuts: Vec<usize> = (1..20).map(|i| i * 5).collect();
    for t in [1, 4] {
        let parts = super::share::split_at(&mut keys, &cuts);
        with(t, |crew| {
            super::share::share_with(t, parts, (0..20u32).collect(), crew, |p, &c| {
                p.iter_mut().for_each(|k| *k += c);
            })
        });
    }
    assert!(keys.iter().enumerate().all(|(i, &k)| k == 2 * (i as u32 / 5)));
}

// ---- arrays made of sorted runs ----

/// `runs` runs of random lengths, each up or down, values below `span`.
/// Returns the keys and the runs' ends.
fn random_runs(
    n: usize,
    runs: usize,
    span: u64,
    down: bool,
    rng: &mut Rng,
) -> (Vec<u32>, Vec<usize>) {
    let mut keys: Vec<u32> = (0..n).map(|_| (rng.next() % span) as u32).collect();
    let mut ends: Vec<usize> = (1..runs).map(|_| 1 + rng.next() as usize % (n - 1)).collect();
    ends.push(n);
    ends.sort_unstable();
    ends.dedup();
    let mut start = 0;
    for &end in &ends {
        keys[start..end].sort_unstable();
        if down && rng.next().is_multiple_of(2) {
            keys[start..end].reverse();
        }
        start = end;
    }
    (keys, ends)
}

/// `runs::cuts`: rows that never go back, end at the runs' ends, and part the
/// output in order, no part above one and a half.
fn check_cuts(keys: &[u32], ends: &[usize], part: usize, t: usize) {
    let rows = with(t, |crew| super::runs::cuts(keys, ends, part, crew));
    assert_eq!(rows.last().unwrap(), ends);
    let mut from: Vec<usize> = std::iter::once(0).chain(ends.iter().copied()).collect();
    from.pop();
    let mut below = 0;
    let most = (3 * part.max(2 * ends.len())).div_ceil(2) + 2 * ends.len();
    for (i, row) in rows.iter().enumerate() {
        let held: Vec<u32> =
            from.iter().zip(row).flat_map(|(&a, &b)| &keys[a..b]).copied().collect();
        // The last part holds what no cut follows: up to a part more.
        let last = i + 1 == rows.len();
        assert!(
            held.len() <= most * (1 + last as usize),
            "part {} of {} keys, {}",
            i,
            held.len(),
            part
        );
        if let (Some(&low), Some(&high)) = (held.iter().min(), held.iter().max()) {
            assert!(below <= low, "part {} starts at {} after {}", i, low, below);
            below = high;
        }
        from.clone_from(row);
    }
}

#[test]
fn gargantua_runs_cuts() {
    let mut rng = Rng(103);
    for round in 0..300 {
        let n = 2 + rng.next() as usize % 4000;
        let runs = 1 + rng.next() as usize % 40;
        let span = [1, 2, 50, 1 << 32][round % 4];
        let (keys, ends) = random_runs(n, runs, span, false, &mut rng);
        for (part, t) in [(1, 1), (64, 3), (500, 4), (10_000, 2)] {
            check_cuts(&keys, &ends, part, t);
        }
    }
}

/// `runs::merge`: any alignment of the array, slots and parts of
/// every size against each other, more threads than parts.
fn check_merge(rounds: usize, threads: &[usize]) {
    let mut rng = Rng(107);
    for round in 0..rounds {
        let n = 2 + rng.next() as usize % 3000;
        let runs = 1 + rng.next() as usize % [3, 20, 200][round % 3];
        let span = [1, 3, 1000, 1 << 32][rng.next() as usize % 4];
        let (keys, ends) = random_runs(n, runs, span, false, &mut rng);
        let mut want = keys.clone();
        want.sort_unstable();
        for &t in threads {
            for (part, slot) in [(100, 16), (300, 64), (20, 32), (5000, 16), (700, 1024)] {
                // The array `skip` keys past the allocation's start.
                let skip = rng.next() as usize % 16;
                let mut got = vec![7; skip];
                got.extend(&keys);
                with(t, |crew| super::runs::merge(&mut got[skip..], &ends, part, slot, crew));
                assert!(got[..skip].iter().all(|&k| k == 7));
                assert!(
                    got[skip..] == want,
                    "n {} runs {} t {} part {} slot {}",
                    n,
                    ends.len(),
                    t,
                    part,
                    slot
                );
            }
        }
    }
}

#[test]
fn gargantua_runs_merge() { check_merge(120, &[1, 2, 4, 12]); }

#[test]
fn miri_gargantua_runs_merge() { check_merge(if cfg!(miri) { 2 } else { 20 }, &[3]); }

/// `runs::find`: the runs follow each other over the whole array, each goes
/// its way.
fn check_runs(keys: &[u32], runs: &[super::runs::Run]) {
    use super::runs::Way;
    let mut start = 0;
    for (at, way) in runs {
        assert_eq!(at.start, start);
        assert!(at.end > start);
        match way {
            Way::Up => assert!(keys[at.clone()].is_sorted()),
            Way::Down => assert!(keys[at.clone()].iter().rev().is_sorted()),
            Way::NearlyUp | Way::NearlyDown | Way::Disorder => {},
        }
        start = at.end;
    }
    assert_eq!(start, keys.len());
}

#[test]
fn gargantua_runs_found() {
    use super::runs::{find, Way};
    let mut rng = Rng(109);
    for round in 0..200 {
        let n = 5000 + rng.next() as usize % 20_000;
        let runs = 1 + rng.next() as usize % 8;
        let span = [40, 1 << 32][round % 2];
        let (keys, _) = random_runs(n, runs, span, true, &mut rng);
        for t in [1, 4] {
            let found = with(t, |crew| find(&keys, crew)).expect("few runs");
            check_runs(&keys, &found);
            assert!(found.iter().all(|(_, way)| *way != Way::Disorder));
        }
    }
    // Random keys, in all, in a third and in two thirds of the array.
    let n = 30_000;
    let random: Vec<u32> = (0..n).map(|_| rng.next() as u32).collect();
    for t in [1, 4] {
        assert!(with(t, |crew| find(&random, crew)).is_none());
        for (sorted, seen) in [(n / 3, false), (2 * n / 3, true)] {
            let mut keys = random.clone();
            keys[..sorted].sort_unstable();
            let found = with(t, |crew| find(&keys, crew));
            // One thread reads in fewer parts: the one astride the limit may
            // turn the count.
            if t == 4 {
                assert_eq!(found.is_some(), seen, "{} sorted", sorted);
            }
            if let Some(runs) = found {
                check_runs(&keys, &runs);
                assert!(runs.iter().any(|(_, way)| *way == Way::Disorder));
            }
        }
    }
    // Short runs: one stretch, nearly in order when they are long enough.
    // (Parts of over 16 of them.)
    let n = 300_000;
    for (teeth, down, way) in
        [(9, false, Way::Disorder), (100, false, Way::NearlyUp), (100, true, Way::NearlyDown)]
    {
        let tooth = |i: u32| if down { teeth - i % teeth } else { i % teeth };
        let saw: Vec<u32> = (0..n as u32).map(tooth).collect();
        let found = with(4, |crew| find(&saw, crew));
        match way {
            Way::Disorder => assert!(found.is_none()),
            _ => assert!(found.unwrap() == [(0..n, way)], "{} keys a run", teeth),
        }
    }
}

#[test]
fn gargantua_reverse() {
    for n in [0, 1, 2, 3, 1024, 2047, 2048, 2049, 4097, 20_001] {
        for t in [1, 3, 8] {
            let mut keys: Vec<u32> = (0..n as u32).collect();
            with(t, |crew| super::runs::reverse(&mut keys, crew));
            assert!(keys.into_iter().rev().eq(0..n as u32), "n {} t {}", n, t);
        }
    }
}

/// `runs::turned`: keys that go down reversed, sorted or not said right wherever
/// one key is out of place (the limits of the blocks and of the threads'
/// parts); random keys reversed too.
#[test]
fn gargantua_turned() {
    use super::runs::turned;
    for n in [2usize, 3, 1023, 2048, 2049, 4097, 20_001] {
        for t in [1, 3, 8] {
            let down: Vec<u32> = (0..n as u32).rev().map(|i| 5 + i / 3 * 2).collect();
            let part = (n / 2).div_ceil(t).max(1024);
            let near = [0, 1, 1024, part, n / 2, n - n / 2, n.saturating_sub(part), n - 1];
            let places = near.iter().flat_map(|&at| [at.saturating_sub(1), at, at + 1]);
            for at in places.filter(|&at| at < n).map(Some).chain([None]) {
                let mut keys = down.clone();
                if let Some(at) = at {
                    keys[at] = if at < n / 2 { 0 } else { u32::MAX };
                }
                let mut want = keys.clone();
                want.reverse();
                let sorted = with(t, |crew| turned(&mut keys, crew));
                assert_eq!(sorted, want.is_sorted(), "n {} t {} at {:?}", n, t, at);
                assert!(keys == want, "n {} t {} at {:?}", n, t, at);
            }
        }
    }
    let mut rng = Rng(157);
    let random: Vec<u32> = (0..300_000).map(|_| rng.next() as u32).collect();
    let mut keys = random.clone();
    assert!(!with(4, |crew| turned(&mut keys, crew)));
    assert!(keys.into_iter().rev().eq(random), "reversed to the end");
}

/// Keys that go down where they are probed and in the middle, random elsewhere: a
/// permutation; not touched without the middle.
#[test]
fn gargantua_false_down() {
    use super::runs::goes_down;
    let mut rng = Rng(163);
    let n = 300_000usize;
    let mut keys: Vec<u32> = (0..n).map(|_| rng.next() as u32 >> 1).collect();
    for i in 0..16 {
        keys[i * (n - 1) / 15] = u32::MAX - i as u32;
    }
    let before = keys.clone();
    let none = |_: &mut [u32], _: Vec<_>| panic!("nothing to sort");
    assert!(!goes_down(&keys));
    assert!(!with(4, |crew| settled(&mut keys, 64, crew, none)) && keys == before);
    for j in 0..1024 {
        keys[n / 2 + j] = 1_000_000 - j as u32;
    }
    let mut want = keys.clone();
    assert!(goes_down(&keys));
    let none = |_: &mut [u32], _: Vec<_>| panic!("nothing to sort");
    assert!(!with(4, |crew| settled(&mut keys, 64, crew, none)));
    assert!(keys != want);
    keys.sort_unstable();
    want.sort_unstable();
    assert!(keys == want);
}

/// The steps that look at the order, one after the other as in a sort.
fn settled<T: super::Key>(
    keys: &mut [T],
    slot: usize,
    crew: &super::crew::Crew,
    sort: impl FnOnce(&mut [T], Vec<std::ops::Range<usize>>),
) -> bool {
    super::runs::plain(keys, crew) || super::runs::settled(keys, slot, false, crew, sort)
}

/// `runs::plain`: reversed keys and long plateaus alone, the others untouched.
#[test]
fn gargantua_plain() {
    use super::runs::plain;
    let mut rng = Rng(173);
    for n in [0usize, 1, 5000, 100_000] {
        let up: Vec<u32> = (0..n as u32).collect();
        let down: Vec<u32> = up.iter().rev().copied().collect();
        let plateaus: Vec<u32> = up.iter().map(|i| (i / 500).wrapping_mul(0x9E37_79B9)).collect();
        let random: Vec<u32> = up.iter().map(|_| rng.next() as u32).collect();
        for t in [1, 3] {
            for (keys, done) in [(&down, true), (&plateaus, true), (&up, false), (&random, false)] {
                let mut got = keys.clone();
                let did = with(t, |crew| plain(&mut got, crew));
                assert!(did == done || n < 5000, "n {} t {}", n, t);
                assert!(if did { got.is_sorted() } else { got == *keys }, "n {} t {}", n, t);
            }
        }
    }
}

/// Keys in order either way, or equal, but for one at the limits of the search's
/// and of the threads' parts: settled, whatever its value.
#[test]
fn gargantua_settled_one_broken() {
    for n in [200usize, 2049, 20_000] {
        let up: Vec<u32> = (0..n as u32).map(|i| 5 + i / 3 * 2).collect();
        let down: Vec<u32> = up.iter().rev().copied().collect();
        for t in [1, 3, 8] {
            let part = n.div_ceil(8 * t);
            for at in [0, 1, part - 1, part, part + 1, n / 2, n - 2, n - 1] {
                for keys in [&up, &down, &vec![7; n]] {
                    for value in [0, u32::MAX] {
                        let mut keys = keys.clone();
                        keys[at] = value;
                        let sort = |_: &mut [u32], parts: Vec<_>| assert!(parts.is_empty());
                        assert!(with(t, |crew| settled(&mut keys, 64, crew, sort)));
                        assert!(keys.is_sorted(), "n {} t {} at {} {}", n, t, at, value);
                    }
                }
            }
        }
    }
}

/// A sorted array, either way, and random keys after or before it: the sorted
/// keys found as one run but for a few keys at its ends, the random ones
/// alone left to sort, and nothing merged when they go where they are.
#[test]
fn gargantua_runs_and_disorder() {
    use super::runs::{find, Way};
    let mut rng = Rng(131);
    for n in [20_000usize, 300_000] {
        for (down, after) in [(false, true), (true, true), (false, false), (true, false)] {
            for t in [1, 4] {
                // Off the limits of the parts, or on one.
                for cut in [n * 9 / 10 + 7, n - n.div_ceil(8 * t)] {
                    // The random keys larger than the others, smaller before them.
                    let step = |i: u32| if down { n as u32 - i } else { i };
                    let sorted = (0..cut as u32).map(|i| (1 << 30) + step(i));
                    let above = if after { 1u32 << 31 } else { 0 };
                    let mut random = || above + (rng.next() as u32 >> 3);
                    let rest: Vec<u32> = (cut..n).map(|_| random()).collect();
                    let mut keys: Vec<u32> = sorted.collect();
                    let at = if after { cut } else { 0 };
                    keys.splice(at..at, rest);
                    let case = format!("n {} cut {} down {} after {} t {}", n, cut, down, after, t);
                    let runs = with(t, |crew| find(&keys, crew)).expect("mostly sorted");
                    let long = runs.iter().filter(|(_, way)| *way != Way::Disorder);
                    let long = long.map(|(at, _)| at.len()).max().unwrap_or(0);
                    // The part where the disorder ends is left before its sorted keys.
                    let lost = if after { 40 } else { n.div_ceil(8 * t) };
                    assert!(long + lost >= cut, "{}: {} keys in a run", case, long);
                    let sort = |keys: &mut [u32], parts: Vec<std::ops::Range<usize>>| {
                        let left: usize = parts.iter().map(|p| p.len()).sum();
                        assert!(left <= n - cut + lost, "{}: {} keys sorted", case, left);
                        parts.into_iter().for_each(|p| keys[p].sort_unstable());
                        // In place at once: the runs need no merge, but for the
                        // largest keys of a run that goes down, in a lost part.
                        assert!(keys.is_sorted() || down && !after, "{}: to merge", case);
                    };
                    assert!(with(t, |crew| settled(&mut keys, 64, crew, sort)), "{}", case);
                    assert!(keys.is_sorted(), "{}", case);
                }
            }
        }
    }
}

/// `runs::falls`: whether runs that go down follow each other downwards, a key
/// out of place at their ends or not.
#[test]
fn gargantua_runs_fall() {
    use super::runs::{falls, Way};
    let run = |i: usize, way| (i * 10..(i + 1) * 10, way);
    let laid = |starts: &[u32]| -> Vec<u32> {
        starts.iter().flat_map(|&s| (0..10).map(move |i| s - i)).collect()
    };
    let runs: Vec<_> = (0..4).map(|i| run(i, Way::Down)).collect();
    let mut down = laid(&[400, 300, 200, 100]);
    assert!(falls(&down, &runs));
    for at in [9, 10, 19, 20] {
        down[at] = if at % 10 == 9 { 0 } else { 1000 };
    }
    assert!(falls(&down, &runs), "keys out of place");
    assert!(!falls(&laid(&[100, 200, 300, 400]), &runs));
    assert!(!falls(&laid(&[100; 4]), &runs), "neither way");
    assert!(!falls(&down[..10], &runs[..1]) && !falls::<u32>(&[], &[]));
    // A stretch in disorder, over the others or under them.
    let mixed = [run(0, Way::Disorder), run(1, Way::Down)];
    assert!(falls(&laid(&[400, 300]), &mixed) && !falls(&laid(&[300, 400]), &mixed));
}

/// `adversarial::deceptive_parts`: arrays whose parts start otherwise than they go
/// on. Mostly in disorder: no runs said, however they start; sorted anyway.
#[test]
fn gargantua_runs_adversary() {
    use super::runs::find;
    for n in [20_000usize, 300_000, 1_000_000] {
        for t in [1, 4] {
            for (name, keys) in crate::adversarial::deceptive_parts(n, 8 * t, 32, 7) {
                let keys: Vec<u32> = keys.iter().map(|&k| k as u32).collect();
                let found = with(t, |crew| find(&keys, crew));
                assert!(found.is_none() || name == "flat_quarters", "{} n {} t {}", name, n, t);
                let mut want = keys.clone();
                want.sort_unstable();
                let mut got = keys;
                sort_mt_cfg(&mut got, t, Config::parse("a24slmgbonewA").unwrap(), true);
                assert!(got == want, "{} n {} t {}", name, n, t);
            }
        }
    }
}

/// `runs::sinks`: the runs reversed alone.
#[test]
fn gargantua_runs_sink() {
    use super::runs::{sinks, Way};
    let down: Vec<u32> = (0..100).rev().collect();
    // One value but for a few keys, in both ways.
    let mut flat = [50u32; 100];
    for at in [3, 40, 90] {
        (flat[at], flat[at + 1]) = (70, 20);
    }
    assert!(sinks(&down, Way::Down) && sinks(&flat, Way::Down) && sinks(&[2u32, 1], Way::Down));
    assert!(sinks(&down, Way::NearlyDown) && !sinks(&flat, Way::NearlyDown));
    assert!(sinks(&[2u32, 1], Way::NearlyDown) && !sinks(&[1u32], Way::NearlyDown));
    for way in [Way::Up, Way::NearlyUp, Way::Disorder] {
        assert!(!sinks(&down, way));
    }
}

/// `runs::most_runs`: the runs merged, by the keys' size and kind, fewer before the split in place
/// of the small arrays on x86.
#[test]
fn gargantua_runs_most() {
    use super::float::{F32, F64};
    use super::runs::most_runs;
    let arm = cfg!(target_arch = "aarch64");
    assert_eq!([most_runs::<u32>(false), most_runs::<i32>(false)], [8; 2]);
    assert_eq!([most_runs::<u64>(false), most_runs::<i64>(false)], [8; 2]);
    assert_eq!([most_runs::<F32>(false), most_runs::<F64>(false)], [64; 2]);
    let small = [most_runs::<u32>(true), most_runs::<u64>(true), most_runs::<F64>(true)];
    assert_eq!(small, if arm { [8, 8, 64] } else { [2, 2, 8] });
    assert_eq!(most_runs::<u16>(true), most_runs::<u128>(false));
}

/// `runs::settled`: more runs than `most_runs`, left as they are in the array, unsorted; as many,
/// merged.
#[test]
fn gargantua_runs_too_many() {
    let mut rng = Rng(582);
    for n in [40_000usize, 300_000] {
        for (runs, done) in [(2, true), (8, true), (9, false), (40, false)] {
            let mut keys: Vec<u32> = (0..n).map(|_| rng.next() as u32).collect();
            keys.chunks_mut(n.div_ceil(runs)).for_each(<[u32]>::sort_unstable);
            let mut want = keys.clone();
            want.sort_unstable();
            let sort = |_: &mut [u32], parts: Vec<_>| assert!(parts.is_empty());
            let did = with(4, |crew| settled(&mut keys, 64, crew, sort));
            assert_eq!((did, keys == want), (done, done), "{} keys in {} runs", n, runs);
            keys.sort_unstable();
            assert!(keys == want, "{} keys in {} runs: the same keys", n, runs);
        }
    }
}

/// `runs::settled`: sorted when it says so, a permutation otherwise.
#[test]
fn gargantua_runs_settled() {
    let mut rng = Rng(113);
    let check_by = |keys: &[u32], t: usize| {
        let mut want = keys.to_vec();
        want.sort_unstable();
        let mut got = keys.to_vec();
        let sort = |keys: &mut [u32], parts: Vec<std::ops::Range<usize>>| {
            parts.into_iter().for_each(|p| keys[p].sort_unstable());
        };
        let done = with(t, |crew| settled(&mut got, 64, crew, sort));
        if !done {
            got.sort_unstable();
        }
        assert!(got == want, "n {} t {}", keys.len(), t);
        done
    };
    // Counted when their span is narrow: no less often settled.
    let check = |keys: &[u32], t: usize| {
        let done = check_by(keys, t);
        let narrow: Vec<u32> = keys.iter().map(|k| 1000 + k / (1 << 22)).collect();
        assert!(check_by(&narrow, t) || !done);
        done
    };
    for n in [0, 1, 2, 3, 100, 5000, 300_000] {
        let up: Vec<u32> = (0..n as u32).collect();
        for t in [1, 4] {
            assert!(check(&up, t));
            assert!(check(&vec![3; n], t));
            assert!(check(&up.iter().rev().copied().collect::<Vec<_>>(), t));
            if n >= 5000 {
                for moves in [1, 20, n / 200] {
                    let near = disturbed(n, moves, &mut rng);
                    assert!(check(&near, t), "n {} t {} moves {}", n, t, moves);
                    assert!(check(&near.into_iter().rev().collect::<Vec<_>>(), t));
                }
            }
            let random: Vec<u32> = up.iter().map(|_| rng.next() as u32).collect();
            assert!(!check(&random, t) || n <= 100);
        }
    }
    for round in 0..100 {
        let n = 5000 + rng.next() as usize % 60_000;
        let (mut keys, _) = random_runs(n, 1 + round % 6, 1 << 32, true, &mut rng);
        assert!(check(&keys, 4));
        // A stretch in disorder at the end.
        let cut = n - n / 5;
        keys[cut..].iter_mut().for_each(|k| *k = rng.next() as u32);
        assert!(check(&keys, 4), "n {}", n);
        // A sorted array and a few keys in disorder after it.
        keys.sort_unstable();
        keys[n - n / 100..].iter_mut().for_each(|k| *k = rng.next() as u32);
        check(&keys, 4);
    }
}

// ---- the digit that covers the keys' span ----

/// The digit of `keys`, equal from `bit` up.
fn digit<T: Key>(keys: &[T], bit: u32, crew: &Crew) -> Option<super::top::Digit> {
    let span = super::top::span(keys, bit, crew)?;
    let inside = |k: &T| (span.lo..=span.hi).contains(&k.high(span.base));
    assert!(keys.iter().all(inside));
    super::top::Digit::of_span(span)
}

/// The digit against its definition, on ranges anywhere: the lowest one with
/// at most 256 values from the smallest key to the largest, and, counted from
/// `first`, in the keys' order.
#[test]
fn gargantua_span_digit() {
    let mut rng = Rng(73);
    for t in [1, 3] {
        with(t, |crew| {
            for bits in 0..=64u32 {
                let span = if bits == 0 { 0 } else { u64::MAX >> (64 - bits) };
                for n in [1, 2, 255, 5000] {
                    // From 0, around a power of two, up to the largest key, anywhere.
                    let around = (1u64 << 63).saturating_sub(span / 2);
                    for lo in [0, around, u64::MAX - span, rng.next().min(u64::MAX - span)] {
                        let mut keys: Vec<u64> = (0..n).map(|_| lo + (rng.next() & span)).collect();
                        let got = digit(&keys, 64, crew);
                        keys.sort_unstable();
                        let (lo, hi) = (keys[0], keys[keys.len() - 1]);
                        let shift = (0..64).find(|s| (hi >> s) - (lo >> s) < 256);
                        assert_eq!(
                            got.map(|d| d.shift),
                            shift.filter(|_| hi > lo),
                            "{} bits, n {}",
                            bits,
                            n
                        );
                        if let Some(d) = got {
                            let place = |k: &u64| (k.digit(d.shift) + 256 - d.first) % 256;
                            assert!(keys.is_sorted_by_key(place), "bits {} n {} {:?}", bits, n, d);
                        }
                    }
                }
            }
        });
    }
    with(2, |crew| assert_eq!(digit::<u32>(&[], 32, crew), None));
}

/// Keys equal from bit `bit` up, and a sample that misses the extreme keys.
#[test]
fn gargantua_span_digit_known_bits() {
    use super::top::Digit;
    with(3, |crew| {
        let high = 0xAB00_0000u32;
        let wide: Vec<u32> = (0..5000).map(|i| high | (i * 3355)).collect();
        assert_eq!(digit(&wide, 24, crew), Some(Digit { shift: 16, first: 0 }));
        let few: Vec<u32> = (0..5000).map(|i| high | (i % 7)).collect();
        assert_eq!(digit(&few, 3, crew).map(|d| d.shift), Some(0));
        let mut late: Vec<u32> = (0..100_000).map(|i| 1 << 31 | (i % 100)).collect();
        late[1] = (1 << 31) - 5000;
        late[99_999] = (1 << 31) + 5000;
        let want = Digit { shift: 6, first: ((1usize << 31) - 5000) >> 6 & 255 };
        assert_eq!(digit(&late, 32, crew), Some(want));
    });
}

/// Whole sorts of ranges that straddle a multiple of 256 values of the digit:
/// the smallest keys in the last buckets.
#[test]
fn gargantua_span_straddles() {
    let mut rng = Rng(79);
    for bits in [4, 9, 17, 26, 31] {
        for t in [1, 4] {
            let span = 1u64 << bits;
            let keys: Vec<u64> =
                (0..400_000).map(|_| (1 << 40) - span / 3 + rng.next() % span).collect();
            let narrow: Vec<u32> = keys
                .iter()
                .map(|&k| k.wrapping_sub(1 << 40).wrapping_add(1 << 31) as u32)
                .collect();
            for name in ["a24slmgbonewA", "a24slmgbewA"] {
                let cfg = Config::parse(name).unwrap();
                let (mut got, mut want) = (keys.clone(), keys.clone());
                want.sort_unstable();
                sort_mt_cfg(&mut got, t, cfg, true);
                assert!(got == want, "{} u64 bits {} t {}", name, bits, t);
                let (mut got, mut want) = (narrow.clone(), narrow.clone());
                want.sort_unstable();
                sort_mt_cfg(&mut got, t, cfg, true);
                assert!(got == want, "{} u32 bits {} t {}", name, bits, t);
            }
        }
    }
}

// ---- frequent values counted by the split pass ----

/// `apart::values`: each bucket's most frequent repeated value, another
/// bucket's where there is none; not under one key in 16.
#[test]
fn gargantua_values() {
    use super::apart::values;
    assert_eq!(values::<u32, BUCKETS>(vec![], 24), None);
    assert_eq!(values::<_, BUCKETS>(vec![7u32], 24), None);
    let sample = |fives: usize| -> Vec<u32> {
        (0..256).map(|i| if i < fives { 5 } else { (i as u32) << 24 | 9 }).rev().collect()
    };
    assert!(values::<_, BUCKETS>(sample(15), 24).is_none());
    assert_eq!(values(sample(16), 24), Some(Box::new([5; BUCKETS])));
    // Two in bucket 0, the second more frequent, and one in bucket 3.
    let keys = [vec![3u32; 40], vec![9; 41], vec![3 << 24; 2], vec![4 << 24]].concat();
    let got = values::<_, BUCKETS>(keys, 24).unwrap();
    assert_eq!((got[0], got[3]), (9, 3 << 24));
    for (d, v) in got.iter().enumerate().filter(|(d, _)| ![0, 3].contains(d)) {
        assert_ne!(v.digit(24), d);
    }
}

/// `apart::moved`: the sample without the values counted apart (each bucket's most
/// frequent one), whole when too few keys repeat, empty when every key is counted.
#[test]
fn gargantua_values_moved() {
    use super::apart::moved;
    assert_eq!(moved::<u32>(vec![], 24), vec![]);
    let sample = |fives: usize| -> Vec<u32> {
        (0..256).map(|i| if i < fives { 5 } else { (i as u32) << 24 | 9 }).rev().collect()
    };
    // Too few repeated keys: nothing is counted, every key moves.
    assert_eq!(moved(sample(15), 24), sample(15));
    // 16 keys of one value: they are counted, the 240 others move, in their order.
    assert_eq!(moved(sample(16), 24), sample(0)[..240].to_vec());
    // Two repeated values in bucket 0: the most frequent is counted, the other moves.
    let keys = [vec![3u32; 40], vec![9; 41], vec![3 << 24; 2], vec![4 << 24]].concat();
    assert_eq!(moved(keys, 24), [vec![3u32; 40], vec![4 << 24]].concat());
    assert_eq!(moved(vec![7u32; 256], 24), vec![]);
}

/// `apart::fill`: gaps at the start, inside and at the end of the buckets,
/// left by `cut` or opened, empty buckets, none counted.
#[test]
fn gargantua_fill() {
    use super::apart::fill;
    let mut rng = Rng(139);
    for round in 0..300 {
        let most = [0, 6, usize::MAX][round % 3];
        let (mut want, mut got, mut places) = (Vec::new(), Vec::new(), Vec::new());
        for d in 0..20u32 {
            let value = 100 * d + (rng.next() % 3) as u32 * 50;
            let counted = (rng.next() % 3 * (rng.next() % 30)) as usize;
            let mut moved: Vec<u32> = (0..rng.next() % 13)
                .map(|_| 100 * d + (rng.next() % 100) as u32)
                .filter(|&k| k != value)
                .collect();
            moved.sort_unstable();
            let bucket = Bucket::new(want.len(), moved.len(), value, counted);
            let mut all = moved.clone();
            all.extend(vec![value; counted]);
            if moved.len() > most {
                // Sorted at the bucket's start, what follows of no matter.
                got.extend(moved.iter().copied().chain(vec![u32::MAX; counted]));
            } else {
                let under: usize = moved.chunks(5).map(|part| bucket.cut(part)).sum();
                got.extend(&moved[..under]);
                got.extend(vec![u32::MAX; counted]);
                got.extend(&moved[under..]);
            }
            all.sort_unstable();
            want.extend(all);
            places.push(bucket);
        }
        for t in [1, 3] {
            // `open` tells `under`: once per bucket.
            if t == 1 || most == usize::MAX {
                let mut got = got.clone();
                with(t, |crew| fill(&mut got, &places, most, crew));
                assert_eq!(got, want, "round {} t {}", round, t);
            }
        }
    }
}

/// The lean loop with values counted: moved and counted keys against a count,
/// two keys of a pair in one bucket or not, equal to its value or not, odd
/// lengths, a bucket with counted keys only.
#[test]
fn gargantua_scatter_values() {
    let mut rng = Rng(151);
    for n in [0usize, 1, 2, 3, 100, 5001] {
        for spread in [1u64, 2, 40, 256] {
            let keys: Vec<u32> = (0..n)
                .map(|_| {
                    let d = (rng.next() % spread) as u32;
                    d << 24 | if d % 5 == 4 { 1 } else { (rng.next() % 3) as u32 }
                })
                .collect();
            // Bucket d's value: its keys ending with 1.
            let values: [u32; BUCKETS] = std::array::from_fn(|d| (d as u32) << 24 | 1);
            let mut array = keys.clone();
            let mut slots = Slots::new(&mut array, 0, 4, n + 2 * BUCKETS + 2);
            let mut sc = Scatter::<_, BUCKETS>::new(2, true, false).lean();
            sc.count_values(&values);
            let mut chains = Chains::new();
            let first = slots.first_chain();
            split_pass(Some(vec![(first.as_slice(), n)]), 24, &mut sc, &mut slots, &mut chains);
            for d in 0..BUCKETS {
                let with = |kept: bool| -> Vec<u32> {
                    let of = keys.iter().copied().filter(|k| k.digit(24) == d);
                    of.filter(|&k| (k != values[d]) == kept).collect()
                };
                let mut got: Vec<u32> = Vec::new();
                for (i, &s) in chains.lists[d].iter().enumerate() {
                    // SAFETY: slots of the pass's chains, written by it.
                    got.extend(unsafe { slots.input(s, (sc.pos[d] - 16 * i).min(16)) });
                }
                assert_eq!(got, with(true), "n {} spread {} d {}", n, spread, d);
                assert_eq!(sc.with_value[d], with(false).len());
            }
        }
    }
}

/// The counted values under Miri: the pass, the gaps left and filled, one value
/// being the smallest key, another in the middle of its bucket.
#[test]
fn miri_gargantua_values() {
    let mut rng = Rng(167);
    let mut keys: Vec<u64> = (0..400)
        .map(|i| match i % 5 {
            0 | 1 => 1 << 40,
            2 => 0,
            _ => rng.next() >> 22,
        })
        .collect();
    let mut want = keys.clone();
    want.sort_unstable();
    sort_mt_with(&mut keys, 16, 4, 2, Config::parse("a24slmgbonA").unwrap(), true);
    assert_eq!(keys, want);
}

/// Whole sorts: two then three frequent values, and one the sample alone sees.
#[test]
fn gargantua_heavy_e2e() {
    use super::top::sample;
    let mut rng = Rng(149);
    let n = 600_000;
    let mut cases: Vec<Vec<u32>> = [2, 3]
        .iter()
        .map(|&values| {
            (0..n)
                .map(|_| match rng.next() {
                    r if r % 10 == 0 => (r >> 32) as u32,
                    r => (r as u32 % values) * 0x3000_0001,
                })
                .collect()
        })
        .collect();
    let places = sample(&(0..n as u32).collect::<Vec<_>>());
    let mut seen: Vec<u32> = (0..n).map(|_| rng.next() as u32).collect();
    places.iter().for_each(|&p| seen[p as usize] = 1 << 30);
    cases.push(seen);
    // A frequent value in each of a few large buckets, sorted in place.
    cases.push(
        (0..n)
            .map(|_| match rng.next() {
                r if r % 3 > 0 => ((r >> 32) as u32 % 4) << 30 | (r >> 40) as u32 & 0xFFFF,
                r => ((r >> 32) as u32 % 4) << 30 | 0x7000,
            })
            .collect(),
    );
    for keys in cases {
        let mut want = keys.clone();
        want.sort_unstable();
        for t in [1, 4] {
            let mut got = keys.clone();
            sort_mt_cfg(&mut got, t, Config::parse("a24slmgbonewA").unwrap(), true);
            assert!(got == want, "t {}", t);
        }
    }
}

// ---- a few values that hold most keys ----

/// Arrays of `n` keys that take `values` for all of them but one in `others`.
fn mostly(n: usize, values: &[u64], others: u64, rng: &mut Rng) -> Vec<u64> {
    (0..n)
        .map(|_| match rng.next() {
            r if r % others == 0 => rng.next(),
            r => values[(r >> 32) as usize % values.len()],
        })
        .collect()
}

/// `few::Values::of`: the repeated values of the sample, each found at its place, no
/// other key taken for one; none when they hold less than three quarters.
#[test]
fn gargantua_few_values() {
    use super::few::{Values, PLACES};
    let mut rng = Rng(179);
    for of in [1usize, 2, 4, 16, 24] {
        let mut values: Vec<u64> = (0..of).map(|_| rng.next()).collect();
        // 0 and the largest key are values as the others.
        values[0] = [0, u64::MAX][of % 2];
        let mut sample = mostly(256, &values, 16, &mut rng);
        let found = Values::of(&mut sample).unwrap();
        assert!(found.sorted.is_sorted());
        // Two in one place: the rarest are left out.
        let there = |value: &&u64| found.sorted.iter().any(|(known, _)| known == *value);
        let met = values.iter().filter(there).count();
        assert!(met + of / 8 >= of, "{} of {}", met, of);
        let keys: Vec<u64> = values.iter().copied().chain((0..1000).map(|_| rng.next())).collect();
        for key in keys {
            let mut counts = [[0; 4]; PLACES];
            let left = found.count(&mut [key], &mut counts);
            let counted: u32 = counts.iter().flatten().sum();
            let known = found.sorted.iter().find(|(value, _)| *value == key);
            assert_eq!((left, counted), if known.is_some() { (0, 1) } else { (1, 0) });
            assert!(known.is_none_or(|&(_, p)| counts[p][0] == 1));
        }
    }
    // As many of the sample as the limit, one fewer, none at all.
    let part = |held: usize| (0..256).map(move |i| if i < held { 7 } else { 1000 + i as u64 });
    assert!(Values::of(&mut part(192).collect::<Vec<_>>()).is_some());
    assert!(Values::of(&mut part(191).collect::<Vec<_>>()).is_none());
    assert!(Values::of(&mut part(0).collect::<Vec<_>>()).is_none());
    assert!(Values::<u64>::of(&mut []).is_none());
}

/// `few::Values::of`: the values met once are taken after the others, where there is a place, and
/// count for nothing in what the values hold.
#[test]
fn gargantua_few_met_once() {
    use super::few::Values;
    // 64 values three times, 64 once: all but a few in the table.
    let key = |i: u64| crate::testing::Rng(i + 1).next();
    let thrice = (0..192).map(|i| key(i % 64));
    let mut sample: Vec<u64> = thrice.chain((64..128).map(key)).collect();
    let found = Values::of(&mut sample).unwrap();
    let there = |i: &u64| found.sorted.iter().any(|&(value, _)| value == key(*i));
    let (often, once) = ((0..64).filter(there).count(), (64..128).filter(there).count());
    assert!(often >= 60 && once >= 48, "{} and {}", often, once);
    // One more met once in the place of a repeated key: too few of these.
    let mut sample: Vec<u64> = (0..191).map(|i| key(i % 64)).chain((64..129).map(key)).collect();
    assert!(Values::of(&mut sample).is_none());
}

/// Values that share a place of the first hash: another one is taken, or the
/// rarest stay with the other keys; sorted either way.
#[test]
fn gargantua_few_colliding() {
    use super::few::{self, Values};
    let mut rng = Rng(181);
    for of in [2, 5, 12] {
        let values = crate::adversarial::hash_collide(of, 64, 8, 3);
        let values: Vec<u64> = values.into_iter().map(|v| v as u64).collect();
        let keys = mostly(20_000, &values, 50, &mut rng);
        let Some(found) = Values::of(&mut keys[..256].to_vec()) else { continue };
        assert!(found.factor != 0x9E37_79B9_7F4A_7C15, "{} values in one place", of);
        let (mut got, mut want) = (keys.clone(), keys);
        with(3, |crew| few::sort(&mut got, &found, crew, |others, _| others.sort_unstable()));
        want.sort_unstable();
        assert!(got == want);
    }
}

/// `few::sort`: the others handed over in their order when one thread reads them,
/// whether the values held a quarter told, no key lost: values met or not,
/// arrays without others, without any value, empty, smaller than the parts.
#[test]
fn gargantua_few_sort() {
    use super::few::{self, Values};
    let mut rng = Rng(191);
    let values = [0, 5, 1 << 40, u64::MAX];
    let found = Values::of(&mut mostly(256, &values, 1000, &mut rng)).unwrap();
    for n in [0usize, 1, 2, 7, 100, 4096, 30_001] {
        for (held, others) in
            [(&values[..], 10), (&values[..2], 2), (&values[2..], 1), (&values[1..3], u64::MAX)]
        {
            let keys = mostly(n, held, others, &mut rng);
            let left: Vec<u64> = keys.iter().copied().filter(|k| !values.contains(k)).collect();
            let mut want = keys.clone();
            want.sort_unstable();
            for t in [1, 2, 5] {
                let mut got = keys.clone();
                with(t, |crew| {
                    few::sort(&mut got, &found, crew, |rest, enough| {
                        // Each part keeps its order, the parts theirs.
                        assert!(rest == left, "n {} t {}", n, t);
                        assert_eq!(enough, left.len() <= n - n / 4);
                        rest.sort_unstable();
                    })
                });
                assert!(got == want, "n {} t {} one in {}", n, t, others);
            }
        }
    }
}

/// `top::falls`: never on keys that go up, on random ones and on a value among others.
#[test]
fn gargantua_sample_falls() {
    use super::top::falls;
    let mut rng = Rng(193);
    for n in [0usize, 1, 2, 300, 100_000] {
        let up: Vec<u64> = (0..n as u64).map(|i| i / 3).collect();
        assert!(!falls(&up));
        assert!(!falls(&vec![9u64; n]));
        assert!(n < 300 || falls(&mostly(n, &[1 << 63], 10, &mut rng)));
        assert!(n < 300 || falls(&mostly(n, &[0], 1, &mut rng)));
    }
    assert!(falls(&[2u32, 1]));
}

/// `top::shuffled`: keys in disorder, whatever their number; not in order, in the reverse one,
/// nearly in order, equal, in long runs, nor when there are none.
#[test]
#[cfg(feature = "voracious_multithread")]
fn gargantua_sample_shuffled() {
    use super::top::shuffled;
    let mut rng = Rng(194);
    for n in [300usize, 5000, 100_000] {
        let keys: Vec<u64> = (0..n).map(|_| rng.next()).collect();
        assert!(shuffled(&keys), "{} keys", n);
        let up: Vec<u64> = (0..n as u64).collect();
        let down: Vec<u64> = up.iter().rev().copied().collect();
        let nearly: Vec<u64> = up.iter().map(|&i| if i % 20 == 3 { 0 } else { i }).collect();
        let runs: Vec<u64> = up.iter().map(|&i| i % 50).collect();
        for (shape, keys) in [up, down, nearly, runs, vec![4; n]].iter().enumerate() {
            assert!(!shuffled(keys), "{} keys, shape {}", n, shape);
        }
    }
    assert!(!shuffled::<u64>(&[]) && !shuffled(&[1u64]));
}

/// Whole sorts of a few values, alone or among others, and of arrays whose sample
/// shows values that nothing else takes, once or level after level.
#[test]
fn gargantua_few_e2e() {
    use crate::adversarial::{planted, spread_position};
    let mut rng = Rng(197);
    let n = 200_000;
    let mut cases: Vec<Vec<u64>> = Vec::new();
    for of in [1usize, 4, 16, 60] {
        let values: Vec<u64> = (0..of).map(|_| rng.next()).collect();
        cases.extend([5, 20, 1000, u64::MAX].map(|others| mostly(n, &values, others, &mut rng)));
    }
    let mut seen: Vec<u64> = (0..n).map(|_| rng.next()).collect();
    (0..256).for_each(|i| seen[spread_position(i, n)] = 1 << (i % 3));
    cases.push(seen);
    cases.push(planted(20_000, 60_000, 200, 256, 64, 5).into_iter().map(|k| k as u64).collect());
    for keys in cases {
        let narrow: Vec<u32> = keys.iter().map(|&k| (k >> 32) as u32 ^ k as u32).collect();
        let (mut want, mut want32) = (keys.clone(), narrow.clone());
        want.sort_unstable();
        want32.sort_unstable();
        for t in [1, 4] {
            let cfg = || Config::parse("a24slmgbonewA").unwrap();
            let (mut got, mut got32) = (keys.clone(), narrow.clone());
            sort_mt_cfg(&mut got, t, cfg(), true);
            sort_mt_cfg(&mut got32, t, cfg(), true);
            assert!(got == want && got32 == want32, "t {}", t);
        }
    }
}

/// `apart::fill_ranges`: the ranges alone, longer than a thread's part or empty.
#[test]
fn gargantua_fill_ranges() {
    use super::apart::fill_ranges;
    for t in [1, 3] {
        let mut keys = vec![0u32; 1000];
        let at = [(0..700, 4), (700..700, 5), (701..702, 6), (900..1000, 7)];
        with(t, |crew| fill_ranges(&mut keys, &at, crew));
        for (i, k) in keys.iter().enumerate() {
            let want = at.iter().find(|(r, _)| r.contains(&i)).map_or(0, |(_, v)| *v);
            assert_eq!(*k, want, "t {} at {}", t, i);
        }
    }
}

/// `few::sort` under Miri: the keys moved within their part.
#[test]
fn miri_gargantua_few() {
    use super::few::{self, Values};
    let mut rng = Rng(199);
    let keys = mostly(500, &[0, 1 << 33, u64::MAX], 8, &mut rng);
    let found = Values::of(&mut keys[..256].to_vec()).unwrap();
    let (mut got, mut want) = (keys.clone(), keys);
    with(2, |crew| few::sort(&mut got, &found, crew, |others, _| others.sort_unstable()));
    want.sort_unstable();
    assert_eq!(got, want);
}

// ---- narrow spans counted ----

/// `dense::count_sort`: spans under, at and over a block of values, one value,
/// one taking most of the keys, values nobody has, up to the largest key.
fn check_count(sizes: &[usize], threads: &[usize]) {
    use super::dense::{count_sort, Window};
    let mut rng = Rng(131);
    for &n in sizes {
        for values in [1u64, 2, 1023, 1024, 1025, 5000] {
            for &t in threads {
                for lo in [0, 1 << 40, u64::MAX - (values - 1)] {
                    for heavy in [false, true] {
                        let mut keys: Vec<u64> = (0..n)
                            .map(|_| {
                                let r = rng.next();
                                lo + if heavy && r >> 62 > 0 { values / 2 } else { r % values }
                            })
                            .collect();
                        let mut want = keys.clone();
                        want.sort_unstable();
                        let window = Window::exact(lo, lo + (values - 1));
                        let done = with(t, |crew| count_sort(&mut keys, window, 1 + n % t, crew));
                        assert!(done);
                        assert!(keys == want, "n {} values {} t {} lo {}", n, values, t, lo);
                    }
                }
            }
        }
    }
}

#[test]
fn gargantua_count_sort() { check_count(&[1, 2, 100, 1025, 30_000], &[1, 3, 8]); }

/// `dense::Window::around`: the sample's keys all in it, their step, a margin
/// of a thirty-second that stays in the type's domain.
#[test]
fn gargantua_count_window() {
    use super::dense::Window;
    let of = |sample: &[u32]| Window::around(sample).map(|w| (w.lo, w.shift, w.last));
    assert_eq!(of(&[]), None);
    assert_eq!(of(&[7, 7, 7]), Some((7, 0, 0)));
    assert_eq!(of(&[1000, 1001, 1320]), Some((990, 0, 340)));
    assert_eq!(of(&[1000 << 16, 1001 << 16, 1320 << 16]), Some((990 << 16, 16, 340)));
    // Multiples of 4, one apart from the others by 2.
    assert_eq!(of(&[100, 104, 106]), Some((100, 1, 3)));
    // At both ends of the domain: no margin past them.
    assert_eq!(of(&[2, 3, 322]), Some((0, 0, 332)));
    assert_eq!(of(&[0, 1, u32::MAX]), Some((0, 0, u32::MAX.into())));
    let top = Window::around(&[u64::MAX - 321, u64::MAX - 1, u64::MAX - 2]).unwrap();
    assert_eq!((top.lo, top.shift, top.last), (u64::MAX - 331, 0, 331));
}

/// `mt::in_window`: keys in the window of the sample, some in a wider one of
/// their own (counted all the same), one in 80 anywhere else (set aside), one in 40
/// (left as they were).
#[test]
fn gargantua_in_window() {
    use crate::adversarial::{narrow_sampled, out_of_window};
    use crate::pipelines::gargantua::chain::in_window;
    let n = 100_000;
    let narrow = narrow_sampled(n, 64, 3);
    let within: Vec<u128> = narrow.iter().map(|k| k % 600).collect();
    let mut cases = vec![(within, true), (narrow, true)];
    let out = out_of_window(n, 64, 3);
    cases.extend(out.into_iter().map(|(name, keys)| (keys, name == "out of window late")));
    for (i, (keys, counted)) in cases.into_iter().enumerate() {
        let keys: Vec<u64> = keys.into_iter().map(|k| k as u64).collect();
        for t in [1, 4] {
            let mut got = keys.clone();
            let sample = super::top::sample(&keys);
            assert_eq!(with(t, |crew| in_window(&mut got, &sample, 64, crew)), counted, "{}", i);
            let mut want = keys.clone();
            if counted {
                want.sort_unstable();
            }
            assert!(got == want, "case {} t {}", i, t);
        }
    }
}

/// `dense::count_sort` with keys out of the window: sorted while they are few and in four
/// places at most among its values; else said not to be, the array as it was.
#[test]
fn gargantua_count_aside() {
    use super::dense::{count_sort, Window};
    let mut rng = Rng(173);
    let n = 64_000;
    let window = Window { lo: 1 << 20, shift: 4, last: 999, squeeze: Default::default() };
    let inside: Vec<u64> = (0..n).map(|_| (1 << 20) + rng.next() % 1000 * 16).collect();
    let ends = [0, (1 << 20) - 1, (1 << 20) + 16 * 1000, u64::MAX];
    let between = (1u64 << 20) + 16 * 500 + 1;
    let check = |out: &[u64], t: usize, done: bool| {
        let mut keys = inside.clone();
        out.iter().enumerate().for_each(|(i, &k)| keys[i * n / out.len()] = k);
        let mut want = keys.clone();
        if done {
            want.sort_unstable();
        }
        assert_eq!(with(t, |crew| count_sort(&mut keys, window, t, crew)), done);
        assert!(keys == want, "{} keys out, {} threads", out.len(), t);
    };
    for t in [1, 3, 8] {
        for out in 0..4 {
            check(&ends[..=out], t, true);
            check(&ends[out..], t, true);
        }
        // Spread evenly, up to the most and over it.
        let many = |count: usize| -> Vec<u64> { (0..count).map(|i| ends[i % 4]).collect() };
        check(&many(n / 64), t, true);
        check(&many(n / 64 + 200), t, false);
        check(&many(n), t, false);
        check(&[between], t, true);
        check(&[0, between, between + 1, u64::MAX], t, true);
        let places = [between, between + 16, between + 64, 3, u64::MAX];
        check(&places[..4], t, true);
        check(&places, t, false);
    }
}

/// The adversaries of the window (`adversarial::bounds`): sorted whether it takes
/// them or not.
#[test]
fn gargantua_count_adversary() {
    use crate::adversarial::{aligned_plus_odd, out_of_window};
    for n in [2000, 100_000, 700_000] {
        for (name, keys) in aligned_plus_odd(n, 32, 5).into_iter().chain(out_of_window(n, 32, 5)) {
            let keys: Vec<u32> = keys.iter().map(|&k| k as u32).collect();
            let mut want = keys.clone();
            want.sort_unstable();
            for t in [1, 4] {
                let mut got = keys.clone();
                sort_mt_cfg(&mut got, t, Config::parse("a24slmgbonewA").unwrap(), true);
                assert!(got == want, "{} n {} t {}", name, n, t);
            }
        }
    }
}

/// `dense::tables`: two keys per counter at least, all the threads or fewer,
/// down to one, then none; tables in the L2, counts in 32 bits.
#[test]
fn gargantua_count_tables() {
    use super::dense::tables;
    let of = |values: u64, n, t| tables(values - 1, n, t, 1, false);
    // No more tables than this machine's L2s hold (2 cores on some: `fitting`, below).
    let (bytes, shared) = (crate::cache::l2_bytes(), crate::cache::l2_cores());
    let most = |values: u64, t: usize| {
        t.min(super::dense::fitting(
            values as usize * 4,
            bytes,
            shared,
            crate::cache::core_threads(),
        ))
    };
    assert_eq!(
        (of(100, 1600, 8), of(100, 1599, 8), of(101, 1600, 8)),
        (most(100, 8), most(100, 7), most(101, 7))
    );
    assert_eq!((of(100, 200, 8), of(100, 199, 8), of(1, 2, 8), of(1, 1, 8)), (1, 0, 1, 0));
    let l2 = crate::cache::l2_bytes() as u64 / 4;
    assert_eq!((of(l2, 1 << 30, 2), of(l2 + 1, 1 << 30, 2)), (most(l2, 2), 0));
    assert_eq!((tables(u64::MAX, 800, 1, 1, false), of(1, u32::MAX as usize, 8)), (0, most(1, 8)));
    if let Some(n) = (u32::MAX as usize).checked_add(1) {
        assert_eq!(of(1, n, 8), 0);
    }
    // No more tables than the L2s hold: one per core when each has its own; when 4
    // cores share one, as many as take half of it, one at least, 4 at most.
    use super::dense::fitting;
    let mib = 1 << 20;
    assert_eq!((fitting(2 * mib, 2 * mib, 1, 16), fitting(64, 2 * mib, 1, 16)), (16, 16));
    assert_eq!((fitting(4 * mib, 12 * mib, 4, 12), fitting(12 * mib, 12 * mib, 4, 12)), (3, 3));
    assert_eq!((fitting(2 * mib, 12 * mib, 4, 12), fitting(mib, 12 * mib, 4, 12)), (9, 12));
    assert_eq!((fitting(mib, 16 * mib, 4, 6), fitting(0, mib, 0, 3)), (8, 3));
    // Beside other threads at work: one table, in this thread's share of the L2.
    let (l2, shared) = (crate::cache::l2_bytes() as u64, crate::cache::l2_cores() as u64);
    let share = l2 / shared / 4;
    assert_eq!(
        (tables(share - 1, 1 << 30, 1, 1, true), tables(share, 1 << 30, 1, 1, true)),
        (1, 0)
    );
    assert_eq!((tables(99, 200, 1, 1, true), tables(99, 199, 1, 1, true)), (1, 0));
    // A forced cache size is one core's.
    let _l2 = crate::testing::ForcedCache::new(1 << 16);
    let cores = crate::cache::core_threads().min(8);
    assert_eq!((crate::cache::l2_cores(), of(1 << 13, 1 << 30, 8)), (1, cores));
    assert_eq!(tables((1 << 14) - 1, 1 << 30, 1, 1, true), 1);
}

/// `dense::tables`, tables over half of a thread's share of the L2: `least` of them or
/// none (their sort is faster); smaller tables: as before, down to one. `dense::least`:
/// the threads over the bytes of a key, rounded up, one at least.
#[test]
fn gargantua_count_tables_far() {
    use super::dense::{least, tables};
    assert_eq!(
        (least(8, 4), least(8, 8), least(12, 8), least(16, 4), least(1, 16)),
        (2, 1, 2, 4, 1)
    );
    assert_eq!((least(3, 1), least(0, 4), least(5, 0)), (3, 0, 5));
    // A forced L2 of 4 MiB is one core's: tables over 2 MiB (2^19 counters) are far.
    let _l2 = crate::testing::ForcedCache::new(1 << 22);
    let far = (1u64 << 19) + 1;
    let n = |tables: u64| (2 * far * tables) as usize;
    // One table where two are needed: none; where one is: it counts.
    assert_eq!((tables(far - 1, n(1), 8, 2, false), tables(far - 1, n(1), 8, 1, false)), (0, 1));
    if crate::cache::core_threads() >= 2 {
        assert_eq!(
            (tables(far - 1, n(2), 2, 2, false), tables(far - 1, n(2), 2, 3, false)),
            (2, 0)
        );
    }
    // One thread (a part sorted beside the others): its table counts.
    assert_eq!(tables(far - 1, n(1), 1, 1, true), 1);
    // Half of the L2 or less: one table still counts, whatever the least.
    assert_eq!(tables(far - 2, 2 * (far as usize - 1), 8, 4, false), 1);
}

/// `share::each_range_on`: every position once, on that many threads at most.
#[test]
fn gargantua_each_range_on() {
    use std::sync::atomic::{AtomicU32, Ordering::Relaxed};
    for (n, threads) in [(0, 1), (1, 1), (1000, 1), (1000, 3), (1000, 4)] {
        let met: Vec<_> = (0..n).map(|_| AtomicU32::new(0)).collect();
        with(4, |crew| {
            super::share::each_range_on(threads, n, crew, |thread, range| {
                assert!(thread < threads);
                range.for_each(|i| {
                    met[i].fetch_add(1, Relaxed);
                });
            })
        });
        assert!(met.iter().all(|m| m.load(Relaxed) == 1), "n {} threads {}", n, threads);
    }
}

/// `digits::from_first`: every bucket once, from the first one round.
#[test]
fn gargantua_from_first() {
    for first in [0, 1, 200, 255] {
        let order: Vec<usize> = super::digits::from_first(first, BUCKETS).collect();
        assert!(order[0] == first && order.len() == BUCKETS);
        assert!(order.windows(2).all(|w| w[1] == (w[0] + 1) % BUCKETS));
    }
}

/// `Key::extremes` against the iterator's: no key, one, vector blocks and tails.
#[test]
fn gargantua_extremes() {
    let mut rng = Rng(83);
    assert_eq!(u64::extremes(&[]), None);
    for n in 1..70 {
        let keys: Vec<u64> = (0..n).map(|_| rng.next()).collect();
        let min_max = |k: &[u64]| (*k.iter().min().unwrap(), *k.iter().max().unwrap());
        assert_eq!(u64::extremes(&keys), Some(min_max(&keys)));
        let low: Vec<u32> = keys.iter().map(|&k| k as u32).collect();
        let want = (*low.iter().min().unwrap(), *low.iter().max().unwrap());
        assert_eq!(u32::extremes(&low), Some(want));
    }
}

// ---- small arrays in place by regions (letters E, G) ----

/// `light::merged`: no bit left out with no size asked, as many as leave buckets of that
/// size on even keys, two buckets at least. `light::bucket_bit`: the digit's own bit for a
/// whole digit, the bits its merged values differ on above it, all the keys' bit for the
/// bucket that wraps past the digit's last value.
#[cfg(feature = "voracious_multithread")]
#[test]
fn gargantua_light_buckets() {
    use super::light::{bucket_bit, merged};
    assert_eq!((merged(1 << 20, 0), merged(0, 0)), (0, 0));
    assert_eq!((merged(1 << 20, 1 << 16), merged((1 << 20) - 1, 1 << 16)), (4, 5));
    assert_eq!((merged(1 << 30, 1 << 16), merged(1 << 24, 1 << 16)), (0, 0));
    assert_eq!((merged(100, 1 << 16), merged(1 << 20, usize::MAX)), (7, 7));
    // A whole digit: every bucket one value.
    assert_eq!((bucket_bit(0, 0, 24, 0, 64), bucket_bit(255, 0, 24, 77, 64)), (24, 24));
    // Four values per bucket from an aligned first value: two bits more.
    assert_eq!((bucket_bit(3, 2, 24, 0, 64), bucket_bit(0, 2, 24, 128, 64)), (26, 26));
    // From value 3: bucket 0 holds 3..=6 (three bits differ), bucket 63 wraps (255, 0..=2).
    assert_eq!((bucket_bit(0, 2, 24, 3, 64), bucket_bit(63, 2, 24, 3, 64)), (27, 64));
    // Two buckets from value 200: 200..=327 wraps, 328..=455 (72..=199) does not.
    assert_eq!((bucket_bit(0, 7, 8, 200, 40), bucket_bit(1, 7, 8, 200, 40)), (40, 16));
}

/// `light::flag`: a part split in place on a digit, with and without low bits left out,
/// buckets in the keys' order from the digit of the smallest ones, their counts returned;
/// every size around the rounds of four; one bucket much larger than the others; keys
/// already split are left as they are.
#[cfg(feature = "voracious_multithread")]
#[test]
fn gargantua_light_flag() {
    use super::light::flag;
    let mut rng = Rng(251);
    for (n, first, merged) in [
        (0usize, 0usize, 0u32),
        (1, 9, 0),
        (3, 0, 2),
        (4, 1, 0),
        (5, 0, 7),
        (1000, 0, 0),
        (1001, 77, 3),
        (5002, 200, 0),
        (70_003, 255, 5),
    ] {
        for heavy in [false, true] {
            let key =
                |r: u64| if heavy && !r.is_multiple_of(8) { 5 << 32 | (r >> 40) } else { r >> 20 };
            let keys: Vec<u64> = (0..n).map(|_| key(rng.next())).collect();
            let place = |k: &u64| ((k.digit(32) + BUCKETS - first) % BUCKETS) >> merged;
            let mut got = keys.clone();
            let hist = flag(&mut got, 32, first, merged);
            let at = (n, first, merged, heavy);
            assert_eq!(hist.iter().sum::<usize>(), n, "{:?}", at);
            assert!((0..BUCKETS).all(|b| hist[b] == keys.iter().filter(|k| place(k) == b).count()));
            assert!(got.is_sorted_by_key(place), "{:?}", at);
            let (mut a, mut b) = (got.clone(), keys.clone());
            a.sort_unstable();
            b.sort_unstable();
            assert!(a == b, "{:?}: keys lost", at);
            let again = got.clone();
            assert_eq!(flag(&mut got, 32, first, merged), hist);
            assert!(got == again, "{:?}: split keys moved", at);
        }
    }
}

/// `light::groups_of`: groups of successive buckets, in order, none past the last, about
/// as many keys each on even counts; one group; no key; a bucket that holds nearly all, or over
/// two even shares, alone in its group; the others under three even shares.
#[cfg(feature = "voracious_multithread")]
#[test]
fn gargantua_light_groups() {
    use super::light::groups_of;
    let even = [10usize; BUCKETS];
    let group = groups_of(&even, 4);
    assert_eq!((group[0], group[63], group[64], group[255]), (0, 0, 1, 3));
    assert!(groups_of(&even, 1).iter().all(|&g| g == 0));
    assert!(groups_of(&[0; BUCKETS], 16).iter().all(|&g| g == 0));
    assert_eq!(groups_of(&even, 256)[255], 255);
    let mut heavy = [1usize; BUCKETS];
    heavy[7] = 1_000_000;
    let group = groups_of(&heavy, 8);
    assert!(group.is_sorted() && (group[6], group[7], group[8], group[255]) == (0, 1, 7, 7));
    let mut rng = Rng(650);
    for groups in [1, 2, 3, 4, 5, 16, 255, 256] {
        for _ in 0..200 {
            let few = 1 + rng.next() % 40;
            let mut count =
                |b| if rng.next() % 40 < few { rng.next() % (1u64 << (b % 24)) } else { 0 };
            let hist: Hist = std::array::from_fn(|b| count(b) as usize);
            let (n, group) = (hist.iter().sum::<usize>(), groups_of(&hist, groups));
            assert!(group.is_sorted() && (group[255] as usize) < groups);
            for g in 0..groups {
                let held = (0..BUCKETS).filter(|&b| group[b] as usize == g && hist[b] > 0);
                let keys = held.clone().map(|b| hist[b]).sum::<usize>();
                let small = held.count() < 2 || keys * groups < 3 * n;
                assert!(small, "{} groups, {} keys of {}", groups, keys, n);
            }
        }
    }
}

/// `mt::largest_group`: three even shares, 32 768 keys at least, four times as many on cores of
/// two kinds.
#[cfg(feature = "voracious_multithread")]
#[test]
fn gargantua_largest_group() {
    use super::mt::largest_group;
    assert_eq!(largest_group(1_600_000, 16, false), 300_000);
    assert_eq!(largest_group(1_600_000, 16, true), 300_000);
    assert_eq!(largest_group(160_000, 16, false), 1 << 15);
    assert_eq!(largest_group(160_000, 16, true), 1 << 17);
}

/// `top::others` and `top::copies`: no copy among different keys, all of them but the first with one
/// value, the random half of a half of copies (not enough for `copies`), nothing on no key.
#[cfg(feature = "voracious_multithread")]
#[test]
fn gargantua_top_others() {
    use super::top::{copies, others};
    let n = 100_000u64;
    let spread = |i: u64| i.wrapping_mul(0x9E37_79B9_7F4A_7C15);
    let different: Vec<u64> = (0..n).map(spread).collect();
    assert_eq!(others(&different), n as usize);
    assert!(!copies(&different));
    let equal = vec![7u64; n as usize];
    assert!(others(&equal) < n as usize / 100 && copies(&equal));
    let part = |of: u64| -> Vec<u64> {
        (0..n).map(|i| if spread(i) >> 32 & 1023 < of { 7 } else { spread(i) }).collect()
    };
    let half = others(&part(512));
    assert!((40_000..60_000).contains(&half), "{}", half);
    assert!(!copies(&part(512)) && copies(&part(920)));
    assert_eq!(others::<u64>(&[]), 0);
}

/// `light::sort_grouped`: the groups of more than `most` keys returned, in their places, not
/// sorted, but those of a few values; the others sorted. Then the whole sort of such arrays: two clusters at the ends of the
/// span, one that holds nine keys in ten, a value for half of the keys, each on 2 to 9 threads.
#[cfg(feature = "voracious_multithread")]
#[test]
fn gargantua_light_large_groups() {
    use crate::detectors::multithread::top::Digit;
    let mut rng = Rng(629);
    let n = 200_000usize;
    let mut make =
        |f: &dyn Fn(u64, usize) -> u64| -> Vec<u64> { (0..n).map(|i| f(rng.next(), i)).collect() };
    let ends = make(&|r, i| if i % 2 == 0 { r >> 40 } else { u64::MAX - (r >> 40) });
    let most_low = make(&|r, i| if i % 10 > 0 { r >> 30 } else { r });
    let half = make(&|r, i| if i % 2 == 0 { 77 << 50 } else { r });
    // A few keys of another bucket under one that holds all the others.
    let few_low = make(&|r, i| if i % 100 == 0 { 0 } else { (0x17 << 56) | (r >> 14) });
    // The group of a value that holds most of it stays on one thread.
    for (keys, left) in [(&ends, true), (&most_low, true), (&few_low, true), (&half, false)] {
        let mut want = keys.clone();
        want.sort_unstable();
        let (mut got, top) = (keys.clone(), Digit { shift: 56, first: 0 });
        let large = with(4, |crew| {
            super::light::sort_grouped(&mut got, top, crew, n / 4, &<u64 as Key>::leaf_sort)
        });
        assert!(large.is_empty() != left);
        for (at, digit) in large {
            assert!(at.len() > n / 4 && at.len() < n);
            let part = &mut got[at];
            assert!(digit.is_none_or(|d| part.iter().all(|&k| (k >> 56) as usize == d)));
            assert!(digit.is_some() || part.len() < 3 * n.div_ceil(4));
            part.sort_unstable();
        }
        assert!(got == want);
        for t in [2, 4, 9] {
            for low in [false, true] {
                let mut got = keys.clone();
                sort_mt_cfg(&mut got, t, Config::small(low), true);
                assert!(got == want, "{} threads, low {}", t, low);
                let floats = |keys: &[u64]| -> Vec<super::float::F64> {
                    keys.iter().map(|&k| super::float::F64(k)).collect()
                };
                let (mut got, mut want) = (floats(keys), floats(keys));
                sort_mt_cfg(&mut got, t, Config::small(low), true);
                want.sort_unstable();
                assert!(got == want, "floats, {} threads, low {}", t, low);
            }
        }
    }
}

/// `light::swap_by`: the keys in their buckets, and no more buckets gone through than keys and
/// buckets, on the keys that take the most rounds: two large buckets in order but for the keys
/// next to their limit (rising keys, each off by a little), one key out of place, random keys.
#[cfg(feature = "voracious_multithread")]
#[test]
fn gargantua_light_swap_visits() {
    use super::light::{count_by, swap_by};
    let mut rng = Rng(13);
    for n in [0usize, 1, 5, 256, 25_000] {
        let rising: Vec<u32> = (0..n as u32).map(|i| 16 * i + rng.next() as u32 % 256).collect();
        let mut one: Vec<u32> = (0..n as u32).map(|i| 16 * i).collect();
        if n > 2 {
            one.swap(n / 2 - 1, n - 1);
        }
        let random: Vec<u32> = (0..n).map(|_| rng.next() as u32 % (16 * n as u32)).collect();
        for keys in [&rising, &one, &random] {
            // Two buckets, one of them a little larger, then many.
            for limits in [2, 3, 200] {
                let place = |k: &u32| (*k as usize * limits / (16 * n + 256)).min(BUCKETS - 1);
                let mut got = keys.clone();
                let hist = count_by(&got, place);
                let visits = swap_by(&mut got, place, &hist);
                assert!(got.is_sorted_by_key(place), "{} keys, {} buckets", n, limits);
                assert!(visits <= n + BUCKETS, "{} keys, {}: {} visits", n, limits, visits);
                let (mut got, mut want) = (got, keys.clone());
                got.sort_unstable();
                want.sort_unstable();
                assert!(got == want);
            }
        }
    }
}

/// `light::parts`: parts that cover the keys, none empty when there are as many keys as
/// threads.
#[cfg(feature = "voracious_multithread")]
#[test]
fn gargantua_light_parts() {
    use super::light::parts;
    assert_eq!(parts(10, 4), vec![2, 5, 7, 10]);
    assert_eq!(parts(3, 3), vec![1, 2, 3]);
    assert_eq!(parts(0, 1), vec![0]);
    assert_eq!(parts(usize::MAX / 2, 3).last(), Some(&(usize::MAX / 2)));
}

/// `light::sort_in_place` and `light::sort_grouped` against the standard sort: random keys, keys of a narrow range that
/// starts inside a digit's value (the buckets' order then starts elsewhere than at 0),
/// every key in one bucket but a few, keys in order, fewer keys than threads, one key;
/// 32, 64 and 128-bit keys, signed ones, floats; with and without `known`'s passes.
#[cfg(feature = "voracious_multithread")]
#[test]
fn gargantua_light_sorted() {
    use super::top::{Digit, Span};
    fn check<T: Key + Ord + std::fmt::Debug>(keys: &[T], t: usize, known: bool, what: &str) {
        let (lo, hi) = (*keys.iter().min().unwrap(), *keys.iter().max().unwrap());
        let Some(top) = Digit::of_span(Span::of(lo, hi)) else { return };
        let bit = 8 * T::BYTES as u32;
        let mut want = keys.to_vec();
        want.sort_unstable();
        // The whole digit, then buckets of 1 KiB, 64 KiB and the whole array at least.
        for least in [0, 1 << 10, 1 << 16, usize::MAX] {
            let how = super::light::InPlace { least, known };
            let ways: [fn(&mut [T]); 2] = [T::leaf_sort, super::quick::sort::<T>];
            for (way, leaf) in ways.iter().enumerate() {
                let mut got = keys.to_vec();
                let work =
                    |crew: &Crew| super::light::sort_in_place(&mut got, top, bit, how, crew, leaf);
                super::crew::with(t, work);
                assert!(got == want, "{:?}: split in place", (what, keys.len(), t, how, way));
            }
        }
        let ways: [fn(&mut [T]); 4] = [
            T::leaf_sort,
            |keys| T::trial_leaf(keys, 1),
            |keys| T::trial_leaf(keys, 2),
            super::quick::sort::<T>,
        ];
        for (way, leaf) in ways.iter().enumerate() {
            let mut got = keys.to_vec();
            super::crew::with(t, |crew| {
                super::light::sort_grouped(&mut got, top, crew, usize::MAX, leaf)
            });
            assert!(got == want, "{:?}: groups", (what, keys.len(), t, way));
        }
    }
    let mut rng = Rng(241);
    for (n, t) in [(1usize, 4usize), (3, 8), (300, 1), (5_000, 3), (70_000, 4), (300_000, 6)] {
        for known in [false, true] {
            let mut make = |f: &mut dyn FnMut(u64, usize) -> u64| -> Vec<u64> {
                (0..n).map(|i| f(rng.next(), i)).collect()
            };
            let random = make(&mut |r, _| r);
            let narrow = make(&mut |r, _| (77 << 40) + 12_345 + r % 100_000);
            let one = make(&mut |r, i| if i % 500 == 3 { r } else { (5 << 50) + r % 1000 });
            let order = make(&mut |_, i| 3 * i as u64);
            // Two clusters at the ends of the span: two groups hold every key.
            let ends = make(&mut |r, i| if i % 2 == 0 { r % 9999 } else { u64::MAX - r % 9999 });
            for (what, keys) in [
                ("random", &random),
                ("narrow", &narrow),
                ("one bucket", &one),
                ("order", &order),
                ("two ends", &ends),
            ] {
                check(keys, t, known, what);
                let signed: Vec<i64> = keys.iter().map(|&k| k as i64).collect();
                check(&signed, t, known, what);
                let small: Vec<u32> = keys.iter().map(|&k| (k >> 13) as u32).collect();
                check(&small, t, known, what);
                let wide: Vec<u128> = keys.iter().map(|&k| u128::from(k) << 50 | 9).collect();
                check(&wide, t, known, what);
                let mut floats: Vec<f64> = keys.iter().map(|&k| k as f64 - 1e15).collect();
                check(super::float::of_f64(&mut floats), t, known, what);
            }
        }
    }
}

/// Miri: the split in place, the regions exchanged (two by two by several threads, the
/// others by one), the buckets and the groups sorted where they are, and the
/// rollercoaster's split, on small arrays.
#[cfg(feature = "voracious_multithread")]
#[test]
fn miri_gargantua_regions() {
    use super::top::{Digit, Span};
    use super::words::Words;
    let mut rng = Rng(29);
    let keys: Vec<u64> = (0..300).map(|_| rng.next() >> (rng.next() % 40)).collect();
    let mut want = keys.clone();
    want.sort_unstable();
    let top = Digit::of_span(Span::of(want[0], want[299])).unwrap();
    for least in [0, usize::MAX] {
        let mut got = keys.clone();
        let how = super::light::InPlace { least, known: least == 0 };
        let leaf = &<u64 as Key>::leaf_sort;
        with(3, |crew| super::light::sort_in_place(&mut got, top, 64, how, crew, leaf));
        assert!(got == want, "split in place, least {}", least);
    }
    let mut got = keys.clone();
    with(3, |crew| {
        super::light::sort_grouped(&mut got, top, crew, usize::MAX, &<u64 as Key>::leaf_sort)
    });
    assert!(got == want, "groups");
    let pairs: Vec<Words<2>> = keys.iter().map(|&k| Words([k % 5, k])).collect();
    let (mut got, mut want) = (pairs.clone(), pairs);
    want.sort_unstable();
    super::roller::sort_from(&mut got, |keys| keys.sort_unstable(), 8);
    assert!(got == want, "rollercoaster");
}

/// `pieces::paired`: every second end and the last. `pieces::slices`: the slices, each
/// merged alone and written where it says, give the merges two by two of the runs; a
/// last run alone, an empty run, runs of equal keys, a share larger than the array or of
/// one key.
#[cfg(feature = "voracious_multithread")]
#[test]
fn gargantua_pieces_slices() {
    use super::pieces::{paired, slices, Slice};
    assert_eq!(paired(&[3, 7, 9, 20]), [7, 20]);
    assert_eq!(paired(&[3, 7, 9]), [7, 9]);
    assert_eq!(paired(&[5]), [5]);
    let mut rng = Rng(77);
    for (ends, share, modulo) in [
        (vec![40, 100], 13, u64::MAX),
        (vec![40, 100, 130], 1, 7),
        (vec![1, 2, 3, 4, 500], 1000, 3),
        (vec![64, 64, 90], 9, 50),
        (vec![300, 1000, 1001, 2000], 250, 1),
    ] {
        let n = ends[ends.len() - 1];
        let mut keys: Vec<u64> = (0..n).map(|_| rng.next() % modulo).collect();
        let mut start = 0;
        for &end in &ends {
            keys[start..end].sort_unstable();
            start = end;
        }
        // What the merges two by two give, and what the slices give when each is merged
        // alone and written at its place.
        let mut want = keys.clone();
        let mut start = 0;
        for pair in ends.chunks(2) {
            want[start..pair[pair.len() - 1]].sort_unstable();
            start = pair[pair.len() - 1];
        }
        let mut got: Vec<u64> = Vec::new();
        for Slice { a, b, out } in slices(&keys, &ends, share) {
            assert_eq!(out, got.len(), "{:?} {}", ends, share);
            let at = got.len();
            got.extend(keys[a].iter().chain(&keys[b]));
            got[at..].sort_unstable();
        }
        assert!(got == want, "{:?} {}", ends, share);
    }
}

/// `pieces::sort` against the standard sort: random keys, few values, keys in order and
/// in reverse; fewer keys than threads, one thread, odd counts of pieces (a last piece
/// alone, the result left in the buffer); 32, 64 and 128-bit keys, signed ones, floats;
/// pieces by the crate's sort and by the vectorised quicksort.
#[cfg(feature = "voracious_multithread")]
#[test]
fn gargantua_pieces_sorted() {
    fn check<T: Key + std::fmt::Debug>(keys: &[T], t: usize, what: &str) {
        let mut want = keys.to_vec();
        want.sort_unstable();
        let mut got = keys.to_vec();
        super::crew::with(t, |crew| super::pieces::sort(&mut got, crew, &T::leaf_sort));
        assert!(got == want, "{:?}", (what, keys.len(), t));
        let mut quick = keys.to_vec();
        let leaf = &super::quick::sort::<T>;
        super::crew::with(t, |crew| super::pieces::sort(&mut quick, crew, leaf));
        assert!(quick == want, "{:?}: pieces by the quicksort", (what, keys.len(), t));
        let mut alone = keys.to_vec();
        let leaf = &T::leaf_sort;
        super::crew::with(t, |crew| super::pieces::sort_merged_alone(&mut alone, crew, leaf));
        assert!(alone == want, "{:?}: merged by one thread", (what, keys.len(), t));
        let mut once = keys.to_vec();
        super::crew::with(t, |crew| super::pieces::sort_one_round(&mut once, crew, leaf));
        assert!(once == want, "{:?}: merged in one round", (what, keys.len(), t));
    }
    let mut rng = Rng(533);
    for (n, t) in [
        (0usize, 4usize),
        (1, 4),
        (3, 8),
        (300, 1),
        (301, 2),
        (5_000, 3),
        (70_000, 4),
        (70_001, 5),
        (100_000, 8),
        (300_000, 16),
    ] {
        let mut make = |f: &mut dyn FnMut(u64, usize) -> u64| -> Vec<u64> {
            (0..n).map(|i| f(rng.next(), i)).collect()
        };
        let random = make(&mut |r, _| r);
        let few = make(&mut |r, _| r % 5);
        let order = make(&mut |_, i| 3 * i as u64);
        let reverse = make(&mut |_, i| u64::MAX - i as u64);
        for (what, keys) in
            [("random", &random), ("few", &few), ("order", &order), ("reverse", &reverse)]
        {
            check(keys, t, what);
            let signed: Vec<i64> = keys.iter().map(|&k| k as i64).collect();
            check(&signed, t, what);
            let small: Vec<u32> = keys.iter().map(|&k| (k >> 13) as u32).collect();
            check(&small, t, what);
            let wide: Vec<u128> = keys.iter().map(|&k| u128::from(k) << 50 | 9).collect();
            check(&wide, t, what);
            let mut floats: Vec<f64> = keys.iter().map(|&k| k as f64 - 1e15).collect();
            check(super::float::of_f64(&mut floats), t, what);
        }
    }
}

/// `pieces::values`: few values counted in order, over runs of any lengths, some empty; many
/// values given up, a single value at the start of a run in disorder with the others too.
#[cfg(feature = "voracious_multithread")]
#[test]
fn gargantua_pieces_values() {
    use super::pieces::{fill, values};
    let few: Vec<u32> = [[3u32; 700], [9; 700]].concat();
    let one = vec![9u32; 500];
    let counted = values(vec![&few[..], &[], &one[..]]);
    assert_eq!(counted, Some(vec![(3, 700), (9, 1200)]));
    let mut out = vec![0; 1900];
    fill(&counted.unwrap(), &mut out);
    assert!(out[..700].iter().all(|&k| k == 3) && out[700..].iter().all(|&k| k == 9));
    assert_eq!(values::<u32>(vec![&[], &[]]), Some(vec![]));
    // The last value is counted however few its keys: nothing is left to merge.
    assert_eq!(values(vec![&[1u32, 1][..], &[1]]), Some(vec![(1, 3)]));
    let many: Vec<u32> = (0..1000).collect();
    assert_eq!(values(vec![&many[..], &one[..]]), None);
    let late: Vec<u32> = (0..2000).map(|i: u32| i.saturating_sub(600)).collect();
    assert_eq!(values(vec![&late[..], &late[..]]), None);
}

/// `pieces::cuts`: for every rank, what each run gives of the first keys of the merge:
/// that many keys in all, none over a key left out, equal keys from the first runs first;
/// runs of random keys, of few values, of one value, empty runs, one run, no run.
#[cfg(feature = "voracious_multithread")]
#[test]
fn gargantua_pieces_cuts() {
    use super::pieces::cuts;
    assert_eq!(cuts::<u64>(&[], 0), Vec::<usize>::new());
    assert_eq!(cuts(&[&[1u64, 1, 1][..], &[1, 1][..], &[][..], &[1][..]], 4), [3, 1, 0, 0]);
    let mut rng = Rng(909);
    for (lens, modulo) in [
        (vec![40usize, 60, 30], u64::MAX),
        (vec![100, 0, 1, 77], 5),
        (vec![64, 64, 64, 64, 64, 64, 64, 64], 1),
        (vec![500], 9),
        (vec![0, 0, 3], 2),
        (vec![1000, 10, 300, 5, 5, 700], 40),
    ] {
        let runs: Vec<Vec<u64>> = lens
            .iter()
            .map(|&len| {
                let mut run: Vec<u64> = (0..len).map(|_| rng.next() % modulo).collect();
                run.sort_unstable();
                run
            })
            .collect();
        let views: Vec<&[u64]> = runs.iter().map(|run| &run[..]).collect();
        let n: usize = lens.iter().sum();
        for r in (0..=n).step_by(1 + n / 97).chain([n]) {
            let cut = cuts(&views, r);
            assert_eq!(cut.iter().sum::<usize>(), r, "{:?} rank {}", lens, r);
            let last = views.iter().zip(&cut).filter_map(|(run, &c)| run[..c].last()).max();
            let next = views.iter().zip(&cut).filter_map(|(run, &c)| run[c..].first()).min();
            assert!(last.zip(next).is_none_or(|(l, x)| l <= x), "{:?} rank {}", lens, r);
            // Equal keys from the first runs first: none left in a run before one taken.
            if let Some(&v) = last {
                let left =
                    views.iter().zip(&cut).position(|(run, &c)| run[c..].first() == Some(&v));
                let taken =
                    views.iter().zip(&cut).rposition(|(run, &c)| run[..c].last() == Some(&v));
                assert!(left.zip(taken).is_none_or(|(l, t)| t <= l), "{:?} rank {}", lens, r);
            }
        }
    }
}

/// The pieces through the engine's entry (letters `K`, `KK`, `KKK`, with `Q`): sorted on
/// 1 to 16 threads, both sides of the largest array they take.
#[cfg(feature = "voracious_multithread")]
#[test]
fn gargantua_pieces_by_letters() {
    let mut rng = Rng(4242);
    for name in [
        "a24slmgbonewARMK",
        "a24slmgbonewARMKK",
        "a24slmgbonewARMKKK",
        "a24slmgbonewARMKQ",
        "a24slmgbonewARMKKKQ",
    ] {
        let cfg = Config::parse(name).unwrap();
        for (n, t) in [(1_000usize, 2usize), (200_000, 4), (333_333, 7), (1_000_000, 16)] {
            let keys: Vec<u32> = (0..n).map(|i| (rng.next() >> (i % 40)) as u32).collect();
            let mut want = keys.clone();
            want.sort_unstable();
            let mut got = keys.clone();
            sort_mt_cfg(&mut got, t, cfg, true);
            assert!(got == want, "{} n {} t {}", name, n, t);
        }
    }
}

// ---- the buckets sorted again by every thread (letter A) ----

/// `gather::alone`: a thread's share up to the largest bucket kept whole,
/// four even shares of the array past it, a slot at least.
#[test]
fn gargantua_alone_sizes() {
    use super::gather::{alone, whole_bytes};
    let whole = whole_bytes() / 4;
    assert_eq!(alone::<u32>(whole, 64, 4, 0, BUCKETS), whole / 4);
    assert_eq!(alone::<u32>(100 * whole, 64, 4, 0, BUCKETS), 4 * (100 * whole).div_ceil(256));
    assert_eq!(alone::<u32>(16 * whole, 64, 4, 0, BUCKETS), whole);
    assert_eq!(alone::<u32>(100, 64, 4, 0, BUCKETS), 64);
    // Capped: the same up to `GATHER_MAX` bytes, that beyond, whatever the array and
    // the threads; a slot at least.
    let max = super::gather::GATHER_MAX;
    let cap = max / size_of::<u32>();
    assert_eq!(alone::<u32>(whole, 64, 4, max, BUCKETS), whole / 4);
    assert_eq!(alone::<u32>(16 * whole, 64, 4, max, BUCKETS), whole);
    assert_eq!(alone::<u32>(64 * cap, 64, 4, max, BUCKETS), cap);
    assert_eq!(alone::<u32>(64 * cap + 256, 64, 4, max, BUCKETS), cap);
    // Arrays as large as can be (a 32-bit target has no 2^40 keys).
    let huge = usize::MAX / 16;
    assert_eq!(alone::<u32>(huge, 64, 192, max, BUCKETS), cap);
    assert_eq!(alone::<u64>(huge, 64, 192, max, BUCKETS), cap / 2);
    assert_eq!(alone::<u32>(huge, 2 * cap, 192, max, BUCKETS), 2 * cap);
    assert_eq!(alone::<u32>(1 << 20, 64, 4, 4096, BUCKETS), 1024);
    // No cap asked: none, or with `uneven` two even shares (n / 256) once they are as
    // many bytes as `GATHER_MAX`; a cap asked stays.
    use super::gather::gathered_max;
    assert_eq!(
        (
            gathered_max::<u32>(0, false, 1 << 30, BUCKETS),
            gathered_max::<u32>(max, false, 9, BUCKETS)
        ),
        (0, max)
    );
    assert_eq!(
        (
            gathered_max::<u32>(max, true, 1 << 30, BUCKETS),
            gathered_max::<u32>(0, true, 1 << 20, BUCKETS)
        ),
        (max, 0)
    );
    assert_eq!(gathered_max::<u32>(0, true, 1 << 30, BUCKETS), 2 * (1 << 22) * 4);
    assert_eq!(gathered_max::<u64>(0, true, 1 << 30, BUCKETS), 2 * (1 << 22) * 8);
    assert_eq!(gathered_max::<u32>(0, true, 128 * cap, BUCKETS), max);
    assert_eq!(gathered_max::<u32>(0, true, 128 * cap - 256, BUCKETS), 0);
    assert_eq!(gathered_max::<u32>(0, true, 128 * cap + 256, BUCKETS), max + 8);
}

/// Keys whose buckets are uneven at every level.
fn uneven(n: usize, seed: u64) -> Vec<(&'static str, Vec<u64>)> {
    let mut rng = Rng(seed);
    let mut keys = |f: fn(u64, u64) -> u64| -> Vec<u64> {
        (0..n).map(|_| f(rng.next(), rng.next())).collect()
    };
    vec![
        ("a value for half of the keys", keys(|a, b| if b % 2 == 0 { 1 << 30 } else { a })),
        ("each bit half as often", keys(|a, b| a >> 32 >> (b % 32))),
        ("a dense low range and the rest", keys(|a, b| if b % 8 > 0 { a % 1000 } else { a })),
        ("one key apart", keys(|a, b| if b % 5000 == 0 { a } else { 0xF00D_0000 + a % 70_000 })),
        ("two dense ranges", keys(|a, b| ((b % 2) << 31) + a % 100_000)),
        ("one low bit", keys(|a, _| a % 2)),
        ("nested", keys(|a, b| a >> 32 & (u64::MAX >> (32 + 8 * (b % 4))))),
    ]
}

/// The whole sort on uneven buckets, slots of 16 keys (audited after every
/// pass) then the default ones.
#[test]
fn gargantua_again_uneven() {
    for t in [1, 2, 5, 8] {
        for n in [2, 300, 5_000, 40_000, 600_000] {
            for (name, keys) in uneven(n, (n + t) as u64) {
                let mut want = keys.clone();
                want.sort_unstable();
                let variants = [
                    "a24slmgbonewA",
                    "a24slmgbewA",
                    "umgeA",
                    "a24slmgbonewAR",
                    "a24slmgbonewAZ",
                    "a24slmgbonewAZC",
                    "a24slmgbonewAM",
                    "capped",
                    "resplit",
                    "a24slmgbonewARUS",
                    "a24slmgbonewARU",
                    "a24slmgbonewARME",
                    "a24slmgboewARMEE",
                    "a24slmgboewARMEEQ",
                    "a24slmgboewARMEG",
                    "a24slmgboewARMEGQ",
                    "a24slmgboewARMEGW",
                    "a24slmgboewARMEGWW",
                    "a24slmgboewARMEGWWW",
                    "a24slmgboewARMEGWWWW",
                ];
                for variant in variants {
                    // The cap brought down to 2 KiB, so that buckets of these arrays pass it.
                    let capped = Config { capped: 2 << 10, ..Config::MT };
                    // The same, its medium buckets split again on their way home.
                    let named = match variant {
                        "resplit" => Config { resplit: true, ..capped },
                        _ => capped,
                    };
                    let cfg = Config::parse(variant).unwrap_or(named);
                    let mut got = keys.clone();
                    let (_, errors) = sort_mt_audited(&mut got, 16, 4, t, cfg);
                    assert!(
                        errors.is_empty(),
                        "{} {} n {} t {}: {:?}",
                        variant,
                        name,
                        n,
                        t,
                        errors
                    );
                    assert!(got == want, "{} {} n {} t {}", variant, name, n, t);
                    let mut got: Vec<u32> = keys.iter().map(|&k| k as u32).collect();
                    let mut want = got.clone();
                    want.sort_unstable();
                    sort_mt_cfg(&mut got, t, cfg, true);
                    assert!(got == want, "u32 {} {} n {} t {}", variant, name, n, t);
                }
            }
        }
    }
}

/// The variants of the first split in 512 to 4096 buckets.
const WIDE: [&str; 7] = [
    "a24slmgbonewARUTT",
    "a24slmgbonewARUTTT",
    "a24slmgbonewARUTTTT",
    "a24slmgbonewARUTTTTT",
    "a24slmgbonewARMTTTTT",
    "a24slmgbewATTTT",
    "a24slvmgbonewARUTTTTT",
];

/// `keys` sorted as `want` by every variant of `WIDE`, audited on slots of 16 keys, then on
/// the default ones.
fn check_wide<T: Key>(name: &str, keys: &[T], t: usize) {
    let mut want = keys.to_vec();
    want.sort_unstable_by_key(|k| k.high(0));
    let same = |got: &[T]| got.iter().zip(&want).all(|(a, b)| a.high(0) == b.high(0));
    for variant in WIDE {
        let cfg = Config::parse(variant).unwrap();
        let mut got = keys.to_vec();
        let (_, errors) = sort_mt_audited(&mut got, 16, 4, t, cfg);
        assert!(errors.is_empty(), "{variant} {name} n {} t {t}: {errors:?}", keys.len());
        assert!(same(&got), "{variant} {name} n {} t {t}", keys.len());
        let mut got = keys.to_vec();
        sort_mt_cfg(&mut got, t, cfg, true);
        assert!(same(&got), "{variant} {name} n {} t {t}, slots of the size", keys.len());
    }
}

/// The first split in more buckets than 256: every type, even and uneven keys, a value that
/// holds half of them (counted apart), arrays of fewer keys than buckets.
#[test]
fn gargantua_wide_split() {
    for t in [1, 2, 5, 8] {
        for n in [2, 300, 5_000, 40_000, 400_000] {
            let mut rng = Rng((n * t) as u64);
            let mut shapes = uneven(n, (n + t) as u64);
            shapes.push(("even", (0..n).map(|_| rng.next()).collect()));
            for (name, keys) in shapes {
                check_wide(name, &keys, t);
                check_wide(name, &keys.iter().map(|&k| k as u32).collect::<Vec<_>>(), t);
                if t == 5 {
                    check_wide(name, &keys.iter().map(|&k| k as i32).collect::<Vec<_>>(), t);
                    check_wide(name, &keys.iter().map(|&k| k as i64).collect::<Vec<_>>(), t);
                    let mut floats: Vec<f32> =
                        keys.iter().map(|&k| f32::from_bits(k as u32)).collect();
                    check_wide(name, super::float::of_f32(&mut floats), t);
                    let mut doubles: Vec<f64> = keys.iter().map(|&k| f64::from_bits(k)).collect();
                    check_wide(name, super::float::of_f64(&mut doubles), t);
                }
            }
        }
    }
}

/// The floats and the integers whose first split is on their magnitude (`Key::form`): between
/// 0 and 1, around 0, in a bell, with some that are not numbers; of every magnitude.
#[test]
fn gargantua_wide_split_magnitudes() {
    let mut rng = Rng(12);
    let mut unit = move || (rng.next() >> 11) as f64 / (1u64 << 53) as f64;
    let shapes: [(&str, fn(f64, f64) -> f64); 5] = [
        ("0 to 1", |a, _| a),
        ("around 0", |a, _| 2.0 * a - 1.0),
        ("a bell", |a, b| (-2.0 * (a + 1e-300).ln()).sqrt() * (std::f64::consts::TAU * b).cos()),
        ("not numbers", |a, b| if b < 0.05 { f64::NAN } else { a }),
        ("every magnitude", |a, b| (a * 60.0).exp2() * (1.0 + b)),
    ];
    for (name, of) in shapes {
        for n in [5_000, 300_000] {
            let mut f64s: Vec<f64> = (0..n).map(|_| of(unit(), unit())).collect();
            let mut f32s: Vec<f32> = f64s.iter().map(|&x| x as f32).collect();
            check_wide(name, &f64s.iter().map(|&x| x as u64).collect::<Vec<_>>(), 5);
            check_wide(name, &f64s.iter().map(|&x| x as i64).collect::<Vec<_>>(), 5);
            check_wide(name, &f32s.iter().map(|&x| x as u32).collect::<Vec<_>>(), 5);
            check_wide(name, super::float::of_f64(&mut f64s), 5);
            check_wide(name, super::float::of_f32(&mut f32s), 5);
        }
    }
}

/// The large buckets of floats split on their magnitude, each sorted from the bit from which its
/// own keys are equal: of keys of both signs, two thirds in the few largest exponents, the
/// others far under the window of exponents share the value next to 0 of their side, with
/// nothing equal among them.
#[test]
fn gargantua_wide_far_magnitudes() {
    for (n, seed) in [(60_000, 5), (231_176, 6), (400_000, 7)] {
        let mut rng = Rng(seed);
        // The exponents near the largest one, `top`, or from 1 to `far`.
        let mut key = |top: u64, far: u64| {
            let (r, low) = (rng.next(), rng.next() >> 12);
            let exponent = if r % 100 < 64 { top - (r >> 8) % 4 } else { 1 + (r >> 8) % far };
            (r >> 63, exponent, low)
        };
        let double = |(sign, exponent, low)| f64::from_bits(sign << 63 | exponent << 52 | low);
        let float = |(sign, exponent, low): (u64, u64, u64)| {
            f32::from_bits((sign << 31 | exponent << 23 | low >> 29) as u32)
        };
        let mut doubles: Vec<f64> = (0..n).map(|_| double(key(1023, 900))).collect();
        let mut floats: Vec<f32> = (0..n).map(|_| float(key(127, 90))).collect();
        for t in [2, 8] {
            check_wide("far under", super::float::of_f64(&mut doubles), t);
            check_wide("far under", super::float::of_f32(&mut floats), t);
        }
    }
}

/// `magnitude::pays` compares shares of the sample and of the array: the answer is the same for
/// an array of any size, up to the largest there is.
#[test]
fn gargantua_magnitude_pays_any_size() {
    let mut rng = Rng(41);
    let mut answers = [0, 0];
    for bits in [0, 20, 40, 60] {
        let mut key = |_| rng.next() >> (rng.next() % (bits + 1)) as u32;
        let sample: Vec<u64> = (0..1024).map(&mut key).collect();
        let of = |n: usize| super::magnitude::pays(&sample, 56, n / 64, n, 1);
        assert_eq!(of(1 << 20), of(1 << (usize::BITS - 2)), "{} bits", bits);
        answers[of(1 << 20) as usize] += 1;
    }
    assert!(answers[0] > 0 && answers[1] > 0, "{:?}", answers);
}

/// The wide splits on a calling thread with the stack of the main thread on Windows, 1 MiB: the
/// tables of 4096 buckets are not on it, whatever the level the sort calls itself at (keys
/// that share a byte, most of them the next one too and so on).
#[test]
fn gargantua_wide_split_small_stack() {
    let work = || {
        let keys =
            |i: u64| u64::MAX << (8 * (i % 8)) | (i.wrapping_mul(0x9E37_79B9_7F4A_7C15) >> 32);
        check_wide("nested", &(0..200_000).map(keys).collect::<Vec<u64>>(), 4);
    };
    let thread = std::thread::Builder::new().stack_size(1 << 20).spawn(work).unwrap();
    thread.join().unwrap();
}

/// What depends on the number of buckets: the digit of the keys, the lowest one that covers a
/// span, the order of the buckets, the slots, the largest bucket gathered.
#[test]
fn gargantua_wide_digits() {
    use super::top::{Digit, Span};
    let key = 0xFEDC_BA98u32;
    assert_eq!((key.digit_of::<256>(24), key.digit_of::<4096>(20)), (0xFE, 0xFED));
    assert_eq!((key.digit_of::<512>(23), key.digit_of::<1024>(0)), (0x1FD, 0x298));
    let span = Span::of(0u32, u32::MAX);
    let shifts = [256, 512, 1024, 2048, 4096].map(|b| Digit::of_span_in(span, b).unwrap().shift);
    assert_eq!(shifts, [24, 23, 22, 21, 20]);
    // The keys start inside a value of the digit and end inside the one before: the order starts
    // from that of the smallest.
    let around = Digit::of_span_in(Span::of(0x7FFF_FFFFu32, 0x8000_0FFE), 4096).unwrap();
    assert_eq!((around.shift, around.first), (0, 0xFFF));
    assert_eq!(Digit::of_span_in(Span::of(5u32, 5), 4096), None);
    let order: Vec<usize> = super::digits::from_first(4095, 4096).collect();
    assert_eq!((order.len(), order[0], order[1], order[4095]), (4096, 4095, 0, 4094));
    assert_eq!((a0(1 << 20, 4096), a0(10, 4096)), (4097, 11));
    assert_eq!(aux_gather(1 << 20, 4, 4096, 4), 4 * 4097 + 21);
    let (n, whole) = (1usize << 28, super::gather::whole_bytes() / 4);
    use super::gather::{alone, gathered_max};
    assert_eq!(alone::<u32>(n, 64, 16, 0, 4096), whole.max(4 * (n / 4096)));
    assert_eq!(gathered_max::<u32>(0, true, n, 4096), 0, "two shares under `GATHER_MAX`");
    assert_eq!(gathered_max::<u32>(0, true, 8 * n, 4096), 2 * (8 * n / 4096) * 4);
}

/// `packets`: a packet fits in half of a core's share of the caches, or in its L2; the buffers
/// in that half too; five machines, their largest arrays measured.
#[test]
fn gargantua_packets_rule() {
    use super::packets::{buckets, Caches};
    let mb = |x: f64| (x * 1048576.0) as usize;
    let of = |share, own, narrow_whole| Caches { share: mb(share), own: mb(own), narrow_whole };
    let (ryzen, m2, snapdragon) = (of(4.0, 0.5, false), of(4.0, 0.0, false), of(3.0, 0.0, false));
    let (ultra, haswell) = (of(2.0, 2.0, true), of(1.5, 0.25, true));
    let packets = [ryzen, m2, snapdragon, ultra, haswell].map(|c| c.packet());
    assert_eq!(packets, [2.0, 2.0, 1.5, 2.0, 0.75].map(mb));
    // A 32-bit target holds fewer bytes than these arrays.
    let million =
        |c: Caches, n: usize, key: usize| c.packets((n * key).saturating_mul(1_000_000), key, 512);
    let (large, most) = (cfg!(target_pointer_width = "64"), usize::MAX);
    assert!(large || million(ryzen, 9000, 8) == ryzen.packets(most, 8, 512));
    if large {
        assert_eq!([100, 268, 1000, 2000].map(|n| million(ryzen, n, 4)), [256, 512, 2048, 4096]);
        assert_eq!([30, 100, 268, 1000].map(|n| million(m2, n, 8)), [256, 512, 1024, 4096]);
        assert_eq!([100, 268, 500, 4000].map(|n| million(snapdragon, n, 4)), [
            256, 1024, 2048, 2048
        ]);
        assert_eq!([100, 268, 1000, 9000].map(|n| million(ultra, n, 8)), [512, 1024, 2048, 2048]);
        assert_eq!([100, 9000].map(|n| million(ultra, n, 4)), [256, 256]);
        assert_eq!([30, 100, 9000].map(|n| million(haswell, n, 8)), [512, 1024, 1024]);
    }
    // Caches so small that nothing fits, an array of no key.
    let tiny = Caches { share: 0, own: 0, narrow_whole: false };
    assert_eq!((tiny.packets(1 << 30, 8, 512), ryzen.packets(0, 8, 512)), (256, 256));
    // The number asked for, and the cases that keep 256: no wider digit, a low memory, few keys
    // (the sample that tells how they fill the packets is then not read).
    let few = [0u64; 9];
    let of = |name: &str, wider| buckets(Config::parse(name).unwrap(), &few, 56, wider);
    let named = ["a2T", "a2TT", "a2TTTTT", "a2MTTTTT"].map(|name| of(name, true));
    assert_eq!(named, [256, 512, 4096, 4096]);
    assert_eq!([of("a2M", true), of("a2", true), of("a2TTTTT", false)], [256; 3]);
    use super::packets::{asked, given};
    let of = |name: &str, wider| given(Config::parse(name).unwrap(), wider);
    assert_eq!([of("a2M", true), of("a2TTTTT", false), of("a2", true)], [
        Some(256),
        Some(256),
        None
    ]);
    assert_eq!((given(Config::mt(true), true), given(Config::mt(false), true)), (Some(256), None));
    let (cfg, huge) = (Config::MT, usize::MAX / 8);
    assert_eq!(asked::<u64>(cfg, 1 << 20, || panic!("a sample for nothing")), 256);
    let most = asked::<u64>(cfg, huge, || huge);
    assert!(most.is_power_of_two() && (256..=4096).contains(&most));
}

/// `packets::crowded_bytes`: the array's bytes for keys split on their value, twice as many or so
/// for floats between 0 and 1 split on their magnitude (half of the window's values), four
/// times at most (one value of the digit for all, but the frequent keys left out).
#[test]
fn gargantua_crowded_packets() {
    use super::packets::crowded_bytes;
    use super::{float, magnitude};
    let mut rng = Rng(3);
    let even: Vec<u64> = (0..1 << 20).map(|_| rng.next()).collect();
    assert_eq!(crowded_bytes(&even, 56), 8 << 20);
    let mut unit: Vec<f64> = even.iter().map(|&k| (k >> 11) as f64 / (1u64 << 53) as f64).collect();
    let keys = float::of_f64(&mut unit);
    let form = float::F64::form(&super::top::sample_of(keys, 4096), 56, 1, keys.len(), 8);
    let bytes = crowded_bytes(magnitude::of(keys), form.expect("floats in a window"));
    assert!((14 << 20..19 << 20).contains(&bytes), "{} bytes", bytes);
    // Integers of one magnitude: a few values of the digit.
    let mut near: Vec<u64> = even.iter().map(|k| (1 << 40) + (k >> 34)).collect();
    assert_eq!(crowded_bytes(magnitude::of(&mut near), 1), 4 * (8 << 20));
    let mut none: Vec<u64> = Vec::new();
    assert_eq!(crowded_bytes(magnitude::of(&mut none), 1), 0);
}

/// The slots of a split in more than 256 buckets: of 8 KiB on pages of 4 KiB, whole ones on the
/// pages of 16 KiB; never under a page of 4 KiB, or over the variant's.
#[test]
fn gargantua_wide_slots() {
    use super::slot_keys_on;
    let (n, small, large) = (1usize << 31, 4 << 10, 16 << 10);
    let of = |buckets, page| slot_keys_on::<u32>(Config::MT, n, 16, buckets, page);
    assert_eq!([of(256, small), of(512, small), of(4096, small)], [4096, 2048, 2048]);
    assert_eq!([of(256, large), of(4096, large)], [4096, 4096]);
    assert_eq!(slot_keys_on::<u64>(Config::MT, n, 16, 4096, small), 1024);
    assert_eq!(slot_keys_on::<u32>(Config::MT, 1 << 20, 16, 4096, small), 1024);
    let short = Config::parse("a24slmgbonewARUk").unwrap();
    assert_eq!(slot_keys_on::<u32>(short, n, 16, 4096, small), 1024);
}

/// Runs `work` on a thread of its own, and panics if it takes a minute: it waits for ever.
fn in_time(what: &str, work: impl FnOnce() + Send + 'static) {
    let (done, wait) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        work();
        let _ = done.send(());
    });
    let ended = wait.recv_timeout(std::time::Duration::from_secs(60));
    assert!(ended.is_ok(), "{}: {:?}", what, ended);
}

/// The most slots of `k` keys in use at once in a gather of `parts` (`Source::taken`) by `t`
/// threads that advance in a random order: those of the slices not read yet, and the homes
/// written, among the `full` slots of the array.
fn most_in_use(
    parts: &[(usize, Vec<usize>, bool)],
    k: usize,
    full: usize,
    t: usize,
    rng: &mut Rng,
) -> usize {
    let mut held: usize = parts.iter().map(|(_, slices, _)| slices.len()).sum();
    let (mut home, mut homes, mut most) = (vec![false; full], 0, held);
    let mut left = parts.iter().map(|(at, slices, whole)| {
        let slices = slices.clone().into_iter();
        (*at, slices, *whole)
    });
    let mut at_work: Vec<_> = left.by_ref().take(t).collect();
    while !at_work.is_empty() {
        let i = rng.next() as usize % at_work.len();
        let (at, slices, whole) = &mut at_work[i];
        // A part to sort is read whole, then written; another one slice by slice.
        let read = if *whole { slices.len() } else { slices.len().min(1) };
        let keys: usize = slices.by_ref().take(read).sum();
        held -= read;
        for slot in (*at..*at + keys).step_by(k).chain((*at + keys).checked_sub(1)) {
            let slot = slot / k;
            if slot < full && !std::mem::replace(&mut home[slot], true) {
                homes += 1;
            }
        }
        *at += keys;
        most = most.max(held + homes);
        if slices.len() == 0 {
            match left.next() {
                Some(next) => at_work[i] = next,
                None => drop(at_work.swap_remove(i)),
            }
        }
    }
    most
}

/// `aux_gather` and the order of `Source::chained_again`: a slot is always vacant, for a few large
/// buckets written home in parts between buckets of a few keys in every lot, on 1 to 16 threads.
/// With the parts taken by their length and a slot per bucket and lot, as before, some of these
/// arrays need more slots than there are.
#[test]
fn gargantua_gather_slots_in_use() {
    use super::gather::Source;
    let (k, lots, mut rng, mut short) = (1024, 8, Rng(89), 0);
    let top = super::top::Digit { shift: 24, first: 0 };
    for round in 0..48 {
        let large = [5, 7, 7, 12][round % 4];
        let n = BUCKETS * (k * (1 + round % 3) + 1 + rng.next() as usize % 40);
        // Few keys in each bucket of each lot, the others in the large buckets.
        let mut counts = vec![vec![0; BUCKETS]; lots];
        let few = 6 * lots * BUCKETS;
        (0..few).for_each(|_| counts[rng.next() as usize % lots][rng.next() as usize % 256] += 1);
        let shares: Vec<usize> = (0..lots * large).map(|_| 90 + rng.next() as usize % 21).collect();
        let (all, mut rest) = (shares.iter().sum::<usize>(), n - few);
        for (i, share) in shares.iter().enumerate() {
            let keys = if i + 1 < shares.len() { (n - few) * share / all } else { rest };
            counts[i % lots][i / lots * 37 % 256] += keys;
            rest -= keys;
        }
        let ids = |keys: &usize| (0..keys.div_ceil(k) as u32).collect::<Vec<_>>();
        let chains: Vec<Vec<_>> = counts.iter().map(|c| c.iter().map(ids).collect()).collect();
        let rows: Vec<_> =
            chains.iter().zip(&counts).map(|(c, n)| (c.as_slice(), n.as_slice())).collect();
        let mut end = 0;
        let bucket = |d: usize| {
            let moved = counts.iter().map(|c| c[d]).sum::<usize>();
            end += moved;
            Bucket::new(end - moved, moved, 0u32, 0)
        };
        let buckets: Vec<_> = (0..BUCKETS).map(bucket).collect();
        let mut keys = vec![0u32; n];
        let slots = Slots::new(&mut keys, 0, k.trailing_zeros(), 3);
        let most = 4 * n.div_ceil(BUCKETS);
        let source = Source::chained(&slots.space(), &rows, &buckets, top, most, None);
        let (mut parts, full) = (source.taken(), slots.full());
        // Those only written home first, from the end of the array to its start.
        let moved = parts.iter().take_while(|(.., sort)| !sort).count();
        assert!(moved > large && parts[moved..].iter().all(|(.., sort)| *sort));
        assert!(parts[..moved].windows(2).all(|two| two[0].0 > two[1].0), "round {}", round);
        for t in [1, 3, 8, 16] {
            let used = most_in_use(&parts, k, full, t, &mut rng);
            let there = full + aux_gather(n, lots, BUCKETS, t);
            assert!(used < there, "round {} t {}: {} slots of {}", round, t, used, there);
        }
        parts.sort_by_key(|(_, slices, _)| std::cmp::Reverse(slices.iter().sum::<usize>()));
        let used = most_in_use(&parts, k, full, 1, &mut rng);
        short += (used > full + lots * a0(n, BUCKETS) + 2) as usize;
    }
    assert!(short > 0, "these arrays never ran out of slots");
}

/// The threads waited for ever on arrays of this size (64 MiB, one key over whole slots per even
/// share), in 7 clusters and a few far keys (`aux_gather`): one sort in three, on 5 and on 8
/// threads, before the correction.
#[test]
fn gargantua_gather_vacant() {
    let n = BUCKETS * 4096 * 16 + 1;
    for (seed, t) in (1..=12).zip([8, 5].iter().copied().cycle()) {
        in_time("clusters", move || {
            let mut rng = Rng(seed);
            let mut key = |i: usize| match (rng.next(), i % (n / 12_288)) {
                (r, 0) => r as u32,
                (r, _) => (((r >> 40) % 7 * 37 + 5) << 24) as u32 | r as u32 >> 8,
            };
            let mut keys: Vec<u32> = (0..n).map(&mut key).collect();
            let sum =
                |keys: &[u32]| keys.iter().map(|&k| k as u64 * k as u64 % 65_521).sum::<u64>();
            let want = sum(&keys);
            sort_mt_cfg(&mut keys, t, Config::parse("a24slmgboneAU").unwrap(), true);
            assert!(keys.is_sorted() && sum(&keys) == want);
        });
    }
}

/// `apart::values` for a digit of 4096 values: the most frequent key of each one.
#[test]
fn gargantua_wide_values() {
    use super::apart::values;
    let keys: Vec<u32> = (0..256).map(|i| if i % 2 == 0 { 0xABC_00007 } else { i << 20 }).collect();
    let got = values::<_, 4096>(keys, 20).unwrap();
    assert_eq!((got.len(), got[0xABC]), (4096, 0xABC_00007));
    assert!(got.iter().enumerate().all(|(d, v)| d == 0xABC || v.digit_of::<4096>(20) != d));
}

/// `mt::by_all`: past a thread's share of the work left, and two lots' worth of keys when the
/// lots are fitted (`w`); never on one thread.
#[test]
fn gargantua_by_all_limits() {
    use super::mt::by_all;
    let plain = Config::parse("a24slmgbeA").unwrap();
    let fitted = Config::parse("a24slmgbewA").unwrap();
    let of = |m, work, t| by_all::<u32>(plain, m, work, t);
    assert!(!of(250, 1000, 4) && of(251, 1000, 4));
    assert!(!of(1000, 1000, 1) && !of(100, 100, 1));
    // Small, but over a share of what is left to do.
    assert!(!of(50, 200, 4) && of(51, 200, 4) && of(1, 1, 4));
    let lot = 256 * 4096 / 4; // keys of one lot
    assert!(by_all::<u32>(fitted, 2 * lot, 2 * lot, 4));
    assert!(!by_all::<u32>(fitted, 2 * lot - 1, 2 * lot, 4), "one lot only");
}

/// `leaves::sort_ranges`: the ranges sorted, the keys between them untouched.
#[test]
fn gargantua_sort_ranges() {
    let keys: Vec<u32> = (0..1000).rev().collect();
    let at = [0..3, 3..3, 10..200, 200..201, 900..1000].map(|range| (range, ()));
    let mut want = keys.clone();
    at.iter().for_each(|(r, _)| want[r.clone()].sort_unstable());
    for t in [1, 4] {
        let mut got = keys.clone();
        with(t, |crew| super::leaves::sort_ranges(&mut got, &at, crew, |_, _| panic!("small")));
        assert_eq!(got, want);
        let none: [(std::ops::Range<usize>, ()); 0] = [];
        with(t, |crew| super::leaves::sort_ranges(&mut got, &none, crew, |_, _| panic!("none")));
        assert_eq!(got, want);
    }
}

/// Under Miri: a bucket over a thread's share, written home unsorted then
/// sorted again by the two threads (the shift found by the scan: one key alone
/// has the top bits), and ranges sorted in place by one thread each.
#[test]
fn miri_gargantua_again() {
    let mut rng = Rng(71);
    let mut keys: Vec<u64> = (0..300)
        .map(|i| {
            let low = rng.next() % 1000;
            if i % 4 == 0 {
                rng.next() >> 20
            } else {
                low
            }
        })
        .collect();
    keys[151] = 1 << 50;
    let mut want = keys.clone();
    want.sort_unstable();
    sort_mt_with(&mut keys, 16, 4, 2, Config::parse("a24slmgbonA").unwrap(), true);
    assert_eq!(keys, want);

    let mut keys: Vec<u32> = (0..60).rev().collect();
    let at = [2..20, 20..21, 40..60].map(|range| (range, ()));
    with(2, |crew| super::leaves::sort_ranges(&mut keys, &at, crew, |_, _| panic!("small")));
    let of = |r: std::ops::Range<u32>| r.collect::<Vec<u32>>();
    assert_eq!(keys[2..20], of(40..58));
    assert_eq!(keys[21..40], (20..39).rev().collect::<Vec<u32>>());
    assert_eq!(keys[40..], of(0..20));
}

/// `plateaus`: long ones listed and sorted, in any order, up, down or all
/// equal; short ones and random keys refused, untouched; lengths around the
/// blocks and the least; sizes around the smallest looked at.
#[test]
fn gargantua_plateaus() {
    use super::plateaus::{find, probed, settled};
    let mut rng = Rng(127);
    let smallest = 64 * 32;
    let made = |n: usize, len: usize, key: &mut dyn FnMut(usize) -> u64| -> Vec<u64> {
        let mut keys = Vec::with_capacity(n);
        while keys.len() < n {
            let k = key(keys.len() / len);
            keys.resize(n.min(keys.len() + len), k);
        }
        keys
    };
    for t in [1, 4] {
        for n in [0, 1, smallest - 1, smallest, smallest + 1, 100_000] {
            for len in [1, 15, 16, 17, 64, 65, 1000, 200_000] {
                for way in 0..4 {
                    let keys = made(n, len, &mut |i| match way {
                        0 => rng.next(),
                        1 => i as u64,
                        2 => (n - i) as u64,
                        _ => i as u64 % 3,
                    });
                    let mut want = keys.clone();
                    want.sort_unstable();
                    let mut got = keys.clone();
                    let done = with(t, |crew| settled(&mut got, crew));
                    let case =
                        format!("{} keys, plateaus of {}, way {}, {} threads", n, len, way, t);
                    assert!(got == if done { want } else { keys }, "{}", case);
                    // The threads' parts cut plateaus: only long ones for sure.
                    assert!(done || n < smallest || len < 1000, "refused: {}", case);
                    assert!(!done || n >= smallest && len >= 16, "taken: {}", case);
                }
            }
        }
        let keys = made(100_000, 1000, &mut |i| i as u64 * 7 % 50);
        assert!(probed(&keys) && !probed(&keys[..100]));
        let list = with(t, |crew| find(&keys, crew)).expect("long plateaus");
        let again: Vec<u64> = list.iter().flat_map(|&(k, len)| vec![k; len]).collect();
        assert!(again == keys, "the list holds the keys, in order");
    }
}

/// The adversary of the search for plateaus: refused late or at once, sorted
/// all the same.
#[test]
fn gargantua_plateaus_adversary() {
    for n in [2048, 5000, 100_000, 1_000_000] {
        for (name, keys) in crate::adversarial::plateau_probes(n, 32, 5) {
            let keys: Vec<u32> = keys.iter().map(|&k| k as u32).collect();
            assert!(super::plateaus::probed(&keys), "{} n {}: not deceived", name, n);
            let mut want = keys.clone();
            want.sort_unstable();
            let mut got = keys.clone();
            let done = with(4, |crew| super::plateaus::settled(&mut got, crew));
            assert!(got == if done { want.clone() } else { keys }, "{} n {}", name, n);
            assert!(!done || n < 100_000, "{} n {}: short plateaus taken", name, n);
            sort_mt_cfg(&mut got, 4, Config::parse("a24slmgbonewA").unwrap(), true);
            assert!(got == want, "{} n {}", name, n);
        }
    }
}

/// `leaves::sort_ranges`: the ranges over the caches, and those alone, go to the
/// sort given for them, with what came with them.
#[test]
fn gargantua_sort_ranges_over_caches() {
    use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};
    let _l2 = crate::testing::ForcedCache::new(64 << 10);
    let whole = super::gather::whole_bytes() / 8;
    let mut keys: Vec<u64> = (0..3 * whole as u64 + 1).rev().collect();
    let mut want = keys.clone();
    let at = [(0..whole, 1), (whole..2 * whole + 1, 2), (2 * whole + 1..3 * whole + 1, 3)];
    at.iter().for_each(|(r, _)| want[r.clone()].sort_unstable());
    let calls = AtomicUsize::new(0);
    with(3, |crew| {
        super::leaves::sort_ranges(&mut keys, &at, crew, |part, which| {
            assert_eq!((part.len(), which), (whole + 1, 2));
            calls.fetch_add(1, Relaxed);
            part.sort_unstable();
        })
    });
    assert!(keys == want && calls.into_inner() == 1);
}

/// `magnitude::pays`: keys over many magnitudes, not even ones nor those of one
/// magnitude, nor when no bucket is too large.
#[test]
fn gargantua_magnitude_pays() {
    use super::magnitude::pays;
    let (mut rng, n) = (Rng(93), 1 << 20);
    let mut of = |key: fn(u64, u64) -> u64| -> Vec<u64> {
        (0..256).map(|_| key(rng.next(), rng.next())).collect()
    };
    let (spread, even) = (of(|x, y| x >> (y % 64)), of(|x, _| x));
    let one = of(|x, _| x | 1 << 63);
    let most = n / 32;
    let half = of(|x, _| x >> 1 | (x & 1) << 63); // two halves: a value of the byte holds few
    let ends = of(|x, y| if y % 2 == 0 { x >> 44 } else { !(x >> 44) }); // one end split only
    let ends: Vec<u32> =
        ends.iter().map(|&k| if k >> 63 == 0 { k as u32 } else { !(!k as u32) }).collect();
    for t in [1, 2, 16] {
        assert!(pays(&spread, 56, most, n, t) && !pays(&spread, 56, n, n, t));
        assert!(!pays(&even, 56, most, n, t) && !pays(&one, 56, most, n, t));
        assert!(!pays(&half, 56, most, n, t) && !pays::<u64>(&[], 56, 1, 1, t));
        assert_eq!(pays(&ends, 24, most, n, t), t == 1, "{} threads", t);
    }
}

/// End to end: keys over many magnitudes, small values repeated (their buckets,
/// all equal, too large to be gathered), the adversary of the choice; u32
/// and u64, one thread and four, caches forced small and as they are.
#[test]
fn gargantua_magnitude_sorted() {
    fn check<T: Key + std::fmt::Debug>(name: &str, keys: &[T]) {
        let mut want = keys.to_vec();
        want.sort_unstable();
        for t in [1, 4] {
            let mut got = keys.to_vec();
            sort_mt_cfg(&mut got, t, Config::parse("a24slmgbonewA").unwrap(), true);
            assert!(got == want, "{} {} keys, t {}", name, keys.len(), t);
        }
    }
    fn cases(n: usize) {
        let mut rng = Rng(95);
        let spread: Vec<u64> = (0..n).map(|_| rng.next() >> (rng.next() % 64)).collect();
        let small: Vec<u64> = spread.iter().map(|&k| if k % 3 == 0 { k % 7 } else { k }).collect();
        let sampled = crate::adversarial::magnitude_sampled(n, 64, 5);
        let sampled = sampled
            .iter()
            .map(|(name, a)| (*name, a.iter().map(|&k| k as u64).collect::<Vec<_>>()));
        for (name, keys) in vec![("spread", spread), ("small", small)].into_iter().chain(sampled) {
            check(name, &keys);
            check(name, &keys.iter().map(|&k| (k >> 32) as u32).collect::<Vec<_>>());
            check(name, &keys.iter().map(|&k| k as u32).collect::<Vec<_>>());
        }
    }
    cases(700_000);
    let _l2 = crate::testing::ForcedCache::new(64 << 10);
    vec![1500, 40_000, 300_000].into_iter().for_each(cases);
}

/// One thread, parts over the (small) caches: runs, a frequent value, both beside
/// disorder, every key in one group: sorted through `sort_alone`.
#[test]
fn gargantua_parts_over_caches() {
    let _l2 = crate::testing::ForcedCache::new(64 << 10);
    let (mut rng, n) = (Rng(97), 200_000usize);
    let mut of = |key: &dyn Fn(usize, u64) -> u64| -> Vec<u64> {
        (0..n).map(|i| key(i, rng.next())).collect()
    };
    let inputs = [
        of(&|i, x| if i < n / 2 { i as u64 } else { x }),
        of(&|_, x| if x % 40 == 0 { x } else { 7 << 40 }),
        of(&|i, x| (i / 50_000) as u64 % 2 * x + (i % 50_000) as u64),
        of(&|_, x| (5 << 60) | (x % (1 << 30))),
        of(&|i, x| if x % 50 == 0 { x } else { i as u64 * 1000 }),
    ];
    for (i, keys) in inputs.iter().enumerate() {
        let mut want = keys.clone();
        want.sort_unstable();
        for t in [1, 3] {
            let mut got = keys.clone();
            sort_mt_cfg(&mut got, t, Config::parse("a24slmgbonewA").unwrap(), true);
            assert!(got == want, "input {} t {}", i, t);
        }
    }
}

/// `chain::tables`: the threads of a count, one table each: more than those of one read of the
/// 32-bit keys (`count_bytes`); none where the window has too many values for the keys.
#[test]
fn gargantua_count_threads() {
    use super::dense::Window;
    use crate::pipelines::gargantua::chain::{count_bytes, table_bytes, tables};
    let keys = vec![1u32; 1 << 20];
    let bytes = size_of_val(&keys[..]);
    with(8, |crew| {
        let (read, most) = (crew.light(bytes), crew.light(keys.len() * count_bytes::<u32>()));
        assert!(read == 2 && most > read);
        // As many, or as many tables as this machine's caches hold.
        let (l2, cores) = (crate::cache::l2_bytes(), crate::cache::core_threads());
        let fit = super::dense::fitting(100 * 4, l2, crate::cache::l2_cores(), cores);
        let near = cores.div_ceil(crate::cache::l3_count().max(1));
        assert_eq!(tables(&keys, Window::exact(0, 99), crew), most.min(near).max(read).min(fit));
        // A table of 65 536 counters costs more than a thread's start, but on ARM.
        let many = crew.light_with(keys.len() * count_bytes::<u32>(), table_bytes(1 << 16));
        assert_eq!(many < most, !cfg!(target_arch = "aarch64"));
        assert!(tables(&keys, Window::exact(0, (1 << 16) - 1), crew) <= many.max(read));
        assert_eq!(tables(&keys, Window::exact(0, u32::MAX as u64), crew), 0);
        assert_eq!(tables(&keys[..1000], Window::exact(0, 99), crew), 1);
    });
}

/// `mt::settled_by_order`: arrays in order, in the reverse one, nearly so or in a few runs are
/// sorted, whatever the threads; keys in disorder are left, all there.
#[test]
#[cfg(feature = "voracious_multithread")]
fn gargantua_settled_by_order() {
    use super::arrays::of_narrow;
    use super::settled_by_order;
    let mut rng = Rng(353);
    let n = 40_000u32;
    let up: Vec<[u32; 3]> = (0..n).map(|i| [i / 100, i % 100, 7]).collect();
    let down = up.iter().rev().copied().collect::<Vec<_>>();
    let mut nearly = up.clone();
    (0..20).for_each(|_| nearly.swap(rng.next() as usize % 40_000, rng.next() as usize % 40_000));
    let runs = [&up[20_000..], &up[..20_000]].concat();
    let random: Vec<[u32; 3]> = (0..n).map(|_| [(); 3].map(|_| rng.next() as u32)).collect();
    let cases = [(&up, true), (&down, true), (&nearly, true), (&runs, true), (&random, false)];
    for (i, &(keys, ordered)) in cases.iter().enumerate() {
        let mut want = keys.clone();
        want.sort_unstable();
        for (t, low) in [(1, false), (2, true), (4, false)] {
            let mut got = keys.clone();
            let settled = settled_by_order(of_narrow(&mut got), t, Config::small(low));
            assert_eq!((settled, got.is_sorted()), (ordered, ordered), "case {} t {}", i, t);
            got.sort_unstable();
            assert!(got == want, "case {} t {}", i, t);
        }
    }
}

/// `mt::by_values`: which keys are counted at each turn. In a narrow window: before the
/// look at the order, not again after; in a wide one: after only; a value that holds
/// most keys, the others far apart: before, these left to the sort.
#[test]
fn gargantua_by_values_turns() {
    use super::dense::Window;
    use super::mt::Known;
    use crate::pipelines::gargantua::chain::{by_values, Turn};
    // The last window whose table lies in 32 KiB, the first that does not.
    let wide = [8190, 8191, 8192].map(|last| Window::exact(5, 5 + last).wide());
    assert_eq!(wide, [false, false, true]);
    let (n, mut rng) = (300_000, Rng(17));
    let mut made = |below: u64, rare: u64| -> Vec<u32> {
        (0..n).map(|_| if rng.next() % rare == 0 { rng.next() % below } else { 7 } as u32).collect()
    };
    let (narrow, wide, one) = (made(900, 1), made(60_000, 1), made(60_000, 20));
    // Sorted, how many keys were left to the sort.
    let turns = [
        (Turn::Before, [Some(0), None, Some(1)]),
        (Turn::After, [None, Some(0), Some(0)]),
        (Turn::Once, [Some(0), Some(0), Some(1)]),
    ];
    for (turn, answers) in turns {
        for (keys, answer) in [&narrow, &wide, &one].iter().zip(answers) {
            for t in [1, 3] {
                let (mut got, mut left) = (keys.to_vec(), 0);
                let done = with(t, |crew| {
                    by_values(&mut got, Known::from(32), turn, crew, &mut |others, _, _| {
                        others.sort_unstable();
                        left += 1;
                    })
                });
                assert_eq!(done.then_some(left), answer, "t {}", t);
                let mut want = keys.to_vec();
                if done {
                    want.sort_unstable();
                }
                assert!(got == want, "t {}", t);
            }
        }
    }
}

/// The trials `Q` (gathered buckets sorted by the vectorised quicksort) and `P` (buckets
/// written home then sorted there), whole sorts on several threads: 32-bit and 64-bit
/// keys, random and of few values (keys counted apart), against the standard sort.
#[test]
fn gargantua_quick_buckets() {
    for variant in ["a24slmgboewAQ", "a24slmgboewAQP", "a24slmgoewAQP"] {
        quick_buckets(super::Config::parse(variant).unwrap());
    }
}

/// `gargantua_quick_buckets` for one variant.
fn quick_buckets(cfg: super::Config) {
    let mut seed = 92u64;
    let mut next = move || {
        seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        (seed >> 11).wrapping_mul(0x9E37_79B9_7F4A_7C15)
    };
    for n in [300_000usize, 2_000_000] {
        for few in [false, true] {
            let draws: Vec<u64> = (0..n)
                .map(|_| if few { next() % 1000 * 0x0123_4567_89AB } else { next() })
                .collect();
            let mut narrow: Vec<u32> = draws.iter().map(|&d| (d >> 13) as u32).collect();
            let mut want = narrow.clone();
            want.sort_unstable();
            super::mt::sort_mt_cfg(&mut narrow, 4, cfg, true);
            assert!(narrow == want, "u32 {} keys, few {}", n, few);
            let mut wide: Vec<i64> = draws.iter().map(|&d| d as i64).collect();
            let mut want = wide.clone();
            want.sort_unstable();
            super::mt::sort_mt_cfg(&mut wide, 4, cfg, true);
            assert!(wide == want, "i64 {} keys, few {}", n, few);
        }
    }
}

/// The route trace counts only while it is watched: a route run while it is not leaves no
/// key of its own (other tests may sort meanwhile: only lower bounds are checked), one
/// run while it is counts its keys, and both return what their work returns; a step that
/// gives up counts no key.
#[test]
fn gargantua_routes_watched() {
    use super::routes::{on, taken, tried, watch, Route};
    let huge = usize::MAX / 4;
    assert_eq!(on(Route::Again, huge, || 7), 7);
    assert!(!tried(Route::Again, huge, || false));
    watch(true);
    assert_eq!(on(Route::Again, 5, || 9), 9);
    assert!(tried(Route::Again, 6, || true));
    assert!(!tried(Route::Again, huge, || false));
    let again = taken().into_iter().find(|&(name, ..)| name == "again").expect("counted");
    watch(false);
    assert!(again.1 >= 11 && again.1 < huge as u64, "keys counted: {}", again.1);
}
