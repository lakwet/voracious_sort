//! Argsort: the indices of the keys in sorted order, the keys untouched.
//!
//! The keys come as bytes, 16 per key (GUID / UUID columns, Arrow's
//! `FixedSizeBinary(16)`), compared as bytes: each key is read as a
//! big-endian `u128`. The indices are `u32`.
//!
//! Engines (measured alone first, `ab_argsort`):
//! - `prefix`: 32 bits of the key above the index in one `u64`
//!   (`(window << 32) | index`), the `u64`s sorted by the 64-bit chain, then
//!   each group of equal windows sorted by the whole keys. Ties are rare on
//!   random keys (about 116 pairs among 1M keys for 32 bits).
//!   - `fixed`: the window is the first 4 bytes;
//!   - `window`: the window starts at the highest bit that varies among
//!     the keys (the OR of the XORs with the first key); a large group of
//!     equal windows (time-ordered v7 within one second, a tenant prefix)
//!     is sorted the same way on its own next 32 varying bits (an MSD on
//!     32-bit digits);
//!   - `fused`: one pass over the bytes (no index vector) gives the words of
//!     the window chosen on a sample, the digit histograms, the varying
//!     bits and the order (sorted, reversed: done); then an LSD on the 32
//!     window bits only (the index is carried, never sorted);
//!   - `words`: the window as wide as the index leaves (`64 - log2(n)`
//!     bits: 51 at 8192 keys), the words sorted by an in-place MSD on
//!     their top bits when they pass half the L2 (the rollercoaster's
//!     layout), then per bucket the top `log2(m) + 4` bits by an LSD and
//!     the runs of equal prefixes by comparison (a DLSD); variants: the
//!     standard sort or the 64-bit chain on all the words.

use crate::v2::pipelines::devour::devour_sort;
use std::convert::TryInto;

/// Bytes per key.
pub const KEY_BYTES: usize = 16;

/// Groups of equal windows up to this size are sorted by their whole keys
/// at once; larger ones on their next window (`window` engine).
const GROUP_DIRECT: usize = 64;

/// The key at `i`: its 16 bytes, big-endian.
#[inline(always)]
fn key_at(bytes: &[u8], i: u32) -> u128 {
    let o = i as usize * KEY_BYTES;
    u128::from_be_bytes(bytes[o..o + KEY_BYTES].try_into().unwrap())
}

/// The 32 bits of `key` whose highest is bit `top` (0 = the lowest bit of
/// the key), zeros below the key when `top` < 31.
#[inline(always)]
fn window_at(key: u128, top: u32) -> u32 {
    if top >= 31 {
        (key >> (top - 31)) as u32
    } else {
        (key << (31 - top)) as u32
    }
}

/// Sorts `idx` by the whole keys (small groups).
fn sort_by_keys(bytes: &[u8], idx: &mut [u32]) {
    if idx.len() < 2 {
        return;
    }
    let mut pairs: Vec<(u128, u32)> = idx.iter().map(|&i| (key_at(bytes, i), i)).collect();
    pairs.sort_unstable_by_key(|p| p.0);
    for (d, p) in idx.iter_mut().zip(pairs) {
        *d = p.1;
    }
}

/// Sorts `idx` by the window of its keys whose highest bit is `top`: the
/// `(window << 32) | index` words sorted by the 64-bit chain. Returns the
/// words (their high halves give the groups of equal windows).
fn sort_by_window(bytes: &[u8], idx: &mut [u32], top: u32) -> Vec<u64> {
    let mut words: Vec<u64> =
        idx.iter().map(|&i| (window_at(key_at(bytes, i), top) as u64) << 32 | i as u64).collect();
    devour_sort(&mut words);
    for (d, w) in idx.iter_mut().zip(&words) {
        *d = *w as u32;
    }
    words
}

/// Each run of equal windows in `words` (sorted, aligned with `idx`):
/// `fix(group)`.
fn for_each_tie(words: &[u64], idx: &mut [u32], mut fix: impl FnMut(&mut [u32])) {
    let n = words.len();
    let mut s = 0;
    while s < n {
        let w = words[s] >> 32;
        let mut e = s + 1;
        while e < n && words[e] >> 32 == w {
            e += 1;
        }
        if e - s > 1 {
            fix(&mut idx[s..e]);
        }
        s = e;
    }
}

/// `fixed` engine: the first 4 bytes as the window, ties by the whole keys.
#[cfg_attr(not(feature = "ab"), allow(dead_code))]
pub(crate) fn argsort_fixed(bytes: &[u8]) -> Vec<u32> {
    let n = bytes.len() / KEY_BYTES;
    let mut idx: Vec<u32> = (0..n as u32).collect();
    let words = sort_by_window(bytes, &mut idx, 127);
    for_each_tie(&words, &mut idx, |g| sort_by_keys(bytes, g));
    idx
}

/// The highest bit that varies among the keys of `idx` (None: all equal).
fn top_varying(bytes: &[u8], idx: &[u32]) -> Option<u32> {
    let first = key_at(bytes, idx[0]);
    let diff = idx.iter().fold(0u128, |a, &i| a | (key_at(bytes, i) ^ first));
    (diff != 0).then(|| 127 - diff.leading_zeros())
}

/// `window` engine on `idx`: the window from the highest varying bit, then
/// small groups of equal windows by their keys, large ones recursively.
#[cfg_attr(not(feature = "ab"), allow(dead_code))]
fn argsort_window_in(bytes: &[u8], idx: &mut [u32]) {
    let Some(top) = top_varying(bytes, idx) else { return };
    let words = sort_by_window(bytes, idx, top);
    for_each_tie(&words, idx, |g| {
        if g.len() <= GROUP_DIRECT {
            sort_by_keys(bytes, g);
        } else {
            argsort_window_in(bytes, g);
        }
    });
}

