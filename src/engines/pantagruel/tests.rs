//! Unit tests of the engine and of its pieces, against the standard sort.

use super::blocks::Space;
use super::digit::Digit;
use super::repair::{crowded, insertion, near};
use super::*;
use crate::testing::Rng;

/// Small blocks and buckets, so that arrays of a few thousand keys are cut several times.
const SMALL: Plan = Plan { block: 128, finish: 1 << 10, aim: 60, most: 5, widest: 6, few: false };
/// Blocks of one key or two, deep splits.
const TINY: Plan = Plan { block: 16, finish: 256, aim: 8, most: 3, widest: 3, few: false };
/// The sizes of a machine with an L2 of 2 MiB.
const LARGE: Plan =
    Plan { block: 16 << 10, finish: 1 << 20, aim: 40_000, most: 8, widest: 12, few: false };
/// More buckets than an uneven cut may have.
const MANY: Plan = Plan { block: 128, finish: 1 << 10, aim: 20, most: 10, widest: 6, few: false };

/// Bits of every kind of array that the engine may be given, or that a detector missed.
fn shapes(n: usize) -> Vec<(&'static str, Vec<u64>)> {
    let mut r = Rng(0x9A47 + n as u64);
    let at = |bits: u64, low: u32| bits << low;
    let mut make = |name, f: &dyn Fn(usize, u64, u64) -> u64| {
        (name, (0..n).map(|i| f(i, r.next(), r.next())).collect::<Vec<u64>>())
    };
    vec![
        make("random", &|_, a, _| a),
        make("low bits", &|_, a, _| a >> 44),
        make("aligned", &|_, a, _| (a >> 24) << 12),
        make("fields", &|_, a, b| at(a % 300, 50) | at(b % 1000, 32) | at(a >> 58, 20) | b >> 55),
        make("four fields", &|_, a, b| {
            let c = a.rotate_left(32);
            at(a % 9, 60) | at(b % 9, 45) | at(c % 9, 30) | at(b >> 60, 15) | (c % 3)
        }),
        make("clusters", &|_, a, b| at(a % 50, 57) | at(b % 50, 40) | (b.rotate_left(32) % 5000)),
        make("every other bit", &|_, a, _| a & 0x5555_5555_5555_5555),
        make("few", &|_, a, _| (a % 16).wrapping_mul(0x0123_4567_89AB_CDEF)),
        make("half of one", &|_, a, b| if a & 1 == 0 { 7 } else { b }),
        make("powers", &|_, a, b| b >> (a % 64)),
        make("ascending", &|i, _, _| i as u64 * 77_777_777),
        make("descending", &|i, _, _| (n - i) as u64 * 77_777_777),
        make("equal", &|_, _, _| 42),
        // On both sides of a value where every bit turns over; then with one key far from it.
        make("around", &|_, a, _| (1u64 << 63).wrapping_add(a >> 40).wrapping_sub(1 << 23)),
        make("around but one", &|i, a, _| match i == n / 3 {
            true => a,
            false => (1u64 << 63).wrapping_add(a >> 40).wrapping_sub(1 << 23),
        }),
        make("one far", &|i, a, _| if i == n / 2 { u64::MAX } else { a >> 50 }),
        // Thousands of keys share their highest bits, and those under them after that.
        make("nested", &|_, a, b| at(a % 3, 62) | at(b % 5, 40) | at(a >> 60, 20) | b >> 50),
        make("composite", &|_, a, b| at(a % 100, 48) | b >> 24),
        // Equal but for the last bit, under the bits a digit takes.
        make("last bit", &|_, a, b| at(a % 4, 62) | b & 1),
        make("two far bits", &|_, a, _| a & (1 << 63 | 1)),
    ]
}

fn check<T: Word>(plan: Plan, sizes: &[usize], make: fn(u64) -> T) {
    let wide = |keys: &[T]| keys.iter().map(|k| k.wide()).collect::<Vec<_>>();
    for &n in sizes {
        for (shape, bits) in shapes(n) {
            let all: Vec<T> = bits.into_iter().map(make).collect();
            // The array begins anywhere in a block.
            for &off in [0, 1, 7].iter().filter(|&&off| off <= n) {
                let (mut got, mut want) = (all.clone(), all.clone());
                want[off..].sort_unstable_by_key(|k| k.wide());
                sort_with(&mut got[off..], plan);
                assert!(
                    wide(&got) == wide(&want),
                    "{}, {} keys from {}, {:?}",
                    shape,
                    n,
                    off,
                    plan
                );
            }
        }
    }
}

