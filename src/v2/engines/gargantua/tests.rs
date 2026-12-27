use super::count::{count1, count4, count_chains, fold, Hists};
use super::crew::with;
use super::digits::{active_digits, histograms, offsets, Hist, Key, BUCKETS};
use super::place::place_pass;
use super::scatter::{read_chains, scatter, stagger, whole, Scatter, Target};
use super::slots::{Slots, NONE};
use super::split::{split_pass, Chains};
use super::unscramble::{place_chains, place_cycles, sources, unscramble};
use super::{aux_slots, slot_keys, sort, sort_cfg, sort_with, wc_keys, AUX_MAX};
use super::{Config, Workflow};

/// Every variant measured (`Config::parse` names).
const VARIANTS: [&str; 54] = [
    "a24e", "a24sle", "a24slde", "ue",
    "u", "u2", "u3", "u23", "a", "a2", "a3", "a4", "a23", "a234", "ax", "a234x", "us", "a24s", "a234xs",
    "up", "a24p", "a24sp", "a24h", "a24q", "a24sh", "a24f", "a24hf", "uf", "a24c", "a24xc", "u2c",
    "a234c", "ud", "a24d", "a24scd", "a24l", "a24sld", "u2l", "a234l", "a2l", "um", "a24slm",
    "a24m", "ur", "a24slr", "umg", "a24slmg", "umgb", "a24slmgb",
    "a24slpv", "a24slmgbpv", "a24slo", "a24sli", "a24slmgbi",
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
    let mut slots = Slots::new(&mut keys, 0, 2, 3);
    assert_eq!((slots.full(), slots.space().slice(2), slots.total()), (2, 0..2, 5));
    assert_eq!(slots.first_chain(), vec![0, 1, 2]);
    assert_eq!(chain_keys(&slots, &[2], 2), vec![8, 9]);
    assert_eq!(slots.free_len(), 2);
    assert_eq!((slots.pop(), slots.pop()), (3, 4));
    slots.push(4);
    assert_eq!(slots.pop(), 4);
    // No tail: every auxiliary slot is free.
    let mut keys = [0u32; 8];
    let slots = Slots::new(&mut keys, 0, 2, 3);
    assert_eq!((slots.first_chain(), slots.free_len()), (vec![0, 1], 3));
}

/// A head: the slots start past it, the loose keys (the tail, then the head)
/// fill the first auxiliary slots, slice 0 is the head at its slot's end.
#[test]
fn gargantua_slots_head() {
    let mut keys: Vec<u32> = (0..14).collect();
    {
        let mut slots = Slots::new(&mut keys, 3, 2, 4);
        let sp = slots.space();
        assert_eq!((sp.full(), sp.heads(), sp.first(), sp.len(), sp.out_slots()), (2, 1, 1, 14, 4));
        assert_eq!((sp.slice(0), sp.slice(1), sp.slice(2), sp.slice(3)), (1..4, 0..4, 0..4, 0..3));
        assert_eq!((slots.first_chain(), slots.free_len()), (vec![0, 1, 2, 3], 2));
        let input = chain_keys(&slots, &[0, 1, 2, 3], 14);
        assert_eq!(input, vec![3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 0, 1, 2]);
        slots.write(5, 1, &[100, 101, 102]);
        slots.write(4, 0, &[111, 112, 113]);
        assert_eq!(slots.store_ends(&[5, 0, 1, 4]), &[0, 1]);
    }
    assert_eq!(keys, vec![100, 101, 102, 3, 4, 5, 6, 7, 8, 9, 10, 111, 112, 113]);
    // A head only, no full slot: one loose slot.
    let mut keys = [7u32, 8, 9];
    let slots = Slots::new(&mut keys, 3, 2, 2);
    assert_eq!((slots.full(), slots.out_slots(), slots.first_chain()), (0, 1, vec![0]));
    // `write_head`: a part of the head, up to its last key.
    // SAFETY: the array's head, used by no one else.
    unsafe { slots.space().write_head(2, &[80, 90]) };
    drop(slots);
    assert_eq!(keys, [7, 80, 90]);
}

/// A head of a whole slot would be a slot.
#[test]
#[should_panic]
fn gargantua_slots_head_of_a_slot() {
    let _ = Slots::new(&mut [0u32; 9], 4, 2, 4);
}

/// `line_head`: under a slot and under the array, else none; `short_slots`:
/// whether the head costs a full slot.
#[test]
fn gargantua_line_head() {
    use super::{line_head, short_slots};
    let a = [0u32; 80];
    for i in 0..16 {
        let head = line_head(&a[i..], 64);
        assert!(head < 16 && (a[i + head..].as_ptr() as usize).is_multiple_of(64));
        assert_eq!(line_head(&a[i..], 8), if head < 8 { head } else { 0 });
        assert_eq!(line_head(&a[i..i + 5], 64), if head < 5 { head } else { 0 });
    }
    assert_eq!((short_slots(17, 2, 4), short_slots(17, 1, 4), short_slots(3, 2, 4)), (1, 0, 0));
}

/// Every placement of the array on its line (a head of 0 to 15 keys of 4
/// bytes, 0 to 7 of 8), small slots and the default ones, sorted.
#[test]
fn gargantua_every_head() {
    fn case<T: Key + std::fmt::Debug>(from: impl Fn(u64) -> T) {
        let mut rng = Rng(71);
        for at in 0..64 / size_of::<T>() {
            for (n, k, w) in [(2, 16, 4), (17, 16, 4), (1000, 16, 16), (4099, 32, 8), (30_000, 4096, 64)] {
                let mut a: Vec<T> = (0..at + n).map(|_| from(rng.next())).collect();
                let mut want = a.clone();
                want[at..].sort_unstable();
                for v in ["u", "a24", "a24sl", "a24slmgb", "a24slr", "a24sld"] {
                    let mut got = a.clone();
                    // `a` itself for the last variant: another placement.
                    sort_with(&mut got[at..], k, w, Config::parse(v).unwrap());
                    assert_eq!(got, want, "{} keys from {} in slots of {}, {}", n, at, k, v);
                }
                sort_with(&mut a[at..], k, w, Config::parse("a24slo").unwrap());
                assert_eq!(a, want, "{} keys from {} in slots of {}", n, at, k);
            }
        }
    }
    case(|x| x as u32);
    case(|x| x);
}