/// `window` engine.
#[cfg_attr(not(feature = "ab"), allow(dead_code))]
pub(crate) fn argsort_window(bytes: &[u8]) -> Vec<u32> {
    let n = bytes.len() / KEY_BYTES;
    let mut idx: Vec<u32> = (0..n as u32).collect();
    if n > 1 {
        argsort_window_in(bytes, &mut idx);
    }
    idx
}

/// `fused` engine: digits of the window (32 bits) sorted by an LSD of 3
/// digits of 11 bits, the index carried in the low half (never sorted).
const DIGIT: u32 = 11;
const BUCKETS: usize = 1 << DIGIT;

/// Keys sampled to choose the window before the full pass.
const SAMPLE: usize = 256;

/// Below this, the pairs (key, index) by the standard sort.
const FUSED_SMALL: usize = 64;

/// The three 11-bit digits of a word's window (bits 32..63).
#[inline(always)]
fn digits(w: u64) -> [usize; 3] {
    let h = (w >> 32) as usize;
    [h & (BUCKETS - 1), (h >> DIGIT) & (BUCKETS - 1), h >> (2 * DIGIT)]
}

/// The words sorted by their high halves (stable LSD on the window digits
/// whose histogram has more than one bucket; `hist` counted beforehand).
fn lsd_window(words: &mut Vec<u64>, hist: &[[u32; BUCKETS]; 3]) {
    let n = words.len();
    // Zeroed by the allocator (fresh pages); every pass writes all n slots.
    let mut buf: Vec<u64> = vec![0; n];
    for (d, h) in hist.iter().enumerate() {
        if h.iter().any(|&c| c as usize == n) {
            continue; // constant digit
        }
        let mut off = [0u32; BUCKETS];
        let mut s = 0u32;
        for (o, &c) in off.iter_mut().zip(h.iter()) {
            *o = s;
            s += c;
        }
        for &w in words.iter() {
            let b = digits(w)[d];
            // SAFETY: off[b] < n: the offsets come from the counts of the n
            // words.
            unsafe { *buf.get_unchecked_mut(off[b] as usize) = w };
            off[b] += 1;
        }
        std::mem::swap(words, &mut buf);
    }
}

/// Histograms of the window digits of `words`.
fn hist_of(words: &[u64]) -> Box<[[u32; BUCKETS]; 3]> {
    let mut h = Box::new([[0u32; BUCKETS]; 3]);
    for &w in words {
        let d = digits(w);
        h[0][d[0]] += 1;
        h[1][d[1]] += 1;
        h[2][d[2]] += 1;
    }
    h
}

/// The groups of equal windows of the sorted `words`: small ones by their
/// whole keys, large ones on their own next window (indices in `words`'
/// low halves, rewritten).
fn fix_ties(bytes: &[u8], words: &mut [u64]) {
    let n = words.len();
    let mut s = 0;
    while s < n {
        let hi = words[s] >> 32;
        let mut e = s + 1;
        while e < n && words[e] >> 32 == hi {
            e += 1;
        }
        if e - s > 1 {
            let mut idx: Vec<u32> = words[s..e].iter().map(|&w| w as u32).collect();
            if idx.len() <= GROUP_DIRECT {
                sort_by_keys(bytes, &mut idx);
            } else {
                fused_group(bytes, &mut idx);
            }
            for (w, &i) in words[s..e].iter_mut().zip(&idx) {
                *w = (*w & !0xFFFF_FFFF) | i as u64;
            }
        }
        s = e;
    }
}

/// A group of indices (its keys scattered in `bytes`): its own window,
/// words, LSD, ties.
fn fused_group(bytes: &[u8], idx: &mut [u32]) {
    let Some(top) = top_varying(bytes, idx) else { return };
    let mut words: Vec<u64> =
        idx.iter().map(|&i| (window_at(key_at(bytes, i), top) as u64) << 32 | i as u64).collect();
    let h = hist_of(&words);
    lsd_window(&mut words, &h);
    fix_ties(bytes, &mut words);
    for (d, w) in idx.iter_mut().zip(&words) {
        *d = *w as u32;
    }
}

/// What the full pass learned: the OR of the XORs with the first key, and
/// whether the keys never decrease / never increase.
struct Pass {
    diff: u128,
    asc: bool,
    desc: bool,
}

/// The full pass over the bytes: the words of the window at `top`, their
/// digit histograms, the varying bits and the order.
fn full_pass(bytes: &[u8], top: u32, words: &mut Vec<u64>, h: &mut [[u32; BUCKETS]; 3]) -> Pass {
    let first = key_at(bytes, 0);
    let (mut diff, mut asc, mut desc, mut prev) = (0u128, true, true, first);
    words.clear();
    for (k, c) in bytes.as_chunks::<KEY_BYTES>().0.iter().enumerate() {
        let key = u128::from_be_bytes(*c);
        diff |= key ^ first;
        asc &= prev <= key;
        desc &= prev >= key;
        prev = key;
        let w = (window_at(key, top) as u64) << 32 | k as u64;
        let d = digits(w);
        h[0][d[0]] += 1;
        h[1][d[1]] += 1;
        h[2][d[2]] += 1;
        words.push(w);
    }
    Pass { diff, asc, desc }
}

