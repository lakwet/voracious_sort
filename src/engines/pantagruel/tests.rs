//! Tests of pantagruel: against the standard sort, both orders, every number of bits for
//! the first scatter so that short arrays take every path.

use super::*;

/// Dev measure only: the runs are left unsorted.
pub(super) static SKIP_FINISH: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);

struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }
}

fn check(name: &str, keys: &[u32], bits: u32) {
    for flip in [0, 1 << 31] {
        let (mut got, mut want) = (keys.to_vec(), keys.to_vec());
        want.sort_unstable_by_key(|k| k ^ flip);
        sort_by_pieces(&mut got, flip, bits);
        let case = (name, keys.len(), flip, bits);
        assert!(got == want, "shape, keys, flip, bits: {:?}", case);
    }
}

/// The scatter: every key once, by its digit, stable inside a digit; the ends returned;
/// the count alone, with one table and with four.
#[test]
fn pantagruel_scatter() {
    let mut rng = Rng(1);
    for (shift, bits) in [(0, 1), (0, 11), (21, 11), (28, 4), (5, 3)] {
        let from: Vec<u32> = (0..3001).map(|_| rng.next() as u32).collect();
        let mut to = vec![0u32; from.len()];
        let digit = |k: u32| (k >> shift) as usize & ((1 << bits) - 1);
        // SAFETY: `to` is as long as `from`, another allocation.
        let ends = unsafe { scatter::<2048, 2>(&from, to.as_mut_ptr(), digit) };
        let mut want = from.clone();
        want.sort_by_key(|&k| digit(k));
        assert!(to == want, "shift {}, {} bits", shift, bits);
        let mut start = 0;
        for (value, &end) in ends[..1 << bits].iter().enumerate() {
            assert!(to[start..end].iter().all(|&k| digit(k) == value));
            start = end;
        }
        assert_eq!(start, from.len());
        let counts = count::<2048, 1>(&from, digit);
        assert_eq!(counts, count::<2048, 4>(&from, digit));
        assert_eq!(counts.iter().sum::<usize>(), from.len());
        assert!((0..2048).all(|d| counts[d] == from.iter().filter(|&&k| digit(k) == d).count()));
    }
}

/// Random keys, narrow ranges at both ends and across the sign, few values, one value,
/// sorted, reversed, one far key, most keys in one run of a piece; every number of bits of
/// the first scatter.
#[test]
fn pantagruel_sorts() {
    let mut rng = Rng(3);
    for n in [0usize, 1, 2, 47, 48, 49, 127, 1000, 3072, 3073, 4097, 24_577, 70_001, 300_000] {
        for bits in [1u32, 4, FIRST, MOST] {
            let random: Vec<u32> = (0..n).map(|_| rng.next() as u32).collect();
            check("random", &random, bits);
            check("narrow", &random.iter().map(|k| k % 1000).collect::<Vec<_>>(), bits);
            let around = |k: &u32| (k % 1000).wrapping_sub(500);
            check("around zero", &random.iter().map(around).collect::<Vec<_>>(), bits);
            check("high", &random.iter().map(|k| k | 0xFFFF_0000).collect::<Vec<_>>(), bits);
            check("few", &random.iter().map(|k| (k % 5) << 29).collect::<Vec<_>>(), bits);
            check("one", &vec![0x8000_0000; n], bits);
            let mut sorted = random.clone();
            sorted.sort_unstable();
            check("sorted", &sorted, bits);
            sorted.reverse();
            check("reversed", &sorted, bits);
            // One key far from the others: the high bits differ for it alone.
            let mut far: Vec<u32> = random.iter().map(|k| k % 300).collect();
            if let Some(last) = far.last_mut() {
                *last = u32::MAX;
            }
            check("far", &far, bits);
            // Keys crowded at the bottom of their piece's values: one long run.
            let crowded = |k: &u32| if k.is_multiple_of(16) { *k } else { k & 0xFF00_00FF };
            check("crowded", &random.iter().map(crowded).collect::<Vec<_>>(), bits);
        }
    }
}

/// The entry: arrays under and over the cache's half.
#[test]
fn pantagruel_entry() {
    let mut rng = Rng(5);
    for n in [1000usize, cache_bytes() / 8, cache_bytes() / 8 + 1, cache_bytes() / 2 + 77] {
        let keys: Vec<u32> = (0..n).map(|_| rng.next() as u32).collect();
        for flip in [0, 1 << 31] {
            let (mut got, mut want) = (keys.clone(), keys.clone());
            want.sort_unstable_by_key(|k| k ^ flip);
            sort(&mut got, flip);
            assert!(got == want, "{} keys, flip {:x}", n, flip);
        }
    }
}