#[test]
fn pantagruel_sorts() {
    let sizes = [0, 1, 2, 47, 48, 49, 100, 1023, 1024, 1025, 5000, 20_000];
    for plan in [SMALL, TINY, MANY] {
        check(plan, &sizes, |b| b);
        check(plan, &sizes, |b| b as u32);
        check(plan, &sizes, |b| b as i32);
        check(plan, &sizes, |b| (b >> 32) as u32);
        check(plan, &sizes, |b| b as i64);
    }
}

#[test]
fn pantagruel_sorts_large() {
    let sizes = [65_535, 65_536, 300_001];
    check(LARGE, &sizes, |b| b);
    check(LARGE, &sizes, |b| b as u32);
    check(LARGE, &sizes, |b| b as i32);
}

#[test]
fn miri_pantagruel() {
    check(SMALL, &[49, 700], |b| b);
    check(TINY, &[130], |b| (b >> 32) as u32);
}

/// The keys' bits: in the order of the keys, and back.
#[test]
fn pantagruel_words() {
    assert!(i64::MIN.wide() == 0 && (-1i64).wide() < 0i64.wide() && 1i64.after(-1));
    assert!([i64::MIN, -1, 0, i64::MAX].iter().all(|&k| i64::narrow(k.wide()) == k));
}

/// The bits that repeat the highest one: none among random keys, those over the size of the keys
/// around a value where every bit turns over, fewer when one key is further.
#[test]
fn pantagruel_repeated() {
    let mut r = Rng(63);
    let around: Vec<u64> = (0..5000).map(|_| (1u64 << 63) + (r.next() >> 50) - (1 << 13)).collect();
    let vary = varying(&around);
    assert_eq!(vary >> 14, u64::MAX >> 14, "both sides");
    assert_eq!(repeated(&around, vary), (1 << 63) - (1 << 13));
    let mut far = around.clone();
    far[4321] = (1 << 63) + (1 << 40);
    assert_eq!(repeated(&far, varying(&far)), (1 << 63) - (1 << 41));
    let random: Vec<u64> = (0..5000).map(|_| r.next()).collect();
    assert_eq!(repeated(&random, varying(&random)), 0);
    assert_eq!(repeated(&[3u64, 2], 1), 0);
}

/// A digit: the highest bits that vary, in at most three runs, in the order of the keys.
#[test]
fn pantagruel_digit() {
    let mut r = Rng(3);
    assert_eq!((Digit::of(u64::MAX, 10).shift, Digit::of(u64::MAX, 10).bits), (54, 10));
    assert_eq!(Digit::of(1, 10).pick(1), 1);
    // 1010101...: three runs of one bit.
    let sparse = Digit::of(0xAAAA_AAAA_AAAA_AAAA, 10);
    assert_eq!((sparse.shift, sparse.bits, sparse.is_one_run()), (59, 3, false));
    assert_eq!(sparse.pick(1 << 63 | 1 << 59 | 1 << 60), 0b101);
    for _ in 0..20_000 {
        let vary = r.next() & r.next() | 1 << (r.next() % 64);
        let most = 1 + (r.next() % 20) as u32;
        let digit = Digit::of(vary, most);
        assert!(digit.bits >= 1 && digit.bits <= most.min(vary.count_ones()));
        // Keys that vary on these bits only: the digit keeps their order down to `shift`.
        let (base, a, b) = (r.next() & !vary, r.next() & vary, r.next() & vary);
        let (a, b) = (base | a, base | b);
        assert!(digit.pick(a) < digit.values());
        assert_eq!(digit.pick(a).cmp(&digit.pick(b)), (a >> digit.shift).cmp(&(b >> digit.shift)));
        if digit.is_one_run() {
            assert_eq!(digit.pick(a), digit.pick_one_run(a));
        }
    }
}

/// The repair: neighbours are put in order, or given up with every key there; `crowded` tells
/// the keys that would be given up, equal ones apart.
#[test]
fn pantagruel_repair() {
    let mut r = Rng(8);
    for (n, per_value, together) in
        [(0, 1, false), (1, 1, false), (500, 2, false), (500, 8, false), (5000, 700, true)]
    {
        let keys: Vec<u64> =
            (0..n).map(|i| ((i / per_value) as u64 * 3) << 40 | r.next() >> 24).collect();
        let (mut got, mut want) = (keys.clone(), keys.clone());
        want.sort_unstable();
        assert_eq!(crowded(&keys, 40), together, "{} of a value", per_value);
        assert_eq!(near(&mut got), !together, "{} of a value", per_value);
        got.sort_unstable();
        assert!(got == want, "{} keys, {} of a value", n, per_value);
        if n <= 500 {
            let mut got: Vec<u64> = keys.iter().rev().copied().collect();
            insertion(&mut got);
            assert!(got == want, "{} keys by insertion", n);
        }
    }
    assert!(!crowded(&[7u64; 1000], 3));
}

