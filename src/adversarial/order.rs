//! Against the order checks (`inspect/presorted.rs`: the ends, the probe
//! pairs, the vector reverse check; `near_sorted`'s repair; the runs) and
//! the probes of the short chains (`few_probes`, `probe8`, `probe18`):
//! shapes one key or one block breaks, and values placed exactly where the
//! probes read.

use super::{mask, Rng};

/// Shapes that one key or one block breaks: sorted but the last key (the
/// smallest), reversed but one key, all equal but one key at the end, two
/// values alternating by blocks of 4 / 16, few values plus one key past the
/// sample, runs broken at one key. Attacks the order checks, the run
/// detection and the few-values tests (a guess confirmed on a sample).
pub fn one_breaks(n: usize, width: u32, seed: u64) -> Vec<(&'static str, Vec<u128>)> {
    if n < 2 {
        return Vec::new();
    }
    let mut r = Rng(seed | 1);
    let m = mask(width);
    let mut sorted: Vec<u128> = (0..n).map(|_| r.below(m) & m).collect();
    sorted.sort_unstable();
    let mut out = Vec::new();
    let mut a = sorted.clone();
    a[n - 1] = 0;
    out.push(("sorted but last", a));
    let mut a: Vec<u128> = sorted.iter().rev().copied().collect();
    a.swap((n - 1) / 2, (n - 1) / 2 + 1);
    out.push(("reversed but one", a));
    let v = r.below(m) & m;
    let mut a = vec![v; n];
    a[n - 1] = v ^ 1;
    out.push(("equal but last", a));
    for block in [4usize, 16] {
        let (x, y) = (r.below(m) & m, r.below(m) & m);
        out.push((
            "alternating blocks",
            (0..n).map(|i| if (i / block) % 2 == 0 { x } else { y }).collect(),
        ));
    }
    for few in [2u128, 4, 16, 255, 256, 257] {
        let mut a: Vec<u128> = (0..n).map(|_| r.below(few.min(m))).collect();
        a[n - 2] = m;
        out.push(("few plus one", a));
    }
    let run = 37.min(n);
    let mut a: Vec<u128> = (0..n).map(|i| (i / run) as u128 & m).collect();
    a[n / 2] = m;
    out.push(("runs broken", a));
    out
}

/// A descending array with one ascending pair next to a vector block's
/// edge (offsets 1, B - 1, B and B + 1 from either end, B = 8, 16 and 32)
/// or at a probe point `k * ((n - 1) / 32)`. Attacks the vector reverse
/// check (its first and last blocks, the probes) and the reversal it
/// undoes on a miss.
pub fn desc_broken_at_block(n: usize, width: u32, seed: u64) -> Vec<(&'static str, Vec<u128>)> {
    if n < 4 {
        return Vec::new();
    }
    let mut r = Rng(seed | 1);
    let m = mask(width);
    let mut desc: Vec<u128> = (0..n).map(|_| r.below(m) & m).collect();
    desc.sort_unstable_by(|a, b| b.cmp(a));
    desc.dedup();
    while desc.len() < n {
        let last = *desc.last().unwrap();
        desc.push(last);
    }
    let mut at: Vec<usize> = Vec::new();
    for b in [8usize, 16, 32] {
        for o in [1, b - 1, b, b + 1] {
            at.push(o);
            at.push(n.saturating_sub(o + 1));
        }
    }
    at.push(5 * ((n - 1) / 32));
    let mut out = Vec::new();
    for i in at {
        if i + 1 < n {
            let mut a = desc.clone();
            a.swap(i, i + 1);
            out.push(("descending broken at a block", a));
        }
    }
    out
}

/// Sorted keys with `n / 40` isolated swaps of neighbours, then 8 keys
/// misplaced in the last 64. Attacks the repair of nearly sorted arrays
/// (`repair_nearly_sorted_with`): it sets misplaced keys aside up to its
/// limit and gives up late, after a full pass.
pub fn late_give_up(n: usize, width: u32, seed: u64) -> Vec<(&'static str, Vec<u128>)> {
    if n < 128 {
        return Vec::new();
    }
    let mut r = Rng(seed | 1);
    let m = mask(width);
    let mut a: Vec<u128> = (0..n).map(|_| r.below(m) & m).collect();
    a.sort_unstable();
    for _ in 0..n / 40 {
        let i = r.next() as usize % (n - 64);
        a.swap(i, i + 1);
    }
    for j in 0..8 {
        let i = n - 64 + 8 * j;
        let to = r.next() as usize % (n - 64);
        a.swap(i, to);
    }
    vec![("late give-up", a)]
}

