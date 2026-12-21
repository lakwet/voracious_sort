use super::count::{count1, count4, count_chains, fold, Hists};
use super::digits::{active_digits, histograms, offsets, Hist, Key, BUCKETS};
use super::place::place_pass;
use super::scatter::{read_chains, scatter, stagger, whole, Scatter, Target};
use super::slots::{Slots, NONE};
use super::split::{split_pass, Chains};
use super::unscramble::{place_chains, place_cycles, sources, unscramble};
use super::{aux_slots, slot_keys, sort, sort_cfg, sort_with, wc_keys, AUX_MAX};
use super::{Config, Workflow};

/// Every variant measured (`Config::parse` names).
const VARIANTS: [&str; 45] = [
    "u", "u2", "u3", "u23", "a", "a2", "a3", "a4", "a23", "a234", "ax", "a234x", "us", "a24s", "a234xs",
    "up", "a24p", "a24sp", "a24h", "a24q", "a24sh", "a24f", "a24hf", "uf", "a24c", "a24xc", "u2c",
    "a234c", "ud", "a24d", "a24scd", "a24l", "a24sld", "u2l", "a234l", "a2l", "um", "a24slm",
    "a24m", "ur", "a24slr", "umg", "a24slmg", "umgb", "a24slmgb",
];

/// The variants as configurations.
fn variants() -> Vec<Config> { VARIANTS.iter().map(|v| Config::parse(v).unwrap()).collect() }

/// A xorshift64 stream (fixed seed per test).
pub(super) struct Rng(pub(super) u64);

impl Rng {
    pub(super) fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
}

/// Every write of a pass, in order.
#[derive(Default)]
struct Record {
    writes: Vec<(usize, usize, Vec<u32>)>,
}

impl Target<u32> for Record {
    fn write(&mut self, _: &mut Slots<'_, u32>, d: usize, start: usize, keys: &[u32]) {
        self.writes.push((d, start, keys.to_vec()));
    }
}

impl Record {
    /// Each key written, with its bucket and position, in write order.
    fn per_key(&self) -> Vec<(usize, usize, u32)> {
        let mut out = Vec::new();
        for (d, start, keys) in &self.writes {
            out.extend(keys.iter().enumerate().map(|(i, &k)| (*d, start + i, k)));
        }
        out
    }
}

/// The keys of slot chain `chain` holding `count` keys.
fn chain_keys(slots: &Slots<'_, u32>, chain: &[u32], count: usize) -> Vec<u32> {
    let k = slots.slot_keys();
    let mut out = Vec::new();
    for (i, &s) in chain.iter().enumerate() {
        // SAFETY: the test reads written keys while nothing writes.
        out.extend_from_slice(unsafe { slots.input(s, (count - i * k).min(k)) });
    }
    out
}

// ---- digits ----

#[test]
fn gargantua_digit() {
    assert_eq!(0x1234_5678u32.digit(0), 0x78);
    assert_eq!(0x1234_5678u32.digit(24), 0x12);
    assert_eq!(0xAB00_0000_0000_0001u64.digit(56), 0xAB);
    assert_eq!(0xAB00_0000_0000_0001u64.digit(0), 1);
}

#[test]
fn gargantua_histograms_and_active_digits() {
    let keys = [0x0102_0300u32, 0x0102_0401, 0x0102_0300];
    let h = histograms(&keys);
    assert_eq!(h.len(), 4);
    assert_eq!((h[0][0], h[0][1]), (2, 1));
    assert_eq!((h[1][3], h[1][4]), (2, 1));
    assert_eq!((h[2][2], h[3][1]), (3, 3));
    assert_eq!(active_digits(&h, 3), vec![0, 1]);
    assert!(active_digits(&histograms(&[7u64; 5]), 5).is_empty());
}

#[test]
fn gargantua_offsets() {
    let mut h: Hist = [0; BUCKETS];
    (h[0], h[2], h[255]) = (3, 4, 1);
    let off = offsets(&h);
    assert_eq!((off[0], off[1], off[2], off[3], off[255]), (0, 3, 3, 7, 7));
}

// ---- sizes ----

#[test]
fn gargantua_sizes() {
    assert_eq!(slot_keys::<u32>(), 4096);
    assert_eq!(slot_keys::<u64>(), 2048);
    assert_eq!(wc_keys::<u32>() * 4, 256);
    assert!(slot_keys::<u64>().is_multiple_of(wc_keys::<u64>()));
    assert_eq!(AUX_MAX, 769);
    assert_eq!(aux_slots(10, 4), 9);
    assert_eq!(aux_slots(1 << 20, 16), AUX_MAX);
}

// ---- slots ----

#[test]
fn gargantua_slots_new_tail_free() {
    let mut keys: Vec<u32> = (0..10).collect();
    let mut slots = Slots::new(&mut keys, 2, 3);
    assert_eq!((slots.full(), slots.tail_len(), slots.total()), (2, 2, 5));
    assert_eq!(slots.first_chain(), vec![0, 1, 2]);
    assert_eq!(chain_keys(&slots, &[2], 2), vec![8, 9]);
    assert_eq!(slots.free_len(), 2);
    assert_eq!((slots.pop(), slots.pop()), (3, 4));
    slots.push(4);
    assert_eq!(slots.pop(), 4);
    // No tail: every auxiliary slot is free.
    let mut keys = [0u32; 8];
    let slots = Slots::new(&mut keys, 2, 3);
    assert_eq!((slots.first_chain(), slots.free_len()), (vec![0, 1], 3));
}

#[test]
fn gargantua_slots_write_copy_tail() {
    let mut keys: Vec<u32> = (0..10).collect();
    {
        let mut slots = Slots::new(&mut keys, 2, 3);
        slots.write(3, 0, &[40, 41, 42, 43]);
        slots.write(1, 2, &[90, 91]);
        assert_eq!(chain_keys(&slots, &[1, 3], 8), vec![4, 5, 90, 91, 40, 41, 42, 43]);
        slots.copy_slot(3, 0);
        slots.write(4, 0, &[70, 71]);
        slots.store_tail(4);
    }
    assert_eq!(keys, vec![40, 41, 42, 43, 4, 5, 90, 91, 70, 71]);
}