/// The memory beside the array does not grow with it: the blocks begun, one a bucket at each
/// level, and those that the first homes push out.
#[test]
fn pantagruel_memory() {
    let mut r = Rng(5);
    let mut added = |n: usize| {
        let mut keys: Vec<u64> = (0..n).map(|_| r.next()).collect();
        let vary = varying(&keys);
        let mut space = Space::new(&mut keys, SMALL);
        let lists = space.split_array(vary);
        space.sort_lists(lists, 0, vary);
        let blocks = space.added_blocks();
        assert!(keys.is_sorted());
        blocks
    };
    assert!(added(10_000) <= 256 && added(300_000) <= 512);
}

/// A run whose sixteen keys looked at lie at every turn (`adversarial::sixteen_liars`): sorted on a
/// small stack, which a turn for each nine keys overflows.
#[test]
fn pantagruel_sixteen_liars() {
    for (name, keys) in crate::adversarial::sixteen_liars(200_000, 64, 3) {
        let keys: Vec<u64> = keys.into_iter().map(|key| key as u64).collect();
        let mut want = keys.clone();
        want.sort_unstable();
        let sort = move || {
            let (mut run, mut array) = (keys.clone(), keys);
            let (keys, n) = (run.as_mut_ptr(), run.len());
            Space::new(&mut run, LARGE).sort_run(keys, keys, n);
            one_bucket(&mut array);
            (run, array)
        };
        let small = std::thread::Builder::new().stack_size(256 << 10).spawn(sort).unwrap();
        let (run, array) = small.join().unwrap();
        assert!(run == want && array == want, "{}", name);
    }
}

/// A value on most of the keys that a split looks at, and there only, in each bucket in turn: the
/// next cut is an even one. Few cuts, where one that trusts the sample takes 2049 keys away.
#[test]
fn pantagruel_cut_by_liars() {
    cut_by_liars(Plan { finish: 32 << 10, aim: 1000, ..LARGE }, 30);
    // Its even cuts take 3 bits away at least, not 5.
    cut_by_liars(Plan { finish: 32 << 10, aim: 1000, ..FEW }, 60);
}

/// The array of `pantagruel_cut_by_liars` against `plan`: fewer cuts than `most`.
fn cut_by_liars(plan: Plan, most: usize) {
    let (n, block, mut r) = (200_000, plan.block / size_of::<u64>(), Rng(8));
    let mut keys = vec![0u64; n];
    let (space, mut value) = (Space::new(&mut keys, plan), u64::MAX);
    let (head, blocks, tail) = space.ends();
    let (start, end) = (head.end, head.end + blocks * block);
    let step = |keys: usize| keys.div_ceil(super::cut::looks(keys, plan.few));
    // The places in the order that the keys go to their bucket: the ends, then the blocks.
    let mut at: Vec<usize> = head.chain(tail).chain(start..end).collect();
    drop(space);
    let mut looked: Vec<usize> = (0..n).step_by(step(n)).collect();
    while at.len() > 2 * plan.finish / size_of::<u64>() {
        looked.truncate(looked.len() / 2 + 1);
        looked.iter().for_each(|&i| keys[i] = value);
        at.retain(|&i| keys[i] == 0);
        value -= 1 << 40;
        let every = step(at.len());
        looked = at.chunks(block).flat_map(|keys| keys.iter().step_by(every)).copied().collect();
    }
    at.iter().for_each(|&i| keys[i] = r.next() >> 8);
    let mut want = keys.clone();
    want.sort_unstable();
    let vary = varying(&keys);
    let mut space = Space::new(&mut keys, plan);
    let lists = space.split_array(vary);
    space.sort_lists(lists, 0, vary);
    let cuts = space.cuts;
    assert!(keys == want);
    assert!(cuts < most, "{} cuts", cuts);
}

/// `varying`: every bit that differs, wherever its key is.
#[test]
fn pantagruel_varying() {
    assert_eq!((varying::<u64>(&[]), varying(&[5u64]), varying(&[5u32; 3000])), (0, 0, 0));
    let mut keys = vec![0u64; 5000];
    keys[4999] = 1 << 63 | 4;
    assert_eq!(varying(&keys), 1 << 63 | 4);
    keys[1] = u64::MAX;
    assert_eq!(varying(&keys), u64::MAX);
}