/// 2 to 4 values at the 8 probes `i * (n - 1) / 7` and at the 18 probes of
/// the 16-bit short sort (the first 16, the middle, the last), random keys
/// everywhere else. Attacks the short chains' probes (`few_probes`,
/// `probe8`, `probe18`: few values seen, a sort chosen for them).
pub fn probe_plants(n: usize, width: u32, seed: u64) -> Vec<(&'static str, Vec<u128>)> {
    if n < 32 {
        return Vec::new();
    }
    let mut r = Rng(seed | 1);
    let m = mask(width);
    let mut out = Vec::new();
    for few in [2u128, 4] {
        let values: Vec<u128> = (0..few).map(|_| r.below(m) & m).collect();
        let mut a: Vec<u128> = (0..n).map(|_| r.below(m) & m).collect();
        for i in 0..8 {
            a[i * (n - 1) / 7] = values[i % few as usize];
        }
        out.push(("probes planted", a));
        let mut a: Vec<u128> = (0..n).map(|_| r.below(m) & m).collect();
        for i in (0..16).chain([n / 2, n - 1]) {
            a[i] = values[i % few as usize];
        }
        out.push(("probes 18 planted", a));
    }
    out
}

/// A nearly sorted array (sorted keys, then the pair at every other probe
/// point `k * ((n - 1) / 32)` swapped), so the probe pairs come out balanced
/// between ascending and descending. Attacks the repair's gate
/// (`repair_nearly_sorted_clear`: one direction three times the other) on a
/// shape it should take.
pub fn balanced_probes(n: usize, width: u32, seed: u64) -> Vec<(&'static str, Vec<u128>)> {
    if n < 66 {
        return Vec::new();
    }
    let mut r = Rng(seed | 1);
    let m = mask(width);
    let mut a: Vec<u128> = (0..n).map(|_| r.below(m) & m).collect();
    a.sort_unstable();
    let step = (n - 1) / 32;
    for k in (0..32).step_by(2) {
        a.swap(k * step, k * step + 1);
    }
    vec![("balanced probes", a)]
}

/// Floats ordered across zero at the 64 positions the floats' order test
/// reads (`i * (n / 64)`, `ravenous::order`), random bit patterns elsewhere
/// (NaNs and infinities among them): the test takes the array as nearly
/// ordered and flips it for nothing, its chain then sorting random keys.
/// Bit patterns of f32 (width 32) or f64 (width 64); none for other widths.
pub fn float_order_plant(n: usize, width: u32, seed: u64) -> Vec<(&'static str, Vec<u128>)> {
    if !(width == 32 || width == 64) || n < 64 {
        return Vec::new();
    }
    let mut r = Rng(seed | 1);
    let m = mask(width);
    let mut a: Vec<u128> = (0..n).map(|_| r.below(m) & m).collect();
    for i in 0..64 {
        let x = i as f64 - 31.5;
        let bits = if width == 32 { (x as f32).to_bits() as u128 } else { x.to_bits() as u128 };
        a[i * (n / 64)] = bits;
    }
    vec![("float order plant", a)]
}

/// Floats ascending in the floats' order across zero (the first key
/// negative) over `n / 2 - 1` keys, random bit patterns after: the prefix
/// scan of the tail-first step (`ravenous::order::tail_first`) reads half
/// the array and stops one key short of its rule, the chain then sorting
/// everything. Bit patterns of f32 (width 32) or f64 (width 64); none for
/// other widths or under 4 keys.
pub fn float_half_prefix(n: usize, width: u32, seed: u64) -> Vec<(&'static str, Vec<u128>)> {
    if !(width == 32 || width == 64) || n < 4 {
        return Vec::new();
    }
    let mut r = Rng(seed | 1);
    let m = mask(width);
    let mut a: Vec<u128> = (0..n).map(|_| r.below(m) & m).collect();
    let p = n / 2 - 1;
    for (i, x) in a[..p].iter_mut().enumerate() {
        let v = i as f64 - (p / 2) as f64 - 0.5;
        *x = if width == 32 { (v as f32).to_bits() as u128 } else { v.to_bits() as u128 };
    }
    // The key after the prefix below its last one: the prefix ends there.
    let below = -(n as f64);
    a[p] = if width == 32 { (below as f32).to_bits() as u128 } else { below.to_bits() as u128 };
    vec![("float half prefix", a)]
}
