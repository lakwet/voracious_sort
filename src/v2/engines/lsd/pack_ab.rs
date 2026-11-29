//! Dev only (feature `ab`): the user's packed digits on the library's LSD.
//! Each digit is made of the bits that vary only (up to two pieces), gathered
//! when its bucket is computed; the keys are never rewritten. Histograms,
//! passes, staging and the 11-bit / byte choice are the library's
//! (`wu32`), called with this digit instead of a plain window.

use super::digit::Digit;
use super::wu32::{hist_const, hist_stack, sort_digits, wide_aliased};
use super::{wide_max_32, MaybeUninit, LSD_MIN, SHORT_MAX, WIDE_MIN};

/// A packed digit: `(k >> s) & m`, or with a second piece
/// `((k >> s) & m) | ((k >> s2) & m2)` (`m2` already above the first).
#[derive(Clone, Copy, Default)]
pub(crate) struct Packed {
    s: u32,
    m: u32,
    s2: u32,
    m2: u32,
    two: bool,
}

impl Digit<u32> for Packed {
    #[inline(always)]
    fn get<const R: usize>(self, key: u32) -> usize {
        if self.two {
            (((key >> self.s) & self.m) | ((key >> self.s2) & self.m2)) as usize
        } else {
            // One piece: the bits above it in the window are equal in every
            // key (last digit) or its own.
            ((key >> self.s) as usize) & (R - 1)
        }
    }

    #[inline(always)]
    fn is_top<const R: usize>(self, bits: u32) -> bool {
        !self.two && self.s as usize + R.trailing_zeros() as usize >= bits as usize
    }

    #[inline(always)]
    fn shift(self) -> Option<u32> { (!self.two).then_some(self.s) }
}

/// Digits of `w` bits over the varying bits `mask`, lowest first, each of
/// at most two pieces; `None` when a digit would need more.
fn packed_digits(mask: u32, w: u32) -> Option<Vec<Packed>> {
    let next = |b: u32| b + (mask >> b).trailing_zeros();
    let run_len = |b: u32| (!(mask >> b)).trailing_zeros().min(32 - b);
    let (mut out, mut bit, mut left) = (Vec::new(), 0u32, mask.count_ones());
    while left > 0 {
        let want = left.min(w);
        let s = next(bit);
        let l1 = run_len(s).min(want);
        let mut d = Packed { s, m: ((1u64 << l1) - 1) as u32, ..Packed::default() };
        bit = s + l1;
        let mut took = l1;
        if took < want {
            let s2 = next(bit);
            let l2 = run_len(s2).min(want - took);
            d = Packed { s2: s2 - l1, m2: (((1u64 << l2) - 1) as u32) << l1, two: true, ..d };
            took += l2;
            bit = s2 + l2;
        }
        if took < want {
            return None;
        }
        out.push(d);
        left -= took;
    }
    Some(out)
}

/// Windows of `w` bits from bit 0 holding varying bits of `mask` (the
/// library LSD's passes).
fn plain_passes(mask: u32, w: u32) -> usize {
    let m = u32::MAX >> (32 - w);
    (0..32).step_by(w as usize).filter(|&s| (mask >> s) & m != 0).count()
}

/// 11-bit digits for `n` keys where the library's LSD would take them.
fn wide_for(n: usize, pop: u32) -> bool {
    (WIDE_MIN..=wide_max_32()).contains(&n) && pop.div_ceil(11) < pop.div_ceil(8)
}

/// The chain's LSD entry (the criterion as measured): digits of 11 bits
/// in the LSD's 11-bit size range, else bytes; packed digits (or plain ones
/// from the lowest varying bit) fewer than the windows from bit 0.
pub(crate) fn saves_at_lsd(mask: u32, n: usize) -> bool {
    let w = if (WIDE_MIN..=wide_max_32()).contains(&n) { 11 } else { 8 };
    let span = (32 - mask.leading_zeros() - mask.trailing_zeros()).div_ceil(w) as usize;
    let packed = packed_digits(mask, w).map_or(span, |d| d.len().min(span));
    packed < plain_passes(mask, w)
}