/// `fused` engine.
#[cfg_attr(not(feature = "ab"), allow(dead_code))]
pub(crate) fn argsort_fused(bytes: &[u8]) -> Vec<u32> {
    let n = bytes.len() / KEY_BYTES;
    if n <= FUSED_SMALL {
        let mut idx: Vec<u32> = (0..n as u32).collect();
        sort_by_keys(bytes, &mut idx);
        return idx;
    }
    // The window from a spread sample, checked by the full pass.
    let step = n / SAMPLE.min(n);
    let first = key_at(bytes, 0);
    let sdiff =
        (0..n).step_by(step.max(1)).fold(0u128, |a, i| a | (key_at(bytes, i as u32) ^ first));
    let mut top = if sdiff == 0 { 127 } else { 127 - sdiff.leading_zeros() };
    let mut words = Vec::with_capacity(n);
    let mut h = Box::new([[0u32; BUCKETS]; 3]);
    let p = full_pass(bytes, top, &mut words, &mut h);
    if p.asc || p.diff == 0 {
        return (0..n as u32).collect();
    }
    if p.desc {
        return (0..n as u32).rev().collect();
    }
    let real = 127 - p.diff.leading_zeros();
    if real != top {
        // The sample missed higher varying bits: the words again.
        top = real;
        *h = [[0u32; BUCKETS]; 3];
        full_pass(bytes, top, &mut words, &mut h);
    }
    lsd_window(&mut words, &h);
    fix_ties(bytes, &mut words);
    words.iter().map(|&w| w as u32).collect()
}

/// Bits of the index in a word: enough for `n` keys (at least 1).
#[inline]
fn index_bits(n: usize) -> u32 { (usize::BITS - (n - 1).leading_zeros()).max(1) }

/// The `w` bits of `key` whose highest is bit `top` (zeros below the key
/// when the window passes bit 0); `w` < 64.
#[inline(always)]
fn window_w(key: u128, top: u32, w: u32) -> u64 {
    let s = top as i32 + 1 - w as i32;
    let v = if s >= 0 { key >> s } else { key << -s };
    v as u64 & ((1u64 << w) - 1)
}

/// What the read of the bytes gives: the words `window << ib | index`, the
/// counts of their top `d` bits, the varying bits and the order.
struct Built {
    words: Vec<u64>,
    counts: Vec<u32>,
    diff: u128,
    asc: bool,
    desc: bool,
}

/// The read of the bytes: words of the window at `top` (`64 - ib` bits),
/// counts of the words' top `d` bits (`d` = 0: none).
fn build_words(bytes: &[u8], top: u32, ib: u32, d: u32) -> Built {
    let n = bytes.len() / KEY_BYTES;
    let w = 64 - ib;
    let mut words = Vec::with_capacity(n);
    let mut counts = vec![0u32; 1 << d];
    let first = key_at(bytes, 0);
    let (mut diff, mut asc, mut desc, mut prev) = (0u128, true, true, first);
    for (k, c) in bytes.as_chunks::<KEY_BYTES>().0.iter().enumerate() {
        let key = u128::from_be_bytes(*c);
        diff |= key ^ first;
        asc &= prev <= key;
        desc &= prev >= key;
        prev = key;
        let word = window_w(key, top, w) << ib | k as u64;
        if d > 0 {
            counts[(word >> (64 - d)) as usize] += 1;
        }
        words.push(word);
    }
    Built { words, counts, diff, asc, desc }
}

/// The highest varying bit on a spread sample of the keys (127: none seen).
fn sample_top(bytes: &[u8]) -> u32 {
    let n = bytes.len() / KEY_BYTES;
    let step = (n / SAMPLE).max(1);
    let first = key_at(bytes, 0);
    let d = (0..n).step_by(step).fold(0u128, |a, i| a | (key_at(bytes, i as u32) ^ first));
    if d == 0 {
        127
    } else {
        127 - d.leading_zeros()
    }
}

/// Insertion sort of words (small slices, nearly sorted runs).
fn insertion(a: &mut [u64]) {
    for i in 1..a.len() {
        let x = a[i];
        let mut j = i;
        while j > 0 && a[j - 1] > x {
            a[j] = a[j - 1];
            j -= 1;
        }
        a[j] = x;
    }
}

/// Up to this size a bucket is sorted by insertion.
const INSERTION_MAX: usize = 24;
/// Up to this size (variant `pdq`) a bucket by the standard sort.
const PDQ_MAX: usize = 256;
/// Bits sorted by the LSD above log2 of the bucket size (the rest by the
/// finish): about 1 / 2^PREFIX_EXTRA keys share their prefix with a neighbour.
const PREFIX_EXTRA: u32 = 4;

/// Stable LSD of `a` on bits `lo..hi` of the words (digits of at most 11
/// bits, equal widths), constant digits skipped; `buf` as large as `a`.
fn lsd_bits(a: &mut [u64], buf: &mut [u64], lo: u32, hi: u32) {
    let bits = hi - lo;
    let passes = bits.div_ceil(11);
    let dw = bits.div_ceil(passes);
    let m = a.len();
    let mut hist = vec![0u32; (passes as usize) << dw];
    let mask = (1u64 << dw) - 1;
    for &x in a.iter() {
        for p in 0..passes {
            let s = (lo + p * dw).min(hi - dw);
            hist[((p as usize) << dw) + ((x >> s) & mask) as usize] += 1;
        }
    }
    let mut in_a = true;
    for p in 0..passes {
        let s = (lo + p * dw).min(hi - dw);
        let h = &mut hist[(p as usize) << dw..((p as usize) + 1) << dw];
        if h.iter().any(|&c| c as usize == m) {
            continue;
        }
        let mut sum = 0;
        for c in h.iter_mut() {
            let t = *c;
            *c = sum;
            sum += t;
        }
        let (src, dst): (&[u64], &mut [u64]) =
            if in_a { (&*a, &mut *buf) } else { (&*buf, &mut *a) };
        // The borrow checker cannot see src and dst apart when both are
        // `a`/`buf` swapped: copy through raw pointers.
        let (sp, dp) = (src.as_ptr(), dst.as_mut_ptr());
        for i in 0..m {
            // SAFETY: i < m = len of both; h[digit] < m (prefix sums of the
            // m words' digits).
            unsafe {
                let x = *sp.add(i);
                let b = ((x >> s) & mask) as usize;
                *dp.add(*h.get_unchecked(b) as usize) = x;
                *h.get_unchecked_mut(b) += 1;
            }
        }
        in_a = !in_a;
    }
    if !in_a {
        a.copy_from_slice(&buf[..m]);
    }
}