/// As one bucket: packets far from one another, fields, a value over and over, random keys, both
/// signs.
#[test]
fn pantagruel_one_bucket() {
    let mut r = Rng(120);
    for n in [2usize, 60, 1025, 4000, 20_000, one_bucket_most()] {
        for shape in 0..6 {
            let far: Vec<u64> = (0..64).map(|_| r.next()).collect();
            let keys: Vec<u64> = (0..n)
                .map(|_| match shape {
                    0 => far[(r.next() % 64) as usize] >> 32 << 32 | r.next() >> 32,
                    1 => far[(r.next() % 9) as usize].wrapping_add(r.next() >> 48),
                    2 => (r.next() % 1000) << 40 | r.next() >> 52,
                    3 => far[(r.next() % 3) as usize],
                    4 => (r.next() >> 50).wrapping_sub(1 << 13),
                    _ => r.next(),
                })
                .collect();
            let (mut got, mut want) = (keys.clone(), keys.clone());
            want.sort_unstable();
            one_bucket(&mut got);
            assert!(got == want, "u64, {} keys, shape {}", n, shape);
            let mut got: Vec<i64> = keys.iter().map(|&k| k as i64).collect();
            let mut want = got.clone();
            want.sort_unstable();
            one_bucket(&mut got);
            assert!(got == want, "i64, {} keys, shape {}", n, shape);
        }
    }
}

/// Packets far from one another, from a few keys each to more than the blocks of the networks
/// merge, their keys differing by a few bits (two small digits) or by many (blocks).
#[test]
fn pantagruel_packets() { packets(&[3, 33, 57, 130, 224, 257, 700], &[2, 9, 14, 15, 22, 40]) }

fn packets(sizes: &[u64], widths: &[u32]) {
    let mut r = Rng(31);
    for &size in sizes {
        for &bits in widths {
            let far: Vec<u64> = (0..30).map(|_| r.next() >> bits << bits).collect();
            let keys: Vec<u64> =
                (0..30 * size).map(|i| far[(i % 30) as usize] | r.next() >> (64 - bits)).collect();
            let (mut got, mut want) = (keys.clone(), keys.clone());
            want.sort_unstable();
            one_bucket(&mut got);
            assert!(got == want, "u64, packets of {}, {} bits", size, bits);
            let mut got: Vec<i64> = keys.iter().map(|&k| k as i64).collect();
            let mut want = got.clone();
            want.sort_unstable();
            one_bucket(&mut got);
            assert!(got == want, "i64, packets of {}, {} bits", size, bits);
            let mut got: Vec<i32> = keys.iter().map(|&k| (k ^ k >> 32) as i32).collect();
            let mut want = got.clone();
            want.sort_unstable();
            one_bucket(&mut got);
            assert!(got == want, "i32, packets of {}, {} bits", size, bits);
        }
    }
}

#[test]
fn miri_pantagruel_packets() { packets(&[5, 40], &[22]) }

/// Once and a half the cache, in keys of 4 bytes; never with a small L2.
#[test]
fn pantagruel_from_32() {
    assert_eq!(from_32(12 << 20, false), 4_718_592);
    assert_eq!(from_32(24 << 20, true), usize::MAX);
    assert_eq!(from_32(16 << 20, false), 6_291_456);
}

/// One bucket for Miri, 32 and 64 bits.
#[test]
fn miri_one_bucket() {
    let mut r = Rng(7);
    let far: Vec<u64> = (0..12).map(|_| r.next()).collect();
    let keys: Vec<u64> =
        (0..500).map(|_| far[(r.next() % 12) as usize] ^ (r.next() >> 50)).collect();
    let (mut got, mut want) = (keys.clone(), keys.clone());
    want.sort_unstable();
    one_bucket(&mut got);
    assert!(got == want);
    let mut got: Vec<i32> = keys.iter().map(|&k| (k >> 32) as i32).collect();
    let mut want = got.clone();
    want.sort_unstable();
    one_bucket(&mut got);
    assert!(got == want);
}

/// Every value of a range once, and on grids, in the sizes where the places are aligned.
#[test]
fn pantagruel_permutations() {
    let mut r = Rng(13);
    for log in [16, 19, 20] {
        for step in [1u64, 2, 16] {
            let mut keys: Vec<u64> = (0..1 << log).map(|i| i * step).collect();
            (1..keys.len()).for_each(|i| keys.swap(i, (r.next() % (i as u64 + 1)) as usize));
            let mut narrow: Vec<u32> = keys.iter().map(|&k| k as u32).collect();
            one_bucket(&mut keys);
            one_bucket(&mut narrow);
            assert!(keys.iter().enumerate().all(|(i, &k)| k == i as u64 * step));
            assert!(narrow.iter().enumerate().all(|(i, &k)| u64::from(k) == i as u64 * step));
        }
    }
}
