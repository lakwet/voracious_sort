use super::digits::{active_digits, histograms, offsets, Hist, Key, BUCKETS};
use super::place::place_pass;
use super::scatter::{emit, read_chains, scatter, Scatter, Target};
use super::slots::{Slots, NONE};
use super::split::{split_pass, Chains};
use super::unscramble::{place_chains, place_cycles, sources, unscramble};
use super::{aux_slots, slot_keys, sort, sort_with, wc_keys, AUX_MAX};

/// A xorshift64 stream (fixed seed per test).
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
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
    let buf: Vec<u32> = (0..BUCKETS as u32 * 4).collect();
    // Bucket 1 (buffer keys 4..8) from position 6: the first run is 6..8.
    emit(&buf, 6, 1, 8, 2, &mut slots, &mut rec);
    // A full run 8..12, then a partial one 12..13.
    emit(&buf, 6, 1, 12, 2, &mut slots, &mut rec);
    emit(&buf, 6, 1, 13, 2, &mut slots, &mut rec);
    // A bucket starting and ending inside one run: 9..11.
    emit(&buf, 9, 2, 11, 2, &mut slots, &mut rec);
    let w = rec.writes;
    assert_eq!(w[0], (1, 6, vec![6, 7]));
    assert_eq!(w[1], (1, 8, vec![4, 5, 6, 7]));
    assert_eq!(w[2], (1, 12, vec![4]));
    assert_eq!(w[3], (2, 9, vec![9, 10]));
}

#[test]
fn gargantua_scatter_flush_and_drain() {
    let mut keys = [0u32; 4];
    let mut slots = Slots::new(&mut keys, 2, 1);
    let mut sc = Scatter::<u32>::new(1);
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

#[test]
fn gargantua_read_chains_frees_slots() {
    let mut keys: Vec<u32> = (0..11).collect();
    let mut slots = Slots::new(&mut keys, 2, 4);
    let mut sc = Scatter::<u32>::new(1);
    sc.start(&[0; BUCKETS]);
    let mut rec = Record::default();
    let chain = slots.first_chain();
    let before = slots.free_len();
    read_chains(&[chain], &[11], 0, &mut sc, &mut slots, &mut rec);
    assert_eq!(slots.free_len(), before + 3);
    assert_eq!(sc.pos.iter().sum::<usize>(), 11);
}

// ---- split pass ----

#[test]
fn gargantua_split_pass_stable_chains() {
    let mut rng = Rng(7);
    let orig: Vec<u32> = (0..37).map(|_| rng.next() as u32 % 6).map(|d| d | 0x100).collect();
    let mut keys = orig.clone();
    let mut slots = Slots::new(&mut keys, 3, aux_slots(37, 8));
    let total = slots.total();
    let mut sc = Scatter::new(2);
    let mut out = Chains::new();
    let first = vec![slots.first_chain()];
    split_pass(&first, &[37], 0, &mut sc, &mut slots, &mut out);
    let h = histograms(&orig);
    let mut used = 0;
    for d in 0..BUCKETS {
        let want: Vec<u32> = orig.iter().copied().filter(|k| k.digit(0) == d).collect();
        assert_eq!(chain_keys(&slots, &out.lists[d], h[0][d]), want, "bucket {}", d);
        used += out.lists[d].len();
    }
    assert_eq!(used + slots.free_len(), total);
}

// ---- place pass ----

#[test]
fn gargantua_place_pass_positions() {
    let mut rng = Rng(11);
    let orig: Vec<u32> = (0..45).map(|_| rng.next() as u32 & 0x0F0F).collect();
    let mut want = orig.clone();
    want.sort_by_key(|k| k & 0xFF);
    let mut keys = orig.clone();
    let mut slots = Slots::new(&mut keys, 3, aux_slots(45, 8));
    let mut sc = Scatter::new(1);
    let first = vec![slots.first_chain()];
    let h = histograms(&orig);
    let out = place_pass(&first, &[45], 0, &h[0], &mut sc, &mut slots);
    assert_eq!(out.len(), 6);
    assert!(!out.contains(&NONE));
    let mut got = Vec::new();
    for (j, &s) in out.iter().enumerate() {
        got.extend_from_slice(&chain_keys(&slots, &[s], (45 - 8 * j).min(8)));
    }
    assert_eq!(got, want);
}

// ---- un-scramble ----

/// Writes output slice j (the positions j K.. as values) into slot `src[j]`
/// of an array of n keys in slots of 4, `aux` auxiliary slots; un-scrambles
/// with `f`; the array must read 0, 1, 2...
fn unscramble_case(n: usize, aux: usize, src: &[u32], f: fn(&mut Slots<'_, u32>, &mut [u32])) {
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

// ---- end to end ----

/// Sorts a copy of `keys` with slots of k and buffers of w, checks it
/// against `sort_unstable`.
fn check<T: Key + Ord + std::fmt::Debug>(keys: &[T], k: usize, w: usize) {
    let mut got = keys.to_vec();
    let mut want = keys.to_vec();
    want.sort_unstable();
    sort_with(&mut got, k, w);
    assert!(got == want, "n {} k {} w {}", keys.len(), k, w);
}

/// The test distributions, n keys from 64-bit draws `bits` wide.
fn shapes(n: usize, bits: u32, seed: u64) -> Vec<Vec<u64>> {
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
    let mut keys: Vec<u64> = (0..50_000).map(|_| rng.next()).collect();
    let mut want = keys.clone();
    want.sort_unstable();
    sort(&mut keys);
    assert_eq!(keys, want);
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