/// Sorts a bucket of words whose bits from `hi` up are equal: the top
/// `log2(m) + PREFIX_EXTRA` bits below `hi` by an LSD, then the runs of
/// equal prefixes by insertion (short) or the standard sort (long). `lo` =
/// the index bits (never sorted by the LSD).
fn dlsd_bucket(a: &mut [u64], buf: &mut Vec<u64>, lo: u32, hi: u32, pdq_small: bool) {
    let m = a.len();
    if m <= INSERTION_MAX {
        insertion(a);
        return;
    }
    if pdq_small && m <= PDQ_MAX {
        a.sort_unstable();
        return;
    }
    let p = (hi - lo).min(usize::BITS - m.leading_zeros() + PREFIX_EXTRA);
    let start = hi - p;
    if buf.len() < m {
        buf.resize(m, 0);
    }
    lsd_bits(a, &mut buf[..m], start, hi);
    // Runs of equal prefix (bits start..hi): their lower bits by comparison.
    let mut s = 0;
    while s < m {
        let pre = a[s] >> start;
        let mut e = s + 1;
        while e < m && a[e] >> start == pre {
            e += 1;
        }
        if e - s > 1 {
            if e - s <= INSERTION_MAX {
                insertion(&mut a[s..e]);
            } else {
                a[s..e].sort_unstable();
            }
        }
        s = e;
    }
}

/// American flag sort of `a` by the top `d` bits (counts given); returns the
/// bucket starts (2^d + 1 entries).
fn msd_in_place(a: &mut [u64], d: u32, counts: &[u32]) -> Vec<usize> {
    let k = 1usize << d;
    let mut starts = vec![0usize; k + 1];
    for b in 0..k {
        starts[b + 1] = starts[b] + counts[b] as usize;
    }
    let mut next = starts[..k].to_vec();
    for b in 0..k {
        while next[b] < starts[b + 1] {
            let mut x = a[next[b]];
            loop {
                let t = (x >> (64 - d)) as usize;
                if t == b {
                    break;
                }
                std::mem::swap(&mut x, &mut a[next[t]]);
                next[t] += 1;
            }
            a[next[b]] = x;
            next[b] += 1;
        }
    }
    starts
}

/// Bits of the in-place MSD digit: buckets of at most half the L2.
fn msd_bits(n: usize) -> u32 {
    let budget = (crate::v2::cache::l2_bytes() / 2 / 8).max(1024);
    if n <= budget {
        0
    } else {
        (usize::BITS - (n.div_ceil(budget) - 1).leading_zeros()).min(11)
    }
}

/// Groups of equal windows (bits from `ib` up) of the sorted `words`: by
/// the whole keys (small) or their own next window (large); the indices
/// in the low `ib` bits.
fn fix_ties_w(bytes: &[u8], words: &mut [u64], ib: u32, local: bool) {
    let n = words.len();
    let low = (1u64 << ib) - 1;
    let mut s = 0;
    while s < n {
        let hi = words[s] >> ib;
        let mut e = s + 1;
        while e < n && words[e] >> ib == hi {
            e += 1;
        }
        if local && e - s <= GROUP_INSERTION {
            if e - s > 1 {
                insertion_by_keys(bytes, &mut words[s..e], low);
            }
        } else if e - s > 1 {
            let mut idx: Vec<u32> = words[s..e].iter().map(|&w| (w & low) as u32).collect();
            if local {
                local_group(bytes, &mut idx);
            } else if idx.len() <= GROUP_DIRECT {
                sort_by_keys(bytes, &mut idx);
            } else {
                fused_group(bytes, &mut idx);
            }
            for (w, &i) in words[s..e].iter_mut().zip(&idx) {
                *w = (*w & !low) | i as u64;
            }
        }
        s = e;
    }
}

/// Groups up to this size by insertion on their whole keys.
const GROUP_INSERTION: usize = 32;

/// Insertion sort of words by the whole keys of their indices (low `ib`
/// bits): small tie groups, in place, no allocation.
fn insertion_by_keys(bytes: &[u8], words: &mut [u64], low: u64) {
    // The keys read once into a stack array (no read of `bytes` per compare).
    let m = words.len();
    debug_assert!(m <= GROUP_INSERTION);
    let mut kw = [(0u128, 0u64); GROUP_INSERTION];
    for (d, &w) in kw.iter_mut().zip(words.iter()) {
        *d = (key_at(bytes, (w & low) as u32), w);
    }
    let kw = &mut kw[..m];
    for i in 1..m {
        let x = kw[i];
        let mut j = i;
        while j > 0 && kw[j - 1].0 > x.0 {
            kw[j] = kw[j - 1];
            j -= 1;
        }
        kw[j] = x;
    }
    for (w, &(_, x)) in words.iter_mut().zip(kw.iter()) {
        *w = x;
    }
}