#[test]
#[should_panic]
fn gargantua_slots_write_past_slot() {
    let mut keys = [0u32; 8];
    let mut slots = Slots::new(&mut keys, 2, 1);
    slots.write(0, 3, &[1, 2]);
}

// ---- scatter ----

#[test]
fn gargantua_emit_aligned_runs() {
    let mut keys = [0u32; 4];
    let mut slots = Slots::new(&mut keys, 2, 1);
    let mut rec = Record::default();
    let mut sc = Scatter::<u32>::new(2, false, false);
    sc.wc.buf = (0..BUCKETS as u32 * 4).collect();
    let mut off: Hist = [0; BUCKETS];
    (off[1], off[2]) = (6, 9);
    sc.start(&off);
    // Bucket 1 (buffer keys 4..8) from position 6: the first run is 6..8.
    sc.wc.emit(1, 8, &mut slots, &mut rec);
    // A full run 8..12, then a partial one 12..13.
    sc.wc.emit(1, 12, &mut slots, &mut rec);
    sc.wc.emit(1, 13, &mut slots, &mut rec);
    // A bucket starting and ending inside one run: 9..11.
    sc.wc.emit(2, 11, &mut slots, &mut rec);
    let w = rec.writes;
    assert_eq!(w[0], (1, 6, vec![6, 7]));
    assert_eq!(w[1], (1, 8, vec![4, 5, 6, 7]));
    assert_eq!(w[2], (1, 12, vec![4]));
    assert_eq!(w[3], (2, 9, vec![9, 10]));
}

#[test]
fn gargantua_emit_across_rotation() {
    let mut keys = [0u32; 4];
    let mut slots = Slots::new(&mut keys, 2, 1);
    let mut rec = Record::default();
    let mut sc = Scatter::<u32>::new(2, false, false);
    sc.wc.buf = (0..BUCKETS as u32 * 4).collect();
    sc.wc.stag[1] = 3;
    let mut off: Hist = [0; BUCKETS];
    off[1] = 5;
    sc.start(&off);
    // Positions 5..8 at buffer indices 0, 1, 2 (5 + 3 = 8 = 0 mod 4): one
    // piece; 8..12 at 3, 0, 1, 2: two pieces, 8 then 9..12.
    sc.wc.emit(1, 8, &mut slots, &mut rec);
    sc.wc.emit(1, 12, &mut slots, &mut rec);
    // A partial run 12..14 at 3, 0: two pieces.
    sc.wc.emit(1, 14, &mut slots, &mut rec);
    let want = vec![
        (1, 5, vec![4, 5, 6]),
        (1, 8, vec![7]),
        (1, 9, vec![4, 5, 6]),
        (1, 12, vec![7]),
        (1, 13, vec![4]),
    ];
    assert_eq!(rec.writes, want);
}

#[test]
fn gargantua_scatter_flush_and_drain() {
    let mut keys = [0u32; 4];
    let mut slots = Slots::new(&mut keys, 2, 1);
    for pair in [false, true] {
        let mut sc = Scatter::<u32>::new(1, pair, false);
        let mut off: Hist = [0; BUCKETS];
        off[1] = 1;
        off[2] = 5;
        sc.start(&off);
        let mut rec = Record::default();
        scatter(&[0x101, 0x202, 0x301, 0x401, 0x501], 0, &mut sc, &mut slots, &mut rec);
        // Bucket 1 (from 1): run 1..2 at once, then 2..4; bucket 2 (from 5):
        // run 5..6 at once.
        let want = vec![(1, 1, vec![0x101]), (2, 5, vec![0x202]), (1, 2, vec![0x301, 0x401])];
        assert_eq!(rec.writes, want);
        assert_eq!((sc.pos[1], sc.pos[2]), (5, 6));
        rec.writes.clear();
        sc.drain(&mut slots, &mut rec);
        assert_eq!(rec.writes, vec![(1, 4, vec![0x501])]);
    }
}

/// The digit streams of the scatter tests (bucket = low byte, key i carries
/// i above it): one bucket, pairs of equal buckets, alternating buckets,
/// random buckets, few random buckets, and the round-robin 16 i mod 256 (16
/// buckets written in lockstep).
fn bucket_streams(n: usize, seed: u64) -> Vec<Vec<u32>> {
    let mut rng = Rng(seed);
    let random: Vec<u32> = (0..n).map(|_| rng.next() as u32).collect();
    let id = |i: usize| (i as u32) << 8;
    vec![
        (0..n).map(|i| id(i) | 7).collect(),
        (0..n).map(|i| id(i) | (i as u32 / 2 % 3)).collect(),
        (0..n).map(|i| id(i) | (i as u32 % 2)).collect(),
        random.iter().enumerate().map(|(i, &r)| id(i) | (r & 0xFF)).collect(),
        random.iter().enumerate().map(|(i, &r)| id(i) | (r % 5)).collect(),
        (0..n).map(|i| id(i) | (16 * i as u32 % 256)).collect(),
    ]
}

/// A scatter's trace: each key written, in write order, with its bucket and
/// position; and the final positions.
type Trace = (Vec<(usize, usize, u32)>, Hist);

/// The trace of a scatter of `input` from offsets `off` (then drained),
/// buffers of 2^`w_log` keys rotated by `stag` if given.
fn scatter_trace(input: &[u32], off: &Hist, w_log: u32, pair: bool, stag: Option<&Hist>)
-> Trace {
    trace_with(input, off, Scatter::<u32>::new(w_log, pair, stag.is_some()), stag)
}

