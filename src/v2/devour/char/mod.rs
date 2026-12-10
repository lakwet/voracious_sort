//! char: a copy of the u32 chain (`chain32.rs`, macro renamed `chain_char`,
//! one instance on the code points), so that `char` can be tuned on its own
//! (code points of at most 21 bits, text: few values in narrow ranges).
//! Same steps as `chain32` (see there).

macro_rules! chain_char {
    ($name:ident, $t:ty, $c:ident, $ls:ident, $st:ident, $ro:ident) => {
        // Lints that macro code hid and the included parts now show: casts that are
        // needed in the other instance of the macro (u32 / i32, u64 / i64), and index
        // loops kept as written in hot paths.
        #[allow(clippy::unnecessary_cast, clippy::needless_range_loop)]
        pub(crate) mod $name {
            use crate::v2::cache::{budget, Budget};
            use crate::v2::decide::path::{can_skip_verge, merges_unpredictable};
            use crate::v2::decide::shape::{globally_ordered, locally_ordered};
            use crate::v2::devour::keys::*;
            use crate::v2::devour::simd32 as simd;
            use crate::v2::devour::DevourSort;
            use crate::v2::engines::counting::exact_count;
            use crate::v2::engines::small::{merge_sort, network_sort, MERGE_MAX, NETWORK_MAX};
            use crate::v2::inspect::presorted::{
                presorted, probe_pairs, repair_nearly_sorted, Unsorted,
            };
            use crate::v2::runs::merge::{self, merge_runs};
            use crate::v2::runs::verge::verge_sort_preprocessing_runs;
            use crate::v2::special::heavy::{
                dominant, heavy_from_spread, heavy_sorted_inline, may_be_heavy, HEAVY_MIN,
            };
            use crate::v2::special::{spread, DENSE_MIN};

            // The macro's parameters under fixed names, for the included parts.
            #[allow(unused_imports, dead_code)]
            type Key = $t;
            #[allow(unused_imports, dead_code)] use crate::v2::devour::keys::$c as codec;
            #[allow(unused_imports, dead_code)] use crate::v2::engines::dlsd::$st as st_eng;
            #[allow(unused_imports, dead_code)] use crate::v2::engines::lsd::$ls as ls_eng;
            #[allow(unused_imports, dead_code)] use crate::v2::engines::roller::$ro as ro_eng;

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

            /// Up to this many keys the half buffer LSD, and beyond while its
            /// buffer (2 bytes per key) stays within twice the largest cache
            /// (`half_up_to`).
            const HALF_MAX: usize = 1 << 20;

            /// The half buffer LSD up to `HALF_MAX` keys, or beyond while n keys
            /// of 2 bytes fit twice the largest cache. Cold, wide code points,
            /// 1M-4M: Ryzen 0.70-0.79, Haswell 0.63-0.81 (up to 6M), Surface
            /// 0.63-0.82; the Haswell 1.21x slower at 10M (beyond its L3).
            #[inline(always)]
            fn half_up_to(n: usize) -> bool {
                n < HALF_MAX || n <= crate::v2::cache::largest_bytes()
            }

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

            // The parts of the chain, one file per idea.
            include!("steps.rs");
            include!("entry.rs");
            include!("few.rs");
            include!("short.rs");
            include!("path.rs");
        }
    };
}

