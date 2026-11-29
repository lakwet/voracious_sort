//! The u32 / i32 decision chain (`chain32!`, instances `cu32` and `ci32`).
//!
//! 1. at most `NETWORK_MAX` keys: a sorting network; up to `MERGE_MAX`:
//!    blocks and a merge;
//! 2. already sorted, reversed or constant arrays (one scan);
//! 3. up to `DIRECT_MAX` keys: comparison networks in SIMD registers
//!    (`simd32`), the range checked in the registers (a narrow one counted);
//! 4. up to `SMALL` keys: `sort_unstable` (no AVX2, or a long sorted head);
//! 5. up to `SHORT32_MAX` keys: `short32`, one inspection pass and few
//!    questions;
//! 6. up to `LIGHT_MAX` keys: the light chain (range and few on the spread
//!    sample, then the engine);
//! 7. beyond: the radix path (`path`), with the detectors (`detect`) and the
//!    engine of each chunk (`sort_chunk`).
//!
//! Choices per architecture (`cfg!`): the direct networks up to 512 keys on
//! x86, from 80 to 256 keys on ARM; the networks in `short32` and its short
//! radix sort on x86 only.

macro_rules! chain32 {
    ($name:ident, $t:ty, $c:ident, $ls:ident, $st:ident, $ro:ident, $pkg:expr) => {
        pub(crate) mod $name {
            /// The library's chain (switches fixed) or the A/B copy (env).
            #[allow(dead_code)]
            const PACKAGED: bool = $pkg;
            use crate::v2::cache::{budget, Budget};
            use crate::v2::decide::path::{
                can_skip_verge, merges_unpredictable, starts_with_random_runs,
            };
            use crate::v2::decide::shape::{globally_ordered, locally_ordered};
            use crate::v2::devour::keys::*;
            use crate::v2::devour::simd32 as simd;
            use crate::v2::devour::DevourSort;
            use crate::v2::engines::counting::exact_count;
            use crate::v2::engines::dlsd::$st;
            use crate::v2::engines::small::{merge_sort, network_sort, MERGE_MAX, NETWORK_MAX};
            use crate::v2::engines::{lsd::$ls, roller::$ro};
            use crate::v2::inspect::presorted::{
                presorted, probe_pairs, repair_nearly_sorted, Unsorted,
            };
            use crate::v2::runs::merge::{self, merge_runs};
            use crate::v2::runs::verge::verge_sort_preprocessing_fast;
            use crate::v2::special::heavy::{dominant, heavy_sorted_by, may_be_heavy, HEAVY_MIN};
            use crate::v2::special::plateaus::plateaus;
            use crate::v2::special::{spread, DENSE_MIN};

            /// Up to this size, when the direct networks do not apply:
            /// `sort_unstable`.
            const SMALL: usize = 96;

            /// The direct SIMD networks up to this many keys: x86 512 (the
            /// networks' limit); ARM 256 (Surface, 129-256 keys: 27-34 cells won
            /// against the best rival, 4-22 through `short32`; from 300 the
            /// radix path wins).
            const DIRECT_MAX: usize =
                if cfg!(target_arch = "aarch64") { 256 } else { simd::SIMD_MAX };

            /// ARM: the direct networks from this many keys only (below, the
            /// half-empty 128-key network loses to `sort_unstable`).
            const DIRECT_MIN: usize = if cfg!(target_arch = "aarch64") { 80 } else { 0 };

            /// `short32` up to this many keys (Surface and Ryzen: it wins
            /// 150-500 keys, the light chain from 700: 25-35 cells).
            const SHORT32_MAX: usize = 600;

            /// The light chain up to this many keys.
            const LIGHT_MAX: usize = 8192;

            /// Up to this many keys `short32` ends with the short radix sort on
            /// x86 (it beats the DLSD on 22-28 cells at 170-300 keys, loses
            /// 26-30 from 500).
            const SHORT_MAX: usize = 400;

            /// Below this many keys a chunk goes to the DLSD.
            const DLSD_MAX: usize = 262_144;

            /// Packaged choices of the head trials (the library build; the
            /// feature `ab` reads the env instead): see `head_on`, `desc_on`,
            /// `big_to_dlsd`.
            #[allow(dead_code)]
            const KEPT_HEAD: bool = true;
            #[allow(dead_code)]
            const KEPT_DESC: bool = true;
            /// `AB_BIG=22` except on older Intel cores (Haswell: Prefix 20b,
            /// Int 0..n 1.12-1.21; Ryzen: Normale 16, EightDup, Bimodal
            /// 0.62-0.70, Surface likewise).
            #[allow(dead_code)]
            fn kept_big() -> u32 { if crate::v2::cache::old_intel() { 0 } else { 22 } }

            // Trial: composite keys to the LSD from this many keys (env
            // `AB_COMP_MIN`, default 65 536 as the library).
            trial_value!(comp_min, "AB_COMP_MIN", usize, 65_536);

            // Trial switch (env `AB_GAP2=1`): the composite test moves into
            // the DLSD (after its gap cut) up to `DLSD_MAX`.
            trial!(gap2_on, "AB_GAP2", true);

            // Trial switch (env `AB_FEWS=1`), packaged.
            trial!(fews_on, "AB_FEWS", true);

            /// Trial (AB_FEWS=1): `few` that also gives up on a heavy-hitter
            /// sample: at most 8 values repeated and the values seen once
            /// foreseeing more than `FEW_MAX` distinct values (their share of
            /// the sample, times n: Heavy 4 at 1k-5k, whose failed counting
            /// pass cost ~1.1 ns per key); then the library's counting pass.
            fn few_ab(values: &mut [$t], sample: &[$t; crate::v2::special::SAMPLE]) -> bool {
                use crate::v2::special::{FEW_BIG_MIN, FEW_MAX, FEW_MIN, FEW_TABLE, FEW_TABLE_BITS, SAMPLE};
                let n = values.len();
                if n < FEW_MIN || n > u32::MAX as usize {
                    return false;
                }
                let hash = |v: $t| {
                    ((bits_of_one(v) as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15) >> (64 - FEW_TABLE_BITS))
                        as usize
                };
                let s = (n / 32).clamp(16, 256);
                let mut keys = [0 as $t; FEW_TABLE];
                let mut seen = [0u8; FEW_TABLE];
                let (mut distinct, mut once) = (0, 0usize);
                for i in 0..s as u64 {
                    let v = if (i as usize) < SAMPLE {
                        sample[i as usize]
                    } else {
                        values[(((i.wrapping_mul(0x9E37_79B9_7F4A_7C15) >> 32) * n as u64) >> 32) as usize]
                    };
                    let mut h = hash(v);
                    while seen[h] != 0 && keys[h] != v {
                        h = (h + 1) & (FEW_TABLE - 1);
                    }
                    // Values seen once, kept as the sample goes (no scan).
                    match seen[h] {
                        0 => {
                            keys[h] = v;
                            distinct += 1;
                            once += 1;
                            if distinct > s / 2 {
                                return false;
                            }
                        },
                        1 => once -= 1,
                        _ => {},
                    }
                    seen[h] = seen[h].saturating_add(1);
                }
                // A heavy-hitter shape: few values repeated (at most 8), the
                // rest seen once (Int 0..100 repeats dozens of values a little:
                // its singletons do not foresee a tail).
                if once * n > FEW_MAX * s && distinct - once <= 8 {
                    return false;
                }
                if distinct > FEW_TABLE / 8 && n >= FEW_BIG_MIN {
                    detectors::few_count::<{ 4 * FEW_TABLE }>(values)
                } else {
                    detectors::few_count::<FEW_TABLE>(values)
                }
            }

            /// The key's bits as an unsigned value (the hash of `few`).
            #[inline(always)]
            fn bits_of_one(v: $t) -> u32 { v as u32 }

            /// Dev only (`AB_SKIP`, a bit mask): detectors left out, to measure
            /// what each costs when it fails (1 near-sorted repair of the light
            /// chain, 2 few4, 4 range, 8 dominant, 16 few, 32 dense, 64
            /// presorted).
            fn skip(bit: u32) -> bool {
                trial_value!(mask, "AB_SKIP", u32, 0);
                mask() & bit != 0
            }

            trial!(desc_on, "AB_DESC", KEPT_DESC);

            /// The 8 spread probes hold at most 4 values spanning at least n
            /// (Few 4, Sparse; not a narrow range like Binary, left to the
            /// range count): out at the 5th distinct value (random keys:
            /// after about 5 reads; the full fold cost 2 % at 500 keys on the
            /// Haswell).
            #[inline]
            fn few_probes(b: &[u32]) -> bool {
                let n = b.len();
                let mut vals = [0u32; 4];
                let mut k = 0;
                for i in 0..8 {
                    let e = $c(b[i * (n - 1) / 7]);
                    if !vals[..k].contains(&e) {
                        if k == 4 {
                            return false;
                        }
                        vals[k] = e;
                        k += 1;
                    }
                }
                let (lo, hi) = vals[..k].iter().fold((u32::MAX, 0), |(l, h), &e| (l.min(e), h.max(e)));
                (hi - lo) as usize >= n
            }

            trial!(head_on, "AB_HEAD", KEPT_HEAD);

            /// A sorted head `arr[..p]` of at least half the array: a tail of
            /// at most 32 keys sorted then inserted key by key; a longer tail
            /// (up to 4096 keys) that is a run (ascending, or descending and
            /// reversed) merged from the back; `false`: nothing done.
            fn order_tail(arr: &mut [$t], known: Unsorted) -> bool {
                let (n, p) = (arr.len(), known.ascending_prefix);
                if p < n / 2 || p >= n {
                    return false;
                }
                let tail = &mut arr[p..];
                if tail.len() <= tail_max() {
                    if presorted(tail).is_err() {
                        tail.sort_unstable();
                    }
                    trace!("order_insert");
                    insert_tail(arr, p);
                    return true;
                }
                // Longer tails: the existing path (its merge beat `merge_back`
                // on Pipe Organ 1k-5k: 1.4-1.7x on the Surface).
                if !two_runs_on() || tail.len() > 4096 || presorted(tail).is_err() {
                    return false;
                }
                trace!("order_two_runs");
                merge_back(arr, p);
                true
            }

            trial!(two_runs_on, "AB_TWORUNS", false);

            /// `arr[..p]` and `arr[p..]` sorted, the tail the shorter: the tail
            /// copied out (on the stack up to 512 keys), then merged from the
            /// back.
            fn merge_back(arr: &mut [$t], p: usize) {
                let n = arr.len();
                let t = n - p;
                let mut stack = [arr[0]; 512];
                let mut heap = Vec::new();
                let buf: &mut [$t] = if t <= 512 {
                    &mut stack[..t]
                } else {
                    heap.extend_from_slice(&arr[p..]);
                    &mut heap[..]
                };
                if t <= 512 {
                    buf.copy_from_slice(&arr[p..]);
                }
                let (mut i, mut j, mut k) = (p, t, n);
                while j > 0 {
                    k -= 1;
                    if i > 0 && arr[i - 1] > buf[j - 1] {
                        arr[k] = arr[i - 1];
                        i -= 1;
                    } else {
                        arr[k] = buf[j - 1];
                        j -= 1;
                    }
                }
            }

            /// Trial (`AB_BIG`, beyond `DLSD_MAX` keys, the LSD's range): 20-26:
            /// `key - min` within that many bits on 256 spread keys (one bit
            /// of margin) → the DLSD (two exact digits up to 22 bits); 1: the
            /// LSD's own counts decide (it gives up on packs, see `BIG_ARM`).
            /// `true` when the keys are sorted.
            fn big_to_dlsd(bits: &mut [u32]) -> bool {
                trial_value!(big_mode, "AB_BIG", u32, kept_big());
                let mode = big_mode();
                match mode {
                    20..=26 => {
                        let step = bits.len() / 256;
                        let (lo, hi) = (0..256).fold((u32::MAX, 0u32), |(l, h), i| {
                            let e = $c(bits[i * step]);
                            (l.min(e), h.max(e))
                        });
                        if 32 - (hi - lo).leading_zeros() + 1 > mode {
                            return false;
                        }
                        $st::dlsd(bits);
                        true
                    },
                    #[cfg(feature = "ab")]
                    1 => {
                        use std::sync::atomic::Ordering::Relaxed;
                        // The packed bits first, as without the trial.
                        if $st::packed_big(bits) {
                            trace!("pack_big");
                            return true;
                        }
                        let lsd = crate::v2::engines::lsd::BIG_ARM.swap(true, Relaxed);
                        crate::v2::engines::lsd::BIG_DECLINED.store(false, Relaxed);
                        $ls::lsd(bits);
                        crate::v2::engines::lsd::BIG_ARM.store(lsd, Relaxed);
                        if crate::v2::engines::lsd::BIG_DECLINED.swap(false, Relaxed) {
                            trace!("big_counts");
                            $st::dlsd(bits);
                        }
                        true
                    },
                    _ => false,
                }
            }

            trial!(tail_on, "AB_TAIL", true);

            // Longest tail inserted key by key (`AB_TAILMAX`, default 32):
            // 8 packaged (Asc rnd tail at 300 keys, a tail of 30: 1.43-1.51 on
            // the Ryzen and the Haswell; Front / Middle move one key).
            trial_value!(tail_max, "AB_TAILMAX", usize, 8);

            // x86: no spread probes in the head up to 256 keys (`AB_NOP86`,
            // packaged): the direct networks beat them there (FakeZipf 129
            // 0.61-0.65 without, Binary, Heavy 4 0.75-0.85 on the Ryzen and the
            // Haswell); from 300 keys they pay (Few 4 300-500 1.44-1.93 without).
            trial!(nop86_on, "AB_NOP86", true);

            /// `arr[..p]` and `arr[p..]` sorted: each tail key, from the first,
            /// moved into place in the sorted part before it.
            fn insert_tail(arr: &mut [$t], p: usize) {
                for i in p..arr.len() {
                    let v = arr[i];
                    let at = arr[..i].partition_point(|&x| x <= v);
                    arr.copy_within(at..i, at + 1);
                    arr[at] = v;
                }
            }

            trial!(p8_on, "AB_P8", false);

            trial!(eq_on, "AB_EQ", false);

            /// Every key equal to the first (ends and middle checked first).
            #[inline]
            fn all_equal_xor(b: &[u32]) -> bool {
                let (n, f) = (b.len(), b[0]);
                if b[n - 1] != f || b[n / 2] != f {
                    return false;
                }
                let (blocks, rest) = b.as_chunks::<256>();
                for block in blocks {
                    if block.iter().fold(0, |a, &v| a | (v ^ f)) != 0 {
                        return false;
                    }
                }
                rest.iter().fold(0, |a, &v| a | (v ^ f)) == 0
            }

            trial!(few6_on, "AB_FEW6", false);

            trial!(lruns_on, "AB_LRUNS", cfg!(not(target_arch = "aarch64")));

            /// The rollercoaster from this size (the L2 bytes; for its memory, n instead of 2n).
            fn roller_min() -> usize { budget(Budget::Roller32) }

            // The range, dense and few detectors of this type, in module `detectors`.
            int_detectors!(detectors, $t, u32, $c, $c, super::roller_min);

            /// Sorts `arr`: a sorting network up to `NETWORK_MAX` keys, else the chain.
            pub(crate) fn sort(arr: &mut [$t]) {
                if arr.len() <= NETWORK_MAX {
                    trace!("network");
                    network_sort(bits_of(arr), $c, $c);
                } else {
                    sort_large(arr);
                }
            }

            /// Arrays beyond the sorting network.
            #[inline(never)]
            fn sort_large(arr: &mut [$t]) {
                let n = arr.len();
                chain! {
                    "merge_small" if n <= MERGE_MAX => do { merge_sort(bits_of(arr), $c, $c) };
                }
                // Trial (AB_EQ=1): a constant array found by the OR of the
                // XORs with the first key (blocks of 256, an exit between
                // blocks) instead of the AND of the comparisons.
                // In the head on ARM only (Ryzen: Equal 2k-20k 1.14-1.21).
                let eq = eq_on() || (head_on() && cfg!(target_arch = "aarch64"));
                if eq && all_equal_xor(bits_of(arr)) {
                    trace!("equal_xor");
                    return;
                }
                // Trial (AB_DESC=1): an array ending lower than it starts
                // scanned descending first, reversed when sorted so (as
                // turbosort), before the spread probes of `presorted`.
                // Below 262 144 keys only (Surface 1M: 1.20 against 0.94;
                // the probes first avoid a long failed scan there).
                if desc_on()
                    && n < 262_144
                    && arr[0] > arr[n - 1]
                    && crate::v2::runs::verge::explore_forward_desc(arr, 0) == n
                {
                    arr.reverse();
                    trace!("desc_scan");
                    return;
                }
                let known = if skip(64) {
                    Unsorted::default()
                } else {
                    match presorted(arr) {
                        Ok(()) => {
                            trace!("presorted");
                            return;
                        },
                        Err(known) => known,
                    }
                };
                // Trial (AB_HEAD=1, the rationalised head): the order step
                // ends a sorted head of at least half the array at once (its
                // tail inserted, or merged when it is a run), then the
                // values seen on 8 spread probes before the networks and the
                // scan of `short32`; the rest unchanged.
                if head_on() {
                    if order_tail(arr, known) {
                        return;
                    }
                    // Values within a range narrower than n (Binary) left to
                    // the range count (Ryzen: Binary 500 1.23-1.27 through few4).
                    let probes = cfg!(target_arch = "aarch64") || !nop86_on() || n > 256;
                    if probes && n > 128 && n <= SHORT32_MAX && few_probes(bits_of(arr)) && probe8(arr) {
                        return;
                    }
                }
                // A sorted head of half the array: its tail first, then one
                // merge (the whole path).
                let head = known.ascending_prefix >= n / 2;
                if (DIRECT_MIN..=DIRECT_MAX).contains(&n) && !head && simd::available() {
                    direct(arr);
                    return;
                }
                chain! {
                    "std_small" if n <= SMALL => do { arr.sort_unstable() };
                }
                if n <= LIGHT_MAX && !head {
                    if n <= SHORT32_MAX {
                        short32(arr);
                        return;
                    }
                    // Mostly equal spread pairs from 2000 keys (plateaus): the
                    // whole path. The pairs are compared here when `presorted`
                    // did not (it does only when the first key is the larger).
                    let probes = known.probes.unwrap_or_else(|| probe_pairs(arr));
                    // Trial (AB_LRUNS=1): nearly all spread pairs ascending
                    // from 2000 keys (sorted runs: Runs 8 at 5000 lost
                    // 1.16-1.76 to glidesort on x86): the whole path.
                    // Kept on x86 from 4096 keys (Runs 8 5k-8k 0.63-0.78 on the
                    // Ryzen and the Haswell; 2000 keys 1.19-1.33 on the Ryzen;
                    // ARM: 2000-3000 keys 1.3-2x).
                    let runs = lruns_on()
                        && cfg!(not(target_arch = "aarch64"))
                        && n >= 4096
                        && probes.ascending >= 30;
                    if !(n >= 2000 && probes.equal() >= 24) && !runs {
                        light(arr, Unsorted { probes: Some(probes), ..known });
                        return;
                    }
                }
                let buffer = std::cell::RefCell::new(Vec::new());
                let sort_chunk =
                    |chunk: &mut [$t]| sort_chunk(bits_of(chunk), &mut buffer.borrow_mut());
                path(arr, known, &detect, &sort_chunk);
            }

            /// The direct SIMD networks: up to 128 keys the range is checked in
            /// the registers (ARM beyond 128: a min / max pass first); within n
            /// values, counted instead.
            fn direct(arr: &mut [$t]) {
                let n = arr.len();
                let r = if cfg!(target_arch = "aarch64") && n > 128 {
                    let (lo, hi) = bits_of(arr)
                        .iter()
                        .fold((u32::MAX, 0u32), |(l, h), &b| (l.min($c(b)), h.max($c(b))));
                    if ((hi - lo) as usize) < n {
                        Some((lo, hi))
                    } else {
                        simd::sort(bits_of(arr), $c(0));
                        None
                    }
                } else {
                    simd::sort_or_range(bits_of(arr), $c(0), n)
                };
                match r {
                    None => {
                        trace!("simd32_direct");
                    },
                    Some((lo, hi)) if hi - lo < 256 => {
                        trace!("simd32_count");
                        count_stack(bits_of(arr), lo, (hi - lo) as usize + 1);
                    },
                    Some((lo, hi)) => {
                        trace!("simd32_count");
                        exact_count(bits_of(arr), lo, (hi - lo) as usize + 1, $c, $c);
                    },
                }
            }

            /// The light chain (`SHORT32_MAX` to `LIGHT_MAX` keys): the
            /// near-sorted repair when nearly all spread pairs go one way, then
            /// few4, range, a dominant value, few, dense on the spread sample;
            /// then the engine (no plateaus, heavy, Verge).
            fn light(arr: &mut [$t], known: Unsorted) {
                let n = arr.len();
                let probes = known.probes.unwrap_or_else(|| probe_pairs(arr));
                // Nearly all pairs in one direction (30 of 32: saw teeth show
                // about 28): the near-sorted repair alone (no Verge: saw teeth
                // and runs cost 1.2-3x on the whole path).
                if !skip(1)
                    && (probes.ascending >= 30 || probes.descending >= 30)
                    && repair_nearly_sorted(arr, known).0
                {
                    trace!("light_repaired");
                    return;
                }
                let sample = spread(arr);
                if !skip(2) && few4(arr, &sample) {
                    trace!("light_few4");
                    return;
                }
                if !skip(4) && detectors::range(arr, &sample) {
                    trace!("light_range");
                    return;
                }
                // One dominant value with a long tail of distinct values
                // (Sparse), on the first 16 sample keys: the majority vote, its
                // count at least 8 and no other value 3 times or more (FakeZipf
                // repeats a second value: left to `few`). Then the std partition
                // (as `detect`). The full `dominant` on the 64 keys cost up to
                // 0.8 ns per key at 250 keys.
                let s16 = &sample[..16];
                let (mut v, mut votes) = (s16[0], 0usize);
                for &x in s16 {
                    if votes == 0 {
                        v = x;
                    }
                    votes = if x == v { votes + 1 } else { votes - 1 };
                }
                let count = |u: $t| s16.iter().filter(|&&x| x == u).count();
                if !skip(8) && count(v) >= 8 && s16.iter().all(|&u| u == v || count(u) < 3) {
                    trace!("light_dominant");
                    arr.sort_unstable();
                    return;
                }
                // Below 512 keys `few` only when the first 16 sample keys hold
                // at most 6 values (Heavy 4 shows about 10: few sorts its ~120
                // values at 300 keys, 1.5x slower than the DLSD).
                let mut distinct = 0;
                for i in 0..16 {
                    distinct += !sample[..i].contains(&sample[i]) as usize;
                }
                // Trial (AB_FEW6=1): the same filter up to 4096 keys (Heavy 4
                // at 1k-2k: the failed `few` cost ~1.1 ns per key, Surface).
                let few_from = if few6_on() { 4096 } else { 512 };
                let few = |a: &mut [$t]| if fews_on() { few_ab(a, &sample) } else { detectors::few(a, &sample) };
                if !skip(16) && (distinct <= 6 || n >= few_from) && few(arr) {
                    trace!("light_few");
                    return;
                }
                // From `DENSE_MIN` keys a dense range with outliers (Int late
                // out: 2.3x slower without it at 5000 keys), on the sorted
                // sample as `detect`.
                if !skip(32) && n >= DENSE_MIN {
                    let mut sorted = sample;
                    sorted.sort_unstable();
                    if detectors::dense(arr, &sorted) {
                        trace!("light_dense");
                        return;
                    }
                }
                sort_chunk(bits_of(arr), &mut Vec::new());
            }

            /// At most 4 distinct values on the sample (Binary, Few 4): each key
            /// compared with them in one pass (no branch per key), the keys
            /// written back from the counts when they are all among them (else
            /// nothing written). Port of the 16-bit `cheap_few`; idea of
            /// blazing-radix (a sample proposes at most four keys, verified by a
            /// full scan before any write).
            fn few4(arr: &mut [$t], sample: &[$t]) -> bool {
                let mut reps = [sample[0]; 4];
                let mut k = 1;
                for &v in &sample[1..] {
                    if !reps[..k].contains(&v) {
                        if k == 4 {
                            return false;
                        }
                        reps[k] = v;
                        k += 1;
                    }
                }
                reps[..k].sort_unstable();
                match k {
                    1 => few4_k::<1>(arr, &reps),
                    2 => few4_k::<2>(arr, &reps),
                    3 => few4_k::<3>(arr, &reps),
                    _ => few4_k::<4>(arr, &reps),
                }
            }

            fn few4_k<const KN: usize>(arr: &mut [$t], reps: &[$t; 4]) -> bool {
                let mut c = [0usize; KN];
                for &x in arr.iter() {
                    for j in 0..KN {
                        c[j] += (x == reps[j]) as usize;
                    }
                }
                if c.iter().sum::<usize>() != arr.len() {
                    return false;
                }
                let mut at = 0;
                for j in 0..KN {
                    arr[at..at + c[j]].fill(reps[j]);
                    at += c[j];
                }
                true
            }

            /// The short sort (up to `SHORT32_MAX` keys), few questions. One
            /// pass: the descents and the bounds (ORs of the distances to the
            /// first key); sorted or reversed (no descent, or all); a range of
            /// at most n values counted; 8 spread probes (at most 4 values, a
            /// dominant one, many duplicates); x86: the SIMD networks, then the
            /// short radix sort up to `SHORT_MAX` keys; else the DLSD.
            fn short32(arr: &mut [$t]) {
                let n = arr.len();
                // Trial (AB_P8=1): the 8 spread probes first (Few 4, Sparse,
                // FakeZipf at 300-500 keys paid the full scan below before
                // them: 1.3-2.2x behind blazing / std, which sample first).
                if p8_on() && probe8(arr) {
                    return;
                }
                let (up, down, desc, e0, any_below) = {
                    let bits: &[u32] = bits_of(arr);
                    let e0 = $c(bits[0]);
                    let (up, down, desc, any) = bits.iter().zip(&bits[1..]).fold(
                        (0u32, 0u32, 0u32, 0u32),
                        |(u, dn, d, a_), (&a, &b)| {
                            let (ea, eb) = ($c(a), $c(b));
                            let x = eb.wrapping_sub(e0);
                            let below = ((x as i32) >> 31) as u32;
                            (u | (x & !below), dn | (!x & below), d + (ea > eb) as u32, a_ | below)
                        },
                    );
                    (up, down, desc as usize, e0, any != 0)
                };
                if desc == 0 {
                    trace!("short32_sorted");
                    return;
                }
                if desc == n - 1 {
                    trace!("short32_reversed");
                    arr.reverse();
                    return;
                }
                let tp = 32 - up.leading_zeros();
                let tn = 32 - down.leading_zeros();
                // No key below the first one: the low bound is the first key
                // (`e0 - 1` underflowed at 0 and dropped the bounds: saws, Int
                // 0..n starting at their minimum).
                let below = if !any_below { 0 } else { 1u32 << tn };
                let bounds = if tp < 31 && tn < 31 {
                    match (e0.checked_sub(below), e0.checked_add((1u32 << tp) - 1)) {
                        (Some(l), Some(h)) => Some((l, h)),
                        _ => None,
                    }
                } else {
                    None
                };
                if let Some((lo, hi)) = bounds {
                    // Counted up to n values (as blazing-radix); up to 256 on the
                    // stack.
                    if ((hi - lo) as usize) < n {
                        if hi - lo < 256 {
                            trace!("short32_count_stack");
                            count_stack(bits_of(arr), lo, (hi - lo) as usize + 1);
                            return;
                        }
                        trace!("short32_count");
                        exact_count(bits_of(arr), lo, (hi - lo) as usize + 1, $c, $c);
                        return;
                    }
                }
                // 8 spread probes only here (wide keys): Binary, Sparse, Few 4
                // 1.4-2.1x faster at 300-500 keys.
                if probe8(arr) {
                    return;
                }
                // ARM: no networks here (the NEON merges of blocks lose to the
                // DLSD from 200 keys on the Surface).
                if cfg!(not(target_arch = "aarch64")) && n <= simd::SIMD_MAX && simd::available() {
                    trace!("short32_simd");
                    simd::sort(bits_of(arr), $c(0));
                    return;
                }
                if let Some((lo, hi)) = bounds {
                    if cfg!(not(target_arch = "aarch64")) && n <= SHORT_MAX {
                        trace!("short32_short");
                        short_radix(bits_of(arr), lo, hi);
                        return;
                    }
                }
                trace!("short32_dlsd");
                $st::dlsd(bits_of(arr));
            }

            /// Keys within `lo..lo + width` (`width` at most 256), counted in
            /// two tables on the stack (consecutive keys alternate), written
            /// back.
            #[inline(never)]
            fn count_stack(bits: &mut [u32], lo: u32, width: usize) {
                let mut a = [0u32; 256];
                let mut b = [0u32; 256];
                let off = |k: u32| ($c(k).wrapping_sub(lo) & 255) as usize;
                if width <= 4 {
                    // At most 4 values: counted by comparisons (vectorized; two
                    // counters in memory would wait on their previous increment:
                    // Binary at 300-600 keys 2x slower than blazing on the
                    // Surface).
                    let mut c = [0u32; 4];
                    for &k in bits.iter() {
                        let o = $c(k).wrapping_sub(lo);
                        for (j, cj) in c.iter_mut().enumerate() {
                            *cj += (o == j as u32) as u32;
                        }
                    }
                    a[..4].copy_from_slice(&c);
                } else {
                    let (pairs, tail) = bits.as_chunks::<2>();
                    for p in pairs {
                        a[off(p[0])] += 1;
                        b[off(p[1])] += 1;
                    }
                    for &k in tail {
                        a[off(k)] += 1;
                    }
                }
                // Short runs by blocks of 16 (the extra copies overwritten by
                // the next runs), as `exact_count`.
                let n = bits.len();
                let mut at = 0;
                for d in 0..width {
                    let c = (a[d] + b[d]) as usize;
                    if c != 0 {
                        let v = $c(lo + d as u32);
                        let end = at + c;
                        if c <= 64 && end + 16 <= n {
                            let block = [v; 16];
                            let mut p = at;
                            while p < end {
                                bits[p..p + 16].copy_from_slice(&block);
                                p += 16;
                            }
                        } else {
                            bits[at..end].fill(v);
                        }
                        at = end;
                    }
                }
            }

            /// 8 spread probes, given up at the 5th value. One value 5 times or
            /// more and the others once (Sparse): `sort_unstable`. At most 4
            /// values: `few4_early`, else many duplicates (FakeZipf):
            /// `sort_unstable` (its partitions set the keys equal to the pivot
            /// aside at once).
            #[inline(never)]
            fn probe8(arr: &mut [$t]) -> bool {
                let n = arr.len();
                let mut p = [arr[0]; 8];
                for i in 0..8 {
                    p[i] = arr[i * (n - 1) / 7];
                }
                let mut vals = [p[0]; 4];
                let mut cnt = [0usize; 4];
                let mut k = 0;
                for &x in p.iter() {
                    match vals[..k].iter().position(|&v| v == x) {
                        Some(j) => cnt[j] += 1,
                        None if k < 4 => {
                            vals[k] = x;
                            cnt[k] = 1;
                            k += 1;
                        },
                        None => return false,
                    }
                }
                let top = *cnt[..k].iter().max().unwrap();
                if top >= 5 && top + (k - 1) == 8 {
                    trace!("short32_dominant");
                    arr.sort_unstable();
                    return true;
                }
                if few4_early(arr, &p[..]) {
                    trace!("short32_few4");
                    return true;
                }
                trace!("short32_dups");
                arr.sort_unstable();
                true
            }

            /// `few4` giving up at the first block of 64 keys holding a key
            /// outside the representatives (`few4` reads every key first). The 4
            /// comparisons of a key without a `j < k` test (missing values padded
            /// with copies, their counts ignored), u32 counters per block:
            /// vectorized (Few 4 at 300-600 keys was 1.6-1.8x slower than
            /// blazing on the Surface).
            fn few4_early(arr: &mut [$t], sample: &[$t]) -> bool {
                let mut reps = [sample[0]; 4];
                let mut k = 1;
                for &v in &sample[1..] {
                    if !reps[..k].contains(&v) {
                        if k == 4 {
                            return false;
                        }
                        reps[k] = v;
                        k += 1;
                    }
                }
                reps[..k].sort_unstable();
                let mut c = [0usize; 4];
                let pad = reps[0];
                for r in reps[k..].iter_mut() {
                    *r = pad;
                }
                for chunk in arr.chunks(64) {
                    let mut cc = [0u32; 4];
                    for &x in chunk {
                        for j in 0..4 {
                            cc[j] += (x == reps[j]) as u32;
                        }
                    }
                    let hit: u32 = cc[..k].iter().sum();
                    if hit as usize != chunk.len() {
                        return false;
                    }
                    for j in 0..k {
                        c[j] += cc[j] as usize;
                    }
                }
                let mut at = 0;
                for j in 0..k {
                    arr[at..at + c[j]].fill(reps[j]);
                    at += c[j];
                }
                true
            }

            /// The short radix sort of `short32` (x86, up to `SHORT_MAX` keys),
            /// on raw bits whose encoded keys lie in `lo..=hi`: the top
            /// log2(n) + 3 bits of `key - lo` (at most 12), one pass up to 8
            /// bits, else 2 LSD passes, both histograms in one read, buffer and
            /// counters on the stack; then an insertion sort finishes the keys
            /// sharing a prefix (`sort_unstable` beyond 2n moves: clustered
            /// keys). No sample, no allocation (the 16-bit short LSD's approach).
            fn short_radix(bits: &mut [u32], lo: u32, hi: u32) {
                let n = bits.len();
                debug_assert!(n <= SHORT_MAX);
                let range = hi - lo;
                if range == 0 {
                    return;
                }
                let top = 32 - range.leading_zeros();
                let log_n = usize::BITS - n.leading_zeros();
                let p = (log_n + 3).min(top);
                let base = top - p;
                // At most 8 bits: one pass (a counting sort that moves the keys:
                // a range of 256 values at 150 keys, where writing the values
                // back from 256 counters costs 2.5x).
                if p <= 8 {
                    let key = |b: u32| ($c(b).wrapping_sub(lo) >> base) as usize;
                    let mut c = [0u32; 256];
                    let c = &mut c[..1 << p];
                    for &b in bits.iter() {
                        // SAFETY: key < 2^p <= 256.
                        unsafe { *c.get_unchecked_mut(key(b)) += 1 };
                    }
                    let mut sum = 0;
                    for x in c.iter_mut() {
                        let v = *x;
                        *x = sum;
                        sum += v;
                    }
                    let mut store = [0u32; SHORT_MAX];
                    let buf = &mut store[..n];
                    // SAFETY: as above; each head plus its keys written is below n.
                    unsafe {
                        for &b in bits.iter() {
                            let at = c.get_unchecked_mut(key(b));
                            *buf.get_unchecked_mut(*at as usize) = b;
                            *at += 1;
                        }
                    }
                    bits.copy_from_slice(buf);
                    if base > 0 {
                        finish_short(bits, n);
                    }
                    return;
                }
                let w0 = p / 2;
                let m0 = (1u32 << w0) - 1;
                let key = |b: u32| $c(b).wrapping_sub(lo) >> base;
                let (mut c0, mut c1) = ([0u32; 128], [0u32; 128]);
                for &b in bits.iter() {
                    let k = key(b);
                    // SAFETY: k < 2^p, p <= 12, so both digits are below 128.
                    unsafe {
                        *c0.get_unchecked_mut((k & m0) as usize) += 1;
                        *c1.get_unchecked_mut((k >> w0) as usize) += 1;
                    }
                }
                let (mut s0, mut s1) = (0u32, 0u32);
                for d in 0..128 {
                    let (a, b) = (c0[d], c1[d]);
                    c0[d] = s0;
                    c1[d] = s1;
                    s0 += a;
                    s1 += b;
                }
                let mut store = [0u32; SHORT_MAX];
                let buf = &mut store[..n];
                // SAFETY (both passes): the digits are below 128 (above); each
                // head plus the keys of its bucket already written is below n.
                unsafe {
                    for &b in bits.iter() {
                        let d = (key(b) & m0) as usize;
                        let at = c0.get_unchecked_mut(d);
                        *buf.get_unchecked_mut(*at as usize) = b;
                        *at += 1;
                    }
                    for &b in buf.iter() {
                        let d = (key(b) >> w0) as usize;
                        let at = c1.get_unchecked_mut(d);
                        *bits.get_unchecked_mut(*at as usize) = b;
                        *at += 1;
                    }
                }
                if base == 0 {
                    return;
                }
                finish_short(bits, n);
            }

            /// The insertion finish of the short radix sort: a block of 16
            /// keys in order passed in one test; `sort_unstable` beyond 2n moves.
            fn finish_short(bits: &mut [u32], n: usize) {
                let mut moves = 0;
                let (mut i, mut test_at) = (1, 1);
                while i < n {
                    if i >= test_at && i + 16 <= n {
                        let block = &bits[i - 1..i + 16];
                        let mut in_order = true;
                        for p in 0..16 {
                            in_order &= $c(block[p]) <= $c(block[p + 1]);
                        }
                        if in_order {
                            i += 16;
                            continue;
                        }
                        test_at = i + 16;
                    }
                    let v = bits[i];
                    let kv = $c(v);
                    if $c(bits[i - 1]) > kv {
                        let mut j = i;
                        while j > 0 && $c(bits[j - 1]) > kv {
                            bits[j] = bits[j - 1];
                            j -= 1;
                        }
                        bits[j] = v;
                        moves += i - j;
                        if moves > 2 * n {
                            bits.sort_unstable_by_key(|&b| $c(b));
                            return;
                        }
                    }
                    i += 1;
                }
            }

            /// The detectors, on one spread sample (sorted once, only when the detectors
            /// that need it in order are reached). `equal_pairs`: equal pairs among the
            /// probes of the near-sorted repair.
            fn detect(arr: &mut [$t], equal_pairs: usize) -> bool {
                let mut sample = spread(arr);
                chain! {
                    return true;
                    "few4" => try few4(arr, &sample);
                    "range" => try detectors::range(arr, &sample);
                    "plateaus" => try plateaus(arr, equal_pairs);
                    // One dominant value among spread ones, short array: the std
                    // partition settles the keys equal to its pivot in one pass.
                    "dominant" if arr.len() < DENSE_MIN
                        && dominant(&sample, |x, y| x == y)
                        => do { arr.sort_unstable() };
                    // AB_FEWS below 24 576 keys (above, FakeZipf's rare values
                    // look like a tail: 1.15x slower at 30k on the Ryzen and
                    // the Surface, 1.45x at 50k-100k).
                    "few" => try if fews_on() && arr.len() < 24_576 {
                        few_ab(arr, &sample)
                    } else {
                        detectors::few(arr, &sample)
                    };
                }
                // Heavy keys and dense ranges: the sample in order.
                if arr.len() < HEAVY_MIN
                    || (arr.len() < DENSE_MIN && !may_be_heavy(&sample, |x, y| x == y))
                {
                    return false;
                }
                sample.sort_unstable();
                chain! {
                    return true;
                    "heavy" => try heavy_sorted_by(
                        arr,
                        &sample,
                        HEAVY_MIN,
                        &|r: &mut [$t]| sort(r),
                        |x, y| x == y,
                        |x, y| x < y,
                    );
                    "dense" if arr.len() >= DENSE_MIN => try detectors::dense(arr, &sample);
                }
                false
            }

            /// The engine of one chunk (the whole array, or a gap between Verge's runs).
            #[inline(always)]
            fn sort_chunk(bits: &mut [u32], _: &mut Vec<std::mem::MaybeUninit<u32>>) {
                let n = bits.len();
                // Below `DLSD_MAX` keys the DLSD, except: a global trend under
                // local noise (timestamps with jitter: spread keys in order,
                // neighbours not), the DLSD 1.3-1.9x slower there (Surface
                // 20k-200k); composite keys from 65 536 keys. Both to the LSD.
                // Beyond the cache, the rollercoaster only on ordered keys (the
                // MSD pass then writes in few sequential streams; random keys go
                // 15 to 45 % faster through the LSD from 30M to 1G).
                if (4096..DLSD_MAX).contains(&n) && globally_ordered(bits) && !locally_ordered(bits)
                {
                    trace!("lsd_trend");
                    $ls::lsd(bits);
                } else if !gap2_on() && (comp_min()..DLSD_MAX).contains(&n) && composite_like(bits) {
                    trace!("lsd_composite");
                    $ls::lsd(bits);
                } else if n < DLSD_MAX {
                    trace!("dlsd");
                    $st::dlsd(bits);
                } else if n >= roller_min() && (locally_ordered(bits) || globally_ordered(bits)) {
                    trace!("roller");
                    $ro::roller(bits);
                } else if big_to_dlsd(bits) {
                    trace!("big_dlsd");
                } else if $st::packed_big(bits) {
                    trace!("pack_big");
                } else {
                    trace!("lsd");
                    $ls::lsd(bits);
                }
            }

            /// Composite keys (few high halves spread over the domain, uniform
            /// low halves: a tenant and a value), on 256 spread keys: 8 to 64
            /// distinct high halves spanning at least 16 times their count. The
            /// DLSD sizes its prefix for the tenants and leaves whole tenants to
            /// its finish (Surface 5k-200k: LSD 1.1-1.25x faster).
            fn composite_like(bits: &[u32]) -> bool {
                let step = bits.len() / 256;
                let mut k = [0u32; 256];
                for (i, x) in k.iter_mut().enumerate() {
                    *x = $c(bits[i * step]);
                }
                k.sort_unstable();
                let (mut distinct, mut groups, mut wide) = (1, 0, 0);
                let mut start = 0;
                for i in 1..=256 {
                    if i == 256 || k[i] >> 16 != k[start] >> 16 {
                        if i - start >= 2 {
                            groups += 1;
                            // Low halves spread over the group (uniform values).
                            wide += ((k[i - 1] & 0xFFFF) - (k[start] & 0xFFFF) >= 1 << 14) as usize;
                        }
                        if i < 256 {
                            distinct += 1;
                            start = i;
                        }
                    }
                }
                let span = ((k[255] >> 16) - (k[0] >> 16)) as usize;
                (8..=64).contains(&distinct)
                    && span >= 16 * distinct
                    && groups >= 4
                    && wide * 4 >= groups * 3
            }

            /// The radix path (as `decide::path`); the first matching rule wins.
            fn path(
                arr: &mut [$t],
                known: Unsorted,
                detect: &dyn Fn(&mut [$t], usize) -> bool,
                sort: &dyn Fn(&mut [$t]),
            ) {
                let n = arr.len();
                let p = known.ascending_prefix;
                chain! {
                    // A sorted prefix of at least half the array: the tail alone goes
                    // through the path, then one merge. A short tail: sorted (or
                    // reversed) as it is, else the engine.
                    "tail_first" if tail_first(n, p) => do {
                        let tail = &mut arr[p..];
                        // Trial (AB_TAIL=1): a short tail (at most 32 keys:
                        // Front, Middle) sorted, then each of its keys inserted
                        // into the sorted head (binary search and one block
                        // move), no allocation (as blazing's repair).
                        if tail_on() && tail.len() <= tail_max() {
                            if presorted(tail).is_err() {
                                tail.sort_unstable();
                            }
                            insert_tail(arr, p);
                            return;
                        }
                        let tail = &mut arr[p..];
                        if tail.len() >= TAIL_PATH_MIN {
                            path(tail, Unsorted::default(), detect, sort);
                        } else if presorted(tail).is_err() {
                            sort(tail);
                        }
                        merge_runs(arr, &mut vec![0, p, n]);
                    };
                }
                let simd_rule = merge::simd_rule_applies::<$t>(n);
                let random_runs = !simd_rule && starts_with_random_runs(arr, p);
                let (sorted, equal_pairs) = if random_runs {
                    (false, known.probes.map_or(0, |p| p.equal()))
                } else {
                    repair_nearly_sorted(arr, known)
                };
                if random_runs {
                    trace!("random_runs");
                }
                chain! {
                    "repaired" if sorted => do {};
                    _ => try detect(arr, equal_pairs);
                    "no_verge" if random_runs || can_skip_verge(arr) => do { sort(arr) };
                }
                // Verge: the unsorted chunks are recorded, sorted after the merge rule.
                let base = arr.as_ptr() as usize;
                let chunks: std::cell::RefCell<Vec<(usize, usize)>> =
                    std::cell::RefCell::new(Vec::new());
                let mut separators =
                    verge_sort_preprocessing_fast::<_, false>(arr, 8, &|chunk: &mut [$t], _| {
                        let start = (chunk.as_ptr() as usize - base) / std::mem::size_of::<$t>();
                        chunks.borrow_mut().push((start, chunk.len()));
                    });
                let chunks = chunks.into_inner();
                // SIMD merges: merging beats the radix sort up to a few merge levels.
                let segments = separators.len().saturating_sub(1);
                let levels = (usize::BITS - segments.saturating_sub(1).leading_zeros()) as usize;
                let max_levels = if crate::v2::runs::verge::ab_runs_on() { 6 } else { merge::SIMD_LEVELS };
                let simd_merge = simd_rule && levels <= max_levels;
                let unpredictable = merges_unpredictable(arr, &separators, &chunks, levels);
                let sort_chunks = |arr: &mut [$t]| {
                    for &(start, len) in chunks.iter() {
                        sort(&mut arr[start..start + len]);
                    }
                };
                chain! {
                    "verge_whole" if unpredictable && !simd_merge => do { sort(arr) };
                    "verge_simd_merge" if unpredictable => do {
                        sort_chunks(arr);
                        merge::merge_runs_simd(arr, &mut separators);
                    };
                    "verge_merge" => do {
                        sort_chunks(arr);
                        merge_runs(arr, &mut separators);
                    };
                }
            }

            /// Tails from this length go through the whole path (repair, detectors);
            /// shorter ones go to the engine.
            const TAIL_PATH_MIN: usize = 4096;

            /// A sorted prefix of `p` keys out of `n`: the tail-first path.
            fn tail_first(n: usize, p: usize) -> bool { p >= n / 2 && p < n }
        }
    };
}

chain32!(cu32, u32, id32, wu32, su32p, ru32, true);
chain32!(ci32, i32, flip32, wi32, si32p, ri32, true);