/// `scatter_trace` with the fresh scatter `sc`.
fn trace_with(input: &[u32], off: &Hist, mut sc: Scatter<u32>, stag: Option<&Hist>) -> Trace {
    let mut keys = [0u32; 4];
    let mut slots = Slots::new(&mut keys, 2, 1);
    if let Some(st) = stag {
        sc.wc.stag = *st;
    }
    sc.start(off);
    let mut rec = Record::default();
    scatter(input, 0, &mut sc, &mut slots, &mut rec);
    sc.drain(&mut slots, &mut rec);
    (rec.per_key(), sc.pos)
}

#[test]
fn gargantua_scatter_pair_matches_single() {
    let mut rng = Rng(23);
    for n in [0, 1, 2, 3, 4, 5, 7, 8, 9, 31, 64, 257, 1001] {
        for input in bucket_streams(n, n as u64 + 3) {
            for w_log in [0, 1, 2, 3] {
                let mut off: Hist = [0; BUCKETS];
                off.iter_mut().for_each(|o| *o = (rng.next() % 9) as usize);
                let one = scatter_trace(&input, &off, w_log, false, None);
                let two = scatter_trace(&input, &off, w_log, true, None);
                assert_eq!(one, two, "n {} w_log {}", n, w_log);
                // Each key once, at consecutive positions of its bucket.
                let mut next = off;
                for &(d, p, k) in &one.0 {
                    assert_eq!((d, p), ((k & 0xFF) as usize, next[d]));
                    next[d] += 1;
                }
                assert_eq!(next, one.1);
                assert_eq!(one.0.len(), n);
            }
        }
    }
}

/// The constant-shift loop (`scatter2c`, checked and unchecked) writes the
/// same keys at the same positions as the pair loop, on every digit of u32
/// keys (the digit at shift s of keys built so that it varies).
#[test]
fn gargantua_scatter_const_shift_matches_pair() {
    let mut rng = Rng(37);
    for n in [0, 1, 2, 3, 5, 64, 257, 1001] {
        for shift in [0u32, 8, 16, 24] {
            let input: Vec<u32> = (0..n).map(|_| rng.next() as u32).collect();
            let off: Hist = [0; BUCKETS];
            for w_log in [0, 2] {
                let plain = trace_shift(&input, &off, Scatter::<u32>::new(w_log, true, false), shift);
                for unchecked in [false, true] {
                    let mut sc = Scatter::<u32>::new(w_log, true, false).const_shift();
                    if unchecked {
                        sc = sc.unchecked();
                    }
                    let c = trace_shift(&input, &off, sc, shift);
                    assert_eq!(plain, c, "n {} shift {} w_log {} {}", n, shift, w_log, unchecked);
                }
            }
        }
    }
}

/// The trace of a scatter of `input` on the digit at `shift` with `sc`.
fn trace_shift(input: &[u32], off: &Hist, mut sc: Scatter<u32>, shift: u32) -> Trace {
    let mut keys = [0u32; 4];
    let mut slots = Slots::new(&mut keys, 2, 1);
    sc.start(off);
    let mut rec = Record::default();
    scatter(input, shift, &mut sc, &mut slots, &mut rec);
    sc.drain(&mut slots, &mut rec);
    (rec.per_key(), sc.pos)
}

#[test]
fn gargantua_scatter_stagger_keeps_positions() {
    // A rotation changes where keys sit in the buffers, not where they land:
    // the same keys at the same positions, flushes split around the buffer's
    // end.
    let mut rng = Rng(29);
    for n in [0, 1, 3, 5, 17, 64, 333, 1024] {
        for input in bucket_streams(n, n as u64 + 5) {
            for w_log in [0, 1, 2, 3] {
                let mut stag: Hist = [0; BUCKETS];
                stag.iter_mut().for_each(|s| *s = (rng.next() % (1 << w_log)) as usize);
                let mut off: Hist = [0; BUCKETS];
                off.iter_mut().for_each(|o| *o = (rng.next() % 11) as usize);
                for pair in [false, true] {
                    let plain = scatter_trace(&input, &off, w_log, pair, None);
                    let rotated = scatter_trace(&input, &off, w_log, pair, Some(&stag));
                    assert_eq!(plain, rotated, "n {} w_log {} pair {}", n, w_log, pair);
                    let sc = Scatter::<u32>::new(w_log, pair, true).unchecked();
                    let unchecked = trace_with(&input, &off, sc, Some(&stag));
                    assert_eq!(plain, unchecked, "unchecked n {} w_log {}", n, w_log);
                }
            }
        }
    }
}

#[test]
fn gargantua_stagger_formula() {
    let count = |s: &Hist, v: usize| s.iter().filter(|&&x| x == v).count();
    // 256-byte buffers, 64-byte lines, 4 KiB per way: groups of 16 buffers,
    // group g rotated by g lines mod 4: each of the 4 rotations 64 times
    // (in u32 keys: 0, 16, 32, 48).
    let s = stagger(256, 64, 4096, 4);
    for v in [0, 16, 32, 48] {
        assert_eq!(count(&s, v), 64, "rotation {}", v);
    }
    // Shuffled: not the plain group order; fixed seed: the same each time.
    let plain: Vec<usize> = (0..BUCKETS).map(|i| i / 16 % 4 * 16).collect();
    assert_ne!(s.to_vec(), plain);
    assert_eq!(s, stagger(256, 64, 4096, 4));
    // The 16 buckets of the round-robin 16 i (one per group) do not all
    // share one rotation.
    assert!((0..16).any(|g| s[16 * g] != s[0]));
    // u64 keys, 128-byte lines, 16 KiB per way: groups of 64, two rotations.
    let s = stagger(256, 128, 16384, 8);
    assert_eq!((count(&s, 0), count(&s, 16)), (128, 128));
    // A buffer within one line: no rotation; buffers below a line:
    // rotations within the buffer.
    assert!(stagger(64, 64, 4096, 4).iter().all(|&x| x == 0));
    assert!(stagger(16, 64, 4096, 8).iter().all(|&x| x < 2));
    // Buffers of two ways (8 KiB): groups of one, bucket i rotated by i
    // lines mod 128 lines: each of the 128 line rotations twice.
    let s = stagger(1 << 13, 64, 4096, 4);
    assert!(s.iter().all(|&x| x % 16 == 0 && x < 2048));
    assert!((0..128).all(|l| count(&s, 16 * l) == 2));
}

