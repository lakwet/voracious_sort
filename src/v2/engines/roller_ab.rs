//! Dev only (feature `ab`): the rollercoaster with out-of-place MSD passes
//! (copy of `roller.rs`). One buffer of the array's size for the whole
//! sort: an MSD pass scatters the keys into it by bucket; each bucket is
//! copied back to its place in the array (it fits in the cache) and sorted
//! there by the DLSD (`dlsd/sort_stack.rs`), whose own buffer is
//! the part of the big one the bucket has just left; a bucket still too
//! large goes through one more MSD pass, array and buffer swapped. No other
//! allocation, nothing zeroed.
//!
//! Trials (`ab_set_oop`, mode read once per sort): bit 1 the scatter through
//! per-bucket staging lines (the LSD's `scatter_staged`), bit 2 those lines
//! written with non-temporal stores; bits 8-12 the widest MSD digit (0: the
//! width's own), bits 16-20 log2 of the most buckets per pass (0: 1024).

/// Target bucket size (keys) for the leaves (as `roller.rs`).
const LEAF_KEYS: usize = 1 << 15;
/// A bucket up to this many times `LEAF_KEYS` still goes to a leaf sort.
const LEAF_SLACK: usize = 4;
/// Most buckets made by one MSD pass (write streams of the scatter).
const MAX_BUCKETS: usize = 1024;
/// MSD digit width bounds (the widest: a parameter of each instance).
const MIN_BITS: u32 = 8;
const MAX_BITS: u32 = 18;
/// The same for the 64-bit integers (as `roller.rs`).
const MAX_BITS_INT64: u32 = 12;

/// Dev only: the trial mode of the next sorts (`ab_set_oop`).
pub(crate) static AB_OOP: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

/// The prefix trial (`ab_set_oop` 4 / 16): the top 16 bits of `key - min`
/// sorted as two LSD digits (low, then high) out of place, the groups of
/// equal prefix finished during the second pass while hot (`Fused`,
/// Axelle's idea) or after it (`After`).
#[derive(Clone, Copy, PartialEq)]
enum Prefix {
    Off,
    Fused,
    After,
}

/// The trial mode, read once per sort.
#[derive(Clone, Copy)]
struct Mode {
    staged: bool,
    stream: bool,
    prefix: Prefix,
    /// Prefix trial: log2 of the target group size (0: a 16-bit prefix).
    group_log: u32,
    max_bits: u32,
    max_buckets: usize,
}

impl Mode {
    fn read(library_bits: u32) -> Mode {
        let m = AB_OOP.load(std::sync::atomic::Ordering::Relaxed);
        let bits = (m >> 8) & 31;
        let buckets = (m >> 16) & 31;
        Mode {
            staged: m & 1 != 0,
            stream: m & 2 != 0,
            prefix: match m {
                m if m & 4 != 0 => Prefix::Fused,
                m if m & 16 != 0 => Prefix::After,
                _ => Prefix::Off,
            },
            group_log: bits,
            max_bits: if bits == 0 { library_bits } else { bits },
            max_buckets: if buckets == 0 { MAX_BUCKETS } else { 1 << buckets },
        }
    }
}

/// Copies one 64-byte line `src` to `dst`, with non-temporal stores when
/// `stream` (x86-64: `movnti`; aarch64: `stnp`).
///
/// # Safety
/// `src` readable and `dst` writable for 64 bytes.
#[inline(always)]
unsafe fn copy_line(dst: *mut u8, src: *const u8, stream: bool) {
    if !stream {
        unsafe { std::ptr::copy_nonoverlapping(src as *const [u8; 64], dst as *mut [u8; 64], 1) };
        return;
    }
    #[cfg(target_arch = "x86_64")]
    unsafe {
        use std::arch::x86_64::_mm_stream_si64;
        for i in 0..8 {
            let v = (src as *const i64).add(i).read_unaligned();
            _mm_stream_si64((dst as *mut i64).add(i), v);
        }
    }
    #[cfg(all(target_arch = "aarch64", not(miri)))]
    unsafe {
        use std::arch::aarch64::*;
        let s = src as *const u64;
        let (a, b) = (vld1q_u64(s), vld1q_u64(s.add(2)));
        let (c, d) = (vld1q_u64(s.add(4)), vld1q_u64(s.add(6)));
        std::arch::asm!("stnp {a:q}, {b:q}, [{p}]", "stnp {c:q}, {d:q}, [{p}, #32]",
            a = in(vreg) a, b = in(vreg) b, c = in(vreg) c, d = in(vreg) d,
            p = in(reg) dst, options(nostack, preserves_flags));
    }
    #[cfg(not(any(target_arch = "x86_64", all(target_arch = "aarch64", not(miri)))))]
    unsafe {
        std::ptr::copy_nonoverlapping(src as *const [u8; 64], dst as *mut [u8; 64], 1)
    };
}

