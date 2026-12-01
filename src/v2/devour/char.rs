//! char: a copy of the u32 chain (`chain32.rs`, macro renamed `chain_char`,
//! one instance on the code points), so that `char` can be tuned on its own
//! (code points of at most 21 bits, text: few values in narrow ranges).
//! Same steps as `chain32` (see there).

macro_rules! chain_char {
    ($name:ident, $t:ty, $c:ident, $ls:ident, $st:ident, $ro:ident) => {
        pub(crate) mod $name {
            use crate::v2::cache::{budget, Budget};
            use crate::v2::decide::path::{
                can_skip_verge, merges_unpredictable,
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
            use crate::v2::runs::verge::verge_sort_preprocessing_runs;
            use crate::v2::special::heavy::{
                dominant, heavy_from_spread, heavy_sorted_by, may_be_heavy, HEAVY_MIN,
            };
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

            /// From this many keys to `HALF_MAX` (the ordered cases aside) the LSD
            /// through a half buffer (`half_buffer_lsd`): the buffer's new pages
            /// are most of the gain of a cold sort. Cold, wide code points:
            /// Ryzen 0.54-0.56 at 30k-50k, 0.80-0.91 at 100k-1M (nothing slower
            /// from 16 384); Surface 0.59-0.87 at 50k-1M, slower below (CJK
            /// 1.26 at 30k).
            const HALF_MIN: usize = if cfg!(target_arch = "aarch64") { 50_000 } else { 16_384 };

            /// Whether the half buffer LSD is on (always; feature `ab`: off when
            /// the trial switch is 99, the chain as before it).
            #[inline(always)]
            fn half_on() -> bool {
                #[cfg(feature = "ab")]
                if super::CHAR_TRIAL.load(std::sync::atomic::Ordering::Relaxed) == 99 {
                    return false;
                }
                true
            }

            /// ARM, beyond `DLSD_MAX`: keys with a global trend (timestamps with
            /// jitter, nearly sorted keys) stay with the chain's engines (Surface
            /// cold: Wide jitter 1.18-1.19, Wide near sorted 1.11-1.16 through
            /// the half buffer at 600k-1M; with this rule 0.84-0.93 of it). Local
            /// order alone (short sorted runs) keeps the half buffer (1.17-1.40
            /// without it). x86 keeps it for all (Ryzen 0.86-0.91 on both).
            #[inline(always)]
            fn arm_trend(bits: &[u32]) -> bool {
                cfg!(target_arch = "aarch64") && globally_ordered(bits)
            }

            /// Below this many keys the half buffer LSD (from 2^20 a char array
            /// is mostly counted: 1.1M code points).
            const HALF_MAX: usize = 1 << 20;

            /// Below this many keys a chunk goes to the DLSD.
            const DLSD_MAX: usize = 262_144;


            /// Beyond `DLSD_MAX` keys, keys whose `key - min` fits this many
            /// bits on a sample go to the DLSD (two exact digits), except on
            /// older Intel cores (Ryzen: Normale 16, EightDup, Bimodal
            /// 0.62-0.70; Haswell: Prefix 20b, Int 0..n 1.12-1.21).
            const BIG_BITS: u32 = 22;

            /// Tails of at most this many keys after a sorted head are
            /// inserted key by key (Front / Middle move one key; a tail of 30
            /// at 300 keys, Asc rnd tail, was 1.43-1.51x slower inserted).
            const TAIL_INSERT_MAX: usize = 8;

            /// x86: the spread probes of the head only beyond this many keys
            /// (below, the direct networks win: FakeZipf 129 0.61-0.65, Binary,
            /// Heavy 4 0.75-0.85 without them; from 300, Few 4 1.44-1.93
            /// faster with them).
            const PROBES_X86_MIN: usize = 257;

            /// `few` that also gives up on a heavy-hitter
            /// sample: at most 8 values repeated and the values seen once
            /// foreseeing more than `FEW_MAX` distinct values (their share of
            /// the sample, times n: Heavy 4 at 1k-5k, whose failed counting
            /// pass cost ~1.1 ns per key); then the library's counting pass.
            fn few_sampled(values: &mut [$t], sample: &[$t; crate::v2::special::SAMPLE]) -> bool {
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

            /// A sorted head `arr[..p]` of at least half the array and a tail
            /// of at most `TAIL_INSERT_MAX` keys: the tail sorted, then
            /// inserted key by key; `false`: nothing done.
            fn order_tail(arr: &mut [$t], known: Unsorted) -> bool {
                let (n, p) = (arr.len(), known.ascending_prefix);
                if p < n / 2 || p >= n {
                    return false;
                }
                let tail = &mut arr[p..];
                if tail.len() <= TAIL_INSERT_MAX {
                    if presorted(tail).is_err() {
                        tail.sort_unstable();
                    }
                    trace!("order_insert");
                    insert_tail(arr, p);
                    return true;
                }
                false
            }


            /// Beyond `DLSD_MAX` keys (the LSD's range): `key - min` within
            /// `BIG_BITS` on 256 spread keys (one bit of margin) → the DLSD;
            /// `true` when the keys are sorted.
            fn big_to_dlsd(bits: &mut [u32]) -> bool {
                if crate::v2::cache::old_intel() {
                    return false;
                }
                let step = bits.len() / 256;
                let (lo, hi) = (0..256).fold((u32::MAX, 0u32), |(l, h), i| {
                    let e = $c(bits[i * step]);
                    (l.min(e), h.max(e))
                });
                if 32 - (hi - lo).leading_zeros() + 1 > BIG_BITS {
                    return false;
                }
                $st::dlsd(bits);
                true
            }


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

            /// Whether the array is constant, on the targets where this step
            /// beats `presorted`'s equality test: ARM (Surface: Equal 500
            /// 0.79-0.81, 1k-200k 0.57-0.76 with 16 accumulators); x86 from
            /// `EQUAL_LONG_MIN` keys, a first block of 128 keys then blocks
            /// of 4096 (idea of blazing-radix: long loops without an exit;
            /// Ryzen / Haswell Equal 10M 0.92-0.94). Below it on x86, the XOR
            /// scans lost to `presorted` (2k-20k 1.14-1.21, 100-100k 1.1-2x).
            #[inline(always)]
            fn constant(arr: &mut [$t]) -> bool {
                let n = arr.len();
                if arr[0] != arr[n - 1] || arr[n / 2] != arr[0] {
                    return false;
                }
                if cfg!(target_arch = "aarch64") {
                    return all_equal_xor(bits_of(arr));
                }
                n >= EQUAL_LONG_MIN && equal_long_blocks(bits_of(arr))
            }

            /// Every key equal to the first, at most 1024 keys: fixed blocks of
            /// 64 (unrolled XOR reductions), an exit per block (trial 138).
            #[inline(always)]
            fn small_constant(b: &[u32]) -> bool {
                let f = b[0];
                let (blocks, rest) = b.as_chunks::<64>();
                for blk in blocks {
                    if blk.iter().fold(0, |a, &v| a | (v ^ f)) != 0 {
                        return false;
                    }
                }
                rest.iter().fold(0, |a, &v| a | (v ^ f)) == 0
            }

            /// x86: the long-block constant scan from this many keys (3M: a
            /// tie; 10M: 0.92-0.94).
            const EQUAL_LONG_MIN: usize = 4_000_000;

            /// Every key equal to the first (ends and middle checked first).
            #[inline]
            fn all_equal_xor(b: &[u32]) -> bool {
                let (n, f) = (b.len(), b[0]);
                if b[n - 1] != f || b[n / 2] != f {
                    return false;
                }
                if super::char_trial(127) || (super::char_trial(131) && n >= 1_000_000) {
                    return equal_rows(b, f);
                }
                // 16 independent accumulators per block of 256 (4 NEON
                // registers, no chain of ORs waiting on each other): cold,
                // Surface Equal 1k-200k 0.57-0.76 of one accumulator. From
                // 1M keys, blocks of 1024 (1M-10M 0.96-0.97).
                if n >= 1_000_000 {
                    return equal_blocks::<1024>(b, f);
                }
                equal_blocks::<256>(b, f)
            }

            /// `all_equal_xor` by blocks of `B` keys on 16 accumulators.
            #[inline(always)]
            fn equal_blocks<const B: usize>(b: &[u32], f: u32) -> bool {
                let (blocks, rest) = b.as_chunks::<B>();
                for block in blocks {
                    let (rows, _) = block.as_chunks::<16>();
                    let mut acc = [0u32; 16];
                    for r in rows {
                        for j in 0..16 {
                            acc[j] |= r[j] ^ f;
                        }
                    }
                    if acc.iter().fold(0, |a, &v| a | v) != 0 {
                        return false;
                    }
                }
                rest.iter().fold(0, |a, &v| a | (v ^ f)) == 0
            }


            /// Length of the ascending prefix of `b` (code points, below 2^31:
            /// compared as i32), blocks of 64 pairs without branch, the
            /// failing block searched for the exact end.
            #[inline]
            fn asc_len_i32(b: &[u32]) -> usize {
                let n = b.len();
                let mut i = 0;
                while i + 64 < n {
                    let mut good = true;
                    let w = &b[i..i + 65];
                    for k in 0..64 {
                        good &= (w[k] as i32) <= (w[k + 1] as i32);
                    }
                    if !good {
                        break;
                    }
                    i += 64;
                }
                while i + 1 < n {
                    if b[i] <= b[i + 1] {
                        i += 1;
                    } else {
                        return i + 1;
                    }
                }
                n
            }

            /// Every key equal to the first: a first block of 128 keys (an early
            /// exit for varying keys), then blocks of 4096 on one accumulator.
            fn equal_long_blocks(b: &[u32]) -> bool {
                let f = b[0];
                let block = |blk: &[u32]| blk.iter().fold(0, |a, &v| a | (v ^ f)) == 0;
                let (head, tail) = b.split_at(128);
                block(head) && tail.chunks(4096).all(block)
            }

            /// Whether the spread sample holds more than two values within
            /// fewer than n integers (as `range_first`).
            fn narrow_sample(arr: &[$t]) -> bool {
                let sample = spread(arr);
                let first = sample[0];
                let second = sample.iter().copied().find(|&v| v != first).unwrap_or(first);
                if sample.iter().all(|&v| v == first || v == second) {
                    return false;
                }
                let (lo, hi) = sample.iter().fold((u32::MAX, 0), |(l, h), &v| {
                    let e = $c(v as u32);
                    (l.min(e), h.max(e))
                });
                ((hi - lo) as usize) < arr.len()
            }

            /// The heavy values (1 to 4 holding a quarter of the sample)
            /// extracted, the other keys sorted by the chain (`heavy`).
            fn heavy_try(arr: &mut [$t], sample: [$t; crate::v2::special::SAMPLE]) -> bool {
                heavy_from_spread(arr, sample, 0, &|r: &mut [$t]| sort(r), |x, y| x == y, |x, y| x < y)
            }

            /// Trial 127: blocks of 64 keys on 16 accumulators (an exit per
            /// block), the tail by a last row of 16 overlapping the blocks.
            #[inline]
            fn equal_rows(b: &[u32], f: u32) -> bool {
                let (blocks, _) = b.as_chunks::<64>();
                for block in blocks {
                    let (rows, _) = block.as_chunks::<16>();
                    let mut acc = [0u32; 16];
                    for r in rows {
                        for j in 0..16 {
                            acc[j] |= r[j] ^ f;
                        }
                    }
                    if acc.iter().fold(0, |a, &v| a | v) != 0 {
                        return false;
                    }
                }
                let n = b.len();
                if n % 64 == 0 {
                    return true;
                }
                if n < 16 {
                    return b.iter().all(|&v| v == f);
                }
                let mut acc = [0u32; 16];
                let (rows, _) = b[n - n % 64..].as_chunks::<16>();
                let (last, _) = b[n - 16..].as_chunks::<16>();
                for r in rows.iter().chain(last) {
                    for j in 0..16 {
                        acc[j] |= r[j] ^ f;
                    }
                }
                acc.iter().fold(0, |a, &v| a | v) == 0
            }

            /// The rollercoaster from this size (the L2 bytes; for its memory, n instead of 2n).
            fn roller_min() -> usize { budget(Budget::Roller32) }

            // The range, dense and few detectors of this type, in module `detectors`.
            int_detectors!(detectors, $t, u32, $c, $c, super::roller_min, runs);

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
                // Trial 138: up to 1024 keys, a constant array settled at the
                // entry (blazing-radix tests it first), fixed blocks of 64.
                if super::char_trial(138) && n <= 1024 && arr[0] == arr[n - 1] && small_constant(bits_of(arr)) {
                    trace!("equal_entry");
                    return;
                }
                chain! {
                    "merge_small" if n <= MERGE_MAX => do { merge_sort(bits_of(arr), $c, $c) };
                }
                let Some(known) = order_steps(arr) else {
                    return;
                };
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
                    // Narrow keys counted at once up to `QUICK_MAX` (text: the
                    // light chain's steps cost more than the count there).
                    if n <= QUICK_MAX && quick_on() && quick_count(arr) {
                        trace!("quick_count");
                        return;
                    }
                    if let Some(known) = light_known(arr, known) {
                        light(arr, known);
                        return;
                    }
                }
                let buffer = std::cell::RefCell::new(Vec::new());
                let sort_chunk =
                    |chunk: &mut [$t]| sort_chunk(bits_of(chunk), &mut buffer.borrow_mut());
                path(arr, known, &detect, &sort_chunk);
            }

            /// The order steps of the head, in one place: constant (ARM),
            /// reversed, sorted, a sorted head with a short tail, few values
            /// on the spread probes. `None`: the keys are sorted; else what
            /// `presorted` learnt.
            #[inline(always)]
            fn order_steps(arr: &mut [$t]) -> Option<Unsorted> {
                let n = arr.len();
                // A constant array, in one place for every target (`constant`):
                // ARM, the XOR scan on 16 accumulators; x86 from 4M keys, long
                // blocks; x86 below, `presorted`'s equality test (faster
                // there: the long blocks 1.1-2x slower at 100-100k keys).
                if constant(arr) {
                    trace!("equal_xor");
                    return None;
                }
                // An array ending lower than it starts scanned descending
                // first, reversed when sorted so (as turbosort), before the
                // spread probes of `presorted` (Surface: Desc 5k-100k 1.07-1.23
                // to a tie). Below 262 144 keys only (Surface 1M: 1.20 against
                // 0.94; the probes first avoid a long failed scan there).
                // Trial 133: ARM, a narrow range ending lower than it starts
                // (descending text) left to the range count (one read, one
                // write) instead of the scan and the reversal.
                if super::char_trial(133)
                    && cfg!(target_arch = "aarch64")
                    && n >= 10_000
                    && arr[0] > arr[n - 1]
                    && narrow_sample(arr)
                {
                    return Some(Unsorted::default());
                }
                if (n < 262_144 || super::char_trial(124))
                    && arr[0] > arr[n - 1]
                    && crate::v2::runs::verge::explore_forward_desc(arr, 0) == n
                {
                    arr.reverse();
                    trace!("desc_scan");
                    return None;
                }
                // x86, ends in order: one ascending scan comparing the code
                // points as i32 (below 2^31: SSE2 has a signed compare, no
                // unsigned one), blocks of 64 pairs. Cold, Sorted text
                // 1k-10M: Ryzen 0.73-0.89, Haswell 0.65-0.90; constant arrays
                // keep `presorted`'s equality test (1.04-1.6x slower here).
                let asc_i32 = cfg!(not(target_arch = "aarch64")) && n >= 1000 && arr[0] < arr[n - 1];
                if asc_i32 || (super::char_trial(128) && arr[0] <= arr[n - 1]) {
                    let prefix = asc_len_i32(bits_of(arr));
                    if prefix == n {
                        trace!("presorted");
                        return None;
                    }
                    return Some(Unsorted { ascending_prefix: prefix, probes: None });
                }
                let known = match presorted(arr) {
                    Ok(()) => {
                        trace!("presorted");
                        return None;
                    },
                    Err(known) => known,
                };
                // A sorted head of at least half the array with a short tail:
                // the tail inserted at once (Front / Middle 500-2k 0.61-0.92).
                if order_tail(arr, known) {
                    return None;
                }
                // The values of 8 spread probes before the networks and the
                // scan of `short32` (Few 4 at 500 0.49-0.52, Sparse 0.79-0.84);
                // values within a range narrower than n (Binary) left to the
                // range count (Ryzen: Binary 500 1.23-1.27 through few4).
                let probes = cfg!(target_arch = "aarch64") || n >= PROBES_X86_MIN;
                if probes && n > 128 && n <= SHORT32_MAX && few_probes(bits_of(arr)) && probe8(arr) {
                    return None;
                }
                Some(known)
            }

            /// From `SHORT32_MAX` to this many keys, `quick_count` before the light
            /// chain. Cold, text (Charset, ASCII, Latin, Digits, Hex, DNA):
            /// 601-1000 keys 0.59-0.88 on the Ryzen, Haswell and Surface, 2000
            /// 0.80-1.04; 5000-8192 1.16-1.24 on the Ryzen (the light chain's
            /// count on 4 lanes wins there).
            const QUICK_MAX: usize = 2048;

            /// Whether `quick_count` is on (always; feature `ab`: off when the
            /// trial switch is 95, the chain as before it).
            #[inline(always)]
            fn quick_on() -> bool {
                #[cfg(feature = "ab")]
                if super::CHAR_TRIAL.load(std::sync::atomic::Ordering::Relaxed) == 95 {
                    return false;
                }
                true
            }

            /// Counts the keys when 8 spread keys hold more than two values
            /// (two: `few4` of the light chain, 1.1-3.4x faster on Yes / No)
            /// within n integers, and the exact bounds too (a stack table up
            /// to 256 values).
            fn quick_count(arr: &mut [$t]) -> bool {
                let n = arr.len();
                let bits = bits_of(arr);
                let probe: [u32; 8] = std::array::from_fn(|i| $c(bits[i * (n / 8)]));
                let other = probe.iter().copied().find(|&v| v != probe[0]).unwrap_or(probe[0]);
                if probe.iter().all(|&v| v == probe[0] || v == other) {
                    return false;
                }
                let (sl, sh) = probe.iter().fold((u32::MAX, 0u32), |(l, h), &e| (l.min(e), h.max(e)));
                if (sh - sl) as usize >= n {
                    return false;
                }
                let (lo, hi) =
                    bits.iter().fold((u32::MAX, 0u32), |(l, h), &b| (l.min($c(b)), h.max($c(b))));
                if (hi - lo) as usize >= n {
                    return false;
                }
                if hi - lo < 256 {
                    count_stack(bits, lo, (hi - lo) as usize + 1);
                } else {
                    exact_count(bits, lo, (hi - lo) as usize + 1, $c, $c);
                }
                true
            }

            /// Whether at least 8 of the first 32 pairs of neighbours are equal
            /// (Yes / No about 18, text about 2).
            #[inline(always)]
            fn repeats_near(bits: &[u32]) -> bool {
                let m = bits.len().min(33);
                bits[..m].windows(2).filter(|w| w[0] == w[1]).count() >= 8
            }

            /// Whether the global-trend LSD goes through the half buffer on x86
            /// (always; feature `ab`: not when the trial switch is 93).
            #[inline(always)]
            fn trend_half_on() -> bool {
                #[cfg(feature = "ab")]
                if super::CHAR_TRIAL.load(std::sync::atomic::Ordering::Relaxed) == 93 {
                    return false;
                }
                true
            }

            /// Whether `count_stack4` may be used (always; feature `ab`: not when
            /// the trial switch is 94, the chain as before it).
            #[inline(always)]
            fn lanes4_on() -> bool {
                #[cfg(feature = "ab")]
                if super::CHAR_TRIAL.load(std::sync::atomic::Ordering::Relaxed) == 94 {
                    return false;
                }
                true
            }

            /// `count_stack` beyond 4 values on 4 lanes, only `width` counters of
            /// each zeroed. Cold, 100-600 keys: Yes / No 0.63-0.91, Padded 90 %
            /// 0.82-0.98, Plateaus 0.86-0.97 (Ryzen, Haswell, Surface); text of
            /// many values 1.03-1.18 on the Ryzen, hence `repeats_near`.
            fn count_stack4(bits: &mut [u32], lo: u32, width: usize) {
                let mut t = [std::mem::MaybeUninit::<[u32; 256]>::uninit(); 4];
                for l in t.iter_mut() {
                    // SAFETY: the first `width` counters of each lane are
                    // zeroed here and only those are read or written.
                    unsafe { (l.as_mut_ptr() as *mut u32).write_bytes(0, width) };
                }
                let p: [*mut u32; 4] = std::array::from_fn(|i| t[i].as_mut_ptr() as *mut u32);
                let off = |k: u32| ($c(k).wrapping_sub(lo) & 255) as usize;
                let (quads, tail) = bits.as_chunks::<4>();
                // SAFETY: offsets are below `width` (the keys lie in lo..lo + width).
                unsafe {
                    for q in quads {
                        *p[0].add(off(q[0])) += 1;
                        *p[1].add(off(q[1])) += 1;
                        *p[2].add(off(q[2])) += 1;
                        *p[3].add(off(q[3])) += 1;
                    }
                    for &k in tail {
                        *p[0].add(off(k)) += 1;
                    }
                }
                let n = bits.len();
                let mut at = 0;
                for d in 0..width {
                    // SAFETY: d < width.
                    let c = unsafe {
                        (*p[0].add(d) + *p[1].add(d) + *p[2].add(d) + *p[3].add(d)) as usize
                    };
                    if c != 0 {
                        let v = $c(lo + d as u32);
                        let end = at + c;
                        if c <= 64 && end + 16 <= n {
                            let block = [v; 16];
                            let mut q = at;
                            while q < end {
                                bits[q..q + 16].copy_from_slice(&block);
                                q += 16;
                            }
                        } else {
                            bits[at..end].fill(v);
                        }
                        at = end;
                    }
                }
            }

            /// The light chain takes the array (the spread pairs compared,
            /// returned in `known`) unless they show plateaus or, on x86,
            /// sorted runs; `None`: the whole path.
            #[inline(always)]
            fn light_known(arr: &mut [$t], known: Unsorted) -> Option<Unsorted> {
                let n = arr.len();
                    // Mostly equal spread pairs from 2000 keys (plateaus): the
                    // whole path. The pairs are compared here when `presorted`
                    // did not (it does only when the first key is the larger).
                    let probes = known.probes.unwrap_or_else(|| probe_pairs(arr));
                    // x86: nearly all spread pairs ascending from 4096 keys
                    // (sorted runs): the whole path (Runs 8 5k-8k 0.63-0.78 on
                    // the Ryzen and the Haswell; from 2000 keys 1.19-1.33 on
                    // the Ryzen; ARM 2000-3000 keys 1.3-2x).
                    let runs = cfg!(not(target_arch = "aarch64"))
                        && n >= 4096
                        && probes.ascending >= 30;
                    if (n >= 2000 && probes.equal() >= 24) || runs {
                        return None;
                    }
                    Some(Unsorted { probes: Some(probes), ..known })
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
                if (probes.ascending >= 30 || probes.descending >= 30)
                    && repair_nearly_sorted(arr, known).0
                {
                    trace!("light_repaired");
                    return;
                }
                let sample = spread(arr);
                if few4(arr, &sample) {
                    trace!("light_few4");
                    return;
                }
                if detectors::range(arr, &sample) {
                    trace!("light_range");
                    return;
                }
                // 1 to 4 heavy values (a quarter of the sample; at most 12
                // values in its first 16 keys: Heavy 4 shows about 10, Sparse
                // 3, wide uniform keys 16) extracted, only the other keys
                // sorted. Cold, 601-5000 keys, Ryzen / Haswell / Surface:
                // Wide heavy 4 0.40-0.64, Wide sparse 0.66-0.97 (now ahead of
                // std); 300-600 keys lost (Digits CSV 1.2-2.1).
                if distinct16(&sample) <= 12 && heavy_try(arr, sample) {
                    trace!("light_heavy");
                    return;
                }
                // One dominant value (Sparse): the std partition (as `detect`).
                if dominant16(&sample[..16]) {
                    trace!("light_dominant");
                    arr.sort_unstable();
                    return;
                }
                // Below 512 keys `few` only when the first 16 sample keys hold
                // at most 6 values (Heavy 4 shows about 10: few sorts its ~120
                // values at 300 keys, 1.5x slower than the DLSD).
                if (distinct16(&sample) <= 6 || n >= 512) && few_sampled(arr, &sample) {
                    trace!("light_few");
                    return;
                }
                // From `DENSE_MIN` keys a dense range with outliers (Int late
                // out: 2.3x slower without it at 5000 keys), on the sorted
                // sample as `detect`.
                if n >= DENSE_MIN {
                    let mut sorted = sample;
                    sorted.sort_unstable();
                    if detectors::dense(arr, &sorted) {
                        trace!("light_dense");
                        return;
                    }
                }
                sort_chunk(bits_of(arr), &mut Vec::new());
            }

            /// One dominant value with a long tail of distinct values (Sparse)
            /// on 16 sample keys: the majority vote, its count at least 8 and
            /// no other value 3 times or more (FakeZipf repeats a second value:
            /// left to `few`). The full `dominant` on the 64 keys cost up to
            /// 0.8 ns per key at 250 keys.
            #[inline(always)]
            fn dominant16(s16: &[$t]) -> bool {
                let (mut v, mut votes) = (s16[0], 0usize);
                for &x in s16 {
                    if votes == 0 {
                        v = x;
                    }
                    votes = if x == v { votes + 1 } else { votes - 1 };
                }
                let count = |u: $t| s16.iter().filter(|&&x| x == u).count();
                count(v) >= 8 && s16.iter().all(|&u| u == v || count(u) < 3)
            }

            /// Distinct values among the first 16 sample keys.
            #[inline(always)]
            fn distinct16(sample: &[$t]) -> usize {
                let mut distinct = 0;
                for i in 0..16 {
                    distinct += !sample[..i].contains(&sample[i]) as usize;
                }
                distinct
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
                // u32 counters per block of 2^16 keys: twice the vector lanes
                // of usize ones (cold, Yes / No 10k-10M: Ryzen 0.50-0.88,
                // Surface 0.51-0.71, Haswell 0.53-0.95).
                for block in arr.chunks(1 << 16) {
                    let mut b = [0u32; KN];
                    for &x in block {
                        for j in 0..KN {
                            b[j] += (x == reps[j]) as u32;
                        }
                    }
                    for j in 0..KN {
                        c[j] += b[j] as usize;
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
            /// pass: the bounds (ORs of the distances to the first key); a
            /// range of at most n values counted; 8 spread probes (at most 4
            /// values, a dominant one, many duplicates); else the DLSD. Sorted
            /// and reversed arrays never get here (`order_steps`), nor, on x86
            /// with AVX2, arrays of at most `DIRECT_MAX` keys (`direct`).
            fn short32(arr: &mut [$t]) {
                let n = arr.len();
                let (up, down, e0, any_below) = short_scan(bits_of(arr));
                if let Some((lo, hi)) = short_bounds(up, down, e0, any_below) {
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
                trace!("short32_dlsd");
                $st::dlsd(bits_of(arr));
            }

            /// The one pass of `short32` on raw bits: the ORs of the distances
            /// to the first key above and below it, the first key (encoded),
            /// whether a key lies below it.
            #[inline(always)]
            fn short_scan(bits: &[u32]) -> (u32, u32, u32, bool) {
                let e0 = $c(bits[0]);
                let (up, down, any) =
                    bits[1..].iter().fold((0u32, 0u32, 0u32), |(u, dn, a_), &b| {
                        let x = $c(b).wrapping_sub(e0);
                        let below = ((x as i32) >> 31) as u32;
                        (u | (x & !below), dn | (!x & below), a_ | below)
                    });
                (up, down, e0, any != 0)
            }

            /// Bounds of the encoded keys from the scan of `short32` (powers of
            /// two around the first key); `None` beyond 30 bits either side.
            #[inline(always)]
            fn short_bounds(up: u32, down: u32, e0: u32, any_below: bool) -> Option<(u32, u32)> {
                let tp = 32 - up.leading_zeros();
                let tn = 32 - down.leading_zeros();
                // No key below the first one: the low bound is the first key
                // (`e0 - 1` underflowed at 0 and dropped the bounds: saws, Int
                // 0..n starting at their minimum).
                let below = if !any_below { 0 } else { 1u32 << tn };
                if tp < 31 && tn < 31 {
                    match (e0.checked_sub(below), e0.checked_add((1u32 << tp) - 1)) {
                        (Some(l), Some(h)) => Some((l, h)),
                        _ => None,
                    }
                } else {
                    None
                }
            }

            /// Keys within `lo..lo + width` (`width` at most 256), counted in
            /// two tables on the stack (consecutive keys alternate), written
            /// back.
            #[inline(never)]
            fn count_stack(bits: &mut [u32], lo: u32, width: usize) {
                // Neighbours often equal (Yes / No, padding, plateaus): 4 lanes,
                // the increments of one counter would wait on each other on 2.
                if width > 4 && lanes4_on() && repeats_near(bits) {
                    count_stack4(bits, lo, width);
                    return;
                }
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

            /// The detectors, on one spread sample (sorted once, only when the detectors
            /// that need it in order are reached).
            fn detect(arr: &mut [$t]) -> bool {
                let mut sample = spread(arr);
                chain! {
                    return true;
                    "few4" => try few4(arr, &sample);
                    "range" => try detectors::range(arr, &sample);
                    // One dominant value among spread ones, short array: the std
                    // partition settles the keys equal to its pivot in one pass.
                    "dominant" if arr.len() < DENSE_MIN
                        && dominant(&sample, |x, y| x == y)
                        => do { arr.sort_unstable() };
                    // `few_sampled` below 24 576 keys (above, FakeZipf's rare values
                    // look like a tail: 1.15x slower at 30k on the Ryzen and
                    // the Surface, 1.45x at 50k-100k).
                    "few" => try if arr.len() < 24_576 {
                        few_sampled(arr, &sample)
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
                // 20k-200k): the LSD (composite keys: the DLSD's sample).
                // Beyond the cache, the rollercoaster only on ordered keys (the
                // MSD pass then writes in few sequential streams; random keys go
                // 15 to 45 % faster through the LSD from 30M to 1G).
                // Trial (feature `ab`, `ab_set_char_trial`): code points have
                // at most 21 bits, two passes of 11-bit digits for the LSD.
                #[cfg(feature = "ab")]
                {
                    let trial = super::CHAR_TRIAL.load(std::sync::atomic::Ordering::Relaxed);
                    let half = match trial {
                        4 => 16_384..DLSD_MAX,
                        5 => 4096..DLSD_MAX,
                        _ => 0..0,
                    };
                    if half.contains(&n) {
                        trace!("lsd21_u16");
                        super::lsd21_half_buffer(bits);
                        return;
                    }
                    // 15..=21: the half buffer LSD with a first digit of
                    // `trial - 10` bits (5 to 11).
                    if (15..=21).contains(&trial) && (16_384..DLSD_MAX).contains(&n) {
                        trace!("lsd21_split");
                        match trial {
                            15 => super::lsd21_half::<5>(bits),
                            16 => super::lsd21_half::<6>(bits),
                            17 => super::lsd21_half::<7>(bits),
                            18 => super::lsd21_half::<8>(bits),
                            19 => super::lsd21_half::<9>(bits),
                            20 => super::lsd21_half::<10>(bits),
                            _ => super::lsd21_half::<11>(bits),
                        }
                        return;
                    }
                    // 200: the half buffer LSD, digit from n, on 16 384..262 144;
                    // 201: the same on 16 384..2^20; 213..=216: the quarter
                    // buffer (u8) with a first digit of 13 to 16 bits.
                    if trial == 200 && (16_384..DLSD_MAX).contains(&n)
                        || trial == 201 && (16_384..1 << 20).contains(&n)
                    {
                        trace!("lsd21_auto");
                        super::lsd21_auto(bits);
                        return;
                    }
                    // 202: the tuned half buffer LSD on 16 384..262 144; 203: on
                    // 16 384..2^20.
                    if trial == 202 && (16_384..DLSD_MAX).contains(&n)
                        || trial == 203 && (16_384..1 << 20).contains(&n)
                    {
                        trace!("lsd21_fast");
                        super::half_buffer_lsd(bits);
                        return;
                    }
                    if (213..=216).contains(&trial) && (16_384..DLSD_MAX).contains(&n) {
                        trace!("lsd21_quarter");
                        match trial - 200 {
                            13 => super::lsd21_quarter::<13>(bits),
                            14 => super::lsd21_quarter::<14>(bits),
                            15 => super::lsd21_quarter::<15>(bits),
                            _ => super::lsd21_quarter::<16>(bits),
                        }
                        return;
                    }
                    // 105..=116: the half buffer LSD with a first digit of
                    // `trial - 100` bits (5 to 16, the low ones), the high
                    // `21 - (trial - 100)` bits kept.
                    if (105..=116).contains(&trial) && (16_384..DLSD_MAX).contains(&n) {
                        trace!("lsd21_split");
                        match trial - 100 {
                            5 => super::lsd21_half::<5>(bits),
                            6 => super::lsd21_half::<6>(bits),
                            7 => super::lsd21_half::<7>(bits),
                            8 => super::lsd21_half::<8>(bits),
                            9 => super::lsd21_half::<9>(bits),
                            10 => super::lsd21_half::<10>(bits),
                            11 => super::lsd21_half::<11>(bits),
                            12 => super::lsd21_half::<12>(bits),
                            13 => super::lsd21_half::<13>(bits),
                            14 => super::lsd21_half::<14>(bits),
                            15 => super::lsd21_half::<15>(bits),
                            _ => super::lsd21_half::<16>(bits),
                        }
                        return;
                    }
                    if trial == 7 && (16_384..DLSD_MAX).contains(&n) {
                        trace!("lsd21_u16_10");
                        super::lsd21_half::<10>(bits);
                        return;
                    }
                    if trial == 6 && (16_384..DLSD_MAX).contains(&n) {
                        trace!("lsd21_u32");
                        super::lsd21_full_buffer(bits);
                        return;
                    }
                    let lsd_range = match trial {
                        1 => 4096..DLSD_MAX,
                        2 => 16_384..DLSD_MAX,
                        3 => 4096..1 << 20,
                        _ => 0..0,
                    };
                    if lsd_range.contains(&n) {
                        trace!("lsd21");
                        $ls::lsd(bits);
                        return;
                    }
                }
                if (4096..DLSD_MAX).contains(&n) && globally_ordered(bits) && !locally_ordered(bits)
                {
                    // x86: through the half buffer too (Ryzen cold, Wide jitter
                    // 16k-50k 0.61-0.78, 100k-200k 0.93-0.95; Surface 1.11-1.20
                    // at 100k-200k: ARM keeps the LSD).
                    if cfg!(not(target_arch = "aarch64")) && n >= HALF_MIN && trend_half_on() {
                        trace!("lsd_trend_half");
                        super::half_buffer_lsd(bits);
                        return;
                    }
                    trace!("lsd_trend");
                    $ls::lsd(bits);
                } else if half_on() && (HALF_MIN..DLSD_MAX).contains(&n) {
                    trace!("half_lsd");
                    super::half_buffer_lsd(bits);
                } else if n < DLSD_MAX {
                    trace!("dlsd");
                    $st::dlsd(bits);
                } else if n >= roller_min() && (locally_ordered(bits) || globally_ordered(bits)) {
                    trace!("roller");
                    $ro::roller(bits);
                } else if half_on() && n < HALF_MAX && !arm_trend(bits) {
                    trace!("half_lsd");
                    super::half_buffer_lsd(bits);
                } else if big_to_dlsd(bits) {
                    trace!("big_dlsd");
                } else {
                    trace!("lsd");
                    $ls::lsd(bits);
                }
            }

            /// The narrow-range count on the spread sample, before the repair,
            /// when the sample holds more than two values within fewer than n
            /// integers (feature `ab`, switch 96: skipped, the chain as before).
            #[inline(always)]
            fn range_first(arr: &mut [$t]) -> bool {
                #[cfg(feature = "ab")]
                if super::CHAR_TRIAL.load(std::sync::atomic::Ordering::Relaxed) == 96 {
                    return false;
                }
                let sample = spread(arr);
                // One or two values: `few4` (two tests per key) beats the count
                // (Yes / No).
                let first = sample[0];
                let second = sample.iter().copied().find(|&v| v != first).unwrap_or(first);
                if sample.iter().all(|&v| v == first || v == second) {
                    return false;
                }
                // A sample spanning n values or more: no full read for a count
                // that would fail or lose (Wide pipe organ 1.04-1.37 on the Ryzen
                // with it: its repair is a reversal).
                let (lo, hi) = sample.iter().fold((u32::MAX, 0), |(l, h), &v| {
                    let e = $c(v as u32);
                    (l.min(e), h.max(e))
                });
                if (hi - lo) as usize >= arr.len() {
                    return false;
                }
                // Trial 121: no count whose table leaves the L2 (Wide keys at
                // 10M: 1.1M counters).
                if super::char_trial(121) && (hi - lo) as usize * 4 > crate::v2::cache::l2_bytes() {
                    return false;
                }
                detectors::range(arr, &sample)
            }

            /// The radix path (as `decide::path`); the first matching rule wins.
            fn path(
                arr: &mut [$t],
                known: Unsorted,
                detect: &dyn Fn(&mut [$t]) -> bool,
                sort: &dyn Fn(&mut [$t]),
            ) {
                let n = arr.len();
                let p = known.ascending_prefix;
                chain! {
                    // A sorted prefix of at least half the array: the tail alone goes
                    // through the path, then one merge. A short tail: sorted (or
                    // reversed) as it is, else the engine.
                    "tail_first" if tail_first(n, p) => do { tail_then_merge(arr, p, detect, sort) };
                }
                let simd_rule = merge::simd_rule_applies::<$t>(n);
                // A narrow range counted before the near-sorted repair: text
                // nearly sorted costs more repaired than counted, or the repair
                // fails after its tries (Near sorted 2k-600k cold: Ryzen
                // 0.39-0.66, Surface 0.35-0.56; Plateaus 0.85-0.96). Wide keys
                // fail on the sample at once.
                if range_first(arr) {
                    trace!("range_first");
                    return;
                }
                let (sorted, _) = repair_nearly_sorted(arr, known);
                chain! {
                    "repaired" if sorted => do {};
                    _ => try detect(arr);
                    "no_verge" if can_skip_verge(arr) => do { sort(arr) };
                }
                verge(arr, simd_rule, sort);
            }

            /// A sorted head `arr[..p]` of at least half the array: a short
            /// tail (Front, Middle) sorted, then each of its keys inserted into
            /// the sorted head (binary search and one block move, no
            /// allocation, as blazing's repair); a longer one through the path
            /// (or the engine), then one merge.
            fn tail_then_merge(
                arr: &mut [$t],
                p: usize,
                detect: &dyn Fn(&mut [$t]) -> bool,
                sort: &dyn Fn(&mut [$t]),
            ) {
                let n = arr.len();
                let tail = &mut arr[p..];
                if tail.len() <= TAIL_INSERT_MAX {
                    if presorted(tail).is_err() {
                        tail.sort_unstable();
                    }
                    insert_tail(arr, p);
                    return;
                }
                if tail.len() >= TAIL_PATH_MIN {
                    path(tail, Unsorted::default(), detect, sort);
                } else if presorted(tail).is_err() {
                    sort(tail);
                }
                merge_runs(arr, &mut vec![0, p, n]);
            }

            /// Verge: long sorted runs kept, the unsorted chunks recorded and
            /// sorted, then the runs merged (SIMD merges up to a few levels
            /// when the merges look unpredictable).
            fn verge(arr: &mut [$t], simd_rule: bool, sort: &dyn Fn(&mut [$t])) {
                // Verge: the unsorted chunks are recorded, sorted after the merge rule.
                let base = arr.as_ptr() as usize;
                let chunks: std::cell::RefCell<Vec<(usize, usize)>> =
                    std::cell::RefCell::new(Vec::new());
                let mut separators =
                    verge_sort_preprocessing_runs(arr, 8, &|chunk: &mut [$t], _| {
                        let start = (chunk.as_ptr() as usize - base) / std::mem::size_of::<$t>();
                        chunks.borrow_mut().push((start, chunk.len()));
                    });
                let chunks = chunks.into_inner();
                // SIMD merges: merging beats the radix sort up to a few merge levels.
                let segments = separators.len().saturating_sub(1);
                let levels = (usize::BITS - segments.saturating_sub(1).leading_zeros()) as usize;
                let max_levels = if crate::v2::runs::verge::short_runs_on() { 6 } else { merge::SIMD_LEVELS };
                let simd_merge = simd_rule && levels <= max_levels;
                let unpredictable =
                    simd_merge && merges_unpredictable(arr, &separators, &chunks, levels);
                let sort_chunks = |arr: &mut [$t]| {
                    for &(start, len) in chunks.iter() {
                        sort(&mut arr[start..start + len]);
                    }
                };
                chain! {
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

/// Dev only (feature `ab`, trial of the user's idea): LSD of code points
/// (at most 21 bits) in two passes of 11 and 10 bits through a buffer of
/// `u16`: after the first pass the keys of bucket `b` all have `b` as their
/// low 11 bits, so only their high 10 bits are written (2n bytes of buffer
/// instead of 4n); the second pass reads the buffer bucket by bucket and
/// rebuilds each key as `(high << 11) | b`. Stable passes.
#[cfg(feature = "ab")]
fn lsd21_half_buffer(keys: &mut [u32]) { lsd21_half::<11>(keys) }

/// `lsd21_half_buffer` with a first digit of `LB` bits (the low `LB` bits,
/// `2^LB` buckets), the high `21 - LB` bits kept in the `u16` buffer.
#[cfg(feature = "ab")]
fn lsd21_half<const LB: u32>(keys: &mut [u32]) {
    lsd21_buf::<LB, u16>(keys, |x| x as u16, |b| b as usize)
}

/// `lsd21_half` with a buffer of `u8` (a first digit of at least 13 bits:
/// the high part fits 8 bits; a quarter of the keys' bytes).
#[cfg(feature = "ab")]
fn lsd21_quarter<const LB: u32>(keys: &mut [u32]) {
    const { assert!(21 - LB <= 8) };
    lsd21_buf::<LB, u8>(keys, |x| x as u8, |b| b as usize)
}

/// The half buffer LSD with the first digit chosen from n: about 32 keys
/// per bucket of the first pass (log2(n) - 5 bits, 9 to 13; Ryzen cold:
/// 10 bits at 16k-30k, 11 at 50k, 12 at 100k-200k).
#[cfg(feature = "ab")]
fn lsd21_auto(keys: &mut [u32]) {
    let lb = (usize::BITS - 1 - keys.len().leading_zeros()).saturating_sub(5).clamp(9, 13);
    match lb {
        9 => lsd21_half::<9>(keys),
        10 => lsd21_half::<10>(keys),
        11 => lsd21_half::<11>(keys),
        12 => lsd21_half::<12>(keys),
        _ => lsd21_half::<13>(keys),
    }
}

/// LSD of code points (at most 21 bits) in two passes through a buffer of
/// `u16` (idea of the user): after the first pass, on the low `LB` bits, the
/// bucket of a key gives those bits, so the buffer keeps only the high
/// `21 - LB` bits (2n bytes instead of 4n: half the new pages of a cold
/// sort); the second pass reads it bucket by bucket and rebuilds each key.
/// The first digit takes log2(n) - 4 bits (10 to 13: about 16 keys per
/// bucket; Ryzen cold: 10 bits best at 16k-30k, 11 at 50k, 12 at 100k-200k).
fn half_buffer_lsd(keys: &mut [u32]) {
    let lb = (usize::BITS - 1 - keys.len().leading_zeros()).saturating_sub(4).clamp(10, 13);
    match lb {
        10 => half_buffer_lsd_with::<10>(keys),
        11 => half_buffer_lsd_with::<11>(keys),
        12 => half_buffer_lsd_with::<12>(keys),
        _ => half_buffer_lsd_with::<13>(keys),
    }
}

/// `half_buffer_lsd` with a first digit of `LB` bits: counters on the stack,
/// 4 keys per round in the histograms and the first pass, the bucket ends of
/// the first pass reused by the second (one function: hot loops).
#[inline(always)]
fn half_buffer_lsd_with<const LB: u32>(keys: &mut [u32]) {
    const { assert!(LB >= 10 && LB <= 13) };
    let low = 1usize << LB;
    let n = keys.len();
    let mut lo = [0u32; 1 << 13];
    let mut hi = [0u32; 1 << 11];
    let lmask = low - 1;
    let (quads, tail) = keys.as_chunks::<4>();
    // SAFETY (whole function): a code point is below 2^21, so its low part is
    // below `low` <= 8192 and its high part below 2^(21 - LB) <= 2048; the
    // heads stay within their buckets, below n.
    unsafe {
        for q in quads {
            for &k in q {
                *lo.get_unchecked_mut(k as usize & lmask) += 1;
                *hi.get_unchecked_mut((k >> LB) as usize) += 1;
            }
        }
        for &k in tail {
            *lo.get_unchecked_mut(k as usize & lmask) += 1;
            *hi.get_unchecked_mut((k >> LB) as usize) += 1;
        }
        let mut at = 0u32;
        for c in lo[..low].iter_mut() {
            let x = *c;
            *c = at;
            at += x;
        }
        let mut at = 0u32;
        for c in hi[..1 << (21 - LB)].iter_mut() {
            let x = *c;
            *c = at;
            at += x;
        }
        let mut buf: Vec<std::mem::MaybeUninit<u16>> = Vec::with_capacity(n);
        buf.set_len(n);
        let bp = buf.as_mut_ptr();
        for q in quads {
            let (b0, b1, b2, b3) = (
                q[0] as usize & lmask,
                q[1] as usize & lmask,
                q[2] as usize & lmask,
                q[3] as usize & lmask,
            );
            let p0 = *lo.get_unchecked(b0);
            *lo.get_unchecked_mut(b0) += 1;
            let p1 = *lo.get_unchecked(b1);
            *lo.get_unchecked_mut(b1) += 1;
            let p2 = *lo.get_unchecked(b2);
            *lo.get_unchecked_mut(b2) += 1;
            let p3 = *lo.get_unchecked(b3);
            *lo.get_unchecked_mut(b3) += 1;
            (*bp.add(p0 as usize)).write((q[0] >> LB) as u16);
            (*bp.add(p1 as usize)).write((q[1] >> LB) as u16);
            (*bp.add(p2 as usize)).write((q[2] >> LB) as u16);
            (*bp.add(p3 as usize)).write((q[3] >> LB) as u16);
        }
        for &k in tail {
            let b = k as usize & lmask;
            let p = *lo.get_unchecked(b);
            *lo.get_unchecked_mut(b) += 1;
            (*bp.add(p as usize)).write((k >> LB) as u16);
        }
        // `lo[b]` now ends bucket b (and starts b + 1).
        let mut s = 0usize;
        for b in 0..low {
            let e = *lo.get_unchecked(b) as usize;
            let low_bits = b as u32;
            for i in s..e {
                let h = (*bp.add(i)).assume_init() as usize;
                let o = hi.get_unchecked_mut(h);
                *keys.get_unchecked_mut(*o as usize) = ((h as u32) << LB) | low_bits;
                *o += 1;
            }
            s = e;
        }
    }
}

/// The half buffer LSD over a buffer of `B` (`to` the high part of a key,
/// `from` back to an index).
#[cfg(feature = "ab")]
#[inline(always)]
fn lsd21_buf<const LB: u32, B: Copy>(
    keys: &mut [u32],
    to: impl Fn(u32) -> B,
    from: impl Fn(B) -> usize,
) {
    const { assert!(LB >= 5 && 21 - LB <= 16) };
    let low = 1usize << LB;
    let high = 1usize << (21 - LB);
    let n = keys.len();
    debug_assert!(keys.iter().all(|&k| k <= 0x10_FFFF));
    let mut lo = vec![0u32; low];
    let mut hi = vec![0u32; high];
    for &k in keys.iter() {
        // SAFETY: a code point is below 2^21: its low part is below `low`, its
        // high part below `high`.
        unsafe {
            *lo.get_unchecked_mut(k as usize & (low - 1)) += 1;
            *hi.get_unchecked_mut((k >> LB) as usize) += 1;
        }
    }
    // Bucket starts of the first pass (kept: the second pass reads bucket
    // by bucket), then the heads that move.
    let mut starts = vec![0u32; low + 1];
    for b in 0..low {
        starts[b + 1] = starts[b] + lo[b];
    }
    let mut heads = starts[..low].to_vec();
    let mut buf: Vec<std::mem::MaybeUninit<B>> = Vec::with_capacity(n);
    // SAFETY: every slot is written by the first pass before it is read.
    unsafe { buf.set_len(n) };
    for &k in keys.iter() {
        let b = k as usize & (low - 1);
        // SAFETY: b < low; each head stays below the end of its bucket <= n.
        unsafe {
            let h = heads.get_unchecked_mut(b);
            buf.get_unchecked_mut(*h as usize).write(to(k >> LB));
            *h += 1;
        }
    }
    let mut out = vec![0u32; high];
    let mut at = 0u32;
    for (o, &c) in out.iter_mut().zip(hi.iter()) {
        *o = at;
        at += c;
    }
    for b in 0..low {
        let (s, e) = (starts[b] as usize, starts[b + 1] as usize);
        for i in s..e {
            // SAFETY: slots below n were all written by the first pass; the
            // high part is below `high`; each output head stays below n.
            unsafe {
                let h = from(buf.get_unchecked(i).assume_init());
                let o = out.get_unchecked_mut(h);
                *keys.get_unchecked_mut(*o as usize) = ((h as u32) << LB) | b as u32;
                *o += 1;
            }
        }
    }
}

/// Dev only (feature `ab`, control of `lsd21_half_buffer`): the same two
/// passes of 11 and 10 bits, the whole keys in a buffer of `u32`.
#[cfg(feature = "ab")]
fn lsd21_full_buffer(keys: &mut [u32]) {
    const LOW: usize = 1 << 11;
    const HIGH: usize = 1 << 10;
    let n = keys.len();
    let mut lo = [0u32; LOW];
    let mut hi = [0u32; HIGH];
    for &k in keys.iter() {
        // SAFETY: a code point is below 2^21.
        unsafe {
            *lo.get_unchecked_mut(k as usize & (LOW - 1)) += 1;
            *hi.get_unchecked_mut((k >> 11) as usize) += 1;
        }
    }
    let mut heads = [0u32; LOW];
    let mut at = 0u32;
    for (h, &c) in heads.iter_mut().zip(lo.iter()) {
        *h = at;
        at += c;
    }
    let mut buf: Vec<std::mem::MaybeUninit<u32>> = Vec::with_capacity(n);
    // SAFETY: every slot is written by the first pass before it is read.
    unsafe { buf.set_len(n) };
    for &k in keys.iter() {
        // SAFETY: as in `lsd21_half_buffer`.
        unsafe {
            let h = heads.get_unchecked_mut(k as usize & (LOW - 1));
            buf.get_unchecked_mut(*h as usize).write(k);
            *h += 1;
        }
    }
    let mut out = [0u32; HIGH];
    let mut at = 0u32;
    for (o, &c) in out.iter_mut().zip(hi.iter()) {
        *o = at;
        at += c;
    }
    for i in 0..n {
        // SAFETY: as in `lsd21_half_buffer`.
        unsafe {
            let k = buf.get_unchecked(i).assume_init();
            let o = out.get_unchecked_mut((k >> 11) as usize);
            *keys.get_unchecked_mut(*o as usize) = k;
            *o += 1;
        }
    }
}

/// Dev only (feature `ab`): the trial of the engine choice (0 the chain's;
/// 1, 2, 3 the LSD on 4096..262 144, 16 384..262 144, 4096..2^20 keys; 4, 5
/// the half buffer LSD on 16 384..262 144, 4096..262 144; 6 its control with
/// a buffer of `u32` on 16 384..262 144; 7 the half buffer LSD with the low
/// 10 bits first on 16 384..262 144; 15 to 21 the half buffer LSD with a first
/// digit of 5 to 11 bits on 16 384..262 144).
#[cfg(feature = "ab")]
pub(crate) static CHAR_TRIAL: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(0);

/// Whether the char trial `v` is on (feature `ab`; never otherwise).
#[inline(always)]
fn char_trial(v: u8) -> bool {
    #[cfg(feature = "ab")]
    return CHAR_TRIAL.load(std::sync::atomic::Ordering::Relaxed) == v;
    #[cfg(not(feature = "ab"))]
    {
        let _ = v;
        false
    }
}

chain_char!(cchar, u32, id32, wu32, s32u, ru32);

/// Sorts `arr` as its code points (`u32`, same order).
pub(crate) fn sort(arr: &mut [char]) {
    // SAFETY: `char` has the size and alignment of `u32`, every `char` is a
    // valid `u32`, and the sorted slice holds the same values.
    let codes = unsafe { std::slice::from_raw_parts_mut(arr.as_mut_ptr() as *mut u32, arr.len()) };
    cchar::sort(codes);
}
