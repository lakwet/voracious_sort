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
    ($name:ident, $t:ty, $c:ident, $ls:ident, $st:ident, $ro:ident) => {
        chain32!(@chain $name, $t, $c, $ls, $st, $ro,);
    };
    // `$hook` (dev only, feature `ab`: the f32 instance on raw bits): called
    // right after the order steps found the keys unsorted; true when it
    // sorted them. Without it the code is the library's, unchanged.
    (@chain $name:ident, $t:ty, $c:ident, $ls:ident, $st:ident, $ro:ident, $($hook:path)?) => {
        pub(crate) mod $name {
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
            use crate::v2::runs::verge::verge_sort_preprocessing_runs;
            use crate::v2::special::heavy::{dominant, heavy_sorted_inline, may_be_heavy, HEAVY_MIN};
            use crate::v2::special::plateaus::plateaus;
            use crate::v2::special::{spread, DENSE_MIN};

            /// Up to this size, when the direct networks do not apply:
            /// `sort_unstable`.
            const SMALL: usize = 96;

            /// The SIMD reverse-check of a descending-ended array from this
            /// size (500 keys: 0.79-1.14, not kept).
            const SIMD_DESC_MIN: usize = 1024;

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

            /// Dev only (feature `ab`): the f32 signed-shape LSD gate at the
            /// large-array engine point from this many keys (Surface: 10k-30k
            /// Normale / Small / Unif +- 1.04-1.10 slower through the LSD;
            /// 100k-200k NaN 5 % 0.71, Unif +- 0.91).
            #[cfg(feature = "ab")]
            const CHUNK_LSD_MIN: usize = if cfg!(target_arch = "aarch64") { 65_536 } else { 0 };

            /// The reduced-buffer LSD in this size range (cold, two code
            /// placements, against the best rival, spans of 17-22 bits:
            /// Ryzen 50k 14/1/3 -> 17/0/1, Core Ultra 185H 50k Prefix 20b /
            /// Normale 16 / Timestamps / Bimodal 0.66-0.74 against the
            /// library; from 100k Timestamps loses on every x86 measured,
            /// 1.06-1.5).
            const REDUCED_KEYS: std::ops::Range<usize> = 50_000..65_536;

            /// Spans the reduced-buffer LSD takes, in bits: two balanced
            /// digits of at most 11 bits (12 + 12 lost on uniform 24-bit keys:
            /// Small3, Timestamps 1.07-1.43 on the Core Ultra from 100k).
            const REDUCED_BITS: u32 = 22;


            /// Beyond `DLSD_MAX` keys, keys whose `key - min` fits this many
            /// bits on a sample go to the DLSD (two exact digits), except on
            /// older Intel cores (Ryzen: Normale 16, EightDup, Bimodal
            /// 0.62-0.70; Haswell: Prefix 20b, Int 0..n 1.12-1.21).
            const BIG_BITS: u32 = 22;

            /// With large pages (Apple), spans up to 24 bits: two exact 12-bit
            /// digits, their 4096 write streams within reach of the TLB. M2,
            /// cold, against the rivals: Timestamps 1M 0.84-0.90 of the time,
            /// Int 0..n 5M-10M 0.54-0.60; u32 / i32 lost cells at 5M-10M
            /// 3-5 -> 2-4.
            const BIG_BITS_LARGE_PAGES: u32 = 25;

            /// The span limit of `big_to_dlsd`: `BIG_BITS_LARGE_PAGES` with
            /// large pages, else `BIG_BITS`.
            #[inline(always)]
            fn big_bits() -> u32 {
                if crate::v2::cache::large_pages() {
                    BIG_BITS_LARGE_PAGES
                } else {
                    BIG_BITS
                }
            }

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
                if 32 - (hi - lo).leading_zeros() + 1 > big_bits() {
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

            /// Every key equal to the first (ends and middle checked first).
            #[inline]
            fn all_equal_xor(b: &[u32]) -> bool {
                let (n, f) = (b.len(), b[0]);
                if b[n - 1] != f || b[n / 2] != f {
                    return false;
                }
                #[cfg(feature = "ab")]
                match crate::v2::devour::AB_EQ_MODE.load(std::sync::atomic::Ordering::Relaxed) {
                    1 => return all_equal_wide(b, f),
                    2 => return all_equal_wide32(b, f),
                    _ => {},
                }
                let (blocks, rest) = b.as_chunks::<256>();
                for block in blocks {
                    if block.iter().fold(0, |a, &v| a | (v ^ f)) != 0 {
                        return false;
                    }
                }
                rest.iter().fold(0, |a, &v| a | (v ^ f)) == 0
            }

            /// Dev only (feature `ab`): `all_equal_xor` with 16 independent
            /// accumulators (4 NEON / 2 AVX2 registers: the single
            /// accumulator's OR chain read 40 KB in 600 ns, blazing 360 ns).
            #[cfg(feature = "ab")]
            #[inline(always)]
            fn all_equal_wide(b: &[u32], f: u32) -> bool {
                let (blocks, rest) = b.as_chunks::<256>();
                for block in blocks {
                    let mut acc = [0u32; 16];
                    for c in block.as_chunks::<16>().0 {
                        for j in 0..16 {
                            acc[j] |= c[j] ^ f;
                        }
                    }
                    if acc.iter().fold(0, |a, &v| a | v) != 0 {
                        return false;
                    }
                }
                rest.iter().fold(0, |a, &v| a | (v ^ f)) == 0
            }

            /// Dev only (feature `ab`): `all_equal_wide` with 32 accumulators
            /// on blocks of 512 keys.
            #[cfg(feature = "ab")]
            #[inline(always)]
            fn all_equal_wide32(b: &[u32], f: u32) -> bool {
                let (blocks, rest) = b.as_chunks::<512>();
                for block in blocks {
                    let mut acc = [0u32; 32];
                    for c in block.as_chunks::<32>().0 {
                        for j in 0..32 {
                            acc[j] |= c[j] ^ f;
                        }
                    }
                    if acc.iter().fold(0, |a, &v| a | v) != 0 {
                        return false;
                    }
                }
                all_equal_wide(rest, f)
            }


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
                #[cfg(feature = "ab")]
                let t1 = std::time::Instant::now();
                let Some(known) = order_steps(arr) else {
                    #[cfg(feature = "ab")]
                    crate::v2::devour::ab_prof(0, t1);
                    return;
                };
                #[cfg(feature = "ab")]
                crate::v2::devour::ab_prof(0, t1);
                $(
                    if $hook(arr) {
                        #[cfg(feature = "ab")]
                        crate::v2::devour::ab_prof(1, t1);
                        return;
                    }
                    #[cfg(feature = "ab")]
                    crate::v2::devour::ab_prof(1, t1);
                )?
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
                    if let Some(known) = light_known(arr, known) {
                        light(arr, known);
                        return;
                    }
                }
                let buffer = std::cell::RefCell::new(Vec::new());
                let sort_chunk =
                    |chunk: &mut [$t]| sort_chunk(bits_of(chunk), &mut buffer.borrow_mut());
                path(arr, known, &detect, &sort_chunk);
                #[cfg(feature = "ab")]
                crate::v2::devour::ab_prof(2, t1);
            }

            /// Dev only (feature `ab`): one test of the chain alone on `arr`
            /// (the cost inventory of the detectors: each timed on inputs
            /// where it does not fire); a test that fires may sort `arr`.
            #[cfg(feature = "ab")]
            pub(crate) fn ab_step(step: &str, arr: &mut [$t]) {
                use std::hint::black_box;
                match step {
                    "eqxor" => {
                        black_box(all_equal_xor(bits_of(arr)));
                    },
                    "presorted" => {
                        black_box(presorted(arr).is_ok());
                    },
                    "order" => {
                        black_box(order_steps(arr).is_some());
                    },
                    "scan" => {
                        black_box(short_scan(bits_of(arr)));
                    },
                    "probe8" => {
                        black_box(probe8(arr));
                    },
                    "pairs" => {
                        black_box(probe_pairs(arr).ascending);
                    },
                    "spread" => {
                        black_box(spread(arr));
                    },
                    "few4" => {
                        let sample = spread(arr);
                        black_box(few4(arr, &sample));
                    },
                    "range" => {
                        let sample = spread(arr);
                        black_box(detectors::range(arr, &sample));
                    },
                    "few" => {
                        let sample = spread(arr);
                        black_box(distinct16(&sample) <= 6 && few_sampled(arr, &sample));
                    },
                    // `few_sampled` as the light chain calls it from 512 keys
                    // (no distinct16 gate).
                    "fewalways" => {
                        let sample = spread(arr);
                        black_box(few_sampled(arr, &sample));
                    },
                    "dominant16" => {
                        let sample = spread(arr);
                        black_box(dominant16(&sample[..16]));
                    },
                    // The spread sample's statistics, printed (choosing the
                    // network / DLSD switch from data): distinct values, distinct
                    // high halves, distinct top bytes, span bits, sorted-sample
                    // gaps above the mean span.
                    "sstat" => {
                        let s = spread(arr);
                        // SAFETY: the 32-bit key types are plain 32-bit integers.
                        let raw = unsafe {
                            std::slice::from_raw_parts(s.as_ptr().cast::<u32>(), s.len())
                        };
                        let mut e: Vec<u32> = raw.iter().map(|&b| $c(b)).collect();
                        e.sort_unstable();
                        let distinct = |f: &dyn Fn(u32) -> u32| {
                            let mut v: Vec<u32> = e.iter().map(|&x| f(x)).collect();
                            v.dedup();
                            v.len()
                        };
                        let span = e[e.len() - 1] - e[0];
                        let mean = span / (e.len() as u32 - 1).max(1);
                        let big_gaps = e.windows(2).filter(|w| w[1] - w[0] > 4 * mean.max(1)).count();
                        eprintln!(
                            "SSTAT {} distinct {} hi16 {} top8 {} spanbits {} biggaps {}",
                            arr.len(),
                            distinct(&|x| x),
                            distinct(&|x| x >> 16),
                            distinct(&|x| x >> 24),
                            32 - span.leading_zeros(),
                            big_gaps
                        );
                        black_box(&e);
                    },
                    // The two small-array engines alone (they sort): the
                    // direct SIMD networks, and `short32` (its switches as
                    // set: AB_SKIP_SCAN, AB_BOUNDS_FIX).
                    "direct" => direct(arr),
                    "short32" => short32(arr),
                    // Proposed step 0: equal, ascending and descending in one
                    // read by blocks of 16, stopped once all three are settled.
                    "order0" => {
                        black_box(order_once(bits_of(arr)));
                    },
                    // Proposed step 1: one 64-key sample read once for every
                    // later test.
                    "sample1" => {
                        black_box(sample_once(arr));
                    },
                    "lightall" => {
                        // The light chain's tests without the sort at the end.
                        let sample = spread(arr);
                        black_box(probe_pairs(arr).ascending);
                        black_box(few4(arr, &sample));
                        black_box(detectors::range(arr, &sample));
                        black_box(dominant16(&sample[..16]));
                        black_box(few_sampled(arr, &sample));
                    },
                    _ => {},
                }
            }

            /// Dev only (feature `ab`, proposal): (all equal, ascending
            /// prefix, descending prefix) in one read by blocks of 16 (encoded
            /// order), stopped as soon as none of the three can grow.
            #[cfg(feature = "ab")]
            fn order_once(b: &[u32]) -> (bool, usize, usize) {
                let n = b.len();
                let first = b[0];
                let (mut eq, mut asc, mut desc) = (true, 1usize, 1usize);
                let (mut asc_on, mut desc_on) = (true, true);
                let mut i = 1;
                while i + 16 <= n && (eq || asc_on || desc_on) {
                    let blk = &b[i - 1..i + 16];
                    let mut e = 0u32;
                    let (mut up, mut down) = (true, true);
                    for p in 0..16 {
                        let (x, y) = ($c(blk[p]), $c(blk[p + 1]));
                        e |= blk[p + 1] ^ first;
                        up &= x <= y;
                        down &= x >= y;
                    }
                    eq &= e == 0;
                    if asc_on {
                        if up { asc += 16 } else { asc_on = false }
                    }
                    if desc_on {
                        if down { desc += 16 } else { desc_on = false }
                    }
                    i += 16;
                }
                (eq && i >= n, asc, desc)
            }

            /// Dev only (feature `ab`, proposal): one 64-key spread sample and,
            /// in the same read, its min / max (a lower bound of the span), the
            /// OR / AND of the keys (constant bits), ascending / descending
            /// neighbour pairs and the distinct values among the first 16.
            #[cfg(feature = "ab")]
            fn sample_once(arr: &[$t]) -> (u32, u32, u32, u32, usize, usize, usize) {
                const S: usize = crate::v2::special::SAMPLE;
                let s = spread(arr);
                // SAFETY: the 32-bit key types are plain 32-bit integers.
                let raw = unsafe { std::slice::from_raw_parts(s.as_ptr().cast::<u32>(), S) };
                let b: [u32; S] = std::array::from_fn(|i| $c(raw[i]));
                let (mut lo, mut hi, mut or, mut and) = (u32::MAX, 0u32, 0u32, u32::MAX);
                let (mut up, mut down) = (0usize, 0usize);
                for i in 0..S {
                    lo = lo.min(b[i]);
                    hi = hi.max(b[i]);
                    or |= b[i];
                    and &= b[i];
                    if i > 0 {
                        up += usize::from(b[i - 1] < b[i]);
                        down += usize::from(b[i - 1] > b[i]);
                    }
                }
                let mut distinct = 0;
                for i in 0..16 {
                    distinct += usize::from(!b[..i].contains(&b[i]));
                }
                (lo, hi, or, and, up, down, distinct)
            }

            /// Dev only (feature `ab`): `sort` with `hook` called once, right
            /// after the order steps found the keys unsorted (the float
            /// inspection of f32 on its raw bits: the order tested once, by
            /// the chain); `hook` returns true when it sorted the keys itself,
            /// false with the keys unchanged.
            #[cfg(feature = "ab")]
            pub(crate) fn sort_hooked(arr: &mut [$t], hook: &dyn Fn(&mut [$t]) -> bool) {
                if arr.len() <= NETWORK_MAX {
                    trace!("network");
                    network_sort(bits_of(arr), $c, $c);
                } else {
                    sort_large_hooked(arr, hook);
                }
            }

            /// Dev only (feature `ab`): `sort_large` with the hook of
            /// `sort_hooked` after the order steps (a copy: the library's
            /// `sort_large` is unchanged).
            #[cfg(feature = "ab")]
            #[inline(never)]
            fn sort_large_hooked(arr: &mut [$t], hook: &dyn Fn(&mut [$t]) -> bool) {
                let n = arr.len();
                chain! {
                    "merge_small" if n <= MERGE_MAX => do { merge_sort(bits_of(arr), $c, $c) };
                }
                let Some(known) = order_steps(arr) else {
                    return;
                };
                if hook(arr) {
                    return;
                }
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
                // ARM: a constant array found by the OR of the XORs with the
                // first key (blocks of 256, an exit between blocks) before the
                // comparisons of `presorted` (Surface: Equal 500 0.79-0.81;
                // Ryzen: Equal 2k-20k 1.14-1.21, so not on x86).
                if cfg!(target_arch = "aarch64") && all_equal_xor(bits_of(arr)) {
                    trace!("equal_xor");
                    return None;
                }
                // An array ending lower than it starts scanned descending
                // first, reversed when sorted so (as turbosort), before the
                // spread probes of `presorted` (Surface: Desc 5k-100k 1.07-1.23
                // to a tie). Below 262 144 keys only (Surface 1M: 1.20 against
                // 0.94; the probes first avoid a long failed scan there).
                // With SIMD (ARM, x86 AVX2) the check fused with the reversal,
                // in one pass: from `SIMD_DESC_MIN` keys below 262 144 (cold
                // Desc 1k-100k: Ryzen 0.53-0.77, Haswell 0.52-0.80, Surface
                // 0.74-0.94), and in `presorted`'s probes branch from 262 144
                // (0.43-0.73).
                let simd = crate::v2::inspect::presorted::simd_desc();
                if n < 262_144 && arr[0] > arr[n - 1] {
                    if simd && n >= SIMD_DESC_MIN {
                        if crate::v2::inspect::presorted::reversed_if_desc(arr) {
                            trace!("desc_scan");
                            return None;
                        }
                    } else if crate::v2::runs::verge::explore_forward_desc(arr, 0) == n {
                        arr.reverse();
                        trace!("desc_scan");
                        return None;
                    }
                }
                let checked = if simd && n >= 262_144 {
                    crate::v2::inspect::presorted::presorted_by::<32, 3, $t>(arr)
                } else {
                    presorted(arr)
                };
                let known = match checked {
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
                // One dominant value (Sparse): the std partition (as `detect`).
                if dominant16(&sample[..16]) {
                    trace!("light_dominant");
                    #[cfg(feature = "ab")]
                    if crate::v2::devour::AB_DOM_ASIDE.load(std::sync::atomic::Ordering::Relaxed) {
                        dominant_aside(arr, vote16(&sample[..16]));
                        return;
                    }
                    arr.sort_unstable();
                    return;
                }
                // Below 512 keys `few` only when the first 16 sample keys hold
                // at most 6 values (Heavy 4 shows about 10: few sorts its ~120
                // values at 300 keys, 1.5x slower than the DLSD).
                if few_gate(n, distinct16(&sample)) && few_sampled(arr, &sample) {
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
                #[cfg(feature = "ab")]
                if engine_lsd(bits_of(arr)) {
                    return;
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

            /// Whether the light chain tries `few`: below 512 keys when the
            /// first 16 sample keys hold at most 6 values, from 512 always (in
            /// the dev builds with `AB_FEW_GATE`: at most 14 values).
            #[inline(always)]
            fn few_gate(n: usize, distinct: usize) -> bool {
                #[cfg(feature = "ab")]
                if n >= 512
                    && crate::v2::devour::AB_FEW_GATE.load(std::sync::atomic::Ordering::Relaxed)
                {
                    return distinct <= 14;
                }
                distinct <= 6 || n >= 512
            }

            /// Dev only (feature `ab`): the majority vote of 16 sample keys.
            #[cfg(feature = "ab")]
            #[inline(always)]
            fn vote16(s16: &[$t]) -> $t {
                let (mut v, mut votes) = (s16[0], 0usize);
                for &x in s16 {
                    if votes == 0 {
                        v = x;
                    }
                    votes = if x == v { votes + 1 } else { votes - 1 };
                }
                v
            }

            /// Dev only (feature `ab`): `v` set aside (one branchless pass:
            /// the other keys compacted to the front), the others sorted by
            /// the chain, then `v`'s block put back between the smaller and
            /// the larger ones.
            #[cfg(feature = "ab")]
            fn dominant_aside(arr: &mut [$t], v: $t) {
                let n = arr.len();
                let mut r = 0;
                for j in 0..n {
                    let x = arr[j];
                    arr[r] = x;
                    r += usize::from(x != v);
                }
                sort(&mut arr[..r]);
                let lt = arr[..r].partition_point(|&x| x < v);
                let c = n - r;
                arr.copy_within(lt..r, lt + c);
                arr[lt..lt + c].fill(v);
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
                #[cfg(feature = "ab")]
                if crate::v2::devour::AB_FEW4_FAST.load(std::sync::atomic::Ordering::Relaxed) {
                    return few4_k32::<KN>(arr, reps);
                }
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

            /// Dev only (feature `ab`): `few4_k` with 32-bit counters on the
            /// keys' bits, 4 lanes per value (the 64-bit counters halve the
            /// vector lanes; one counter per value chains its adds).
            #[cfg(feature = "ab")]
            #[inline(never)]
            fn few4_k32<const KN: usize>(arr: &mut [$t], reps: &[$t; 4]) -> bool {
                let r: [u32; KN] = std::array::from_fn(|j| bits_of_one(reps[j]));
                let tot = {
                    let bits: &[u32] = bits_of(arr);
                    let mut c = [[0u32; 8]; KN];
                    let (blocks, rest) = bits.as_chunks::<8>();
                    for b in blocks {
                        for j in 0..KN {
                            for l in 0..8 {
                                c[j][l] += (b[l] == r[j]) as u32;
                            }
                        }
                    }
                    let mut tot = [0usize; KN];
                    for j in 0..KN {
                        tot[j] = c[j].iter().map(|&x| x as usize).sum::<usize>()
                            + rest.iter().filter(|&&x| x == r[j]).count();
                    }
                    tot
                };
                if tot.iter().sum::<usize>() != arr.len() {
                    return false;
                }
                let mut at = 0;
                for j in 0..KN {
                    arr[at..at + tot[j]].fill(reps[j]);
                    at += tot[j];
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
                #[cfg(feature = "ab")]
                if crate::v2::devour::AB_NET_NARROW.load(std::sync::atomic::Ordering::Relaxed)
                    && n <= simd::SIMD_MAX
                    && simd::available()
                    && net_narrow(bits_of(arr))
                {
                    trace!("short32_net");
                    direct(arr);
                    return;
                }
                #[cfg(feature = "ab")]
                if cfg!(target_arch = "aarch64")
                    && crate::v2::devour::AB_SKIP_SCAN.load(std::sync::atomic::Ordering::Relaxed)
                    && probes_wide(bits_of(arr))
                {
                    if probe8(arr) {
                        return;
                    }
                    trace!("short32_dlsd");
                    small_dlsd(bits_of(arr));
                    return;
                }
                let (up, down, desc, e0, any_below) = short_scan(bits_of(arr));
                if desc == 0 {
                    trace!("short32_sorted");
                    return;
                }
                if desc == n - 1 {
                    trace!("short32_reversed");
                    arr.reverse();
                    return;
                }
                let bounds = short_bounds(up, down, e0, any_below);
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
                small_dlsd(bits_of(arr));
            }

            /// The DLSD of the small arrays, or in the dev builds with
            /// `AB_SHORT_LSD` the plain byte LSD on the stack.
            #[inline(always)]
            fn small_dlsd(bits: &mut [u32]) {
                #[cfg(feature = "ab")]
                if engine_lsd(bits) {
                    return;
                }
                #[cfg(feature = "ab")]
                if crate::v2::devour::AB_SHORT_LSD.load(std::sync::atomic::Ordering::Relaxed) {
                    use std::sync::atomic::Ordering::Relaxed;
                    crate::v2::engines::lsd::FORCE_BYTES.store(true, Relaxed);
                    $ls::lsd_stack(bits);
                    crate::v2::engines::lsd::FORCE_BYTES.store(false, Relaxed);
                    return;
                }
                $st::dlsd(bits);
            }

            /// Dev only (feature `ab`): with `AB_ENGINE_LSD` (set by the f32
            /// variants only), keys the gate `crate::ab_f32_lsd_gate` picks
            /// sorted by the byte LSD instead of the DLSD (stack up to 1024
            /// keys); true when sorted.
            #[cfg(feature = "ab")]
            #[inline(never)]
            fn engine_lsd(bits: &mut [u32]) -> bool {
                use std::sync::atomic::Ordering::Relaxed;
                if !crate::v2::devour::AB_ENGINE_LSD.load(Relaxed) || !crate::ab_f32_lsd_gate(bits) {
                    return false;
                }
                trace!("engine_lsd");
                crate::v2::engines::lsd::FORCE_BYTES.store(true, Relaxed);
                if bits.len() <= 1024 {
                    $ls::lsd_stack(bits);
                } else {
                    $ls::lsd(bits);
                }
                crate::v2::engines::lsd::FORCE_BYTES.store(false, Relaxed);
                true
            }

            /// Dev only (feature `ab`): rule A in its form `AB_NET_MODE` (see
            /// there) on 8 spread probes.
            #[cfg(feature = "ab")]
            #[inline(always)]
            fn net_narrow(bits: &[u32]) -> bool {
                let mode = crate::v2::devour::AB_NET_MODE.load(std::sync::atomic::Ordering::Relaxed);
                let n = bits.len();
                let step = n / 8;
                let p: [u32; 8] = std::array::from_fn(|i| $c(bits[i * step]));
                let span = probes_span(bits) as usize;
                let limit = if mode >= 2 { 2 * n } else { 1024 };
                if span >= limit || (mode == 3 && span < 256) {
                    return false;
                }
                if mode >= 1 {
                    // A value on 4 probes or more (a dominant value: Sparse).
                    let most = (0..8).map(|i| p.iter().filter(|&&x| x == p[i]).count()).max();
                    if most.unwrap_or(0) >= 4 {
                        return false;
                    }
                }
                true
            }

            /// Dev only (feature `ab`): span of 8 spread keys (encoded).
            #[cfg(feature = "ab")]
            #[inline(always)]
            fn probes_span(bits: &[u32]) -> u32 {
                let step = bits.len() / 8;
                let (mut lo, mut hi) = ($c(bits[0]), $c(bits[0]));
                for i in 1..8 {
                    let e = $c(bits[i * step]);
                    lo = lo.min(e);
                    hi = hi.max(e);
                }
                hi - lo
            }

            /// Dev only (feature `ab`): 8 spread keys (encoded) spanning at
            /// least n values: the whole array does too (the sample's span is
            /// a lower bound), so no count path of `short32` can apply.
            #[cfg(feature = "ab")]
            #[inline(always)]
            fn probes_wide(bits: &[u32]) -> bool {
                let n = bits.len();
                let step = n / 8;
                let (mut lo, mut hi) = ($c(bits[0]), $c(bits[0]));
                for i in 1..8 {
                    let e = $c(bits[i * step]);
                    lo = lo.min(e);
                    hi = hi.max(e);
                }
                (hi - lo) as usize >= n
            }

            /// The one pass of `short32` on raw bits: the ORs of the distances
            /// to the first key above and below it, the descents, the first
            /// key (encoded), whether a key lies below it.
            #[inline(always)]
            fn short_scan(bits: &[u32]) -> (u32, u32, usize, u32, bool) {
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
                    #[cfg(feature = "ab")]
                    let low = if crate::v2::devour::AB_BOUNDS_FIX
                        .load(std::sync::atomic::Ordering::Relaxed)
                    {
                        Some(e0.saturating_sub(below))
                    } else {
                        e0.checked_sub(below)
                    };
                    #[cfg(not(feature = "ab"))]
                    let low = e0.checked_sub(below);
                    match (low, e0.checked_add((1u32 << tp) - 1)) {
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
                // Dev only (feature `ab`, `AB_COUNT4`): blocks of 4 keys (one
                // 16-byte store), at least one per value (no test on the
                // count), while 4 keys fit before the end (Small1 / Pipe
                // Organ at 500: ~2 keys per value, 64-byte blocks wrote 8x).
                #[cfg(feature = "ab")]
                // At most 2 keys per value on average (Small1, Pipe Organ;
                // Int 0..100 at 500, 5 per value: 1.08-1.13).
                if crate::v2::devour::AB_COUNT4.load(std::sync::atomic::Ordering::Relaxed)
                    && n <= 2 * width
                {
                    let mut d = 0;
                    while d < width {
                        let c = (a[d] + b[d]) as usize;
                        let v = $c(lo + d as u32);
                        let end = at + c;
                        if end + 16 > n || at + 8 > n {
                            break;
                        }
                        // 8 keys always (two 16-byte stores, no test: a loop
                        // of 1 or 2 rounds mispredicted per value, Int 0..100
                        // at 500 1.75x), blocks of 16 past 8 keys (a test
                        // predictable per shape).
                        bits[at..at + 8].copy_from_slice(&[v; 8]);
                        if c > 8 {
                            let block = [v; 16];
                            let mut p = at + 8;
                            while p < end {
                                bits[p..p + 16].copy_from_slice(&block);
                                p += 16;
                            }
                        }
                        at = end;
                        d += 1;
                    }
                    while d < width {
                        let c = (a[d] + b[d]) as usize;
                        bits[at..at + c].fill($c(lo + d as u32));
                        at += c;
                        d += 1;
                    }
                    return;
                }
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
                    #[cfg(feature = "ab")]
                    if crate::v2::devour::AB_DOM_ASIDE.load(std::sync::atomic::Ordering::Relaxed) {
                        let j = (0..k).max_by_key(|&j| cnt[j]).unwrap();
                        dominant_aside(arr, vals[j]);
                        return true;
                    }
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
                #[cfg(feature = "ab")]
                if crate::v2::devour::AB_FEW4E.load(std::sync::atomic::Ordering::Relaxed) {
                    return few4_early_lanes(arr, &reps, k);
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

            /// Dev only (feature `ab`): `few4_early`'s count vectorised over
            /// the keys (8 lanes per value, one chunk of 64 checked at a
            /// time): over the 4 values, one vector accumulator chained its
            /// adds key after key.
            #[cfg(feature = "ab")]
            #[inline(never)]
            fn few4_early_lanes(arr: &mut [$t], reps: &[$t; 4], k: usize) -> bool {
                let r: [u32; 4] = std::array::from_fn(|j| bits_of_one(reps[j]));
                let mut c = [0usize; 4];
                {
                    let bits: &[u32] = bits_of(arr);
                    for chunk in bits.chunks(64) {
                        let mut cc = [[0u32; 8]; 4];
                        let (blocks, rest) = chunk.as_chunks::<8>();
                        for b in blocks {
                            for j in 0..4 {
                                for l in 0..8 {
                                    cc[j][l] += (b[l] == r[j]) as u32;
                                }
                            }
                        }
                        let mut t = [0u32; 4];
                        for j in 0..4 {
                            t[j] = cc[j].iter().sum::<u32>()
                                + rest.iter().filter(|&&x| x == r[j]).count() as u32;
                        }
                        let hit: u32 = t[..k].iter().sum();
                        if hit as usize != chunk.len() {
                            return false;
                        }
                        for j in 0..k {
                            c[j] += t[j] as usize;
                        }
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
                    radix_one_pass(bits, lo, base, p);
                } else {
                    radix_two_passes(bits, lo, base, p);
                }
            }

            /// `short_radix` in one pass: the top `p` (at most 8) bits of
            /// `key - lo` counted, the keys moved; the insertion finish
            /// unless the digit covers the whole key.
            #[inline(always)]
            fn radix_one_pass(bits: &mut [u32], lo: u32, base: u32, p: u32) {
                let n = bits.len();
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
            }

            /// `short_radix` in two LSD passes on the top `p` (9 to 12) bits of
            /// `key - lo`, both histograms in one read; the insertion finish
            /// unless the digits cover the whole key.
            #[inline(always)]
            fn radix_two_passes(bits: &mut [u32], lo: u32, base: u32, p: u32) {
                let n = bits.len();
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
                    // Inlined here (char's extraction): cold Heavy 4 10k-10M
                    // Ryzen 0.90-0.97, Haswell 0.91-1.0, Surface neutral.
                    "heavy" => try heavy_sorted_inline(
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
                if REDUCED_KEYS.contains(&n) && reduced_lsd(bits) {
                    trace!("reduced_lsd");
                    return;
                }
                #[cfg(feature = "ab")]
                if reduced_trial(bits) {
                    trace!("reduced_lsd");
                    return;
                }
                #[cfg(feature = "ab")]
                if crate::v2::devour::AB_CHUNK_LSD.load(std::sync::atomic::Ordering::Relaxed)
                    && (n >= CHUNK_LSD_MIN
                        || (crate::v2::devour::AB_CHUNK_NAN.load(std::sync::atomic::Ordering::Relaxed)
                            && crate::ab_f32_sample_has_nan(bits)))
                    && engine_lsd(bits)
                {
                    return;
                }
                #[cfg(feature = "ab")]
                {
                    let m = crate::v2::devour::AB_F32_ROLLER_MIN
                        .load(std::sync::atomic::Ordering::Relaxed);
                    if m != 0 && n >= m {
                        trace!("roller_f32");
                        $ro::roller(bits);
                        return;
                    }
                }
                // Below `DLSD_MAX` keys the DLSD, except: a global trend under
                // local noise (timestamps with jitter: spread keys in order,
                // neighbours not), the DLSD 1.3-1.9x slower there (Surface
                // 20k-200k): the LSD (composite keys: the DLSD's sample).
                // Beyond the cache, the rollercoaster only on ordered keys (the
                // MSD pass then writes in few sequential streams; random keys go
                // 15 to 45 % faster through the LSD from 30M to 1G).
                if (4096..DLSD_MAX).contains(&n) && globally_ordered(bits) && !locally_ordered(bits)
                {
                    trace!("lsd_trend");
                    $ls::lsd(bits);
                } else if n < DLSD_MAX {
                    trace!("dlsd");
                    if n <= 2048 {
                        small_dlsd(bits);
                    } else {
                        $st::dlsd(bits);
                    }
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

            /// The reduced-buffer LSD (`engines::lsd::reduced`) when the encoded
            /// keys span 17 to `REDUCED_BITS` bits and are not dense (a span of
            /// at least 2n: Int 0..n and EightDup stay with the DLSD, 1.4-3.7x
            /// faster there); not on older Intel cores (L2 of 256 KiB:
            /// Haswell Timestamps 50k 1.06-1.18); not for 64-bit keys narrowed
            /// to 32 bits (`narrow64::narrowed`). 16 spread keys decline
            /// first: their span is at most the true span, so a decline only
            /// gives up a gain; the full read is lost only when outliers
            /// widen the span past the limit.
            fn reduced_lsd(bits: &mut [u32]) -> bool {
                let n = bits.len();
                if crate::v2::cache::old_intel() || crate::v2::devour::narrow64::narrowed() {
                    return false;
                }
                let step = n / 16;
                let (mut lo, mut hi) = (u32::MAX, 0u32);
                for i in 0..16 {
                    let k = $c(bits[i * step]);
                    lo = lo.min(k);
                    hi = hi.max(k);
                }
                let fits = |s: u32| s >> REDUCED_BITS == 0 && s as usize >= 2 * n;
                if !fits(hi - lo) {
                    return false;
                }
                let (min, max) =
                    bits.iter().fold((u32::MAX, 0u32), |(l, h), &k| (l.min($c(k)), h.max($c(k))));
                if !fits(max - min) {
                    return false;
                }
                bits.iter_mut().for_each(|k| *k = $c(*k));
                crate::v2::engines::lsd::reduced::sort_span(bits, min, max - min);
                bits.iter_mut().for_each(|k| *k = $c(*k));
                true
            }

            /// Dev only (feature `ab`, `ab_set_rb32`): the reduced-buffer LSD
            /// at the engine step, after every detector, when the span of the
            /// encoded keys fits: bit 1 a span within 2^16 but not below n
            /// (8 + 8 bits, u8 buffer) from 10 000 keys, bit 2 the same from
            /// 50 000; bit 4 a span within 2^24 (12 + 12 bits, u16 buffer)
            /// from 50 000 keys, bit 8 the same from 500 000. Gated by 16
            /// spread keys (their span over 2^24: no full read); a full read
            /// that finds the span too wide is lost (`Int late out` measures
            /// it). Bit 16: balanced digits; bit 32: no dense keys (span < 2n).
            #[cfg(feature = "ab")]
            fn reduced_trial(bits: &mut [u32]) -> bool {
                let m = super::AB_RB32.load(std::sync::atomic::Ordering::Relaxed);
                let n = bits.len();
                let small_min = if m & 1 != 0 { 10_000 } else if m & 2 != 0 { 50_000 } else { usize::MAX };
                let wide_min = if m & 4 != 0 { 50_000 } else if m & 8 != 0 { 500_000 } else { usize::MAX };
                if n < small_min.min(wide_min) {
                    return false;
                }
                let step = n / 16;
                let (mut lo, mut hi) = (u32::MAX, 0u32);
                for i in 0..16 {
                    let k = $c(bits[i * step]);
                    lo = lo.min(k);
                    hi = hi.max(k);
                }
                // Bit 256: wide spans up to 22 bits only (11 + 11 at most: 12 + 12
                // lost on uniform 24-bit keys, Small3 / Timestamps, gros intel
                // 1.07-1.43 from 100k, Ryzen 1.19 at 5M).
                let wide_bits = if m & 256 != 0 { 22 } else { 24 };
                if (hi - lo) >> wide_bits != 0 {
                    return false;
                }
                // Bit 64: decline on the spread keys before the full read,
                // which was lost on dense keys (Int 0..n, EightDup: Ryzen
                // 1.03-1.05). Their span is at most the true span: a span
                // below 2n there only gives up a gain, never wastes work.
                if m & 64 != 0 {
                    let s = (hi - lo) as usize;
                    let need = if s >> 16 == 0 { small_min } else { wide_min };
                    if (m & 32 != 0 && s < 2 * n) || n < need {
                        return false;
                    }
                }
                let (min, max) =
                    bits.iter().fold((u32::MAX, 0u32), |(l, h), &k| (l.min($c(k)), h.max($c(k))));
                let span = max - min;
                let small = span >> 16 == 0;
                let fits = if small {
                    n >= small_min && span as usize >= n
                } else {
                    span >> wide_bits == 0 && n >= wide_min
                };
                // Bit 32: dense keys (a span below 2n: Int 0..n, EightDup) stay
                // with the DLSD, 1.4-3.7x faster there (Surface).
                if !fits || (m & 32 != 0 && (span as usize) < 2 * n) {
                    return false;
                }
                bits.iter_mut().for_each(|k| *k = $c(*k));
                // Bit 128: spans of 17-24 bits by one MSD pass then buckets in
                // cache; bit 16: digits balanced on the span's bits.
                if m & 128 != 0 {
                    crate::v2::engines::lsd::reduced_ab::sort_known_msd(bits, min, span);
                } else if m & 16 != 0 {
                    crate::v2::engines::lsd::reduced_ab::sort_known_balanced(bits, min, span);
                } else {
                    crate::v2::engines::lsd::reduced_ab::sort_known(bits, min, span);
                }
                bits.iter_mut().for_each(|k| *k = $c(*k));
                true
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
                    "tail_first" if tail_first(n, p) => do { tail_then_merge(arr, p, detect, sort) };
                }
                #[cfg(feature = "ab")]
                let t6 = std::time::Instant::now();
                let simd_rule = merge::simd_rule_applies::<$t>(n);
                let random_runs = !simd_rule && starts_with_random_runs(arr, p);
                #[cfg(feature = "ab")]
                crate::v2::devour::ab_prof(6, t6);
                let (sorted, equal_pairs) = if random_runs {
                    (false, known.probes.map_or(0, |p| p.equal()))
                } else {
                    repair_nearly_sorted(arr, known)
                };
                #[cfg(feature = "ab")]
                crate::v2::devour::ab_prof(7, t6);
                if random_runs {
                    trace!("random_runs");
                }
                chain! {
                    "repaired" if sorted => do {};
                    _ => try detect(arr, equal_pairs);
                    "no_verge" if random_runs || can_skip_verge(arr) => do { sort(arr) };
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
                detect: &dyn Fn(&mut [$t], usize) -> bool,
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
            /// sorted, then the runs merged (SIMD merges up to a few levels),
            /// or the whole array sorted when the merges look unpredictable.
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

/// Dev only (feature `ab`): the reduced-buffer trial mode (`ab_set_rb32`).
#[cfg(feature = "ab")]
pub(crate) static AB_RB32: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

chain32!(cu32, u32, id32, wu32, s32u, ru32);
chain32!(ci32, i32, flip32, wi32, s32i, ri32);
// Dev only (feature `ab`): the i32 chain for f32 raw bits, with the float
// inspection compiled in after the order steps (`ab_f32_hook`).
#[cfg(feature = "ab")]
chain32!(@chain cf32, i32, flip32, wi32, s32i, ri32, crate::ab_f32_hook);