#[test]
fn gargantua_slots_write_copy_tail() {
    let mut keys: Vec<u32> = (0..10).collect();
    {
        let mut slots = Slots::new(&mut keys, 0, 2, 3);
        slots.write(3, 0, &[40, 41, 42, 43]);
        slots.write(1, 2, &[90, 91]);
        assert_eq!(chain_keys(&slots, &[1, 3], 8), vec![4, 5, 90, 91, 40, 41, 42, 43]);
        slots.copy_slot(3, 0);
        slots.write(4, 0, &[70, 71]);
        assert_eq!(slots.store_ends(&[0, 1, 4]), &[0, 1]);
    }
    assert_eq!(keys, vec![40, 41, 42, 43, 4, 5, 90, 91, 70, 71]);
}

/// The allocations of the auxiliary slots: the loose keys' slots first, then `per` each,
/// the rest last; none of no slot.
#[test]
fn gargantua_slots_parts_of() {
    use super::slots::parts_of;
    assert_eq!(parts_of(9, 0, 9), vec![9]);
    assert_eq!(parts_of(9, 2, 3), vec![2, 3, 3, 1]);
    assert_eq!(parts_of(8, 2, 3), vec![2, 3, 3]);
    assert_eq!(parts_of(7, 0, 3), vec![3, 3, 1]);
    assert_eq!(parts_of(5, 1, 1), vec![1; 5]);
    assert_eq!(parts_of(3, 5, 2), vec![3]);
    assert_eq!(parts_of(4, 0, 100), vec![4]);
}

/// Auxiliary slots in several allocations hold what one allocation holds: each slot
/// written then read back, the loose keys kept, the keys copied home the same; the
/// allocations given back by as many calls as asked, each of them once.
#[test]
fn gargantua_slots_in_parts() {
    use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};
    for (head, n) in [(0, 10), (3, 14), (0, 8), (1, 9)] {
        for per in [1, 2, 3, 4, 7, 50] {
            let start: Vec<u32> = (0..n).collect();
            let (mut one, mut several) = (start.clone(), start.clone());
            let mut whole = Slots::new(&mut one, head, 2, 7);
            let mut parts = Slots::in_parts(&mut several, head, 2, 7, per);
            assert_eq!(whole.take_free(), parts.take_free(), "head {} n {} per {}", head, n, per);
            let (full, total) = (parts.full() as u32, parts.total() as u32);
            for slots in [&mut whole, &mut parts] {
                for s in (0..total).rev() {
                    slots.write(s, 0, &[s * 10, s * 10 + 1, s * 10 + 2, s * 10 + 3]);
                }
                for s in 0..total {
                    let want: Vec<u32> = (0..4).map(|i| s * 10 + i).collect();
                    assert_eq!(chain_keys(slots, &[s], 4), want, "per {} slot {}", per, s);
                }
                slots.copy_slot(total - 1, 0);
                assert_eq!(chain_keys(slots, &[0], 4)[0], (total - 1) * 10);
            }
            let calls = AtomicUsize::new(0);
            let loose = (head as usize + (n as usize - head as usize) % 4).div_ceil(4);
            let lead = if per < 7 { loose } else { 0 };
            let allocations = super::slots::parts_of(7, lead, per).len();
            let freed = parts.release(3, |tasks, work| (0..tasks).for_each(|i| {
                calls.fetch_add(1, Relaxed);
                work(i)
            }));
            let want = if allocations >= 2 { (allocations.min(3), allocations) } else { (0, 0) };
            assert_eq!((calls.load(Relaxed), freed), want, "per {} full {}", per, full);
            assert_eq!(parts.release(3, |_, _| panic!("nothing left")), 0);
        }
    }
}

#[test]
#[should_panic]
fn gargantua_slots_write_past_slot() {
    let mut keys = [0u32; 8];
    let mut slots = Slots::new(&mut keys, 0, 2, 1);
    slots.write(0, 3, &[1, 2]);
}

// ---- scatter ----

#[test]
fn gargantua_emit_aligned_runs() {
    let mut keys = [0u32; 4];
    let mut slots = Slots::new(&mut keys, 0, 2, 1);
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
    let mut slots = Slots::new(&mut keys, 0, 2, 1);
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
    let mut slots = Slots::new(&mut keys, 0, 2, 1);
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
    let mut slots = Slots::new(&mut keys, 0, 2, 1);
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
    let mut slots = Slots::new(&mut keys, 0, 2, 1);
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
    let mut slots = Slots::new(&mut keys, 0, 2, 4);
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
        let mut slots = Slots::new(&mut keys, 0, 3, aux_slots(37, 8));
        let total = slots.total();
        let mut sc = Scatter::new(2, pair, staggered);
        if staggered {
            sc.wc.stag.iter_mut().enumerate().for_each(|(i, s)| *s = i % 4);
        }
        let mut out = Chains::new();
        let first = vec![slots.first_chain()];
        split_pass(Some(whole(&first, &[37])), 0, &mut sc, &mut slots, &mut out);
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
        let mut slots = Slots::new(&mut keys, 0, 3, aux_slots(45, 8));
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
    let mut slots = Slots::new(&mut keys, 0, 3, aux_slots(203, 8));
    let mut sc = Scatter::new(1, false, false);
    let mut out = Chains::new();
    let first = vec![slots.first_chain()];
    split_pass(Some(whole(&first, &[203])), 0, &mut sc, &mut slots, &mut out);
    let counts = sc.pos.to_vec();
    let want = histograms(&orig)[3];
    for four in [false, true] {
        assert_eq!(count_chains(&whole(&out.lists, &counts), 24, &slots, four), want);
    }
}

// ---- un-scramble ----

