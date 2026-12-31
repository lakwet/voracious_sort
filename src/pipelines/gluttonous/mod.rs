//! Argsort: the indices of the keys in sorted order, the keys untouched.
//!
//! The keys come as bytes, 16 per key (GUID / UUID columns, Arrow's
//! `FixedSizeBinary(16)`), compared as bytes: each key is read as a
//! big-endian `u128`. The indices are `u32`.
//!
//! The engine (`argsort_words`): the window of the key from its highest varying bit, as
//! wide as the index leaves (`64 - log2(n)` bits: 51 at 8192 keys), above
//! the index in one `u64` (`(window << ib) | index`); the words sorted by the
//! 64-bit chain, then each group of equal windows sorted on its own next
//! window, or by the whole keys when small. Before it: ordered keys, a few
//! ascending runs, few distinct keys, few distinct heads.

use crate::detectors::special::few_probe_budget;
use crate::pipelines::devour::devour_sort;
use std::convert::TryInto;

/// Bytes per key.
pub const KEY_BYTES: usize = 16;

/// The key at `i`: its 16 bytes, big-endian.
#[inline(always)]
fn key_at(bytes: &[u8], i: u32) -> u128 {
    let o = i as usize * KEY_BYTES;
    u128::from_be_bytes(bytes[o..o + KEY_BYTES].try_into().unwrap())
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
/// Keys sampled to choose the window before the words are built
/// (`sample_top`).
const SAMPLE: usize = 256;

/// Below this, the pairs (key, index) by the standard sort.
const FUSED_SMALL: usize = 64;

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
/// varying bits and the order.
struct Built {
    words: Vec<u64>,
    diff: u128,
    asc: bool,
    desc: bool,
}

/// The read of the bytes: words of the window at `top` (`64 - ib` bits).
fn build_words(bytes: &[u8], top: u32, ib: u32) -> Built {
    let n = bytes.len() / KEY_BYTES;
    let w = 64 - ib;
    let mut words = Vec::with_capacity(n);
    let first = key_at(bytes, 0);
    let (mut diff, mut asc, mut desc, mut prev) = (0u128, true, true, first);
    for (k, c) in bytes.as_chunks::<KEY_BYTES>().0.iter().enumerate() {
        let key = u128::from_be_bytes(*c);
        diff |= key ^ first;
        asc &= prev <= key;
        desc &= prev >= key;
        prev = key;
        words.push(window_w(key, top, w) << ib | k as u64);
    }
    Built { words, diff, asc, desc }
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

/// Groups up to this size by insertion on their whole keys.
const GROUP_INSERTION: usize = 32;

/// Groups up to this size: their words by the standard sort (beyond, the
/// 64-bit chain).
const PDQ_MAX: usize = 256;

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
    let mut probes = few_probe_budget(keys.len(), HEAD_SLOTS);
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
            // Heads that all fall on a few slots: given up rather than searched one by one.
            probes = probes.checked_sub(1)?;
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
    let mut probes = few_probe_budget(n, KEY_SLOTS);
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
            // As the heads.
            probes = probes.checked_sub(1)?;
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

/// The argsort on words with the variable window (`64 - log2(n)` bits of
/// key above the index), after the shapes settled without it; ties by the
/// next windows and the whole keys (`ties_in_place`).
fn argsort_words(bytes: &[u8]) -> Vec<u32> {
    let n = bytes.len() / KEY_BYTES;
    if n <= FUSED_SMALL {
        let mut idx: Vec<u32> = (0..n as u32).collect();
        sort_by_keys(bytes, &mut idx);
        return idx;
    }
    if let Some(idx) = ordered_indices(bytes) {
        return idx;
    }
    if let Some(idx) = argsort_runs(bytes) {
        return idx;
    }
    if n >= KEYS_MIN && keys_few_on_sample(bytes) {
        if let Some(idx) = argsort_key_dictionary(bytes) {
            return idx;
        }
    }
    if let Some(idx) = argsort_heads(bytes) {
        return idx;
    }
    let ib = index_bits(n);
    let mut top = sample_top(bytes);
    let mut b = build_words(bytes, top, ib);
    if b.asc || b.diff == 0 {
        return (0..n as u32).collect();
    }
    if b.desc {
        return (0..n as u32).rev().collect();
    }
    let real = 127 - b.diff.leading_zeros();
    if real != top {
        top = real;
        b = build_words(bytes, top, ib);
    }
    let words = &mut b.words;
    devour_sort(&mut words[..]);
    ties_in_place(bytes, words, ib);
    let low = (1u64 << ib) - 1;
    words.iter().map(|&w| (w & low) as u32).collect()
}

/// The indices of the 16-byte keys of `bytes` in ascending key order
/// (keys compared as bytes, like `memcmp`; equal keys in any order).
///
/// `bytes.len()` must be a multiple of 16 and the number of keys must fit
/// a `u32`.
pub(crate) fn argsort(bytes: &[u8]) -> Vec<u32> {
    assert!(bytes.len().is_multiple_of(KEY_BYTES), "argsort: not a multiple of 16 bytes");
    assert!(bytes.len() / KEY_BYTES <= u32::MAX as usize, "argsort: over 2^32 keys");
    argsort_words(bytes)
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

    /// Few keys, or few first words, that all hash to the same slot: the tables give up (they
    /// searched slot after slot, 2000 of them per key), and the argsort is right.
    #[test]
    fn tables_give_up_on_colliding_keys() {
        // The hash multiplies by an odd constant: times its inverse, `j` comes out, and its
        // high bits are 0.
        let odd = 0x9E37_79B9_7F4A_7C15u64;
        let inverse =
            (0..6).fold(odd, |x: u64, _| x.wrapping_mul(2u64.wrapping_sub(odd.wrapping_mul(x))));
        assert_eq!(odd.wrapping_mul(inverse), 1);
        let n = 1 << 16;
        let of = |key: &dyn Fn(u64) -> u128, values: u64| -> Vec<u8> {
            (0..n as u64).flat_map(|i| key(i * 7919 % values).to_be_bytes()).collect()
        };
        let whole = of(&|j| u128::from(j.rotate_left(29)) << 64 | u128::from(j), 4096);
        assert!(argsort_key_dictionary(&whole).is_none());
        let heads = of(&|j| u128::from(inverse.wrapping_mul(j)) << 64, 500);
        assert!(heads_of(&heads).is_none());
        // As many keys and first words that do not collide.
        assert!(argsort_key_dictionary(&of(&|j| u128::from(j) << 64, 4096)).is_some());
        assert!(heads_of(&of(&|j| u128::from(j) << 64, 500)).is_some());
        for bytes in [&whole, &heads] {
            check(bytes, &argsort(bytes));
        }
    }

    /// Keys sharing long prefixes, equal keys, runs, a few sizes.
    #[test]
    fn argsort_sorts_the_indices() {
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
                check(&bytes, &argsort(&bytes));
            }
        }
    }
}
