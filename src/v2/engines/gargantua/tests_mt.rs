//! Tests of the multithread version: the batches, the pool's balance after
//! each pass, the shared output slices, the parallel un-scramble, end to end.

use super::batch::{batch, batch_start, locate, At};
use super::digits::{active_digits, histograms, Hist, Key, BUCKETS};
use super::slots::Slots;
use super::mt::{a0, aux_mt, matrix_offsets, shared_slices, sort_mt_audited, sort_mt_with};
use super::tests::{shapes, unscramble_case, Rng};
use super::unscramble::unscramble;
use super::unscramble_mt::{paths, plan, unscramble_mt, Path, Segment};
use super::{slot_keys, sort_mt_cfg, wc_keys, Config, AUX_MAX};

/// Thread counts tested.
const THREADS: [usize; 6] = [1, 2, 3, 4, 7, 12];

/// Variants tested end to end (`Config::parse` names).
const MT_VARIANTS: [&str; 19] = [
    "a24", "a234", "u", "u23x", "a24s", "us", "a24p", "a24sp", "a24f", "a24c", "a24sxc", "ud", "a24scd",
    "a24sl", "a24sld", "um", "a24slm", "ur", "a24slr",
];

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
    assert_eq!(a0(1 << 20), BUCKETS + 1);
    assert_eq!(aux_mt(1 << 20, 1), AUX_MAX);
    assert_eq!(aux_mt(1 << 20, 4), 4 * AUX_MAX);
    assert_eq!(aux_mt(10, 3), 3 * 11 + 2 * 10);
}

/// Sorts `keys` on t threads with every pass's slots checked (one check
/// per digit sorted, no error), then the result.
fn audited<T: Key + Ord + std::fmt::Debug>(keys: &[T], t: usize, name: &str) {
    let mut got = keys.to_vec();
    let (checks, errors) = sort_mt_audited(&mut got, 16, 4, t, Config::parse(name).unwrap());
    assert!(errors.is_empty(), "t {} {}: {:?}", t, name, errors);
    let digits = match name.as_bytes()[0] {
        b'u' if keys.len() > 1 => active_digits(&histograms(keys), keys.len()).len(),
        b'a' if keys.len() > 1 => T::BYTES,
        _ => 0,
    };
    assert_eq!(checks, digits, "t {} {}", t, name);
    let mut want = keys.to_vec();
    want.sort_unstable();
    assert!(got == want, "t {} {}", t, name);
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
fn shared_brute(hists: &[Hist], k: usize) -> Vec<usize> {
    let offs = matrix_offsets(hists);
    let n: usize = hists.iter().flatten().sum();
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
    (0..owners.len()).filter(|&j| owners[j].len() > 1).collect()
}

#[test]
fn gargantua_mt_offsets_and_shared_slices() {
    // Bucket 0: 3 keys of thread 0, 2 of thread 1; bucket 5: 6 of thread 1.
    let (mut h0, mut h1): (Hist, Hist) = ([0; BUCKETS], [0; BUCKETS]);
    (h0[0], h1[0], h1[5]) = (3, 2, 6);
    let offs = matrix_offsets(&[h0, h1]);
    assert_eq!((offs[0][0], offs[1][0], offs[0][5], offs[1][5], offs[0][6]), (0, 3, 5, 5, 11));
    // Ranges [0, 3), [3, 5), [5, 11) in slots of 4: slices 0 and 1 shared.
    assert_eq!(shared_slices(&[h0, h1], 2), vec![0, 1]);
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
            assert_eq!(shared_slices(&hists, k_log), shared_brute(&hists, 1 << k_log));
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
    move |s, src| unscramble_mt(s, src, t)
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
        let aux = 1 + (rng.next() % 8) as usize + (tail > 0) as usize;
        let n = 4 * full + tail;
        let outs = full + (tail > 0) as usize;
        let mut ids: Vec<u32> = (0..(full + aux) as u32).collect();
        for i in (1..ids.len()).rev() {
            ids.swap(i, (rng.next() % (i as u64 + 1)) as usize);
        }
        if n == 0 {
            continue;
        }
        unscramble_case(n, aux, &ids[..outs], unscramble);
        for t in [1, 2, 3, 5, 8] {
            unscramble_case(n, aux, &ids[..outs], un_mt(t));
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