/// Orders the non-temporal stores before what follows (x86-64).
#[inline(always)]
fn stream_fence(stream: bool) {
    #[cfg(target_arch = "x86_64")]
    if stream {
        // SAFETY: SSE2 is in the x86-64 base.
        unsafe { std::arch::x86_64::_mm_sfence() };
    }
    let _ = stream;
}
/// log2 of the average number of keys per digit value.
const KEYS_PER_DIGIT_LOG: u32 = 7;

macro_rules! roller_oop {
    ($uint:ty, $w:ident, $d:ident, $m:ident, $max_bits:expr) => {
        pub(crate) mod $m {
            use std::mem::MaybeUninit;

            use super::super::dlsd::$d as d;
            use super::super::lsd::$w as w;
            use super::*;

            /// Sorts raw bits.
            pub(crate) fn roller(bits: &mut [$uint]) {
                let n = bits.len();
                if n <= LEAF_KEYS {
                    d::dlsd(bits);
                    return;
                }
                let (mut min, mut max) = (<$uint>::MAX, 0);
                for b in bits.iter_mut() {
                    let k = w::encode_key(*b);
                    *b = k;
                    min = min.min(k);
                    max = max.max(k);
                }
                let mut buf: Vec<MaybeUninit<$uint>> = Vec::with_capacity(n);
                // SAFETY: `MaybeUninit` needs no initialization.
                unsafe { buf.set_len(n) };
                let mode = Mode::read($max_bits);
                if mode.prefix != Prefix::Off {
                    prefix_lsd(
                        bits,
                        &mut buf,
                        min,
                        max,
                        mode.prefix == Prefix::Fused,
                        mode.group_log,
                    );
                    return;
                }
                let mut staging: Vec<$uint> =
                    if mode.staged { vec![0; mode.max_buckets * WB] } else { Vec::new() };
                msd(bits, &mut buf, min, max, mode, &mut staging);
            }

            /// The prefix trial (see `Prefix`): one read counts every prefix
            /// (hi, lo); pass 1 scatters on lo into `buf`; pass 2 reads `buf`
            /// bucket by bucket of lo and writes each key to its group (hi,
            /// lo) in `keys`. Once bucket lo is read, every group (hi, lo)
            /// is complete and was just written: `fused` sorts it at once
            /// (the DLSD on its remaining bits, the bucket's slots of `buf`
            /// as free space), else all groups are sorted after the pass.
            fn prefix_lsd(
                keys: &mut [$uint],
                buf: &mut [MaybeUninit<$uint>],
                min: $uint,
                max: $uint,
                fused: bool,
                group_log: u32,
            ) {
                let n = keys.len();
                let range = max - min;
                if range == 0 {
                    keys.iter_mut().for_each(|k| *k = w::decode_key(*k));
                    return;
                }
                let top = <$uint>::BITS - range.leading_zeros();
                // A 16-bit prefix, or as many bits as give groups of about
                // 2^group_log keys (at least 2, at most 16).
                let p = if group_log == 0 {
                    top.min(16)
                } else {
                    (n.ilog2().saturating_sub(group_log)).clamp(2, 16).min(top)
                };
                let lo_bits = p / 2;
                let shift = top - p;
                let (nlo, nhi) = (1usize << lo_bits, 1usize << (p - lo_bits));
                let lo_mask = nlo - 1;
                let prefix = |k: $uint| ((k - min) >> shift) as usize;
                let mut count = vec![0u32; nlo * nhi];
                for &k in keys.iter() {
                    count[prefix(k)] += 1;
                }
                let mut lo_start = vec![0usize; nlo + 1];
                for (g, &c) in count.iter().enumerate() {
                    lo_start[(g & lo_mask) + 1] += c as usize;
                }
                for lo in 0..nlo {
                    lo_start[lo + 1] += lo_start[lo];
                }
                let mut group_start = vec![0usize; nlo * nhi];
                let mut s = 0;
                for (g, &c) in count.iter().enumerate() {
                    group_start[g] = s;
                    s += c as usize;
                }
                debug_assert_eq!(s, n);
                let bp = buf.as_mut_ptr() as *mut $uint;
                let kp = keys.as_mut_ptr();
                let mut head = lo_start[..nlo].to_vec();
                for i in 0..n {
                    // SAFETY: `i < n`; the heads stay within their bucket.
                    unsafe {
                        let k = *kp.add(i);
                        let lo = prefix(k) & lo_mask;
                        *bp.add(*head.get_unchecked(lo)) = k;
                        *head.get_unchecked_mut(lo) += 1;
                    }
                }
                // One group (hi, lo), complete, sorted with `space` free.
                let finish = |g: usize, space: *mut $uint| {
                    let len = count[g] as usize;
                    if len == 0 {
                        return;
                    }
                    // SAFETY: the group lies in `keys`; `space` holds at
                    // least `len` free slots of `buf`.
                    let group =
                        unsafe { std::slice::from_raw_parts_mut(kp.add(group_start[g]), len) };
                    if len == 1 {
                        group[0] = w::decode_key(group[0]);
                        return;
                    }
                    let free = unsafe {
                        std::slice::from_raw_parts_mut(space as *mut MaybeUninit<$uint>, len)
                    };
                    d::dlsd_encoded_in(group, free);
                };
                let mut cur = vec![0usize; nhi];
                for lo in 0..nlo {
                    let (a, b) = (lo_start[lo], lo_start[lo + 1]);
                    if a == b {
                        continue;
                    }
                    for (hi, c) in cur.iter_mut().enumerate() {
                        *c = group_start[hi * nlo + lo];
                    }
                    for i in a..b {
                        // SAFETY: `a..b` within `buf`, written by pass 1; the
                        // cursors stay within their group.
                        unsafe {
                            let k = *bp.add(i);
                            let hi = prefix(k) >> lo_bits;
                            *kp.add(*cur.get_unchecked(hi)) = k;
                            *cur.get_unchecked_mut(hi) += 1;
                        }
                    }
                    if fused {
                        // SAFETY: bucket lo of `buf` was read: free.
                        let space = unsafe { bp.add(a) };
                        for hi in 0..nhi {
                            finish(hi * nlo + lo, space);
                        }
                    }
                }
                if !fused {
                    for g in 0..nlo * nhi {
                        finish(g, bp);
                    }
                }
            }

            /// Range of encoded keys.
            fn min_max(keys: &[$uint]) -> ($uint, $uint) {
                keys.iter().fold((<$uint>::MAX, 0), |(lo, hi), &k| (lo.min(k), hi.max(k)))
            }

            /// Sorts the encoded keys of `keys` (all in `min..=max`) and
            /// writes them back decoded, in `keys`; `buf` (as long) is free
            /// space.
            fn msd(
                keys: &mut [$uint],
                buf: &mut [MaybeUninit<$uint>],
                min: $uint,
                max: $uint,
                mode: Mode,
                staging: &mut [$uint],
            ) {
                let n = keys.len();
                let range = max - min;
                if range == 0 {
                    keys.iter_mut().for_each(|k| *k = w::decode_key(*k));
                    return;
                }
                let top = <$uint>::BITS - range.leading_zeros();
                let log_n = usize::BITS - n.leading_zeros();
                let width = log_n
                    .saturating_sub(KEYS_PER_DIGIT_LOG)
                    .clamp(MIN_BITS, mode.max_bits.max(MIN_BITS))
                    .min(top);
                let shift = top - width;
                let counts = histogram(keys, min, shift, 1 << width);
                let (map, ends) = group_digits(&counts, n, mode.max_buckets);
                if ends.len() == 1 {
                    d::dlsd_encoded_in(keys, buf);
                    return;
                }
                let mut heads: Vec<usize> =
                    std::iter::once(0).chain(ends[..ends.len() - 1].iter().copied()).collect();
                let starts = heads.clone();
                if mode.staged {
                    scatter_staged(keys, buf, &mut heads, min, shift, &map, staging, mode.stream);
                } else {
                    scatter(keys, buf, &mut heads, min, shift, &map);
                }
                let kp = keys.as_mut_ptr();
                let bp = buf.as_mut_ptr() as *mut $uint;
                for (&start, &end) in starts.iter().zip(ends.iter()) {
                    let len = end - start;
                    if len == 0 {
                        continue;
                    }
                    // SAFETY: both slices lie in their own (disjoint) array,
                    // `start..end` within `0..n`; the scatter wrote every slot
                    // of `buf`.
                    let (a, b) = unsafe {
                        (
                            std::slice::from_raw_parts_mut(kp.add(start), len),
                            std::slice::from_raw_parts_mut(bp.add(start), len),
                        )
                    };
                    if len <= LEAF_SLACK * LEAF_KEYS {
                        a.copy_from_slice(b);
                        // SAFETY: the bucket's slots of `buf` are free now.
                        let space = unsafe {
                            std::slice::from_raw_parts_mut(
                                b.as_mut_ptr() as *mut MaybeUninit<$uint>,
                                len,
                            )
                        };
                        d::dlsd_encoded_in(a, space);
                    } else {
                        // Sorted where it is (in `buf`), the array's slots as
                        // its free space, then copied back.
                        let (lo, hi) = min_max(b);
                        // SAFETY: the array's slots of the bucket are free.
                        let space = unsafe {
                            std::slice::from_raw_parts_mut(
                                a.as_mut_ptr() as *mut MaybeUninit<$uint>,
                                len,
                            )
                        };
                        msd(b, space, lo, hi, mode, staging);
                        a.copy_from_slice(b);
                    }
                }
            }

            /// Consecutive digit values grouped into buckets (as `roller.rs`).
            fn group_digits(
                counts: &[usize],
                n: usize,
                max_buckets: usize,
            ) -> (Vec<u32>, Vec<usize>) {
                let target = LEAF_KEYS.max(n.div_ceil(max_buckets));
                let mut map = vec![0u32; counts.len()];
                let mut ends: Vec<usize> = Vec::new();
                let (mut sum, mut open) = (0usize, 0usize);
                for (digit, &c) in counts.iter().enumerate() {
                    if open > 0 && open + c > target {
                        ends.push(sum);
                        open = 0;
                    }
                    map[digit] = ends.len() as u32;
                    sum += c;
                    open += c;
                }
                ends.push(sum);
                (map, ends)
            }

            /// Counts of the digit `(key - min) >> shift` in 4 lanes.
            fn histogram(keys: &[$uint], min: $uint, shift: u32, r: usize) -> Vec<usize> {
                let mask = (r - 1) as $uint;
                let mut total = vec![0usize; r];
                for block in keys.chunks(1 << 31) {
                    let mut lanes = vec![0u32; 4 * r];
                    let (l0, rest) = lanes.split_at_mut(r);
                    let (l1, rest) = rest.split_at_mut(r);
                    let (l2, l3) = rest.split_at_mut(r);
                    let mut quads = block.chunks_exact(4);
                    for q in &mut quads {
                        l0[((q[0].wrapping_sub(min) >> shift) & mask) as usize] += 1;
                        l1[((q[1].wrapping_sub(min) >> shift) & mask) as usize] += 1;
                        l2[((q[2].wrapping_sub(min) >> shift) & mask) as usize] += 1;
                        l3[((q[3].wrapping_sub(min) >> shift) & mask) as usize] += 1;
                    }
                    for &k in quads.remainder() {
                        l0[((k.wrapping_sub(min) >> shift) & mask) as usize] += 1;
                    }
                    for b in 0..r {
                        total[b] += (l0[b] + l1[b] + l2[b] + l3[b]) as usize;
                    }
                }
                total
            }

            /// Stable out-of-place scatter of `keys` into `buf` by bucket
            /// `map[(key - min) >> shift]`, 4 keys read before their stores.
            fn scatter(
                keys: &[$uint],
                buf: &mut [MaybeUninit<$uint>],
                heads: &mut [usize],
                min: $uint,
                shift: u32,
                map: &[u32],
            ) {
                let mask = (map.len() - 1) as $uint;
                // SAFETY: the masked digit indexes `map`.
                let bucket = |k: $uint| unsafe {
                    *map.get_unchecked(((k.wrapping_sub(min) >> shift) & mask) as usize) as usize
                };
                let dst = buf.as_mut_ptr() as *mut $uint;
                let mut quads = keys.chunks_exact(4);
                // SAFETY (all writes): each bucket's head plus its keys already
                // written is below its end; the buckets partition 0..n.
                unsafe {
                    for q in &mut quads {
                        let (a, b, c, e) = (q[0], q[1], q[2], q[3]);
                        let (ba, bb, bc, be) = (bucket(a), bucket(b), bucket(c), bucket(e));
                        let pa = *heads.get_unchecked(ba);
                        *heads.get_unchecked_mut(ba) = pa + 1;
                        let pb = *heads.get_unchecked(bb);
                        *heads.get_unchecked_mut(bb) = pb + 1;
                        let pc = *heads.get_unchecked(bc);
                        *heads.get_unchecked_mut(bc) = pc + 1;
                        let pe = *heads.get_unchecked(be);
                        *heads.get_unchecked_mut(be) = pe + 1;
                        dst.add(pa).write(a);
                        dst.add(pb).write(b);
                        dst.add(pc).write(c);
                        dst.add(pe).write(e);
                    }
                    for &k in quads.remainder() {
                        let bk = bucket(k);
                        let p = *heads.get_unchecked(bk);
                        *heads.get_unchecked_mut(bk) = p + 1;
                        dst.add(p).write(k);
                    }
                }
            }

            /// Keys per staging line (64 bytes).
            const WB: usize = 64 / std::mem::size_of::<$uint>();

            /// `scatter` through per-bucket staging lines (as the LSD's
            /// `scatter_staged`): a key going to position `p` is staged at
            /// slot `p % WB` of its bucket's line, the line copied out (with
            /// non-temporal stores when `stream`) once its last slot is
            /// written; the bucket's first and last partial lines by plain
            /// copies.
            #[allow(clippy::too_many_arguments)]
            fn scatter_staged(
                keys: &[$uint],
                buf: &mut [MaybeUninit<$uint>],
                heads: &mut [usize],
                min: $uint,
                shift: u32,
                map: &[u32],
                staging: &mut [$uint],
                stream: bool,
            ) {
                let r = heads.len();
                // A pass may make a few more buckets than `max_buckets`
                // (`group_digits`): then lines of its own.
                if staging.len() < r * WB {
                    let mut own = vec![0 as $uint; r * WB];
                    scatter_staged(keys, buf, heads, min, shift, map, &mut own, stream);
                    return;
                }
                let starts: Vec<usize> = heads.to_vec();
                let mask = (map.len() - 1) as $uint;
                // SAFETY: the masked digit indexes `map`.
                let bucket = |k: $uint| unsafe {
                    *map.get_unchecked(((k.wrapping_sub(min) >> shift) & mask) as usize) as usize
                };
                let dst = buf.as_mut_ptr() as *mut $uint;
                let stage = staging.as_mut_ptr();
                // SAFETY (all accesses): `b < r`, slots `< WB` stay inside
                // `staging`; positions `from..=p` belong to bucket `b` (its
                // head stays below its end) and `dst` holds `keys.len()`.
                unsafe {
                    for &k in keys {
                        let b = bucket(k);
                        let p = *heads.get_unchecked(b);
                        *heads.get_unchecked_mut(b) = p + 1;
                        let slot = p & (WB - 1);
                        stage.add(b * WB + slot).write(k);
                        if slot == WB - 1 {
                            let line = p + 1 - WB;
                            let from = *starts.get_unchecked(b);
                            if line >= from {
                                copy_line(
                                    dst.add(line) as *mut u8,
                                    stage.add(b * WB) as *const u8,
                                    stream,
                                );
                            } else {
                                std::ptr::copy_nonoverlapping(
                                    stage.add(b * WB + (from & (WB - 1))),
                                    dst.add(from),
                                    p + 1 - from,
                                );
                            }
                        }
                    }
                    for b in 0..r {
                        let end = heads[b];
                        let from = (end & !(WB - 1)).max(starts[b]);
                        if end > from {
                            std::ptr::copy_nonoverlapping(
                                stage.add(b * WB + (from & (WB - 1))),
                                dst.add(from),
                                end - from,
                            );
                        }
                    }
                }
                stream_fence(stream);
            }
        }
    };
}

roller_oop!(u32, wu32, su32, ou32, MAX_BITS);
roller_oop!(u32, wi32, si32, oi32, MAX_BITS);
roller_oop!(u64, wu64, su64, ou64, MAX_BITS_INT64);
roller_oop!(u64, wi64, si64, oi64, MAX_BITS_INT64);