/// Passes of the packed LSD on `mask` for `n` keys when fewer than plain
/// digits from the lowest to the highest varying bit (the DLSD's own,
/// which skips the low constant bits), `None` otherwise.
pub(crate) fn saves_vs_span(mask: u32, n: usize) -> Option<usize> {
    let w = if wide_for(n, mask.count_ones()) { 11 } else { 8 };
    let packed = packed_digits(mask, w)?.len();
    let span = 32 - mask.leading_zeros() - mask.trailing_zeros();
    (packed < span.div_ceil(w) as usize).then_some(packed)
}

/// Sorts encoded (unsigned order) `keys` whose varying bits are `mask`,
/// output decoded by the identity (u32 keys).
pub(crate) fn lsd(keys: &mut [u32], mask: u32) {
    if mask == 0 {
        return;
    }
    if keys.len() <= LSD_MIN {
        keys.sort_unstable();
        return;
    }
    let mut buffer = Vec::new();
    let pop = mask.count_ones();
    if wide_for(keys.len(), pop) {
        if let Some(d) = packed_digits(mask, 11) {
            if sort_wide(keys, &d, &mut buffer) {
                return;
            }
        }
    }
    match packed_digits(mask, 8) {
        Some(d) => sort_bytes(keys, &d, &mut buffer),
        None => super::wu32::lsd(keys),
    }
}

/// Bit `t` set: digit `t` has two pieces.
fn two_mask(d: &[Packed]) -> u8 {
    d.iter().enumerate().fold(0u8, |m, (t, x)| m | ((x.two as u8) << t))
}

/// Digit `t` for the histograms: its form fixed at compile time by `PKM`.
#[inline(always)]
fn at<const PKM: u8>(d: &[Packed], t: usize) -> Packed {
    Packed { two: (PKM >> t) & 1 == 1, ..d[t] }
}

macro_rules! by_shape {
    ($f:ident, $keys:expr, $d:expr, $buf:expr; $($k:literal: $($m:literal)*;)*) => {
        match ($d.len(), two_mask($d)) {
            $($(($k, $m) => $f::<$k, $m>($keys, $d, $buf),)*)*
            _ => unreachable!(),
        }
    };
}

/// 11-bit packed digits; `false` (nothing done) if a pass is aliased.
fn sort_wide(keys: &mut [u32], d: &[Packed], buf: &mut Vec<MaybeUninit<u32>>) -> bool {
    by_shape!(wide_k, keys, d, buf; 1: 0 1; 2: 0 1 2 3; 3: 0 1 2 3 4 5 6 7;)
}

fn wide_k<const K: usize, const PKM: u8>(
    keys: &mut [u32],
    d: &[Packed],
    buf: &mut Vec<MaybeUninit<u32>>,
) -> bool {
    let mut tables = hist_const::<u32, 2048, K, 2, false, _, _>(keys, |t| at::<PKM>(d, t));
    if wide_aliased(&tables, keys.len()) {
        return false;
    }
    sort_digits::<u32, 2048, false, Packed>(keys, d, &mut tables, buf);
    true
}

/// Packed byte digits.
fn sort_bytes(keys: &mut [u32], d: &[Packed], buf: &mut Vec<MaybeUninit<u32>>) {
    by_shape!(bytes_k, keys, d, buf;
        1: 0 1; 2: 0 1 2 3; 3: 0 1 2 3 4 5 6 7; 4: 0 1 2 3 4 5 6 7 8 9 10 11 12 13 14 15;)
}

fn bytes_k<const K: usize, const PKM: u8>(
    keys: &mut [u32],
    d: &[Packed],
    buf: &mut Vec<MaybeUninit<u32>>,
) {
    if keys.len() < SHORT_MAX {
        let mut tables = hist_stack::<u32, K, false, _, _>(keys, |t| at::<PKM>(d, t));
        sort_digits::<u32, 256, false, Packed>(keys, d, &mut tables, buf);
    } else {
        let mut tables = hist_const::<u32, 256, K, 4, false, _, _>(keys, |t| at::<PKM>(d, t));
        sort_digits::<u32, 256, false, Packed>(keys, d, &mut tables, buf);
    }
}