/// LSD of code points (at most 21 bits) in two passes through a buffer of
/// `u16` (idea of the user): after the first pass, on the low `LB` bits, the
/// bucket of a key gives those bits, so the buffer keeps only the high
/// `21 - LB` bits (2n bytes instead of 4n: half the new pages of a cold
/// sort); the second pass reads it bucket by bucket and rebuilds each key.
/// The first digit: 12 bits from `HALF_BIG_DIGIT` keys; from 2^16, 9 bits
/// where the L2 holds 512 KiB or more (its 4096-counter second pass stays
/// there); otherwise log2(n) - 4 bits (10 to 13). Cold sweep of 8 to 13
/// bits, 65k-4M: Haswell (256 KiB L2) 12 best everywhere, small first digits
/// 1.3-1.5x slower; Ryzen and Surface 8 to 10 best up to 524k (0.77-0.93),
/// 12 from 1M (0.66-0.76; at 1 000 000 keys 9 bits 1.10x slower on the
/// Surface).
fn half_buffer_lsd(keys: &mut [u32]) {
    let n = keys.len();
    let lb = if n >= HALF_BIG_DIGIT {
        12
    } else if n >= 1 << 16 && crate::v2::cache::l2_bytes() >= 512 * 1024 {
        9
    } else {
        (usize::BITS - 1 - n.leading_zeros()).saturating_sub(4).clamp(10, 13)
    };
    match lb {
        8 => half_buffer_lsd_with::<8>(keys),
        9 => half_buffer_lsd_with::<9>(keys),
        10 => half_buffer_lsd_with::<10>(keys),
        11 => half_buffer_lsd_with::<11>(keys),
        12 => half_buffer_lsd_with::<12>(keys),
        _ => half_buffer_lsd_with::<13>(keys),
    }
}

/// Keys counted on their low byte, all assumed within `base..base + 256`
/// (from the sample), 4 lanes of 256 counters on the stack, checked by
/// blocks of 1024 keys. No bet on the sample: a key outside the block is set
/// aside (its block counted again key by key) and the count goes on; past 8
/// of them (frequent outliers: Charset Den), one read of the rest gives the
/// bounds and a countable span goes on in a wider table (`widen_count`) that
/// keeps every count. At the end the outliers below the block, sorted, the
/// counted values, then the outliers above. False only past n / 16 outliers
/// (wide keys, found early), nothing written then. Idea of blazing-radix's
/// one-byte count; its sample bet (a miss throws the count away: Late emoji
/// 5.7-6x slower there) replaced by the outliers set aside (Axelle's rule).
fn byte_count(keys: &mut [u32], base: u32) -> bool {
    let n = keys.len();
    let mut c = [[0u32; 256]; 4];
    let mut out: Vec<u32> = Vec::new();
    let max_out = n / 16;
    let mut widened = false;
    let mut at = 0;
    while at < n {
        let end = if at == 0 { n.min(64) } else { (at + 1024).min(n) };
        let block = &keys[at..end];
        let mut outside = 0u32;
        let (quads, tail) = block.as_chunks::<4>();
        for q in quads {
            for (l, &k) in q.iter().enumerate() {
                outside |= (k ^ base) & !255;
                // SAFETY: masked to 0..256, l below 4.
                unsafe { *c.get_unchecked_mut(l).get_unchecked_mut((k & 255) as usize) += 1 };
            }
        }
        for &k in tail {
            outside |= (k ^ base) & !255;
            c[0][(k & 255) as usize] += 1;
        }
        if outside != 0 {
            // Undo the block, then count it again key by key.
            for (i, &k) in block.iter().enumerate() {
                let l = if i < quads.len() * 4 { i % 4 } else { 0 };
                c[l][(k & 255) as usize] -= 1;
            }
            for &k in block {
                if (k ^ base) & !255 == 0 {
                    c[0][(k & 255) as usize] += 1;
                } else {
                    out.push(k);
                }
            }
            if out.len() > max_out {
                return false;
            }
            // Past 8 outliers (frequent ones), one read of the rest for its
            // bounds; a countable span goes on in a wider table.
            if !widened && out.len() > 8 {
                widened = true;
                if widen_count(keys, end, &c, &out, base) {
                    return true;
                }
            }
        }
        at = end;
    }
    out.sort_unstable();
    let below = out.partition_point(|&k| k < base);
    keys[..below].copy_from_slice(&out[..below]);
    let mut start = below;
    for b in 0..256 {
        let m = (c[0][b] + c[1][b] + c[2][b] + c[3][b]) as usize;
        if m != 0 {
            keys[start..start + m].fill(base | b as u32);
            start += m;
        }
    }
    keys[start..].copy_from_slice(&out[below..]);
    true
}