#[test]
fn gargantua_read_chains_frees_slots() {
    let mut keys: Vec<u32> = (0..11).collect();
    let mut slots = Slots::new(&mut keys, 2, 4);
    let mut sc = Scatter::<u32>::new(1, false, false);
    sc.start(&[0; BUCKETS]);
    let mut rec = Record::default();
    let chain = slots.first_chain();
    let before = slots.free_len();
    read_chains(&[(&chain, 11)], 0, &mut sc, &mut slots, &mut rec);
    assert_eq!(slots.free_len(), before + 3);
    assert_eq!(sc.pos.iter().sum::<usize>(), 11);
}

// ---- split pass ----

#[test]
fn gargantua_split_pass_stable_chains() {
    let mut rng = Rng(7);
    let orig: Vec<u32> = (0..37).map(|_| rng.next() as u32 % 6).map(|d| d | 0x100).collect();
    let h = histograms(&orig);
    for (pair, staggered) in [(false, false), (true, false), (false, true), (true, true)] {
        let mut keys = orig.clone();
        let mut slots = Slots::new(&mut keys, 3, aux_slots(37, 8));
        let total = slots.total();
        let mut sc = Scatter::new(2, pair, staggered);
        if staggered {
            sc.wc.stag.iter_mut().enumerate().for_each(|(i, s)| *s = i % 4);
        }
        let mut out = Chains::new();
        let first = vec![slots.first_chain()];
        split_pass(&whole(&first, &[37]), 0, &mut sc, &mut slots, &mut out);
        let mut used = 0;
        for (d, &c) in h[0].iter().enumerate() {
            let want: Vec<u32> = orig.iter().copied().filter(|k| k.digit(0) == d).collect();
            assert_eq!(chain_keys(&slots, &out.lists[d], c), want, "bucket {}", d);
            assert_eq!(sc.pos[d], c);
            used += out.lists[d].len();
        }
        assert_eq!(used + slots.free_len(), total);
    }
}

// ---- place pass ----

#[test]
fn gargantua_place_pass_positions() {
    let mut rng = Rng(11);
    let orig: Vec<u32> = (0..45).map(|_| rng.next() as u32 & 0x0F0F).collect();
    let mut want = orig.clone();
    want.sort_by_key(|k| k & 0xFF);
    let h = histograms(&orig);
    for (pair, staggered) in [(false, false), (true, true)] {
        let mut keys = orig.clone();
        let mut slots = Slots::new(&mut keys, 3, aux_slots(45, 8));
        let mut sc = Scatter::new(1, pair, staggered);
        if staggered {
            sc.wc.stag.iter_mut().enumerate().for_each(|(i, s)| *s = i % 2);
        }
        let first = vec![slots.first_chain()];
        let out = place_pass(&whole(&first, &[45]), 0, &h[0], &mut sc, &mut slots);
        assert_eq!(out.len(), 6);
        assert!(!out.contains(&NONE));
        let mut got = Vec::new();
        for (j, &s) in out.iter().enumerate() {
            got.extend_from_slice(&chain_keys(&slots, &[s], (45 - 8 * j).min(8)));
        }
        assert_eq!(got, want);
    }
}

// ---- count of the last digit ----

/// The count tests' inputs: random, all equal, runs of 16 equal keys.
fn count_inputs(n: usize, seed: u64) -> Vec<Vec<u64>> {
    let mut rng = Rng(seed);
    let random: Vec<u64> = (0..n).map(|_| rng.next()).collect();
    let runs = (0..n).map(|i| random[i / 16 * 16]).collect();
    vec![random, vec![0xABCD_EF01_2345_6789; n], runs]
}

#[test]
fn gargantua_count4_matches_count1() {
    for n in [0, 1, 3, 4, 5, 8, 15, 16, 17, 1000, 4099] {
        for keys in count_inputs(n, n as u64 + 7) {
            for shift in [0, 8, 56] {
                let mut want: Hist = [0; BUCKETS];
                count1(&keys, shift, &mut want);
                let mut lanes: Hists = [0; 4 * (BUCKETS + 1)];
                count4(&keys, shift, &mut lanes);
                assert_eq!(fold(&lanes), want, "n {} shift {}", n, shift);
                assert_eq!(want.iter().sum::<usize>(), n);
                // The padding counters between the histograms stay at 0.
                assert!((1..=4).all(|i| lanes[i * (BUCKETS + 1) - 1] == 0));
            }
        }
    }
}

#[test]
fn gargantua_count_chains_both_ways() {
    let mut rng = Rng(31);
    let orig: Vec<u32> = (0..203).map(|_| rng.next() as u32).collect();
    let mut keys = orig.clone();
    let mut slots = Slots::new(&mut keys, 3, aux_slots(203, 8));
    let mut sc = Scatter::new(1, false, false);
    let mut out = Chains::new();
    let first = vec![slots.first_chain()];
    split_pass(&whole(&first, &[203]), 0, &mut sc, &mut slots, &mut out);
    let counts = sc.pos.to_vec();
    let want = histograms(&orig)[3];
    for four in [false, true] {
        assert_eq!(count_chains(&whole(&out.lists, &counts), 24, &slots, four), want);
    }
}

// ---- un-scramble ----