/// A group of equal windows (its keys scattered in `bytes`): its own mask,
/// its own window as wide as its index leaves, its words sorted (insertion,
/// the standard sort or the 64-bit chain by size), its own ties the same
/// way: an MSD on windows recomputed per group.
fn local_group(bytes: &[u8], idx: &mut [u32]) {
    let m = idx.len();
    if m <= GROUP_INSERTION {
        for i in 1..m {
            let x = idx[i];
            let kx = key_at(bytes, x);
            let mut j = i;
            while j > 0 && key_at(bytes, idx[j - 1]) > kx {
                idx[j] = idx[j - 1];
                j -= 1;
            }
            idx[j] = x;
        }
        return;
    }
    let Some(top) = top_varying(bytes, idx) else { return };
    let ib = index_bits(m);
    let w = 64 - ib;
    // Words of positions in the group (not of key indices).
    let mut words: Vec<u64> = idx
        .iter()
        .enumerate()
        .map(|(k, &i)| window_w(key_at(bytes, i), top, w) << ib | k as u64)
        .collect();
    if m <= PDQ_MAX {
        words.sort_unstable();
    } else {
        devour_sort(&mut words[..]);
    }
    let low = (1u64 << ib) - 1;
    let old: Vec<u32> = idx.to_vec();
    for (d, &x) in idx.iter_mut().zip(&words) {
        *d = old[(x & low) as usize];
    }
    // Ties of this window: the same, one level down.
    let mut s = 0;
    while s < m {
        let hi = words[s] >> ib;
        let mut e = s + 1;
        while e < m && words[e] >> ib == hi {
            e += 1;
        }
        if e - s > 1 {
            local_group(bytes, &mut idx[s..e]);
        }
        s = e;
    }
}

/// The groups of equal windows of the sorted `words` (bits from `ib` up),
/// in place, no allocation: small ones by insertion on their whole keys;
/// large ones get their own window (from their own varying bits, as wide),
/// written over the same words (the index kept in the low `ib` bits), are
/// sorted, and their ties the same way.
fn ties_in_place(bytes: &[u8], words: &mut [u64], ib: u32) {
    let low = (1u64 << ib) - 1;
    let n = words.len();
    let mut s = 0;
    while s < n {
        let hi = words[s] >> ib;
        let mut e = s + 1;
        while e < n && words[e] >> ib == hi {
            e += 1;
        }
        let g = &mut words[s..e];
        if g.len() <= GROUP_INSERTION {
            if g.len() > 1 {
                insertion_by_keys(bytes, g, low);
            }
        } else {
            let first = key_at(bytes, (g[0] & low) as u32);
            let diff = g.iter().fold(0u128, |a, &w| a | (key_at(bytes, (w & low) as u32) ^ first));
            if diff != 0 {
                let top = 127 - diff.leading_zeros();
                for w in g.iter_mut() {
                    let i = *w & low;
                    *w = window_w(key_at(bytes, i as u32), top, 64 - ib) << ib | i;
                }
                if g.len() <= PDQ_MAX {
                    g.sort_unstable();
                } else {
                    devour_sort(&mut g[..]);
                }
                ties_in_place(bytes, g, ib);
            }
        }
        s = e;
    }
}

/// Spread keys whose heads (top 64 bits) are hashed into a 256-bit set to
/// estimate their distinct count, and the most bits set to try the head
/// dictionary (random heads set about 100, 64 heads about 57).
const HEADS_PROBE: usize = 128;
const HEADS_PROBE_BITS: u32 = 72;
/// Distinct heads the dictionary takes (else the plain words).
const HEADS_MAX: usize = 1024;
/// Slots of its hash table (a power of two, at least twice `HEADS_MAX`).
const HEAD_SLOTS: usize = 2048;

/// Few distinct heads on spread keys (estimated, no sort), and not one.
fn heads_few_on_sample(bytes: &[u8]) -> bool {
    let n = bytes.len() / KEY_BYTES;
    let step = (n / HEADS_PROBE).max(1);
    let first = (key_at(bytes, 0) >> 64) as u64;
    let mut set = [0u64; 4];
    let mut differ = false;
    for i in (0..n).step_by(step).take(HEADS_PROBE) {
        let h = (key_at(bytes, i as u32) >> 64) as u64;
        differ |= h != first;
        let b = (h.wrapping_mul(0x9E37_79B9_7F4A_7C15) >> 56) as usize;
        set[b >> 6] |= 1 << (b & 63);
    }
    differ && set.iter().map(|x| x.count_ones()).sum::<u32>() <= HEADS_PROBE_BITS
}

/// The head dictionary: each key's head id (`ids`), the rank of each id in
/// head order, the bits of the ranks, and the varying bits of the tails
/// (low 64 bits). `None`: more than `HEADS_MAX` distinct heads.
struct Heads {
    ids: Vec<u16>,
    rank: Vec<u16>,
    rank_bits: u32,
    tail_diff: u64,
}