/// `unscramble_head` without a head.
pub(super) fn unscramble_case(n: usize, aux: usize, src: &[u32],
                              f: impl Fn(&mut Slots<'_, u32>, &mut [u32])) {
    unscramble_head(0, n, aux, src, f)
}

/// Writes output slice j (its positions as values, from 0) into slot
/// `src[j]` of an array of n keys, `head` of them before its slots of 4,
/// `aux` auxiliary slots; un-scrambles with `f`; the array must read 0, 1,
/// 2...
pub(super) fn unscramble_head(head: usize, n: usize, aux: usize, src: &[u32],
                              f: impl Fn(&mut Slots<'_, u32>, &mut [u32])) {
    let mut keys = vec![u32::MAX; n];
    {
        let mut slots = Slots::new(&mut keys, head, 2, aux);
        assert_eq!(src.len(), slots.out_slots());
        for (j, &s) in src.iter().enumerate() {
            let r = slots.space().slice(j);
            let from = 4 * j - slots.first().min(4 * j) + r.start - slots.first().min(r.start);
            slots.write(s, r.start, &(from as u32..(from + r.len()) as u32).collect::<Vec<_>>());
        }
        f(&mut slots, &mut src.to_vec());
    }
    assert_eq!(keys, (0..n as u32).collect::<Vec<_>>(), "src {:?}", src);
}

#[test]
fn gargantua_unscramble_crafted() {
    let un = |s: &mut Slots<'_, u32>, src: &mut [u32]| unscramble(s, src);
    // A head of 3 and a tail of 1, slices anywhere; a head alone.
    unscramble_head(3, 12, 3, &[1, 4, 0, 3], un);
    unscramble_head(2, 2, 2, &[1], un);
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
        let head = (rng.next() % 4) as usize;
        let ends = (tail > 0) as usize + (head > 0) as usize;
        let aux = 1 + (rng.next() % 6) as usize + ends;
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
    }
}

/// Large pages: the whole pages of a range, none under 2 MiB; the hint
/// leaves what is written as it was.
#[test]
fn gargantua_huge_hint() {
    use super::huge::{hint, inside};
    const M: usize = 1 << 20;
    assert_eq!(inside(4096, 2 * M), Some((4096, 2 * M)));
    assert_eq!(inside(4097, 2 * M), None);
    assert_eq!(inside(4097, 3 * M), Some((8192, 3 * M - 4096)));
    assert_eq!((inside(1, 0), inside(5000, 100)), (None, None));
    let mut v = vec![7u32; 3 * M];
    hint(v.as_ptr(), v.len());
    v.push(8);
    assert!(v[..3 * M].iter().all(|&x| x == 7));
    hint(v.as_ptr(), 0);
}

/// The digit counted while the pass after `count_ahead` reads the keys, and
/// only then: equal to the count alone, slots larger than a counting step.
#[test]
fn gargantua_count_ahead() {
    let mut rng = Rng(83);
    let orig: Vec<u32> = (0..70_001).map(|_| rng.next() as u32).collect();
    for name in ["a", "a2", "a24sl"] {
        let cfg = Config::parse(name).unwrap();
        let mut keys = orig.clone();
        let mut slots = Slots::new(&mut keys, 0, 12, 800);
        let mut sc = Scatter::new(4, cfg.pair, false);
        if cfg.lean {
            sc = sc.lean();
        }
        sc.count_ahead(24);
        assert_eq!(sc.counted(), None);
        let (mut out, mut out2) = (Chains::new(), Chains::new());
        let input = slots.first_chain();
        split_pass(Some(vec![(&input[..], orig.len())]), 0, &mut sc, &mut slots, &mut out);
        assert_eq!(sc.counted(), Some(histograms(&orig)[3]), "{}", name);
        let counts = sc.pos.to_vec();
        split_pass(Some(whole(&out.lists, &counts)), 8, &mut sc, &mut slots, &mut out2);
        assert_eq!(sc.counted(), Some(histograms(&orig)[3]), "{}: counted once", name);
    }
}

/// The two histograms the lean loop counts in are the first two of the
/// four, which `fold` sums.
#[test]
fn gargantua_two_lanes() {
    use super::count::{fold, two_lanes, Hists};
    let mut h: Hists = [0; size_of::<Hists>() / size_of::<usize>()];
    let (a, b) = two_lanes(&mut h);
    (a[0], a[255], b[0], b[7]) = (1, 2, 10, 5);
    let sum = fold(&h);
    assert_eq!((sum[0], sum[7], sum[255], sum.iter().sum::<usize>()), (11, 5, 2, 18));
}

// ---- groups with known bits ----

/// `gather::sort_pieces` with `known`'s passes, the keys in three pieces, on
/// groups equal from each bit up: random bits below,
/// bits that vary only below the passes' (the crate's sort), all but one key
/// equal there (the finish's groups), one value, sizes around its minimum
/// and the finish's; the buffer kept between calls.
#[test]
fn gargantua_known_sorts() {
    use super::gather::{sort_pieces, Below};
    fn case<T: Key + std::fmt::Debug>(from: impl Fn(u64) -> T, belows: &[u32]) {
        let mut rng = Rng(73);
        let mut scratch = super::known::Scratch::new();
        for &below in belows {
            let low = (1u64 << below) - 1;
            for n in [0, 1, 2, 64, 65, 255, 256, 257, 512, 513, 1000, 1 << 14, 20_000] {
                let top = 0x5A5A_5A5A_5A5A_5A5A & !low;
                for shape in 0..5 {
                    let keys: Vec<T> = (0..n as u64)
                        .map(|i| from(top | low & match shape {
                            0 => rng.next(),
                            1 => rng.next() & 0xFF,
                            2 => if i == n as u64 / 2 { low } else { rng.next() & 0xFFF },
                            3 => 7,
                            _ => i * 31,
                        }))
                        .collect();
                    let mut want = keys.clone();
                    want.sort_unstable();
                    let mut out = vec![T::default(); n];
                    let (a, b) = keys.split_at(n / 3);
                    let read = |_, f: &mut dyn FnMut(&[T])| {
                        [a, &b[..b.len() / 5], &b[b.len() / 5..]].iter().for_each(|p| f(p))
                    };
                    let work = |keys: &mut [T]| keys.sort_unstable();
                    let left = Below { bit: below, split: false, huge: false, known: true };
                    sort_pieces(read, &mut out, left, &mut scratch, &work);
                    assert_eq!(out, want, "{} keys below {} shape {}", n, below, shape);
                }
            }
        }
    }
    case(|x| x as u32, &[1, 2, 8, 19, 24, 31]);
    case(|x| x, &[1, 19, 24, 51, 56, 63]);
}

/// `count_two` and `scatter` against a count and a stable sort on the digit,
/// the smallest and the largest widths, lengths around a step of four keys.
#[test]
fn gargantua_known_loops() {
    use super::known::{count_two, scatter, starts, MAX_WIDTH};
    let digit = |k: u64, shift: u32, w: u32| (k >> shift) as usize % (1 << w);
    let mut rng = Rng(91);
    for (low, w0, w1) in [(0, 1, 1), (3, 5, 6), (13, 9, 10), (10, 11, 11), (42, 11, 11)] {
        for n in [0, 1, 3, 4, 5, 7, 8, 1000, 1023] {
            let keys: Vec<u64> = (0..n).map(|_| rng.next()).collect();
            let mut heads = [[0; 1 << MAX_WIDTH]; 2];
            count_two(&keys, (low, w0), (low + w0, w1), &mut heads);
            for (h, (shift, w)) in heads.iter_mut().zip([(low, w0), (low + w0, w1)]) {
                for (v, &count) in h.iter().enumerate() {
                    let of = keys.iter().filter(|&&k| digit(k, shift, w) == v).count();
                    assert_eq!(count as usize, of, "{} keys, value {} at {}", n, v, shift);
                }
                if n < 2 || !starts(h, n) {
                    continue;
                }
                let mut want = keys.clone();
                want.sort_by_key(|&k| digit(k, shift, w));
                let mut out = vec![0; n];
                scatter(&keys, &mut out, (shift, w), h);
                assert_eq!(out, want, "{} keys at {}", n, shift);
            }
        }
    }
}

/// `Stage`: a pass through staging lines, the keys given in pieces, against the plain
/// `scatter`: keys of 4, 8 and 16 bytes (lines of 16, 8 and 4 keys), random ones and
/// every value once (values that start and end on a line), lengths around a line.
#[test]
fn gargantua_stage_pass() {
    use super::known::{line_keys, scatter, starts, Stage, MAX_WIDTH};
    fn check<T: Key + Ord + std::fmt::Debug>(keys: &[T], shift: u32, w: u32, piece: usize) {
        let n = keys.len();
        let mut h = [0u32; 1 << MAX_WIDTH];
        keys.iter().for_each(|k| h[k.high(shift) as usize % (1 << w)] += 1);
        if !starts(&mut h[..1 << w], n) {
            return;
        }
        let (mut plain, mut staged) = (h, h);
        let mut want = vec![T::default(); n];
        scatter(keys, &mut want, (shift, w), &mut plain);
        let mut got = vec![T::default(); n];
        let mut stage = Stage::new();
        // Lines left from a wider pass must not show.
        stage.begin(&[0; 1 << MAX_WIDTH]);
        stage.begin(&staged[..1 << w]);
        keys.chunks(piece).for_each(|p| stage.put(p, &mut got, (shift, w), &mut staged));
        stage.end(&mut got, (shift, w), &staged);
        assert!(got == want, "{} keys of {} bytes, {} bits, pieces of {}", n, size_of::<T>(), w, piece);
        assert!(staged[..1 << w] == plain[..1 << w], "heads, {} keys", n);
    }
    assert_eq!((line_keys::<u32>(), line_keys::<u64>(), line_keys::<u128>()), (16, 8, 4));
    let mut rng = Rng(131);
    for n in [2usize, 3, 4, 5, 15, 16, 17, 63, 64, 65, 1000, 1024, 4096, 5000] {
        for (shift, w) in [(0, 1), (0, 8), (3, 5), (2, 9), (0, 11)] {
            for piece in [1, 7, 16, n] {
                let random: Vec<u64> = (0..n).map(|_| rng.next()).collect();
                let mut once: Vec<u64> = (0..n as u64).collect();
                for i in (1..n).rev() {
                    once.swap(i, rng.next() as usize % (i + 1));
                }
                for keys in [random, once] {
                    check(&keys, shift, w, piece);
                    check(&keys.iter().map(|&k| k as u32).collect::<Vec<_>>(), shift, w, piece);
                    check(&keys.iter().map(|&k| k as u128).collect::<Vec<_>>(), shift, w, piece);
                }
            }
        }
    }
}

/// `crowds`: values that hold as many keys each, a power of two, crowd; not random
/// keys, nor keys that fit in an L1, nor a digit whose lines would not.
#[test]
fn gargantua_stage_crowds() {
    use super::known::{crowds, STAGE_BYTES};
    let even = |values: usize, each: u32| -> Vec<u32> { (0..values as u32).map(|v| v * each).collect() };
    assert!(crowds::<u32>(&even(256, 256), 256 * 256), "256 streams 1 KiB apart");
    assert!(crowds::<u32>(&even(512, 256), 512 * 256), "512 streams");
    assert!(crowds::<u64>(&even(256, 256), 256 * 256), "2 KiB apart");
    assert!(crowds::<u128>(&even(256, 256), 256 * 256), "a page apart");
    assert!(!crowds::<u32>(&even(1024, 256), 1024 * 256), "lines of 64 KiB");
    assert!(!crowds::<u32>(&even(32, 256), 32 * 256), "keys that fit in an L1");
    assert_eq!(STAGE_BYTES, 32 << 10);
    let mut rng = Rng(137);
    let mut counts = [0u32; 256];
    (0..1 << 16).for_each(|_| counts[rng.next() as usize % 256] += 1);
    let mut sum = 0;
    let heads: Vec<u32> = counts.iter().map(|&c| { sum += c; sum - c }).collect();
    assert!(!crowds::<u32>(&heads, 1 << 16), "random keys");
}

/// A group of every value once (streams a power of two apart: the staged passes where
/// `known::staged` takes them, x86-64) through `sort_pieces`: sorted, for 32 and 64-bit
/// keys, two digits of 8 and of 8 and 9 bits. `staged`: no key over 8 bytes.
#[test]
fn gargantua_stage_group() {
    use super::gather::{sort_pieces, Below};
    use super::known::staged;
    assert_eq!(staged::<u32>(), cfg!(target_arch = "x86_64"));
    assert_eq!(staged::<u64>(), cfg!(target_arch = "x86_64"));
    assert!(!staged::<u128>() && !staged::<[u64; 2]>());
    let mut rng = Rng(139);
    for bits in [16u32, 17] {
        let n = 1usize << bits;
        let mut keys: Vec<u64> = (0..n as u64).map(|k| k | 0xABCD << 20).collect();
        for i in (1..n).rev() {
            keys.swap(i, rng.next() as usize % (i + 1));
        }
        let left = Below { bit: bits, split: false, huge: false, known: true };
        let mut want = keys.clone();
        want.sort_unstable();
        let mut out = vec![0u64; n];
        let read = |_, f: &mut dyn FnMut(&[u64])| keys.chunks(4097).for_each(f);
        let mut scratch = super::known::Scratch::new();
        sort_pieces(read, &mut out, left, &mut scratch, &|k: &mut [u64]| k.sort_unstable());
        assert!(out == want, "{} keys of 64 bits", n);
        let keys: Vec<u32> = keys.iter().map(|&k| k as u32).collect();
        let mut out = vec![0u32; n];
        let read = |_, f: &mut dyn FnMut(&[u32])| keys.chunks(4097).for_each(f);
        let mut scratch = super::known::Scratch::new();
        sort_pieces(read, &mut out, left, &mut scratch, &|k: &mut [u32]| k.sort_unstable());
        let want: Vec<u32> = want.iter().map(|&k| k as u32).collect();
        assert!(out == want, "{} keys of 32 bits", n);
    }
}

/// The sample of `tight`: its size and its keys whatever the pieces, and
/// what it calls crowded: groups of 200 keys, not uniform keys, nor equal
/// ones.
#[test]
fn gargantua_tight_sample() {
    use super::tight::Sample;
    let mut rng = Rng(97);
    let crowded = |keys: &[u64], low: u32| {
        let mut verdicts = Vec::new();
        for piece in [keys.len().max(1), 1000, 7] {
            let mut sample = Sample::new(5000);
            sample.take(&keys[..keys.len().min(3000)]); // of another group
            sample.restart(keys.len());
            keys.chunks(piece).for_each(|p| sample.take(p));
            let near = sample.near(low);
            assert!(near == sample.near(low), "asked twice");
            verdicts.push(near.crowded());
        }
        assert!(verdicts.iter().all(|&v| v == verdicts[0]), "pieces of {} keys", keys.len());
        verdicts[0]
    };
    for n in [0, 1, 2, 3, 4, 255, 256, 257, 5000, 1 << 18, (1 << 18) + 1, 300_000] {
        let uniform: Vec<u64> = (0..n).map(|_| rng.next()).collect();
        assert!(!crowded(&uniform, 40), "uniform {}", n);
        assert!(!crowded(&vec![7; n], 40), "one value {}", n);
        let centres: Vec<u64> = (0..n / 200 + 1).map(|_| rng.next()).collect();
        let tight = |i: usize, r: u64| (centres[i % centres.len()] & !1023) | (r % 1024);
        let mut keys: Vec<u64> = (0..n).map(|i| tight(i, rng.next())).collect();
        for i in (1..n).rev() {
            keys.swap(i, rng.next() as usize % (i + 1));
        }
        assert!(crowded(&keys, 10) || n < 5000, "groups {}", n);
    }
}

/// `sort_tight` on keys sorted on their prefix, and `two_tight` alone: it
/// sorts the group, or says no and leaves it as it was; sizes around its
/// minimum and a power of two, spans that two digits hold or not, one value,
/// digits with a single value.
#[test]
fn gargantua_tight_groups() {
    use super::known::MAX_WIDTH;
    use super::tight::{sort_tight, two_tight};
    fn case<T: Key + std::fmt::Debug>(from: impl Fn(u64) -> T) {
        let mut rng = Rng(101);
        let mut heads = [[7; 1 << MAX_WIDTH]; 2]; // left by another use
        let mut taken = 0;
        for n in [0, 1, 2, 64, 65, 200, 512, 513, 1023, 1024, 5000] {
            for under in [0u32, 1, 2, 10, 11, 20, 22, 23, 30] {
                for step in [1, 1 << (under / 2)] {
                    let top = 0x5A5A_5A5Au64 >> under << under;
                    let key = |r: u64| from(top | ((r % (1 << under)) / step * step));
                    let keys: Vec<T> = (0..n).map(|_| key(rng.next())).collect();
                    let mut want = keys.clone();
                    want.sort_unstable();
                    let (mut got, mut buf) = (keys.clone(), vec![T::default(); n]);
                    let yes = two_tight(&mut got, &mut buf, &mut heads);
                    assert_eq!(got, if yes { want } else { keys }, "{} keys, {} bits", n, under);
                    assert!(!yes || n > T::small_max() && under > 1);
                    taken += yes as usize;
                }
            }
        }
        assert!(taken > 10, "two passes taken {} times", taken);
        // Groups of 1 to 300 keys, one after the other.
        for low in [1, 10, 20] {
            let mut keys: Vec<T> = Vec::new();
            for g in 0..100u64 {
                let size = 1 + rng.next() % if g % 7 == 0 { 300 } else { 4 };
                keys.extend((0..size).map(|_| from((g << low) | (rng.next() % (1 << low)))));
            }
            let mut want = keys.clone();
            want.sort_unstable();
            let mut buf = vec![T::default(); keys.len()];
            sort_tight(&mut keys, &mut buf, low, &mut heads);
            assert_eq!(keys, want, "groups under bit {}", low);
        }
    }
    case(|x| x as u32);
    case(|x| x);
}

/// The digits placed on bits: from the highest one down, no wider than asked nor than
/// the bits; the bits in which keys given in pieces differ.
#[test]
fn gargantua_known_varying() {
    use super::known::{highest, varying};
    let cases = [(0u64, 8, (0, 0)), (1, 8, (0, 1)), (0b1011 << 20, 8, (20, 4)),
                 (0b1011 << 20, 2, (23, 1)), (0b1111 << 20, 2, (22, 2)), (!0, 11, (53, 11)),
                 (1 << 63 | 1, 11, (63, 1)), (0x7FF, 11, (0, 11)), (0xFFF, 11, (1, 11))];
    for (bits, most, want) in cases {
        assert_eq!(highest(bits, most), want, "{:b}, {} wide", bits, most);
    }
    let of = |pieces: &[&[u64]]| varying(|f| pieces.iter().for_each(|p| f(p)), 0);
    assert_eq!((of(&[]), of(&[&[], &[5]]), of(&[&[5, 5], &[5]])), (0, 0, 0));
    assert_eq!(of(&[&[0b100, 0b110], &[], &[0b1100]]), 0b1010);
}

/// What the passes choose for a group, then the group sorted, given in two pieces:
/// uniform keys, groups on the digits with the bits under them in reach of a third
/// one or not, a digit of one value, equal keys, fields with holes, a few prefixes
/// far apart, the counts deceived (`halves_apart`).
#[test]
fn gargantua_known_ways() {
    use super::known::{layout, room, varying, Passes, Scratch, Way, MAX_WIDTH};
    let mut rng = Rng(103);
    let mut scratch = Scratch::<u64>::new();
    for n in [100usize, 1000, 5000, 100_000] {
        for below in [20u32, 24, 28, 56] {
            let (low, w0, _) = layout(n, below);
            let third = low <= MAX_WIDTH;
            let mut any = || rng.next() & ((1 << below) - 1);
            let centres: Vec<u64> = (0..n / 40 + 1).map(|_| any() >> low << low).collect();
            let look = if third { Way::Sort } else { Way::Look };
            let tops = crate::adversarial::halves_apart(n, below, low + w0, 7);
            // Whether the first answer is known, then whether the digits move.
            type Shape = (&'static str, Vec<u64>, Option<Way>, Option<bool>);
            let shapes: Vec<Shape> = vec![
                ("uniform", (0..n).map(|_| any()).collect(), Some(Way::Sort), None),
                ("groups", (0..n).map(|_| {
                    centres[any() as usize % centres.len()] | any() & ((1 << low) - 1)
                // Two bits under the digits: most of a group's keys are equal.
                }).collect(), if n < 1000 || low == 2 { None } else { Some(look) },
                 if n < 5000 { None } else { Some(false) }),
                ("one top", (0..n).map(|_| any() & ((1 << (low + w0)) - 1)).collect(),
                 Some(look), Some(true)),
                ("one value", vec![any(); n], Some(look), Some(true)),
                ("equal", (0..n).map(|_| centres[any() as usize % centres.len()]).collect(),
                 if n < 5000 { None } else { Some(Way::Sort) }, None),
                ("fields", (0..n).map(|_| {
                    any() & (0xF << (below - 4) | 0xF_FFFF << (below / 3) | 0x3F)
                }).collect(), None, None),
                ("prefixes", (0..n).map(|_| {
                    centres[any() as usize % 2] | any() & ((1 << (below / 2)) - 1)
                }).collect(), None, None),
                ("halves", tops.iter().map(|&k| k as u64).collect(), None, None),
            ];
            for (name, keys, want, moves) in &shapes {
                let Scratch { buf, counted } = &mut scratch;
                let mut passes = Passes::<u64>::new(n, below, counted).unwrap();
                let (a, b) = keys.split_at(n / 3);
                let read = |f: &mut dyn FnMut(&[u64])| [a, b].iter().for_each(|p| f(p));
                read(&mut |piece| passes.count(piece));
                let mut way = passes.way();
                let of = format!("{} {} below {}: {:?}", name, n, below, way);
                assert!(want.is_none_or(|w| w == way), "{}", of);
                if way == Way::Look {
                    let moved = passes.place(varying(read, 0));
                    assert!(moves.is_none_or(|m| m == moved), "{}, moved {}", of, moved);
                    way = passes.unplaced();
                    if moved {
                        read(&mut |piece| passes.recount(piece));
                        way = Way::Sort;
                    }
                }
                if passes.third() {
                    passes.count_under(read);
                }
                if way == Way::Crate {
                    continue;
                }
                let mut out = vec![0; n];
                passes.sort(read, room(buf, n), &mut out);
                let mut sorted = keys.clone();
                sorted.sort_unstable();
                assert!(out == sorted, "{}", of);
            }
        }
    }
}

/// Digits placed and counted again: fields with holes are sorted there, a few prefixes
/// far apart whose bits took the digits are left to the crate's sort, whatever the
/// sample said before.
#[test]
fn gargantua_known_placed() {
    use super::known::{Passes, Scratch, Way};
    let mut rng = Rng(107);
    let mut scratch = Scratch::<u64>::new();
    let n = 20_000;
    let fields = 0xF << 52 | 0xF_FFFF << 20 | 0x3FF;
    let far = [0, 0x55_5555 << 32];
    let mut any = || rng.next();
    let keys: [(&str, Vec<u64>, u64, Way); 2] = [
        ("fields", (0..n).map(|_| any() & fields).collect(), fields, Way::Sort),
        ("prefixes", (0..n).map(|_| far[any() as usize % 2] | any() >> 32).collect(),
         0x55_5555_FFFF_FFFF, Way::Crate),
    ];
    for (name, keys, bits, want) in &keys {
        let mut passes = Passes::<u64>::new(n, 56, &mut scratch.counted).unwrap();
        // No sample taken: only the counts tell.
        passes.recount(keys);
        assert!(passes.place(*bits), "{}", name);
        passes.recount(keys);
        assert!(passes.third(), "{}", name);
        passes.count_under(|f| f(keys));
        assert_eq!(passes.placed(), *want, "{}", name);
    }
}

/// The two passes when their sample is deceived either way
/// (`adversarial::tight_sampled`, at the sample's own step), and on groups
/// it sees, a third digit in reach (24 bits) or not: sorted all the same.
#[test]
fn gargantua_tight_adversaries() {
    use super::gather::{sort_pieces, Below};
    let mut scratch = super::known::Scratch::new();
    for n in [65usize, 256, 1000, 1 << 14, 100_000] {
        let step = n.div_ceil((n / 4).isqrt());
        for (below, low) in [(56, 10), (56, 30), (40, 4), (24, 6), (24, 10)] {
            for crowd in [false, true] {
                let keys = crate::adversarial::tight_sampled(n, below, low, step, crowd, 11);
                let keys: Vec<u64> = keys.iter().map(|&k| k as u64).collect();
                let mut want = keys.clone();
                want.sort_unstable();
                let mut out = vec![0; n];
                let left = Below { bit: below, split: false, huge: false, known: true };
                let read = |_, f: &mut dyn FnMut(&[u64])| keys.chunks(333).for_each(f);
                sort_pieces(read, &mut out, left, &mut scratch, &|k: &mut [u64]| k.sort_unstable());
                assert!(out == want, "{} keys below {}, crowd {}", n, below, crowd);
            }
        }
    }
}

#[test]
fn gargantua_known_layout() {
    use super::known::layout;
    // 2^14 keys: 19 bits of prefix under the known ones.
    assert_eq!(layout(1 << 14, 51), (32, 9, 10));
    // Bits that two passes hold: all of them. At most 11 per pass.
    assert_eq!((layout(1 << 10, 22), layout(1 << 24, 56)), ((0, 11, 11), (34, 11, 11)));
    assert_eq!(layout(300, 1), (0, 0, 1));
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
    assert_eq!((a("a24lo").wc_lines, a("a24li").wc_lines), (8, 16));
    assert!(a("a24f").fixed && !a("a24").fixed && a("a24hf").wc_lines == 2);
    assert!(a("a24c").const_shift && a("a24sc").const_shift && !a("a24").const_shift);
    assert!(a("a24scd").divert && a("ud").divert && !a("a24sc").divert);
    assert!(a("a24sl").lean && a("u2l").lean && !a("a24s").lean);
    assert!(a("a24slm").partition && a("um").partition && !a("a24sl").partition);
    assert!(a("a24slr").by_size && a("ur").by_size && !a("a24slm").by_size);
    assert!(a("a24slmg").gather && a("umg").gather && !a("a24slm").gather);
    assert_eq!(super::slot_keys_cfg::<u32>(a("a24")), super::slot_keys::<u32>());
    assert_eq!(super::slot_keys_cfg::<u32>(a("a24j")), super::slot_keys::<u32>() / 2);
    assert_eq!(super::slot_keys_cfg::<u64>(a("a24slmgbk")), super::slot_keys::<u64>() / 4);
    assert!(a("a24slv").wide && a("usv").wide && !a("a24sl").wide);
    assert!(a("a24slmgb").split && a("umgb").split && !a("a24slmg").split);
    let u3 = a("u3");
    let got = (u3.workflow, u3.pair, u3.stagger, u3.four_hists, u3.unchecked);
    assert_eq!(got, (Workflow::Upfront, false, true, false, false));
    assert!(a("a2ZC").cut && a("a2ZC").even && !a("a2Z").cut && !Config::V0.cut);
    assert_eq!((a("a2E").regions, a("aE2E").regions, Config::MT.regions),
               (1, super::gather::SPLIT_BYTES, 0));
    assert_eq!(a("aE2EE").regions, 4 * super::gather::SPLIT_BYTES);
    assert_eq!((a("a2G").grouped, a("a2E").grouped, Config::MT.grouped), (true, false, false));
    assert_eq!((a("a2W").by_word, a("aW2WW").by_word, Config::MT.by_word), (1, 3, 0));
    assert_eq!(a("a2M").capped, super::gather::GATHER_MAX);
    assert_eq!((a("a2U").uneven, a("a2M").uneven, a("a2U").capped), (true, false, 0));
    assert_eq!((a("a2Z").even_large, a("a2ZZ").even_large, a("a2ZZ").even), (false, true, true));
    assert!(!Config::MT.even_large);
    assert_eq!((a("a2S").resplit, a("a2").resplit, Config::MT.resplit), (true, false, false));
    assert_eq!((a("a2H").whole_shr, a("a2HH").whole_shr, Config::MT.whole_shr), (2, 4, 0));
    assert!(a("a2T").aux_parts && !a("a2").aux_parts && !Config::MT.aux_parts);
    assert_eq!((a("a2F").form_sample, a("a2FF").form_sample, Config::MT.form_sample), (1, 2, 0));
    let sample = super::top::form_sample;
    assert_eq!((sample(100, 0), sample(100, 1), sample(100, 2)), (256, 256, 256));
    assert_eq!((sample(900, 1), sample(3_000, 1), sample(3_000, 2)), (900, 1024, 3_000));
    assert_eq!((sample(30 << 20, 0), sample(30 << 20, 1), sample(30 << 20, 2)), (256, 1024, 4096));
    // Grown with the array, and bounded however large it is.
    assert_eq!((sample(100, 3), sample(1 << 20, 3), sample(3 << 20, 3)), (256, 256, 768));
    assert_eq!((sample(16 << 20, 3), sample(17 << 20, 3), sample(usize::MAX, 3)), (4096, 4096, 4096));
    assert_eq!(a("a2FFF").form_sample, 3);
    assert_eq!((Config::MT.uneven, Config::mt(false).uneven, Config::mt(true).uneven),
               (true, true, false));
    assert_eq!((Config::MT.capped, Config::mt(true).capped), (0, super::gather::GATHER_MAX));
    assert_eq!((a("a2Z").capped, Config::V0.capped), (0, 0));
    for bad in ["", "x", "a5", "ua", "a2Y", "a2D", "a2K", "a2J", "a2X"] {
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
    unscramble_case(18, 3, &[6, 2, 1, 5, 0], |s, src| unscramble(s, src));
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

/// `stream::copy` and `copy_wide` (where the CPU has it) against a plain
/// copy: every destination misalignment (0 to 31 bytes, so every head length), lengths 0 to 300 bytes (no
/// 16-byte block, one, the 64-byte loop and every tail), the bytes around
/// the range untouched; then `fence` (no effect to check, it must not fault).
#[test]
fn gargantua_stream_copy() {
    let src: Vec<u8> = (0..400u32).map(|i| (i * 7 + 3) as u8).collect();
    let wide = super::stream::has_wide();
    for (mis, len, wide) in (0..32).flat_map(|m| (0..300).map(move |l| (m, l))).flat_map(|(m, l)| {
        [(m, l, false), (m, l, wide)]
    }) {
        {
            let mut buf = vec![0xAAu8; 400 + 64];
            let base = (buf.as_ptr() as usize).wrapping_neg() & 31;
            let at = base + mis;
            let (from, to) = (src.as_ptr().wrapping_add(5), buf.as_mut_ptr().wrapping_add(at));
            // SAFETY: src has 400 >= 5 + len bytes; buf has 464 bytes and
            // at + len <= 62 + 299 < 464; distinct allocations; AVX2 if `wide`.
            unsafe {
                if wide {
                    super::stream::copy_wide(from, to, len)
                } else {
                    super::stream::copy(from, to, len)
                }
            }
            super::stream::fence();
            assert_eq!(&buf[at..at + len], &src[5..5 + len], "mis {} len {}", mis, len);
            assert!(buf[..at].iter().chain(&buf[at + len..]).all(|&b| b == 0xAA), "{} {}", mis, len);
        }
    }
}

/// `stream::copy_lines` against a plain copy: 0 to 8 whole lines, from and
/// to addresses on a 32-byte boundary, the bytes around untouched.
#[test]
#[cfg(target_arch = "x86_64")]
fn gargantua_stream_copy_lines() {
    if !super::stream::has_wide() {
        return;
    }
    let src: Vec<u8> = (0..1000u32).map(|i| (i * 7 + 3) as u8).collect();
    let on_32 = |p: *const u8| (p as usize).wrapping_neg() & 31;
    let from = on_32(src.as_ptr());
    for (lines, off) in (0..=8).flat_map(|l| [(l, 0), (l, 32)]) {
        let mut buf = vec![0xAAu8; 1000];
        let (len, at) = (64 * lines, on_32(buf.as_ptr()) + off);
        let to = buf.as_mut_ptr().wrapping_add(at);
        // SAFETY: from + len and at + len <= 63 + 512 < 1000, both on a
        // 32-byte boundary; distinct allocations; AVX2 checked above.
        unsafe { super::stream::copy_lines(src.as_ptr().add(from), to, len) };
        super::stream::fence();
        assert_eq!(&buf[at..at + len], &src[from..from + len], "{} lines", lines);
        assert!(buf[..at].iter().chain(&buf[at + len..]).all(|&b| b == 0xAA), "{} lines", lines);
    }
}

/// `Slots::wide_lines`: asked for, with streaming stores, AVX2, slots of
/// whole lines, and the array's slots on a line (`head` keys set aside).
#[test]
fn gargantua_wide_lines() {
    let avx2 = super::stream::has_wide();
    let mut keys = vec![0u32; 1000];
    let head = super::slots::to_line(keys.as_ptr());
    for (stream, wide, head, k_log) in [(true, true, head, 6), (true, true, head, 4), (true, true, head, 3),
        (true, true, (head + 1) % 16, 6), (true, false, head, 6), (false, true, head, 6)]
    {
        // A head of 8 keys or more does not fit before slots of 8 keys.
        if head >> k_log != 0 {
            continue;
        }
        let want = avx2 && stream && wide && k_log >= 4 && super::slots::to_line(keys[head..].as_ptr()) == 0;
        let mut s = Slots::new(&mut keys, head, k_log, 8);
        s.set_stream(stream);
        s.set_wide(wide);
        assert_eq!(s.wide_lines(), want, "stream {} wide {} k_log {}", stream, wide, k_log);
    }
}

/// The lean passes with `flush_wide` (buffers of whole lines, slots on
/// lines) sort as `sort_unstable`: every misalignment of the array, lengths
/// around the slot's size, u32 and u64.
#[test]
fn gargantua_flush_wide_sorts() {
    let mut rng = Rng(53);
    for (variant, off) in ["a24slv", "a24slov", "a24slve"].iter().flat_map(|v| (0..16).map(move |o| (v, o))) {
        let cfg = Config::parse(variant).unwrap();
        for n in [4095usize, 4096, 4097, 50_000] {
            let mut keys: Vec<u32> = (0..n + off).map(|_| rng.next() as u32).collect();
            let mut long: Vec<u64> = (0..n + off).map(|_| rng.next()).collect();
            let (mut want, mut want_long) = (keys[off..].to_vec(), long[off..].to_vec());
            want.sort_unstable();
            want_long.sort_unstable();
            sort_with(&mut keys[off..], 1024, 64, cfg);
            sort_with(&mut long[off..], 1024, 32, cfg);
            assert!(keys[off..] == want[..], "{} u32 n {} off {}", variant, n, off);
            assert!(long[off..] == want_long[..], "{} u64 n {} off {}", variant, n, off);
        }
    }
}

// ---- prefetch across a slot jump ----

/// `prefetch::lines` never faults, even on addresses not mapped.
#[test]
fn gargantua_prefetch_lines() {
    use super::prefetch::lines;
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
                with(t, |c| par_finish(&mut got, shift, c, t));
                assert_eq!(got, want, "n {} shift {} t {}", n, shift, t);
                let mut got = keys.clone();
                with(t, |c| par_finish(&mut got, shift, c, 8 * t));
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
                with(t, |c| sort_buckets(&mut got, 24, c));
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
                with(t, |c| sort_groups(&mut got, 16, c, parts));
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
            with(t, |c| {
                share(split_at(&mut got, &cuts), c, |p| p.iter_mut().for_each(|k| *k += 1000))
            });
            assert!(got.iter().zip(&keys).all(|(g, k)| *g == k + 1000), "t {} {:?}", t, cuts);
        }
    }
    with(3, |c| share(Vec::<&mut [u32]>::new(), c, |_| panic!("no part to work on")));
}

/// `to_line`: the first key on a line boundary, from every key of a line.
#[test]
fn gargantua_to_line() {
    use super::slots::to_line;
    let a = [0u32; 64];
    for (i, key) in a.iter().enumerate().take(32) {
        let (p, k) = (key as *const u32, to_line(key));
        assert!(k < 16 && (p.wrapping_add(k) as usize).is_multiple_of(64), "u32 at {}: {}", i, k);
    }
    // Keys never on a boundary (a u64 address off by 4 cannot be; three-byte keys can).
    let odd = std::ptr::without_provenance::<[u8; 3]>(64 + 1);
    assert_eq!((to_line(odd), odd.wrapping_add(21) as usize % 64), (21, 0));
    assert_eq!(to_line(std::ptr::without_provenance::<[u8; 3]>(64 + 2)), 0);
}

// ---- neighbours in order ----

/// `pairs::settle` against the even then the odd pairs one by one, or
/// nothing done where it takes no block: every length around the blocks, the
/// largest key among them.
#[test]
fn gargantua_pairs_settle() {
    fn case<T: Key + std::fmt::Debug>(from: impl Fn(u64) -> T) {
        let mut rng = Rng(81);
        let mut key = |mask| match rng.next() {
            x if x < u64::MAX / 9 => u64::MAX,
            _ => rng.next() & mask,
        };
        for n in (0..70).chain([1000, 4099]) {
            for mask in [3, 0xFF, u64::MAX] {
                let mut keys: Vec<T> = (0..n).map(|_| from(key(mask))).collect();
                let mut want = keys.clone();
                if T::settle_blocks(&mut keys.clone()) > 0 {
                    for start in [0, 1] {
                        for i in (start..n - 1).step_by(2).filter(|&i| i + 1 < n) {
                            want[i..i + 2].sort_unstable();
                        }
                    }
                }
                super::pairs::settle(&mut keys);
                assert_eq!(keys, want, "{} keys, mask {:x}", n, mask);
            }
        }
    }
    assert_eq!(u32::settle_blocks(&mut [0; 23]), if cfg!(target_arch = "aarch64") { 16 } else { 0 });
    case(|x| x as u32);
    case(|x| x as i32);
    case(|x| x);
}

/// The same loads and stores under Miri.
#[test]
fn miri_gargantua_pairs() {
    for n in [7, 8, 9, 16, 17, 33] {
        let mut keys: Vec<u32> = (0..n).rev().collect();
        let mut signed: Vec<i32> = (0..n as i32).rev().map(|k| k - 8).collect();
        super::pairs::settle(&mut keys);
        super::pairs::settle(&mut signed);
        keys.sort_unstable();
        signed.sort_unstable();
        assert!(keys.into_iter().eq(0..n) && signed.into_iter().eq(-8..n as i32 - 8));
    }
}