/// A few small cases for Miri: the buffer's raw writes and reads.
#[test]
fn miri_pantagruel() {
    let mut rng = Rng(7);
    for n in [0usize, 1, 50, 700] {
        let keys: Vec<u32> = (0..n).map(|_| rng.next() as u32 % 5000).collect();
        check("miri", &keys, 3);
    }
}

/// Dev measure (ignored): the whole sort on uniform keys, warm, ns per key.
#[test]
#[ignore]
fn pantagruel_whole() {
    use std::time::Instant;
    let mut rng = Rng(11);
    for n in [300_000usize, 1_000_000, 3_000_000, 10_000_000, 30_000_000] {
        let keys: Vec<u32> = (0..n).map(|_| rng.next() as u32).collect();
        let time = |sort: &dyn Fn(&mut [u32])| {
            (0..3)
                .map(|_| {
                    let mut k = keys.clone();
                    let t = Instant::now();
                    sort(&mut k);
                    assert!(k.is_sorted());
                    t.elapsed().as_nanos() as f64 / n as f64
                })
                .fold(f64::MAX, f64::min)
        };
        let panta = time(&|k| sort(k, 0));
        let quick = time(&|k| vquick::sort(k, 0));
        println!("{n}: pantagruel {panta:.2} vquick {quick:.2}");
    }
}

/// Dev measure (ignored): the steps of the sort on uniform keys, ns per key: the buffer and
/// the first scatter, the second scatters, the finish.
#[test]
#[ignore]
fn pantagruel_steps() {
    use std::sync::atomic::Ordering::Relaxed;
    use std::time::Instant;
    let mut rng = Rng(11);
    for n in [1_000_000usize, 10_000_000] {
        let keys: Vec<u32> = (0..n).map(|_| rng.next() as u32).collect();
        let per = |t: Instant| t.elapsed().as_nanos() as f64 / n as f64;
        let mut best = [f64::MAX; 5];
        for _ in 0..3 {
            let mut k = keys.clone();
            let t = Instant::now();
            let differ = k.iter().fold(0, |d, &x| d | (x ^ k[0]));
            let or = per(t);
            assert!(differ != 0);
            let t = Instant::now();
            let mut buffer: Vec<u32> = Vec::with_capacity(n);
            let other = unsafe {
                buffer.set_len(n);
                std::slice::from_raw_parts_mut(buffer.as_mut_ptr(), n)
            };
            let digit = |x: u32| (x >> 24) as usize;
            unsafe { cut::<256, 4>(&mut k, other, digit, |_, _| ()) };
            let first = per(t);
            SKIP_FINISH.store(true, Relaxed);
            let mut k2 = keys.clone();
            let t = Instant::now();
            sort_by_pieces(&mut k2, 0, FIRST);
            let unfinished = per(t);
            SKIP_FINISH.store(false, Relaxed);
            let mut k3 = keys.clone();
            let t = Instant::now();
            sort_by_pieces(&mut k3, 0, FIRST);
            let whole = per(t);
            assert!(k3.is_sorted());
            let t = Instant::now();
            let mut again = k3.clone();
            let copy = per(t);
            again[0] = 0;
            for (b, x) in best.iter_mut().zip([or, first, unfinished, whole, copy]) {
                *b = b.min(x);
            }
        }
        let [or, first, unfinished, whole, copy] = best;
        println!("{n}: or {or:.2} buffer + first {first:.2} all but finish {unfinished:.2}");
        println!("{n}: whole {whole:.2} (a fresh copy {copy:.2})");
    }
}

/// Dev measure (ignored): the whole sort by number of bits of the first scatter, uniform
/// keys, warm, ns per key.
#[test]
#[ignore]
fn pantagruel_first_bits() {
    use std::time::Instant;
    let mut rng = Rng(11);
    for n in [1_000_000usize, 10_000_000, 30_000_000] {
        let keys: Vec<u32> = (0..n).map(|_| rng.next() as u32).collect();
        let mut line = format!("{n}:");
        for bits in [6u32, 8, 9, 10, 11] {
            let best = (0..3)
                .map(|_| {
                    let mut k = keys.clone();
                    let t = Instant::now();
                    sort_by_pieces(&mut k, 0, bits);
                    assert!(k.is_sorted());
                    t.elapsed().as_nanos() as f64 / n as f64
                })
                .fold(f64::MAX, f64::min);
            line += &format!(" {bits} bits {best:.2}");
        }
        println!("{line}");
    }
}
