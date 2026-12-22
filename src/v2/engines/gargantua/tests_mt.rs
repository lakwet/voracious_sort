//! Tests of the multithread version: the batches, the pool's balance after
//! each pass, the shared output slices, the parallel un-scramble, end to end.

use super::batch::{batch, batch_start, locate, At};
use super::crew::{with, with_pool, Crew};
use super::digits::{active_digits, histograms, Hist, Key, BUCKETS};
use super::slots::Slots;
use super::mt::{a0, aux_mt, matrix_offsets, shared_slices, sort_mt_audited, sort_mt_with};
use super::tests::{shapes, unscramble_case, unscramble_head, Rng};
use super::unscramble::unscramble;
use super::unscramble_mt::{paths, plan, unscramble_mt, Path, Segment};
use super::{slot_keys, sort_mt_cfg, wc_keys, Config, AUX_MAX};

/// Thread counts tested.
const THREADS: [usize; 6] = [1, 2, 3, 4, 7, 12];

/// Variants tested end to end (`Config::parse` names).
const MT_VARIANTS: [&str; 41] = [
    "a24", "a234", "u", "u23x", "a24s", "us", "a24p", "a24sp", "a24f", "a24c", "a24sxc", "ud", "a24scd",
    "a24sl", "a24sld", "um", "a24slm", "ur", "a24slr", "umg",
    "a24slmg", "umgb", "a24slmgb", "a24slpv", "a24slmgbpv", "a24slo", "a24slmgbi", "umgn", "a24slmgbn", "uy", "a24slmgbny",
    "a24e", "a24slde", "umge", "a24slmgbe", "a24slmgbR", "a24slmgbonewR",
    "umgez", "a24slmgbonewz", "umgeA", "a24slmgbonewA",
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
        crew.run(n, &|i| { calls[i].fetch_add(1, Relaxed); });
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

/// More tasks than threads: refused.
#[test]
#[should_panic(expected = "3 tasks for 2 threads")]
fn gargantua_crew_too_many_tasks() { with(2, |crew| crew.run(3, &|_| ())) }

/// Pauses between two jobs, long enough for the helpers to sleep.
#[test]
fn gargantua_crew_sleep() {
    use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};
    let done = AtomicUsize::new(0);
    with(4, |crew| for _ in 0..20 {
        std::thread::sleep(std::time::Duration::from_millis(2));
        crew.run(4, &|_| { done.fetch_add(1, Relaxed); });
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
        with(t, |crew| crew.run(t, &|i| {
            if i == 1 {
                while others.load(Acquire) < t - 1 {
                    std::thread::yield_now();
                }
            } else {
                others.fetch_add(1, AcqRel);
            }
        }));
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
            let bad = catch_unwind(AssertUnwindSafe(|| crew.run(t, &|i| {
                assert!(i != t - 1, "the last task");
                done.fetch_add(1, Relaxed);
            })));
            assert!(bad.is_err() && done.load(Relaxed) == t - 1, "t {}", t);
            crew.run(t, &|_| { done.fetch_add(1, Relaxed); });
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
    assert_eq!(a0(1 << 20), BUCKETS + 1);
    assert_eq!(aux_mt(1 << 20, 1), AUX_MAX);
    assert_eq!(aux_mt(1 << 20, 4), 4 * AUX_MAX);
    assert_eq!(aux_mt(10, 3), 3 * 11 + 2 * 10);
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
fn audited_passes<T: Key + Ord + std::fmt::Debug>(keys: &[T], t: usize, name: &str,
                                                  passes: usize) {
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
            let large: Vec<u32> = keys.iter().map(|k| if k % 8 > 0 { k >> 8 } else { *k }).collect();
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
        for (n, t, want) in [(0, 1, w), (1, 32, w), (256 * 32 * w, 32, w),
            (256 * 32 * 2 * w - 1, 32, w), (256 * 32 * 2 * w, 32, 2 * w),
            (256 * 8 * k - 1, 8, k / 2), (256 * 8 * k, 8, k), (1 << 40, 8, k)]
        {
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
    for (n, t, want) in [(0, 8, 1), (mib - 1, 8, 1), (mib, 8, 1), (3 * mib - 1, 8, 2), (3 * mib, 8, 3),
        (8 * mib, 8, 8), (100 * mib, 8, 8), (100 * mib, 1, 1)]
    {
        assert_eq!(lots::<u32>(fitted, n, t), want, "n {} t {}", n, t);
        assert_eq!(lots::<u32>(plain, n, t), t);
        assert_eq!(lots::<u64>(fitted, n / 2, t), want, "u64 n {} t {}", n, t);
    }
}

/// The fitted slots sort: every clamp of the slot's size, 1 to 8 threads.
#[test]
fn gargantua_fitted_sorts() {
    let mut rng = Rng(67);
    for v in ["a24slt", "a24slmgbet", "a24slmgbonet", "a24slrt", "a24slow", "a24slmgbonew", "a24slrw"] {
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
fn gargantua_gather_random_maps() { check_gather(300, &[1, 2, 3, 6]) }

/// The same under Miri: the locks, the slices moved, the homes written.
#[test]
fn miri_gargantua_gather() { check_gather(6, &[1, 3]) }

fn check_gather(rounds: usize, threads: &[usize]) {
    use super::gather::{sort_home, Below, Source};
    let mut rng = Rng(61);
    for round in 0..rounds {
        let n = 1 + (rng.next() % 200) as usize;
        let ranges = 1 + (rng.next() % 12) as usize;
        let mut ends: Vec<usize> = (1..ranges).map(|_| (rng.next() % (n as u64 + 1)) as usize).collect();
        ends.push(n);
        ends.sort_unstable();
        let mut placed: Vec<u32> = Vec::new();
        for (d, &e) in ends.iter().enumerate() {
            while placed.len() < e {
                placed.push((d as u32) << 16 | (rng.next() as u32 & 0xFFFF));
            }
        }
        let mut want = placed.clone();
        want.sort_unstable();
        let aux = ranges + 3;
        let head = (rng.next() as usize % 4).min(n);
        for &t in threads {
            let mut keys = vec![u32::MAX; n];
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
                let below = Below { bit: 16, split: round % 2 > 0, huge: round % 3 > 0, known: false };
                let source = Source::placed(&slots.space(), src, &ends);
                with(t, |c| {
                    sort_home(slots.space(), source, c, below, |k| k.sort_unstable())
                });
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
        let mut buckets: Vec<Vec<Vec<u32>>> = (0..rows).map(|_| {
            (0..BUCKETS as u32).map(|d| {
                let len = if d % 7 < used % 8 && d < 8 * used { rng.next() % 11 } else { 0 };
                (0..len).map(|_| d << 24 | (rng.next() as u32 & 0xFF_FFFF)).collect()
            }).collect()
        }).collect();
        buckets[0][0].push(5);
        let mut want: Vec<u32> = buckets.iter().flatten().flatten().copied().collect();
        want.sort_unstable();
        let n = want.len();
        let head = (rng.next() as usize % 4).min(n);
        for t in [1, 3] {
            let mut keys = vec![u32::MAX; n];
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
                        let chain: Vec<u32> = keys.chunks(4).map(|c| {
                            let s = ids.pop().unwrap();
                            slots.write(s, 0, c);
                            s
                        }).collect();
                        lists.push(chain);
                    }
                    chains.push((lists, row.iter().map(Vec::len).collect()));
                }
                let rows: Vec<_> =
                    chains.iter().map(|(c, n)| (c.as_slice(), n.as_slice())).collect();
                let source = Source::chained(&slots.space(), &rows, usize::MAX);
                let below = Below { bit: 24, split: false, huge: false, known: false };
                with(t, |c| {
                    sort_home(slots.space(), source, c, below, |k| k.sort_unstable())
                });
            }
            assert_eq!(keys, want, "round {} n {} t {}", round, n, t);
        }
    }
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

/// A stock of vacant slots alone: every slot once, the auxiliary ones first,
/// whatever the batch; an empty list; the slots put come back.
#[test]
fn gargantua_vacant_stock() {
    use super::vacant::Vacant;
    for (array, total, threads) in [(0, 0, 1), (5, 5, 2), (0, 7, 1), (3, 10, 4), (400, 1000, 3)] {
        let all = Vacant::new((0..total).rev(), array as usize, threads);
        let mut stock = all.stock();
        let mut out: Vec<u32> = std::iter::from_fn(|| stock.take()).collect();
        let aux = (total - array) as usize;
        assert!(out[..aux].iter().all(|&s| s >= array) && out[aux..].iter().all(|&s| s < array));
        for &s in &out {
            stock.put(s);
        }
        drop(stock);
        let mut stock = all.stock();
        let mut again: Vec<u32> = std::iter::from_fn(|| stock.take()).collect();
        out.sort_unstable();
        again.sort_unstable();
        assert!(out == again && out == (0..total).collect::<Vec<_>>(), "{} of {}", array, total);
    }
}

/// A thread's stock keeps less than two batches of a kind (here a batch of
/// 1000 / (8 x 5) = 25, cut to 16): the rest is there for the others, and all
/// of it once the stock is dropped, by a panic too.
#[test]
fn gargantua_vacant_shared() {
    use super::vacant::Vacant;
    let all = Vacant::new(0..1000, 1000, 5);
    let mut mine = all.stock();
    let taken: Vec<u32> = std::iter::from_fn(|| mine.take()).collect();
    taken.iter().for_each(|&s| mine.put(s));
    let mut other = all.stock();
    let left = std::iter::from_fn(|| other.take()).count();
    assert!(left > 1000 - 32 && left < 1000, "{} for the others", left);
    let panic = std::panic::AssertUnwindSafe(|| {
        let _mine = mine;
        panic!("a sort's panic");
    });
    assert!(std::panic::catch_unwind(panic).is_err());
    assert_eq!(left + std::iter::from_fn(|| other.take()).count(), 1000);
}

/// Threads taking and putting at once: no slot lost, none held twice.
#[test]
fn gargantua_vacant_threads() { check_vacant_threads(20_000) }

#[test]
fn miri_gargantua_vacant() { check_vacant_threads(60) }

fn check_vacant_threads(turns: usize) {
    use super::vacant::Vacant;
    use std::sync::atomic::{AtomicBool, Ordering::*};
    let all = Vacant::new(0..64, 20, 4);
    let held: Vec<_> = (0..64).map(|_| AtomicBool::new(false)).collect();
    std::thread::scope(|scope| for me in 0..4 {
        let (all, held) = (&all, &held);
        scope.spawn(move || {
            let (mut stock, mut mine) = (all.stock(), Vec::new());
            for i in 0..turns {
                if (i / 7 + me) % 2 == 0 {
                    let Some(s) = stock.take() else { continue };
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
    });
    let mut stock = all.stock();
    let mut left: Vec<u32> = std::iter::from_fn(|| stock.take()).collect();
    left.sort_unstable();
    assert_eq!(left, (0..64).collect::<Vec<_>>());
}

/// Buckets sorted straight from their slots (`Homes::gather_known`): sizes
/// around the least the two passes take, bits that vary everywhere, only
/// below the passes' digits or nowhere (then gathered and left to the given
/// sort, called for those alone); u32 and u64, one thread and several.
#[test]
fn gargantua_gather_known() {
    use super::gather::{sort_home, Below, Source};
    use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};
    fn case<T: Key + std::fmt::Debug>(from: impl Fn(u64, u64) -> T, bit: u32) {
        let mut rng = Rng(79);
        for (n, low, passes) in [(255, !0, false), (256, !0, true), (5000, !0, true),
                                 (70_000, !0, true), (5000, 1, false), (5000, 0, false)] {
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
                    with(t, |c| sort_home(slots.space(), source, c, below, |k| {
                        sorts.fetch_add(1, Relaxed);
                        k.sort_unstable()
                    }));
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
/// and the array ends sorted; random keys, all keys in one group, one key
/// value; u32 and u64, a bucket's top digit at 24 and 56.
#[test]
fn gargantua_gather_split() {
    use super::gather::{sort_home, split_bits, whole_bytes, Below, Source};
    use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};
    // An L2 of 64 KiB: buckets split from 128 KiB up.
    let _l2 = crate::v2::testing::ForcedCache::new(64 << 10);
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
            with(2, |c| sort_home(slots.space(), source, c, below, |k| {
                largest.fetch_max(k.len(), Relaxed);
                k.sort_unstable()
            }));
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
    assert_eq!(case(|x| ((x & 1) << 24 | x >> 8 & 0xFFFF) as u32, 24, "one group"), 100_000);
    assert_eq!(case(|x| ((x & 1) << 24) as u32, 24, "one value"), 100_000);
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

/// `gather::split_bits`: none up to the largest bucket kept whole, then the
/// fewest bits that bring the groups to `SPLIT_BYTES`, 8 at most.
#[test]
fn gargantua_split_bits() {
    use super::gather::{split_bits, SPLIT_BYTES as G};
    for (bytes, whole, want) in [(0, 0, 0), (8 * G, 8 * G, 0), (8 * G + 1, 8 * G, 4), (G + 1, G, 1),
        (16 * G, 8 * G, 4), (16 * G + 1, 16 * G, 5), (256 * G, 16 * G, 8), (1000 * G, 16 * G, 8),
        (1000 * G, usize::MAX, 0)]
    {
        assert_eq!(split_bits(bytes, whole), want, "{} bytes, whole {}", bytes, whole);
    }
}

/// `gather::whole_bytes`: twice the L2, 1 MiB at most.
#[test]
fn gargantua_whole_bytes() {
    use super::gather::whole_bytes;
    use crate::v2::testing::ForcedCache;
    for (l2, want) in [(256, 512), (512, 1024), (513, 1024), (2048, 1024)] {
        let _l2 = ForcedCache::new(l2 << 10);
        assert_eq!(whole_bytes(), want << 10, "L2 of {} KiB", l2);
    }
}

// ---- the digit on the bits that vary (letter z) ----

/// The digit's shift against the bits' plain OR: every range width, high bits
/// constant but not zero, equal keys, one or two keys.
#[test]
fn gargantua_top_shift() {
    use super::top::shift;
    let mut rng = Rng(61);
    for t in [1, 3] {
        with(t, |crew| for width in 0..=64u32 {
            for (n, high) in [(1, 0), (2, 0), (255, 0), (5000, 0), (5000, 0xA5A5_5A5A_1234_8765u64)] {
                let mask = if width == 0 { 0 } else { u64::MAX >> (64 - width) };
                let keys: Vec<u64> = (0..n).map(|_| (rng.next() & mask) | (high & !mask)).collect();
                let vary = keys.iter().fold(0, |v, k| v | (k ^ keys[0]));
                let want = (vary > 0).then(|| (64 - vary.leading_zeros()).saturating_sub(8));
                // The bits known to be equal change nothing.
                for bit in [64, width.max(1)] {
                    assert_eq!(shift(&keys, bit, crew), want, "width {} n {}", width, n);
                }
                let keys: Vec<u32> = keys.iter().map(|&k| k as u32).collect();
                let vary = vary as u32;
                let want = (vary > 0).then(|| (32 - vary.leading_zeros()).saturating_sub(8));
                assert_eq!(shift(&keys, 32, crew), want, "u32, width {} n {}", width, n);
            }
        });
    }
}

/// The sample defeated: one key out of the range, at a place it never reads.
#[test]
fn gargantua_top_shift_late_key() {
    let n = 100_000;
    for at in [1, n / 2 + 1, n - 1] {
        for bit in [31, 24, 20] {
            let mut keys: Vec<u32> = (0..n as u32).map(|i| i % 1000).collect();
            keys[at] |= 1 << bit;
            assert_eq!(with(4, |crew| super::top::shift(&keys, 32, crew)), Some(bit - 7));
            let mut want = keys.clone();
            want.sort_unstable();
            sort_mt_cfg(&mut keys, 4, Config::parse("a24slmgbonewz").unwrap(), true);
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
        for name in ["a24slmgbonewz", "a24slmgbewzR", "a24slmgbonewA"] {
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

// ---- the buckets sorted again by every thread (letter A) ----

/// `gather::alone`: a thread's share up to the largest bucket kept whole,
/// four even shares of the array past it, a slot at least.
#[test]
fn gargantua_alone_sizes() {
    use super::gather::{alone, whole_bytes};
    let whole = whole_bytes() / 4;
    assert_eq!(alone::<u32>(whole, 64, 4), whole / 4);
    assert_eq!(alone::<u32>(100 * whole, 64, 4), 4 * (100 * whole).div_ceil(256));
    assert_eq!(alone::<u32>(16 * whole, 64, 4), whole);
    assert_eq!(alone::<u32>(100, 64, 4), 64);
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
                for variant in ["a24slmgbonewA", "a24slmgbewA", "umgeA", "a24slmgbonewAR"] {
                    let cfg = Config::parse(variant).unwrap();
                    let mut got = keys.clone();
                    let (_, errors) = sort_mt_audited(&mut got, 16, 4, t, cfg);
                    assert!(errors.is_empty(), "{} {} n {} t {}: {:?}", variant, name, n, t, errors);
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

/// `mt::by_all`: past a thread's share, and two lots' worth of keys when the
/// lots are fitted (`w`); never on one thread.
#[test]
fn gargantua_by_all_limits() {
    use super::mt::by_all;
    let plain = Config::parse("a24slmgbeA").unwrap();
    let fitted = Config::parse("a24slmgbewA").unwrap();
    assert!(!by_all::<u32>(plain, 250, 1000, 4) && by_all::<u32>(plain, 251, 1000, 4));
    assert!(!by_all::<u32>(plain, 1000, 1000, 1));
    let lot = 256 * 4096 / 4; // keys of one lot
    assert!(by_all::<u32>(fitted, 2 * lot, 2 * lot, 4));
    assert!(!by_all::<u32>(fitted, 2 * lot - 1, 2 * lot, 4), "one lot only");
}

/// `leaves::sort_ranges`: the ranges sorted, the keys between them untouched.
#[test]
fn gargantua_sort_ranges() {
    let keys: Vec<u32> = (0..1000).rev().collect();
    let at = [0..3, 3..3, 10..200, 200..201, 900..1000];
    let mut want = keys.clone();
    at.iter().for_each(|r| want[r.clone()].sort_unstable());
    for t in [1, 4] {
        let mut got = keys.clone();
        with(t, |crew| super::leaves::sort_ranges(&mut got, &at, crew));
        assert_eq!(got, want);
        with(t, |crew| super::leaves::sort_ranges(&mut got, &[], crew));
        assert_eq!(got, want);
    }
}

/// Under Miri: a bucket over a thread's share, written home unsorted then
/// sorted again by the two threads (the shift found by the scan: one key alone
/// has the top bits), and ranges sorted in place by one thread each.
#[test]
fn miri_gargantua_again() {
    let mut rng = Rng(71);
    let mut keys: Vec<u64> = (0..300).map(|i| {
        let low = rng.next() % 1000;
        if i % 4 == 0 { rng.next() >> 20 } else { low }
    }).collect();
    keys[151] = 1 << 50;
    let mut want = keys.clone();
    want.sort_unstable();
    sort_mt_with(&mut keys, 16, 4, 2, Config::parse("a24slmgbonA").unwrap(), true);
    assert_eq!(keys, want);

    let mut keys: Vec<u32> = (0..60).rev().collect();
    with(2, |crew| super::leaves::sort_ranges(&mut keys, &[2..20, 20..21, 40..60], crew));
    let of = |r: std::ops::Range<u32>| r.collect::<Vec<u32>>();
    assert_eq!(keys[2..20], of(40..58));
    assert_eq!(keys[21..40], (20..39).rev().collect::<Vec<u32>>());
    assert_eq!(keys[40..], of(0..20));
}