fn heads_of(bytes: &[u8]) -> Option<Heads> {
    let keys = bytes.as_chunks::<KEY_BYTES>().0;
    let mut slot_head = vec![0u64; HEAD_SLOTS];
    let mut slot_id = vec![u16::MAX; HEAD_SLOTS];
    let mut heads: Vec<u64> = Vec::new();
    let mut ids = Vec::with_capacity(keys.len());
    let first_tail = u128::from_be_bytes(keys[0]) as u64;
    let mut tail_diff = 0u64;
    for c in keys {
        let key = u128::from_be_bytes(*c);
        let (head, tail) = ((key >> 64) as u64, key as u64);
        tail_diff |= tail ^ first_tail;
        // Open addressing, a multiplicative hash.
        let mut s = (head.wrapping_mul(0x9E37_79B9_7F4A_7C15) >> 53) as usize & (HEAD_SLOTS - 1);
        let id = loop {
            let id = slot_id[s];
            if id == u16::MAX {
                if heads.len() == HEADS_MAX {
                    return None;
                }
                let id = heads.len() as u16;
                heads.push(head);
                slot_head[s] = head;
                slot_id[s] = id;
                break id;
            }
            if slot_head[s] == head {
                break id;
            }
            s = (s + 1) & (HEAD_SLOTS - 1);
        };
        ids.push(id);
    }
    let mut order: Vec<u16> = (0..heads.len() as u16).collect();
    order.sort_unstable_by_key(|&i| heads[i as usize]);
    let mut rank = vec![0u16; heads.len()];
    for (r, &i) in order.iter().enumerate() {
        rank[i as usize] = r as u16;
    }
    let rank_bits = (usize::BITS - (heads.len().max(2) - 1).leading_zeros()).max(1);
    Some(Heads { ids, rank, rank_bits, tail_diff })
}

/// The words of the head dictionary: the head's rank above the tail's
/// window (from the tail's highest varying bit), the index below.
fn head_words(bytes: &[u8], h: &Heads, ib: u32) -> Vec<u64> {
    let w = 64 - ib;
    let tw = w - h.rank_bits;
    let ttop = if h.tail_diff == 0 { 63 } else { 63 - h.tail_diff.leading_zeros() };
    bytes
        .as_chunks::<KEY_BYTES>()
        .0
        .iter()
        .zip(&h.ids)
        .enumerate()
        .map(|(k, (c, &id))| {
            let tail = u128::from_be_bytes(*c) as u64 as u128;
            let r = h.rank[id as usize] as u64;
            ((r << tw) | window_w(tail, ttop, tw)) << ib | k as u64
        })
        .collect()
}

/// The argsort with the head dictionary when a sample shows few heads:
/// `None` when it does not apply (then the plain words).
fn argsort_heads(bytes: &[u8]) -> Option<Vec<u32>> {
    if !heads_few_on_sample(bytes) {
        return None;
    }
    let h = heads_of(bytes)?;
    let n = bytes.len() / KEY_BYTES;
    let ib = index_bits(n);
    let mut words = head_words(bytes, &h, ib);
    devour_sort(&mut words[..]);
    ties_in_place(bytes, &mut words, ib);
    let low = (1u64 << ib) - 1;
    Some(words.iter().map(|&x| (x & low) as u32).collect())
}

/// Spread keys hashed into a 4096-bit set to estimate the distinct keys,
/// and the most bits set to try the key dictionary (1024 random keys set
/// about 900 bits, 1000 distinct keys about 600).
const KEYS_PROBE: usize = 1024;
const KEYS_PROBE_BITS: u32 = 700;
/// From this size the key dictionary is tried (its probe costs 1024 reads).
const KEYS_MIN: usize = 1 << 16;
/// Distinct keys the dictionary takes.
const KEYS_MAX: usize = 4096;
const KEY_SLOTS: usize = 8192;

#[inline(always)]
fn key_hash(k: u128) -> u64 {
    ((k >> 64) as u64 ^ (k as u64).rotate_left(29)).wrapping_mul(0x9E37_79B9_7F4A_7C15)
}

/// Few distinct keys on spread keys (estimated, no sort).
fn keys_few_on_sample(bytes: &[u8]) -> bool {
    let n = bytes.len() / KEY_BYTES;
    let step = (n / KEYS_PROBE).max(1);
    let mut set = [0u64; 64];
    for i in (0..n).step_by(step).take(KEYS_PROBE) {
        let b = (key_hash(key_at(bytes, i as u32)) >> 52) as usize;
        set[b >> 6] |= 1 << (b & 63);
    }
    set.iter().map(|x| x.count_ones()).sum::<u32>() <= KEYS_PROBE_BITS
}

/// Few distinct keys: each key's id in one pass (open addressing, at most
/// `KEYS_MAX` keys, else `None`), the distinct keys ranked, then a counting
/// sort of the indices by rank (stable).
fn argsort_key_dictionary(bytes: &[u8]) -> Option<Vec<u32>> {
    let keys = bytes.as_chunks::<KEY_BYTES>().0;
    let n = keys.len();
    let mut slot_key = vec![0u128; KEY_SLOTS];
    let mut slot_id = vec![u16::MAX; KEY_SLOTS];
    let mut distinct: Vec<u128> = Vec::new();
    let mut ids: Vec<u16> = Vec::with_capacity(n);
    for c in keys {
        let k = u128::from_be_bytes(*c);
        let mut s = (key_hash(k) >> 51) as usize & (KEY_SLOTS - 1);
        let id = loop {
            let id = slot_id[s];
            if id == u16::MAX {
                if distinct.len() == KEYS_MAX {
                    return None;
                }
                let id = distinct.len() as u16;
                distinct.push(k);
                slot_key[s] = k;
                slot_id[s] = id;
                break id;
            }
            if slot_key[s] == k {
                break id;
            }
            s = (s + 1) & (KEY_SLOTS - 1);
        };
        ids.push(id);
    }
    let d = distinct.len();
    let mut order: Vec<u16> = (0..d as u16).collect();
    order.sort_unstable_by_key(|&i| distinct[i as usize]);
    let mut counts = vec![0u32; d];
    for &id in &ids {
        counts[id as usize] += 1;
    }
    // Start of each id's bucket, the ids in key order.
    let mut start = vec![0u32; d];
    let mut s = 0u32;
    for &i in &order {
        start[i as usize] = s;
        s += counts[i as usize];
    }
    let mut out = vec![0u32; n];
    for (k, &id) in ids.iter().enumerate() {
        let p = &mut start[id as usize];
        out[*p as usize] = k as u32;
        *p += 1;
    }
    Some(out)
}

