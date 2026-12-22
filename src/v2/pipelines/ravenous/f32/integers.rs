//! Integer-valued keys (counts, ratings, grids of 0.5 / 0.25...): keys that
//! are integers once multiplied by 2^s (s from 0 to `GRID_MAX_SHIFT`) are
//! sorted as i32 integers (the integer chain's range and count paths), then
//! converted back exactly (Int 0..100 0.33-0.41 of the time at 500-10k, Grid
//! 0.30-0.61). Idea: blazing-radix `float_range` (Max Tikhomirov, crate
//! 0.1.0, 2026).

use super::{as_i32, total_order_key, ORDERED_TURNS};
use crate::v2::pipelines::devour::devour_sort;

/// Integer keys converted below this many keys (from 30k the chain's own
/// paths on the raw bits do better: Int 0..100 30k 1.27 converted).
const MAX_KEYS: usize = 1 << 14;

/// ARM: grids (a scale above 1) converted up to this many keys (Grid 30k
/// 0.31 of the time, Surface; on x86 the grids at 100k lost 1.54).
pub(super) const GRID_MAX_KEYS: usize =
    if cfg!(target_arch = "aarch64") { 1 << 17 } else { MAX_KEYS };

/// Span of the scaled sample always accepted (beyond: at most 4 per key).
const MAX_SPAN: usize = 1 << 16;

/// Largest scale tried: keys multiple of 2^-GRID_MAX_SHIFT.
const GRID_MAX_SHIFT: i32 = 4;

/// Sorts f32 raw bits that are all integers once scaled by a power of two,
/// in the float order; false (keys unchanged) when they are not.
pub(super) fn sort(b: &mut [u32]) -> bool {
    if b.len() < 64 || b.len() >= GRID_MAX_KEYS {
        return false;
    }
    let Some(scale) = gate(b) else { return false };
    // Past `MAX_KEYS`, grids only (integers stay with the chain).
    if b.len() >= MAX_KEYS && scale == 1.0 {
        return false;
    }
    let inv = 1.0 / scale;
    if !convert(b, scale, inv) {
        return false;
    }
    let s = as_i32(b);
    devour_sort(s);
    for k in s.iter_mut() {
        *k = ((*k as f32) * inv).to_bits() as i32;
    }
    true
}

/// The tests on a 64-key spread sample, copied once, each a loop without an
/// early exit (vectorised): 4 keys first (floats that are not integers fail
/// there), then the turns (ordered keys: the chain's runs path), then the
/// scale read from the bits (exponent and trailing zeros of the mantissa)
/// and the span from the floats' min / max. The scale, or None.
pub(super) fn gate(b: &[u32]) -> Option<f32> {
    let step = b.len() / 64;
    sample_shift((0..4).map(|i| b[i * step]))?;
    let mut v = [0u32; 64];
    for (i, x) in v.iter_mut().enumerate() {
        *x = total_order_key(b[i * step]);
    }
    let mut turns = 0u32;
    for i in 2..64 {
        turns += ((v[i - 2] < v[i - 1]) != (v[i - 1] < v[i])) as u32;
    }
    if turns as usize <= ORDERED_TURNS {
        return None;
    }
    let (mut bad, mut shift, mut emax) = (0u32, 0i32, 0i32);
    let (mut lo, mut hi) = (f32::INFINITY, f32::NEG_INFINITY);
    for i in 0..64 {
        let k = b[i * step];
        let zero = k << 1 == 0;
        let e = ((k >> 23) & 0xFF) as i32;
        let m = (k & 0x7F_FFFF) | 0x80_0000;
        let frac = 150 - e - m.trailing_zeros() as i32;
        bad |= ((k == 0x8000_0000) | (!zero & ((e == 0) | (e == 0xFF)))) as u32;
        shift = shift.max(if zero { 0 } else { frac });
        emax = emax.max(if zero { 0 } else { e });
        let f = f32::from_bits(k);
        lo = lo.min(f);
        hi = hi.max(f);
    }
    if bad != 0 || shift > GRID_MAX_SHIFT || emax - 127 + shift > 29 {
        return None;
    }
    let scale = (shift as f32).exp2();
    if (hi - lo) * scale > (4 * b.len()).max(MAX_SPAN) as f32 {
        return None;
    }
    Some(scale)
}

/// The smallest power of two (at most 2^GRID_MAX_SHIFT) making every key of
/// `keys` (raw bits) an integer within +-2^30, read from the bits (value =
/// m * 2^(e - 150): fraction bits = 150 - e - tz(m)), or None (-0.0, NaN,
/// infinity, subnormal, too many fraction bits or too large).
fn sample_shift(keys: impl Iterator<Item = u32>) -> Option<i32> {
    let mut shift = 0;
    for k in keys {
        if k << 1 == 0 {
            if k != 0 {
                return None;
            }
            continue;
        }
        let e = ((k >> 23) & 0xFF) as i32;
        if e == 0 || e == 0xFF {
            return None;
        }
        let m = (k & 0x7F_FFFF) | 0x80_0000;
        shift = shift.max(150 - e - m.trailing_zeros() as i32);
        if shift > GRID_MAX_SHIFT || e - 127 + shift > 29 {
            return None;
        }
    }
    Some(shift)
}

/// The keys converted to `key * scale` as i32, by blocks of 64 without a
/// branch (vectorised), each block checked as a whole from a copy: a block
/// that does not fit is restored and the blocks before it converted back
/// (exact both ways); false then, the keys as they were.
fn convert(b: &mut [u32], scale: f32, inv: f32) -> bool {
    let mut done = 0;
    while done < b.len() {
        let end = (done + 64).min(b.len());
        let block = &mut b[done..end];
        let mut copy = [0u32; 64];
        copy[..block.len()].copy_from_slice(block);
        let mut fit = true;
        for k in block.iter_mut() {
            let y = f32::from_bits(*k) * scale;
            let i = y as i32;
            fit &= (*k != 0x8000_0000) & (i as f32 == y) & (i.unsigned_abs() <= 1 << 30);
            *k = i as u32;
        }
        if !fit {
            block.copy_from_slice(&copy[..block.len()]);
            for k in &mut b[..done] {
                *k = ((*k as i32) as f32 * inv).to_bits();
            }
            return false;
        }
        done = end;
    }
    true
}