/// Writes output slice j (the positions j K.. as values) into slot `src[j]`
/// of an array of n keys in slots of 4, `aux` auxiliary slots; un-scrambles
/// with `f`; the array must read 0, 1, 2...
pub(super) fn unscramble_case(n: usize, aux: usize, src: &[u32],
                              f: impl Fn(&mut Slots<'_, u32>, &mut [u32])) {
    let mut keys = vec![u32::MAX; n];
    {
        let mut slots = Slots::new(&mut keys, 2, aux);
        assert_eq!(src.len(), slots.out_slots());
        for (j, &s) in src.iter().enumerate() {
            let slice: Vec<u32> = (4 * j as u32..n.min(4 * j + 4) as u32).collect();
            slots.write(s, 0, &slice);
        }
        f(&mut slots, &mut src.to_vec());
    }
    assert_eq!(keys, (0..n as u32).collect::<Vec<_>>(), "src {:?}", src);
}

#[test]
fn gargantua_unscramble_crafted() {
    let un = unscramble::<u32>;
    unscramble_case(16, 2, &[0, 1, 2, 3], un);
    // A chain from free slot 1 to auxiliary slot 5.
    unscramble_case(16, 2, &[5, 0, 2, 3], un);
    // A long chain: 3 <- 2 <- 1 <- 0 <- aux 4.
    unscramble_case(16, 2, &[4, 0, 1, 2], un);
    // Pure cycles: (0 1 2) and (3 4).
    unscramble_case(20, 1, &[1, 2, 0, 4, 3], un);
    // Chains and a cycle; the tail's slice in an array slot.
    unscramble_case(18, 3, &[6, 2, 1, 5, 0], un);
    // The tail's slice in an auxiliary slot, a cycle among the rest.
    unscramble_case(14, 2, &[1, 2, 0, 4], un);
    // Only a tail (n < K).
    unscramble_case(3, 2, &[1], un);
}

#[test]
fn gargantua_unscramble_steps() {
    assert_eq!(sources(&[5, 0, 2, 3]), vec![true, false, true, true]);
    assert_eq!(sources(&[4, 6, 1]), vec![false, true, false]);
    // Chains alone settle a map without cycles; cycles alone a permutation.
    unscramble_case(12, 3, &[4, 0, 5], place_chains);
    unscramble_case(12, 1, &[2, 0, 1], place_cycles);
}

#[test]
fn gargantua_unscramble_random_maps() {
    let mut rng = Rng(3);
    for _ in 0..300 {
        let full = (rng.next() % 12) as usize;
        let tail = (rng.next() % 4) as usize;
        let aux = 1 + (rng.next() % 6) as usize + (tail > 0) as usize;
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
    }
}

// ---- variants ----

#[test]
fn gargantua_config_parse() {
    let a = |s| Config::parse(s).unwrap();
    assert_eq!(a("u"), Config::V0);
    let all = a("a234");
    assert_eq!(all.workflow, Workflow::Authors);
    assert!(all.pair && all.stagger && all.four_hists);
    assert!(!all.unchecked && a("a2x").unchecked);
    assert!(!all.stream && a("a24s").stream && a("us").stream && !a("u").stream);
    assert!(a("a24p").prefetch && a("a24sp").prefetch && !a("a24s").prefetch);
    assert_eq!((a("a24").wc_lines, a("a24h").wc_lines, a("a24q").wc_lines), (0, 2, 1));
    assert_eq!(super::wc_keys_cfg::<u32>(a("a24h")), 32);
    assert_eq!(super::wc_keys_cfg::<u64>(a("a24q")), 8);
    assert_eq!(super::wc_keys_cfg::<u32>(a("a24")), super::wc_keys::<u32>());
    assert!(a("a24f").fixed && !a("a24").fixed && a("a24hf").wc_lines == 2);
    assert!(a("a24c").const_shift && a("a24sc").const_shift && !a("a24").const_shift);
    assert!(a("a24scd").divert && a("ud").divert && !a("a24sc").divert);
    assert!(a("a24sl").lean && a("u2l").lean && !a("a24s").lean);
    assert!(a("a24slm").partition && a("um").partition && !a("a24sl").partition);
    assert!(a("a24slr").by_size && a("ur").by_size && !a("a24slm").by_size);
    assert!(a("a24slmg").gather && a("umg").gather && !a("a24slm").gather);
    assert!(a("a24slmgb").split && a("umgb").split && !a("a24slmg").split);
    let u3 = a("u3");
    let got = (u3.workflow, u3.pair, u3.stagger, u3.four_hists, u3.unchecked);
    assert_eq!(got, (Workflow::Upfront, false, true, false, false));
    for bad in ["", "x", "a5", "ua", "a2z"] {
        assert_eq!(Config::parse(bad), None, "{}", bad);
    }
}

// ---- end to end ----

/// Sorts a copy of `keys` with slots of k and buffers of w, every variant,
/// checks it against `sort_unstable`.
fn check<T: Key + Ord + std::fmt::Debug>(keys: &[T], k: usize, w: usize) {
    let mut want = keys.to_vec();
    want.sort_unstable();
    for cfg in variants() {
        let mut got = keys.to_vec();
        sort_with(&mut got, k, w, cfg);
        assert!(got == want, "n {} k {} w {} {:?}", keys.len(), k, w, cfg);
    }
}

/// The test distributions, n keys from 64-bit draws `bits` wide.
pub(super) fn shapes(n: usize, bits: u32, seed: u64) -> Vec<Vec<u64>> {
    let mut rng = Rng(seed);
    let top = |v: u64| v << (64 - bits) >> (64 - bits);
    let random: Vec<u64> = (0..n).map(|_| top(rng.next())).collect();
    let mut sorted = random.clone();
    sorted.sort_unstable();
    let reversed: Vec<u64> = sorted.iter().rev().copied().collect();
    vec![
        random.clone(),
        vec![top(0xDEAD_BEEF_1234_5678); n],
        random.iter().map(|v| top(v % 5 * 0x0101_0101_0101_0101)).collect(),
        sorted,
        reversed,
        random.iter().map(|v| v & 0xFF00).collect(),
        random.iter().map(|v| v >> (bits - 8) << (bits - 8)).collect(),
        random.iter().map(|v| v & 0x0003_0000_0F00_00FF & top(u64::MAX)).collect(),
        (0..n).map(|i| random[i / 16 * 16]).collect(),
        random.iter().enumerate().map(|(i, v)| v & !0xFF | (16 * i as u64 % 256)).collect(),
    ]
}

/// Every shape at every size of `sizes`, u32 and u64, slots of k, buffers w.
fn check_all(sizes: &[usize], k: usize, w: usize, k64: usize, w64: usize) {
    for &n in sizes {
        for keys in shapes(n, 32, n as u64 + 1) {
            check(&keys.iter().map(|&v| v as u32).collect::<Vec<_>>(), k, w);
        }
        for keys in shapes(n, 64, n as u64 + 2) {
            check(&keys, k64, w64);
        }
    }
}

#[test]
fn gargantua_e2e_tiny_slots() {
    for (k, w) in [(16, 4), (8, 2), (16, 16), (1, 1)] {
        let sizes = [0, 1, 2, 3, k - 1, k, k + 1, 5 * k, 5 * k + 3, 300 * k + 7, 2000];
        check_all(&sizes, k, w, k, w);
    }
}

#[test]
fn gargantua_e2e_defaults() {
    let (k, w) = (slot_keys::<u32>(), wc_keys::<u32>());
    let (k64, w64) = (slot_keys::<u64>(), wc_keys::<u64>());
    let sizes = [0, 1, 2, 100, 1000, k - 1, k, k + 1, 7 * k + 5, 300_000];
    check_all(&sizes, k, w, k64, w64);
    check_all(&[k64 - 1, k64, k64 + 1, 3 * k64 + 1], k, w, k64, w64);
}

#[test]
fn gargantua_e2e_many_partial_slots() {
    // Slots much larger than the buckets' share: most slots in use are
    // partial, the case the auxiliary bound is sized for.
    let mut rng = Rng(5);
    for n in [256 * 40, 256 * 64 + 17, 100_000] {
        let keys: Vec<u32> = (0..n).map(|_| rng.next() as u32).collect();
        check(&keys, 64, 4);
        check(&keys, 256, 64);
    }
}

#[test]
fn gargantua_sort_entry() {
    let mut rng = Rng(9);
    let keys: Vec<u64> = (0..50_000).map(|_| rng.next()).collect();
    let mut want = keys.clone();
    want.sort_unstable();
    let mut got = keys.clone();
    sort(&mut got);
    assert_eq!(got, want);
    for cfg in variants() {
        let mut got: Vec<u32> = keys.iter().map(|&v| v as u32).collect();
        let mut want32 = got.clone();
        want32.sort_unstable();
        sort_cfg(&mut got, cfg);
        assert_eq!(got, want32, "{:?}", cfg);
    }
}

// ---- Miri ----

#[test]
fn miri_gargantua_u32() {
    let mut rng = Rng(13);
    let keys: Vec<u32> = (0..100).map(|_| rng.next() as u32).collect();
    check(&keys, 8, 2);
    check(&keys[..5], 8, 2);
}

#[test]
fn miri_gargantua_u64() {
    let mut rng = Rng(17);
    let keys: Vec<u64> = (0..77).map(|_| rng.next() >> (rng.next() % 64)).collect();
    check(&keys, 4, 2);
    unscramble_case(18, 3, &[6, 2, 1, 5, 0], unscramble);
}

// ---- streaming stores ----

/// Miri: the streaming copy's three parts (head, 64-byte loop, 16-byte loop,
/// tail) on a few misalignments, and a sort with 64-byte flushes (W = 16 u32).
#[test]
fn miri_gargantua_stream() {
    let src: Vec<u8> = (0..160u32).map(|i| i as u8).collect();
    for (mis, len) in [(0, 0), (3, 13), (0, 64), (5, 100), (12, 150)] {
        let mut buf = vec![0u8; 192];
        let at = ((buf.as_ptr() as usize).wrapping_neg() & 15) + mis;
        // SAFETY: at + len <= 15 + 12 + 150 < 192; src has 160 >= len bytes.
        unsafe { super::stream::copy(src.as_ptr(), buf.as_mut_ptr().add(at), len) };
        super::stream::fence();
        assert_eq!(&buf[at..at + len], &src[..len]);
    }
    let mut rng = Rng(29);
    let keys: Vec<u32> = (0..300).map(|_| rng.next() as u32).collect();
    let mut want = keys.clone();
    want.sort_unstable();
    let mut got = keys;
    sort_with(&mut got, 64, 16, Config::parse("a24s").unwrap());
    assert_eq!(got, want);
}

/// `stream::copy` against a plain copy: every destination misalignment
/// (0 to 15 bytes, so every head length), lengths 0 to 300 bytes (no
/// 16-byte block, one, the 64-byte loop and every tail), the bytes around
/// the range untouched; then `fence` (no effect to check, it must not fault).
#[test]
fn gargantua_stream_copy() {
    let src: Vec<u8> = (0..400u32).map(|i| (i * 7 + 3) as u8).collect();
    for mis in 0..16 {
        for len in 0..300 {
            let mut buf = vec![0xAAu8; 400 + 32];
            let base = (buf.as_ptr() as usize).wrapping_neg() & 15;
            let at = base + mis;
            // SAFETY: src has 400 >= len bytes; buf has 432 bytes and
            // at + len <= 31 + 299 < 432; distinct allocations.
            unsafe { super::stream::copy(src.as_ptr().add(5), buf.as_mut_ptr().add(at), len) };
            super::stream::fence();
            assert_eq!(&buf[at..at + len], &src[5..5 + len], "mis {} len {}", mis, len);
            assert!(buf[..at].iter().chain(&buf[at + len..]).all(|&b| b == 0xAA), "{} {}", mis, len);
        }
    }
}

// ---- prefetch across a slot jump ----

/// `prefetch::split_at` keeps the last eighth (rounded down) for after the
/// hint; `prefetch::lines` never faults, even on addresses not mapped.
#[test]
fn gargantua_prefetch_parts() {
    use super::prefetch::{lines, split_at};
    for (len, head) in [(0, 0), (1, 1), (7, 7), (8, 7), (4096, 3584), (4095, 3584)] {
        assert_eq!(split_at(len), head, "{}", len);
    }
    lines(std::ptr::null(), 4096);
    lines(usize::MAX as *const u8, 1024);
    let v = [1u8; 100];
    lines(v.as_ptr(), 100);
}

// ---- fixed-size flushes ----

/// `slots::copy_fixed` against a plain copy: lengths 0 to 300 bytes (the
/// three fixed sizes and every other one), 8 misalignments of each side, the
/// bytes around the range untouched.
#[test]
fn gargantua_copy_fixed() {
    let src: Vec<u8> = (0..400u32).map(|i| (i * 13 + 1) as u8).collect();
    for len in 0..300 {
        for (ms, md) in [(0, 0), (1, 3), (5, 0), (0, 7), (3, 3), (7, 1), (2, 6), (6, 2)] {
            let mut buf = vec![0x55u8; 400];
            // SAFETY: ms + len < 400 and md + len < 400; distinct allocations.
            unsafe { super::slots::copy_fixed(src.as_ptr().add(ms), buf.as_mut_ptr().add(md), len) };
            assert_eq!(&buf[md..md + len], &src[ms..ms + len], "len {} {} {}", len, ms, md);
            assert!(buf[..md].iter().chain(&buf[md + len..]).all(|&b| b == 0x55), "len {}", len);
        }
    }
}

// ---- diverting mode (finish.rs) ----

/// The prefix digits: ceil((log2 n + 3) / 8) of the most significant ones,
/// all of them when fewer.
#[test]
fn gargantua_prefix_digits() {
    use super::finish::prefix_digits;
    let all: Vec<usize> = (0..8).collect();
    assert_eq!(prefix_digits(&all, 50_000_000), &[4, 5, 6, 7]); // 26 + 3 bits
    assert_eq!(prefix_digits(&all, 1 << 21), &[5, 6, 7]); // 21 + 3 = 24 bits
    assert_eq!(prefix_digits(&all, (1 << 21) + 1), &[4, 5, 6, 7]); // 22 + 3
    assert_eq!(prefix_digits(&all, 1000), &[6, 7]); // 10 + 3
    assert_eq!(prefix_digits(&all, 2), &[7]);
    assert_eq!(prefix_digits(&[1, 3], 50_000_000), &[1, 3]);
    assert_eq!(prefix_digits(&[], 1000), &[] as &[usize]);
}

/// The finish against `sort_unstable`: keys sorted on their prefix only
/// (random low bits: the insertion path), one prefix for every key with the
/// low bits reversed (the budget runs out: the groups path), and both
/// helpers alone (a stopped insertion leaves a permutation sorted on the
/// prefix; the groups sort each run).
#[test]
fn gargantua_finish_paths() {
    use super::finish::{finish, insertion_within, sort_groups};
    let mut rng = Rng(41);
    for n in [0usize, 1, 2, 3, 17, 1000, 5000] {
        for shift in [8u32, 16, 32] {
            let mut keys: Vec<u64> = (0..n).map(|_| rng.next()).collect();
            keys.sort_by_key(|&k| k >> shift);
            let mut want = keys.clone();
            want.sort_unstable();
            let mut got = keys.clone();
            finish(&mut got, shift);
            assert_eq!(got, want, "n {} shift {}", n, shift);
            let mut groups = keys.clone();
            sort_groups(&mut groups, shift);
            assert_eq!(groups, want, "groups n {} shift {}", n, shift);
        }
        // One prefix, low bits descending: insertion needs ~n^2 / 2 moves.
        let mut one: Vec<u64> = (0..n as u64).rev().map(|i| (7 << 40) | i).collect();
        let mut want = one.clone();
        want.sort_unstable();
        let mut stopped = one.clone();
        if n > 3 {
            assert!(!insertion_within(&mut stopped, 2 * n));
            let mut s = stopped.clone();
            s.sort_unstable();
            assert_eq!(s, want, "a stopped insertion keeps the keys");
        }
        finish(&mut one, 40);
        assert_eq!(one, want, "one group n {}", n);
    }
}

/// The parallel finish: cuts at prefix changes only (each cut starts a new
/// prefix, the key before it has a smaller one), increasing, at most t - 1;
/// the result equal to `sort_unstable` for 1 to 7 threads, with few prefixes
/// (one group spanning every nominal cut) and many.
#[test]
fn gargantua_par_finish() {
    use super::finish::{cuts, par_finish};
    let mut rng = Rng(43);
    for n in [0usize, 1, 2, 5, 100, 3000] {
        for (shift, spread) in [(8u32, u64::MAX), (40, 3 << 40), (40, 1 << 40)] {
            let mut keys: Vec<u64> = (0..n).map(|_| rng.next() % spread.max(1)).collect();
            keys.sort_by_key(|&k| k >> shift);
            let mut want = keys.clone();
            want.sort_unstable();
            for t in 1..=7 {
                let c = cuts(&keys, shift, t);
                assert!(c.len() < t.max(1) && c.windows(2).all(|w| w[0] < w[1]));
                for &x in &c {
                    assert!(x > 0 && x < n && keys[x - 1] >> shift < keys[x] >> shift);
                }
                let mut got = keys.clone();
                par_finish(&mut got, shift, t, t);
                assert_eq!(got, want, "n {} shift {} t {}", n, shift, t);
                let mut got = keys.clone();
                par_finish(&mut got, shift, t, 8 * t);
                assert_eq!(got, want, "n {} shift {} t {} in 8 t parts", n, shift, t);
            }
        }
    }
}

// ---- lean loop ----

/// The lean loop writes the same keys at the same positions as the pair
/// loop and leaves the same final positions: random keys on every u32 digit,
/// buffers of 1 to 8 keys, buckets starting at 0 (split passes) or at random
/// offsets (the last pass: first runs partial).
#[test]
fn gargantua_scatter_lean_matches_pair() {
    let mut rng = Rng(47);
    for n in [0, 1, 2, 3, 5, 64, 257, 1001] {
        for shift in [0u32, 8, 24] {
            let input: Vec<u32> = (0..n).map(|_| rng.next() as u32).collect();
            for zero in [true, false] {
                let mut off: Hist = [0; BUCKETS];
                if !zero {
                    off.iter_mut().for_each(|o| *o = (rng.next() % 100) as usize);
                }
                for w_log in [0, 1, 2, 3] {
                    let plain = trace_shift(&input, &off, Scatter::<u32>::new(w_log, true, false), shift);
                    let lean = Scatter::<u32>::new(w_log, true, false).lean();
                    assert!(lean.lean.is_some());
                    let got = trace_shift(&input, &off, lean, shift);
                    assert_eq!(plain, got, "n {} shift {} w_log {} zero {}", n, shift, w_log, zero);
                }
            }
        }
    }
    // Not taken with one key per step or with stagger.
    assert!(Scatter::<u32>::new(2, false, false).lean().lean.is_none());
    assert!(Scatter::<u32>::new(2, true, true).lean().lean.is_none());
}

// ---- partition mode (leaves.rs) ----

/// Bucket ends on the top digit, and the sort of each bucket on 1 to 5
/// threads, against `sort_unstable`: keys sorted on their top byte only,
/// with every bucket, a few, or one.
#[test]
fn gargantua_sort_buckets() {
    use super::leaves::{bucket_ends, sort_buckets};
    let mut rng = Rng(53);
    for n in [0usize, 1, 2, 7, 300, 5000] {
        for spread in [u32::MAX, 0x03FF_FFFF, 0x00FF_FFFF] {
            let mut keys: Vec<u32> = (0..n).map(|_| rng.next() as u32 % spread.max(1)).collect();
            keys.sort_by_key(|&k| k >> 24);
            let ends = bucket_ends(&keys, 24);
            assert_eq!(ends.len(), BUCKETS);
            assert_eq!(*ends.last().unwrap(), n);
            for d in 0..BUCKETS {
                let start = if d == 0 { 0 } else { ends[d - 1] };
                assert!(keys[start..ends[d]].iter().all(|&k| (k >> 24) as usize == d));
            }
            let mut want = keys.clone();
            want.sort_unstable();
            for t in 1..=5 {
                let mut got = keys.clone();
                sort_buckets(&mut got, 24, t);
                assert_eq!(got, want, "n {} spread {:x} t {}", n, spread, t);
            }
        }
    }
}

/// The depth rule: one digit while n / 256 keys fit a leaf group
/// (LEAF_SLACK x LEAF_KEYS = 131 072), two up to 256 times that, none
/// (the plain LSD) when it would take every digit; and the groups sorted on
/// 1 to 5 threads against `sort_unstable` (keys sorted on their top 16 bits).
#[test]
fn gargantua_depth_and_groups() {
    use super::leaves::{depth, sort_groups};
    let leaf = 131_072usize;
    assert_eq!(depth(0, 4), Some(1));
    assert_eq!(depth(256 * leaf, 4), Some(1));
    assert_eq!(depth(256 * leaf + 1, 4), Some(2));
    assert_eq!(depth(100_000_000, 4), Some(2));
    assert_eq!(depth(256 * 256 * leaf + 1, 4), Some(3));
    assert_eq!(depth(100_000_000, 2), None);
    assert_eq!(depth(1000, 1), None);
    let mut rng = Rng(59);
    for n in [0usize, 1, 3, 500, 20_000] {
        let mut keys: Vec<u32> = (0..n).map(|_| rng.next() as u32).collect();
        keys.sort_by_key(|&k| k >> 16);
        let mut want = keys.clone();
        want.sort_unstable();
        for t in 1..=5 {
            for parts in [t, 8 * t] {
                let mut got = keys.clone();
                sort_groups(&mut got, 16, t, parts);
                assert_eq!(got, want, "n {} t {} parts {}", n, t, parts);
            }
        }
    }
}

/// The parts of `split_at` are the array in order, one more than the cuts;
/// `share` works on each part exactly once, with fewer, as many and more
/// threads than parts, empty parts and no part at all.
#[test]
fn gargantua_share() {
    use super::share::{share, split_at};
    let mut keys: Vec<u32> = (0..100).collect();
    for cuts in [vec![], vec![0], vec![100], vec![1, 1, 40, 99], (1..100).collect::<Vec<_>>()] {
        let parts = split_at(&mut keys, &cuts);
        assert_eq!(parts.len(), cuts.len() + 1);
        assert_eq!(parts.concat(), (0..100).collect::<Vec<u32>>());
        let lens: Vec<usize> = parts.iter().map(|p| p.len()).collect();
        assert_eq!(lens[0], cuts.first().copied().unwrap_or(100));
        for t in [0, 1, 2, 5, 200] {
            let mut got = keys.clone();
            share(split_at(&mut got, &cuts), t, |p| p.iter_mut().for_each(|k| *k += 1000));
            assert!(got.iter().zip(&keys).all(|(g, k)| *g == k + 1000), "t {} {:?}", t, cuts);
        }
    }
    share(Vec::<&mut [u32]>::new(), 3, |_| panic!("no part to work on"));
}