/// At most this many ascending runs are merged (else the words): 8 random
/// runs merge 2.5x slower than the radix (a mispredicted branch per key).
const RUNS_MAX: usize = 4;

/// The starts of the ascending runs when there are at most `RUNS_MAX`
/// (left at the first one more: random keys after about 32 keys).
fn run_starts(bytes: &[u8]) -> Option<Vec<usize>> {
    let keys = bytes.as_chunks::<KEY_BYTES>().0;
    let n = keys.len();
    let mut starts = vec![0usize];
    let mut prev = u128::from_be_bytes(keys[0]);
    for (i, c) in keys.iter().enumerate().skip(1) {
        let k = u128::from_be_bytes(*c);
        if k < prev {
            if starts.len() == RUNS_MAX {
                return None;
            }
            starts.push(i);
        }
        prev = k;
    }
    starts.push(n);
    Some(starts)
}

/// Merges the sorted index runs `a` and `b` (by their keys) into `out`.
fn merge_by_keys(bytes: &[u8], a: &[u32], b: &[u32], out: &mut [u32]) {
    let (mut i, mut j, mut o) = (0, 0, 0);
    while i < a.len() && j < b.len() {
        if key_at(bytes, b[j]) < key_at(bytes, a[i]) {
            out[o] = b[j];
            j += 1;
        } else {
            out[o] = a[i];
            i += 1;
        }
        o += 1;
    }
    out[o..o + a.len() - i].copy_from_slice(&a[i..]);
    let o = o + a.len() - i;
    out[o..].copy_from_slice(&b[j..]);
}

/// A few ascending runs: the indices merged pairwise by their keys.
fn argsort_runs(bytes: &[u8]) -> Option<Vec<u32>> {
    let mut starts = run_starts(bytes)?;
    let n = bytes.len() / KEY_BYTES;
    let mut cur: Vec<u32> = (0..n as u32).collect();
    let mut next = vec![0u32; n];
    while starts.len() > 2 {
        let mut merged = vec![0usize];
        let mut r = 0;
        while r + 2 < starts.len() {
            let (s, m, e) = (starts[r], starts[r + 1], starts[r + 2]);
            merge_by_keys(bytes, &cur[s..m], &cur[m..e], &mut next[s..e]);
            merged.push(e);
            r += 2;
        }
        if r + 1 < starts.len() {
            let (s, e) = (starts[r], starts[r + 1]);
            next[s..e].copy_from_slice(&cur[s..e]);
            merged.push(e);
        }
        std::mem::swap(&mut cur, &mut next);
        starts = merged;
    }
    Some(cur)
}

/// Keys already in order: one scan in the direction the ends suggest, left
/// at the first key out of order (random keys: after about two); the
/// indices `0..n` (ascending or all equal) or `n-1..0` (non-increasing).
fn ordered_indices(bytes: &[u8]) -> Option<Vec<u32>> {
    let keys = bytes.as_chunks::<KEY_BYTES>().0;
    let n = keys.len();
    let k = |i: usize| u128::from_be_bytes(keys[i]);
    let up = k(0) <= k(n - 1);
    let mut i = 1;
    if up {
        while i < n && k(i - 1) <= k(i) {
            i += 1;
        }
    } else {
        while i < n && k(i - 1) >= k(i) {
            i += 1;
        }
    }
    if i < n {
        return None;
    }
    Some(if up { (0..n as u32).collect() } else { (0..n as u32).rev().collect() })
}

/// How the words are sorted (A/B variants).
#[derive(Clone, Copy)]
#[allow(dead_code)] // the variants other than Runs: A/B only
pub(crate) enum WordSort {
    /// In-place MSD on the top bits when the words pass half the L2, then
    /// per bucket the DLSD (`pdq`: the standard sort up to 256 words).
    Roller { pdq: bool },
    /// The standard sort on all the words.
    Pdq,
    /// The 64-bit chain (`devour_sort`) on all the words.
    Devour,
    /// The 64-bit chain, ties by `local_group` (windows recomputed per group).
    DevourLocal,
    /// `DevourLocal` after `ordered_indices` (sorted, reversed, equal keys).
    DevourLocalOrd,
    /// `DevourLocalOrd` with the ties in place (`ties_in_place`).
    DevourInPlace,
    /// `DevourInPlace` after the head dictionary (`argsort_heads`).
    Heads,
    /// `Heads` after the key dictionary from `KEYS_MIN` keys.
    Keys,
    /// `Keys` after the merge of a few ascending runs (`argsort_runs`).
    Runs,
}