/// The count of `byte_count` moved to a table spanning
/// the counted keys, the outliers and the keys from `from` on (one read for
/// their bounds), then the rest counted there and everything written. False,
/// nothing written, when the span is wider than 2^16 or than n.
fn widen_count(keys: &mut [u32], from: usize, c: &[[u32; 256]; 4], out: &[u32], base: u32) -> bool {
    let n = keys.len();
    let used = |b: usize| c[0][b] + c[1][b] + c[2][b] + c[3][b] != 0;
    let first = (0..256).find(|&b| used(b)).map_or(u32::MAX, |b| base + b as u32);
    let last = (0..256).rev().find(|&b| used(b)).map_or(0, |b| base + b as u32);
    let (mut lo, mut hi) = out.iter().fold((first, last), |(l, h), &k| (l.min(k), h.max(k)));
    for &k in &keys[from..] {
        lo = lo.min(k);
        hi = hi.max(k);
    }
    let span = (hi - lo) as usize + 1;
    if span > 1 << 16 || span > n {
        return false;
    }
    let mut t = vec![0u32; span];
    for b in 0..256 {
        let m = c[0][b] + c[1][b] + c[2][b] + c[3][b];
        if m != 0 {
            t[(base + b as u32 - lo) as usize] += m;
        }
    }
    for &k in out {
        t[(k - lo) as usize] += 1;
    }
    for &k in &keys[from..] {
        // SAFETY: lo <= k <= hi.
        unsafe { *t.get_unchecked_mut((k - lo) as usize) += 1 };
    }
    let mut start = 0;
    for (d, &m) in t.iter().enumerate() {
        if m != 0 {
            keys[start..start + m as usize].fill(lo + d as u32);
            start += m as usize;
        }
    }
    true
}

/// At least 56 of 64 spread aligned quadruples made of one value (as the
/// run count's own test).
fn runs_of_equal(keys: &[u32]) -> bool {
    let (quads, _) = keys.as_chunks::<4>();
    if quads.len() < 64 {
        return false;
    }
    let step = quads.len() / 64;
    (0..64)
        .filter(|&i| {
            let q = quads[i * step];
            q[0] == q[1] && q[1] == q[2] && q[2] == q[3]
        })
        .count()
        >= 56
}

/// From this many keys the half buffer LSD's first digit takes 12 bits (the
/// sweep's crossover, between 524 288 and 1 000 000 keys).
const HALF_BIG_DIGIT: usize = 3 << 18;

/// `half_buffer_lsd` with a first digit of `LB` bits: counters on the stack,
/// 4 keys per round in the histograms and the first pass, the bucket ends of
/// the first pass reused by the second (one function: hot loops).
#[inline(always)]
fn half_buffer_lsd_with<const LB: u32>(keys: &mut [u32]) {
    const { assert!(LB >= 8 && LB <= 13) };
    let low = 1usize << LB;
    let n = keys.len();
    let mut lo = [0u32; 1 << 13];
    // The high counters: 2^(21 - LB) used (2048 for LB 10, 8192 for LB 8),
    // only those zeroed.
    let hn = 1usize << (21 - LB);
    let mut hi_raw = [std::mem::MaybeUninit::<u32>::uninit(); 1 << 13];
    for x in hi_raw[..hn].iter_mut() {
        x.write(0);
    }
    // SAFETY: the first `hn` counters are initialised above.
    let hi: &mut [u32] =
        unsafe { std::slice::from_raw_parts_mut(hi_raw.as_mut_ptr() as *mut u32, hn) };
    let lmask = low - 1;
    let (quads, tail) = keys.as_chunks::<4>();
    // SAFETY (whole function): a code point is below 2^21, so its low part is
    // below `low` <= 8192 and its high part below 2^(21 - LB) <= 8192; the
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

chain_char!(cchar, u32, id32, wu32, s32u, ru32);

/// Sorts `arr` as its code points (`u32`, same order).
pub(crate) fn sort(arr: &mut [char]) {
    // SAFETY: `char` has the size and alignment of `u32`, every `char` is a
    // valid `u32`, and the sorted slice holds the same values.
    let codes = unsafe { std::slice::from_raw_parts_mut(arr.as_mut_ptr() as *mut u32, arr.len()) };
    cchar::sort(codes);
}