/// The argsort on words with the variable window (`64 - log2(n)` bits of
/// key above the index), sorted by `how`; ties by the whole keys.
pub(crate) fn argsort_words(bytes: &[u8], how: WordSort) -> Vec<u32> {
    let n = bytes.len() / KEY_BYTES;
    if n <= FUSED_SMALL {
        let mut idx: Vec<u32> = (0..n as u32).collect();
        sort_by_keys(bytes, &mut idx);
        return idx;
    }
    if matches!(
        how,
        WordSort::DevourLocalOrd
            | WordSort::DevourInPlace
            | WordSort::Heads
            | WordSort::Keys
            | WordSort::Runs
    ) {
        if let Some(idx) = ordered_indices(bytes) {
            return idx;
        }
    }
    if matches!(how, WordSort::Runs) {
        if let Some(idx) = argsort_runs(bytes) {
            return idx;
        }
    }
    if matches!(how, WordSort::Keys | WordSort::Runs) && n >= KEYS_MIN && keys_few_on_sample(bytes)
    {
        if let Some(idx) = argsort_key_dictionary(bytes) {
            return idx;
        }
    }
    if matches!(how, WordSort::Heads | WordSort::Keys | WordSort::Runs) {
        if let Some(idx) = argsort_heads(bytes) {
            return idx;
        }
    }
    let ib = index_bits(n);
    let d = if let WordSort::Roller { .. } = how { msd_bits(n) } else { 0 };
    let mut top = sample_top(bytes);
    let mut b = build_words(bytes, top, ib, d);
    if b.asc || b.diff == 0 {
        return (0..n as u32).collect();
    }
    if b.desc {
        return (0..n as u32).rev().collect();
    }
    let real = 127 - b.diff.leading_zeros();
    if real != top {
        top = real;
        b = build_words(bytes, top, ib, d);
    }
    let words = &mut b.words;
    match how {
        WordSort::Pdq => words.sort_unstable(),
        WordSort::Devour
        | WordSort::DevourLocal
        | WordSort::DevourLocalOrd
        | WordSort::DevourInPlace
        | WordSort::Heads
        | WordSort::Keys
        | WordSort::Runs => devour_sort(&mut words[..]),
        WordSort::Roller { pdq } => {
            let mut buf = Vec::new();
            if d == 0 {
                dlsd_bucket(words, &mut buf, ib, 64, pdq);
            } else {
                let starts = msd_in_place(words, d, &b.counts);
                for w in starts.windows(2) {
                    dlsd_bucket(&mut words[w[0]..w[1]], &mut buf, ib, 64 - d, pdq);
                }
            }
        },
    }
    if matches!(how, WordSort::DevourInPlace | WordSort::Heads | WordSort::Keys | WordSort::Runs) {
        ties_in_place(bytes, words, ib);
    } else {
        fix_ties_w(
            bytes,
            words,
            ib,
            matches!(how, WordSort::DevourLocal | WordSort::DevourLocalOrd),
        );
    }
    let low = (1u64 << ib) - 1;
    words.iter().map(|&w| (w & low) as u32).collect()
}

/// The indices of the 16-byte keys of `bytes` in ascending key order
/// (keys compared as bytes, like `memcmp`; equal keys in any order).
///
/// `bytes.len()` must be a multiple of 16 and the number of keys must fit
/// a `u32`.
///
/// ```
/// use voracious_radix_sort::voracious_argsort;
///
/// let keys: [[u8; 16]; 3] = [[9; 16], [1; 16], [5; 16]];
/// assert_eq!(voracious_argsort(keys.as_flattened()), vec![1, 2, 0]);
/// ```
pub fn voracious_argsort(bytes: &[u8]) -> Vec<u32> {
    assert!(bytes.len().is_multiple_of(KEY_BYTES), "voracious_argsort: not a multiple of 16 bytes");
    assert!(bytes.len() / KEY_BYTES <= u32::MAX as usize, "voracious_argsort: over 2^32 keys");
    argsort_words(bytes, WordSort::Runs)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn check(bytes: &[u8], idx: &[u32]) {
        let n = bytes.len() / KEY_BYTES;
        assert_eq!(idx.len(), n);
        let mut seen = vec![false; n];
        for &i in idx {
            assert!(!seen[i as usize]);
            seen[i as usize] = true;
        }
        for w in idx.windows(2) {
            assert!(key_at(bytes, w[0]) <= key_at(bytes, w[1]));
        }
    }

    /// Both engines on keys sharing long prefixes, equal keys, a few sizes.
    #[test]
    fn engines_sort() {
        let mut s = 0x9E37_79B9_7F4A_7C15u64;
        let mut next = || {
            s ^= s << 13;
            s ^= s >> 7;
            s ^= s << 17;
            s
        };
        for n in [0usize, 1, 2, 3, 65, 100, 1000, 5000, 70_000] {
            for shape in 0..7 {
                let mut keys: Vec<u128> = (0..n)
                    .map(|_| {
                        let r = (next() as u128) << 64 | next() as u128;
                        match shape {
                            0 => r,
                            1 => r & 0xFF, // equal prefixes, low bits vary
                            2 => (r & 0x3) << 100 | (r >> 80), // 4 prefixes, then random
                            3 => (r % 37) << 64 | (r >> 64), // 37 heads, random tails
                            4 => r % 7,    // few values
                            _ => r,
                        }
                    })
                    .collect();
                // 5: three ascending runs; 6: descending.
                if shape == 5 {
                    for c in keys.chunks_mut(n / 3 + 1) {
                        c.sort_unstable();
                    }
                } else if shape == 6 {
                    keys.sort_unstable_by(|a, b| b.cmp(a));
                }
                let bytes: Vec<u8> = keys.iter().flat_map(|k| k.to_be_bytes()).collect();
                check(&bytes, &argsort_fixed(&bytes));
                check(&bytes, &argsort_window(&bytes));
                check(&bytes, &argsort_fused(&bytes));
                for how in [
                    WordSort::Roller { pdq: false },
                    WordSort::Roller { pdq: true },
                    WordSort::Pdq,
                    WordSort::Devour,
                    WordSort::DevourLocal,
                    WordSort::DevourLocalOrd,
                    WordSort::DevourInPlace,
                    WordSort::Heads,
                    WordSort::Keys,
                    WordSort::Runs,
                ] {
                    check(&bytes, &argsort_words(&bytes, how));
                }
                check(&bytes, &voracious_argsort(&bytes));
            }
        }
    }
}
