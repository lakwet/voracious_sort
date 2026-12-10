//! The packed digits (the user's idea) on the library's LSD.
//! Each digit is made of the bits that vary only (up to two pieces), gathered
//! when its bucket is computed; the keys are never rewritten. Histograms,
//! passes, staging and the 11-bit / byte choice are the library's (`wu32`,
//! `wu64`), called with this digit instead of a plain window.

use super::digit::Digit;
use super::{wide_max_32, MaybeUninit, LSD_MIN, SHORT_MAX, WIDE_MIN};

macro_rules! packed_lsd {
    ($m:ident, $uint:ty, $w:ident) => {
        pub(crate) mod $m {
            use super::super::$w::{hist_const, hist_stack, sort_digits, wide_aliased};
            use super::*;

            const BITS: u32 = <$uint>::BITS;

            /// A packed digit: `(k >> s) & m`, or with a second piece
            /// `((k >> s) & m) | ((k >> s2) & m2)` (`m2` already above the first).
            #[derive(Clone, Copy, Default)]
            pub(crate) struct Packed {
                s: u32,
                m: $uint,
                s2: u32,
                m2: $uint,
                two: bool,
            }

            impl Digit<$uint> for Packed {
                #[inline(always)]
                fn get<const R: usize>(self, key: $uint) -> usize {
                    if self.two {
                        (((key >> self.s) & self.m) | ((key >> self.s2) & self.m2)) as usize
                    } else {
                        // One piece: the bits above it in the window are equal in
                        // every key (last digit) or its own.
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

            /// `l` low bits set.
            #[inline(always)]
            fn ones(l: u32) -> $uint {
                if l >= BITS {
                    <$uint>::MAX
                } else {
                    ((1 as $uint) << l) - 1
                }
            }

            /// Digits of `w` bits over the varying bits `mask`, lowest first, each
            /// of at most two pieces; `None` when a digit would need more.
            fn packed_digits(mask: $uint, w: u32) -> Option<Vec<Packed>> {
                let next = |b: u32| b + (mask >> b).trailing_zeros();
                let run_len = |b: u32| (!(mask >> b)).trailing_zeros().min(BITS - b);
                let (mut out, mut bit, mut left) = (Vec::new(), 0u32, mask.count_ones());
                while left > 0 {
                    let want = left.min(w);
                    let s = next(bit);
                    let l1 = run_len(s).min(want);
                    let mut d = Packed { s, m: ones(l1), ..Packed::default() };
                    bit = s + l1;
                    let mut took = l1;
                    if took < want {
                        let s2 = next(bit);
                        let l2 = run_len(s2).min(want - took);
                        d = Packed { s2: s2 - l1, m2: ones(l2) << l1, two: true, ..d };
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

            /// Windows of `w` bits from bit 0 holding varying bits of `mask`
            /// (the library LSD's passes).
            #[allow(dead_code)]
            fn plain_passes(mask: $uint, w: u32) -> usize {
                let m = ones(w);
                (0..BITS).step_by(w as usize).filter(|&s| (mask >> s) & m != 0).count()
            }

            /// 11-bit digits for `n` keys where the library's LSD could take them.
            fn wide_for(n: usize, pop: u32) -> bool {
                n >= WIDE_MIN
                    && (BITS == 64 || n <= wide_max_32())
                    && pop.div_ceil(11) < pop.div_ceil(8)
            }

            /// The chain's LSD entry (the criterion as measured): digits of 11 bits
            /// in the LSD's 11-bit size range, else bytes; packed digits (or plain
            /// ones from the lowest varying bit) fewer than the windows from bit 0.
            #[allow(dead_code)]
            pub(crate) fn saves_at_lsd(mask: $uint, n: usize) -> bool {
                let w = if n >= WIDE_MIN && (BITS == 64 || n <= wide_max_32()) { 11 } else { 8 };
                let span =
                    (BITS - mask.leading_zeros() - mask.trailing_zeros()).div_ceil(w) as usize;
                let packed = packed_digits(mask, w).map_or(span, |d| d.len().min(span));
                packed < plain_passes(mask, w)
            }

            /// Passes of the packed LSD on `mask` for `n` keys when fewer than plain
            /// digits from the lowest to the highest varying bit (the DLSD's own,
            /// which skips the low constant bits), `None` otherwise.
            #[allow(dead_code)]
            pub(crate) fn saves_vs_span(mask: $uint, n: usize) -> Option<usize> {
                let w = if wide_for(n, mask.count_ones()) { 11 } else { 8 };
                let packed = packed_digits(mask, w)?.len();
                let span = BITS - mask.leading_zeros() - mask.trailing_zeros();
                (packed < span.div_ceil(w) as usize).then_some(packed)
            }

            /// Sorts encoded (unsigned order) `keys` whose varying bits are
            /// `mask`; `false` (nothing done) when no packed shape applies.
            pub(crate) fn lsd(keys: &mut [$uint], mask: $uint) -> bool {
                if mask == 0 {
                    return true;
                }
                if keys.len() <= LSD_MIN {
                    keys.sort_unstable();
                    return true;
                }
                let mut buffer = Vec::new();
                if wide_for(keys.len(), mask.count_ones()) {
                    if let Some(d) = packed_digits(mask, 11) {
                        if sort_wide(keys, &d, &mut buffer) == Some(true) {
                            return true;
                        }
                    }
                }
                match packed_digits(mask, 8) {
                    Some(d) => sort_bytes(keys, &d, &mut buffer).is_some(),
                    None => false,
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

            /// 11-bit packed digits; `Some(false)` if a pass is aliased, `None`
            /// for a shape not compiled.
            fn sort_wide(
                keys: &mut [$uint],
                d: &[Packed],
                buf: &mut Vec<MaybeUninit<$uint>>,
            ) -> Option<bool> {
                match (d.len(), two_mask(d)) {
                    (1, 0) => Some(wide_k::<1, 0>(keys, d, buf)),
                    (1, 1) => Some(wide_k::<1, 1>(keys, d, buf)),
                    (2, 0) => Some(wide_k::<2, 0>(keys, d, buf)),
                    (2, 1) => Some(wide_k::<2, 1>(keys, d, buf)),
                    (2, 2) => Some(wide_k::<2, 2>(keys, d, buf)),
                    (2, 3) => Some(wide_k::<2, 3>(keys, d, buf)),
                    (3, 0) => Some(wide_k::<3, 0>(keys, d, buf)),
                    (3, 1) => Some(wide_k::<3, 1>(keys, d, buf)),
                    (3, 2) => Some(wide_k::<3, 2>(keys, d, buf)),
                    (3, 4) => Some(wide_k::<3, 4>(keys, d, buf)),
                    (3, 3) => Some(wide_k::<3, 3>(keys, d, buf)),
                    (3, 5) => Some(wide_k::<3, 5>(keys, d, buf)),
                    (3, 6) => Some(wide_k::<3, 6>(keys, d, buf)),
                    (4, 0) => Some(wide_k::<4, 0>(keys, d, buf)),
                    (4, 1) => Some(wide_k::<4, 1>(keys, d, buf)),
                    (4, 2) => Some(wide_k::<4, 2>(keys, d, buf)),
                    (4, 4) => Some(wide_k::<4, 4>(keys, d, buf)),
                    (4, 8) => Some(wide_k::<4, 8>(keys, d, buf)),
                    (4, 3) => Some(wide_k::<4, 3>(keys, d, buf)),
                    (4, 5) => Some(wide_k::<4, 5>(keys, d, buf)),
                    (4, 9) => Some(wide_k::<4, 9>(keys, d, buf)),
                    (4, 6) => Some(wide_k::<4, 6>(keys, d, buf)),
                    (4, 10) => Some(wide_k::<4, 10>(keys, d, buf)),
                    (4, 12) => Some(wide_k::<4, 12>(keys, d, buf)),
                    (5, 0) => Some(wide_k::<5, 0>(keys, d, buf)),
                    (5, 1) => Some(wide_k::<5, 1>(keys, d, buf)),
                    (5, 2) => Some(wide_k::<5, 2>(keys, d, buf)),
                    (5, 4) => Some(wide_k::<5, 4>(keys, d, buf)),
                    (5, 8) => Some(wide_k::<5, 8>(keys, d, buf)),
                    (5, 16) => Some(wide_k::<5, 16>(keys, d, buf)),
                    (5, 3) => Some(wide_k::<5, 3>(keys, d, buf)),
                    (5, 5) => Some(wide_k::<5, 5>(keys, d, buf)),
                    (5, 9) => Some(wide_k::<5, 9>(keys, d, buf)),
                    (5, 17) => Some(wide_k::<5, 17>(keys, d, buf)),
                    (5, 6) => Some(wide_k::<5, 6>(keys, d, buf)),
                    (5, 10) => Some(wide_k::<5, 10>(keys, d, buf)),
                    (5, 18) => Some(wide_k::<5, 18>(keys, d, buf)),
                    (5, 12) => Some(wide_k::<5, 12>(keys, d, buf)),
                    (5, 20) => Some(wide_k::<5, 20>(keys, d, buf)),
                    (5, 24) => Some(wide_k::<5, 24>(keys, d, buf)),
                    (6, 0) => Some(wide_k::<6, 0>(keys, d, buf)),
                    (6, 1) => Some(wide_k::<6, 1>(keys, d, buf)),
                    (6, 2) => Some(wide_k::<6, 2>(keys, d, buf)),
                    (6, 4) => Some(wide_k::<6, 4>(keys, d, buf)),
                    (6, 8) => Some(wide_k::<6, 8>(keys, d, buf)),
                    (6, 16) => Some(wide_k::<6, 16>(keys, d, buf)),
                    (6, 32) => Some(wide_k::<6, 32>(keys, d, buf)),
                    (6, 3) => Some(wide_k::<6, 3>(keys, d, buf)),
                    (6, 5) => Some(wide_k::<6, 5>(keys, d, buf)),
                    (6, 9) => Some(wide_k::<6, 9>(keys, d, buf)),
                    (6, 17) => Some(wide_k::<6, 17>(keys, d, buf)),
                    (6, 33) => Some(wide_k::<6, 33>(keys, d, buf)),
                    (6, 6) => Some(wide_k::<6, 6>(keys, d, buf)),
                    (6, 10) => Some(wide_k::<6, 10>(keys, d, buf)),
                    (6, 18) => Some(wide_k::<6, 18>(keys, d, buf)),
                    (6, 34) => Some(wide_k::<6, 34>(keys, d, buf)),
                    (6, 12) => Some(wide_k::<6, 12>(keys, d, buf)),
                    (6, 20) => Some(wide_k::<6, 20>(keys, d, buf)),
                    (6, 36) => Some(wide_k::<6, 36>(keys, d, buf)),
                    (6, 24) => Some(wide_k::<6, 24>(keys, d, buf)),
                    (6, 40) => Some(wide_k::<6, 40>(keys, d, buf)),
                    (6, 48) => Some(wide_k::<6, 48>(keys, d, buf)),
                    _ => None,
                }
            }

            fn wide_k<const K: usize, const PKM: u8>(
                keys: &mut [$uint],
                d: &[Packed],
                buf: &mut Vec<MaybeUninit<$uint>>,
            ) -> bool {
                let mut tables =
                    hist_const::<u32, 2048, K, 2, false, _, _>(keys, |t| at::<PKM>(d, t));
                if wide_aliased(&tables, keys.len()) {
                    return false;
                }
                sort_digits::<u32, 2048, false, Packed>(keys, d, &mut tables, buf);
                true
            }

            /// Packed byte digits; `None` for a shape not compiled.
            fn sort_bytes(
                keys: &mut [$uint],
                d: &[Packed],
                buf: &mut Vec<MaybeUninit<$uint>>,
            ) -> Option<()> {
                match (d.len(), two_mask(d)) {
                    (1, 0) => Some(bytes_k::<1, 0>(keys, d, buf)),
                    (1, 1) => Some(bytes_k::<1, 1>(keys, d, buf)),
                    (2, 0) => Some(bytes_k::<2, 0>(keys, d, buf)),
                    (2, 1) => Some(bytes_k::<2, 1>(keys, d, buf)),
                    (2, 2) => Some(bytes_k::<2, 2>(keys, d, buf)),
                    (2, 3) => Some(bytes_k::<2, 3>(keys, d, buf)),
                    (3, 0) => Some(bytes_k::<3, 0>(keys, d, buf)),
                    (3, 1) => Some(bytes_k::<3, 1>(keys, d, buf)),
                    (3, 2) => Some(bytes_k::<3, 2>(keys, d, buf)),
                    (3, 4) => Some(bytes_k::<3, 4>(keys, d, buf)),
                    (3, 3) => Some(bytes_k::<3, 3>(keys, d, buf)),
                    (3, 5) => Some(bytes_k::<3, 5>(keys, d, buf)),
                    (3, 6) => Some(bytes_k::<3, 6>(keys, d, buf)),
                    (4, 0) => Some(bytes_k::<4, 0>(keys, d, buf)),
                    (4, 1) => Some(bytes_k::<4, 1>(keys, d, buf)),
                    (4, 2) => Some(bytes_k::<4, 2>(keys, d, buf)),
                    (4, 4) => Some(bytes_k::<4, 4>(keys, d, buf)),
                    (4, 8) => Some(bytes_k::<4, 8>(keys, d, buf)),
                    (4, 3) => Some(bytes_k::<4, 3>(keys, d, buf)),
                    (4, 5) => Some(bytes_k::<4, 5>(keys, d, buf)),
                    (4, 9) => Some(bytes_k::<4, 9>(keys, d, buf)),
                    (4, 6) => Some(bytes_k::<4, 6>(keys, d, buf)),
                    (4, 10) => Some(bytes_k::<4, 10>(keys, d, buf)),
                    (4, 12) => Some(bytes_k::<4, 12>(keys, d, buf)),
                    (5, 0) => Some(bytes_k::<5, 0>(keys, d, buf)),
                    (5, 1) => Some(bytes_k::<5, 1>(keys, d, buf)),
                    (5, 2) => Some(bytes_k::<5, 2>(keys, d, buf)),
                    (5, 4) => Some(bytes_k::<5, 4>(keys, d, buf)),
                    (5, 8) => Some(bytes_k::<5, 8>(keys, d, buf)),
                    (5, 16) => Some(bytes_k::<5, 16>(keys, d, buf)),
                    (5, 3) => Some(bytes_k::<5, 3>(keys, d, buf)),
                    (5, 5) => Some(bytes_k::<5, 5>(keys, d, buf)),
                    (5, 9) => Some(bytes_k::<5, 9>(keys, d, buf)),
                    (5, 17) => Some(bytes_k::<5, 17>(keys, d, buf)),
                    (5, 6) => Some(bytes_k::<5, 6>(keys, d, buf)),
                    (5, 10) => Some(bytes_k::<5, 10>(keys, d, buf)),
                    (5, 18) => Some(bytes_k::<5, 18>(keys, d, buf)),
                    (5, 12) => Some(bytes_k::<5, 12>(keys, d, buf)),
                    (5, 20) => Some(bytes_k::<5, 20>(keys, d, buf)),
                    (5, 24) => Some(bytes_k::<5, 24>(keys, d, buf)),
                    (6, 0) => Some(bytes_k::<6, 0>(keys, d, buf)),
                    (6, 1) => Some(bytes_k::<6, 1>(keys, d, buf)),
                    (6, 2) => Some(bytes_k::<6, 2>(keys, d, buf)),
                    (6, 4) => Some(bytes_k::<6, 4>(keys, d, buf)),
                    (6, 8) => Some(bytes_k::<6, 8>(keys, d, buf)),
                    (6, 16) => Some(bytes_k::<6, 16>(keys, d, buf)),
                    (6, 32) => Some(bytes_k::<6, 32>(keys, d, buf)),
                    (6, 3) => Some(bytes_k::<6, 3>(keys, d, buf)),
                    (6, 5) => Some(bytes_k::<6, 5>(keys, d, buf)),
                    (6, 9) => Some(bytes_k::<6, 9>(keys, d, buf)),
                    (6, 17) => Some(bytes_k::<6, 17>(keys, d, buf)),
                    (6, 33) => Some(bytes_k::<6, 33>(keys, d, buf)),
                    (6, 6) => Some(bytes_k::<6, 6>(keys, d, buf)),
                    (6, 10) => Some(bytes_k::<6, 10>(keys, d, buf)),
                    (6, 18) => Some(bytes_k::<6, 18>(keys, d, buf)),
                    (6, 34) => Some(bytes_k::<6, 34>(keys, d, buf)),
                    (6, 12) => Some(bytes_k::<6, 12>(keys, d, buf)),
                    (6, 20) => Some(bytes_k::<6, 20>(keys, d, buf)),
                    (6, 36) => Some(bytes_k::<6, 36>(keys, d, buf)),
                    (6, 24) => Some(bytes_k::<6, 24>(keys, d, buf)),
                    (6, 40) => Some(bytes_k::<6, 40>(keys, d, buf)),
                    (6, 48) => Some(bytes_k::<6, 48>(keys, d, buf)),
                    (7, 0) => Some(bytes_k::<7, 0>(keys, d, buf)),
                    (7, 1) => Some(bytes_k::<7, 1>(keys, d, buf)),
                    (7, 2) => Some(bytes_k::<7, 2>(keys, d, buf)),
                    (7, 4) => Some(bytes_k::<7, 4>(keys, d, buf)),
                    (7, 8) => Some(bytes_k::<7, 8>(keys, d, buf)),
                    (7, 16) => Some(bytes_k::<7, 16>(keys, d, buf)),
                    (7, 32) => Some(bytes_k::<7, 32>(keys, d, buf)),
                    (7, 64) => Some(bytes_k::<7, 64>(keys, d, buf)),
                    (7, 3) => Some(bytes_k::<7, 3>(keys, d, buf)),
                    (7, 5) => Some(bytes_k::<7, 5>(keys, d, buf)),
                    (7, 9) => Some(bytes_k::<7, 9>(keys, d, buf)),
                    (7, 17) => Some(bytes_k::<7, 17>(keys, d, buf)),
                    (7, 33) => Some(bytes_k::<7, 33>(keys, d, buf)),
                    (7, 65) => Some(bytes_k::<7, 65>(keys, d, buf)),
                    (7, 6) => Some(bytes_k::<7, 6>(keys, d, buf)),
                    (7, 10) => Some(bytes_k::<7, 10>(keys, d, buf)),
                    (7, 18) => Some(bytes_k::<7, 18>(keys, d, buf)),
                    (7, 34) => Some(bytes_k::<7, 34>(keys, d, buf)),
                    (7, 66) => Some(bytes_k::<7, 66>(keys, d, buf)),
                    (7, 12) => Some(bytes_k::<7, 12>(keys, d, buf)),
                    (7, 20) => Some(bytes_k::<7, 20>(keys, d, buf)),
                    (7, 36) => Some(bytes_k::<7, 36>(keys, d, buf)),
                    (7, 68) => Some(bytes_k::<7, 68>(keys, d, buf)),
                    (7, 24) => Some(bytes_k::<7, 24>(keys, d, buf)),
                    (7, 40) => Some(bytes_k::<7, 40>(keys, d, buf)),
                    (7, 72) => Some(bytes_k::<7, 72>(keys, d, buf)),
                    (7, 48) => Some(bytes_k::<7, 48>(keys, d, buf)),
                    (7, 80) => Some(bytes_k::<7, 80>(keys, d, buf)),
                    (7, 96) => Some(bytes_k::<7, 96>(keys, d, buf)),
                    (8, 0) => Some(bytes_k::<8, 0>(keys, d, buf)),
                    (8, 1) => Some(bytes_k::<8, 1>(keys, d, buf)),
                    (8, 2) => Some(bytes_k::<8, 2>(keys, d, buf)),
                    (8, 4) => Some(bytes_k::<8, 4>(keys, d, buf)),
                    (8, 8) => Some(bytes_k::<8, 8>(keys, d, buf)),
                    (8, 16) => Some(bytes_k::<8, 16>(keys, d, buf)),
                    (8, 32) => Some(bytes_k::<8, 32>(keys, d, buf)),
                    (8, 64) => Some(bytes_k::<8, 64>(keys, d, buf)),
                    (8, 128) => Some(bytes_k::<8, 128>(keys, d, buf)),
                    (8, 3) => Some(bytes_k::<8, 3>(keys, d, buf)),
                    (8, 5) => Some(bytes_k::<8, 5>(keys, d, buf)),
                    (8, 9) => Some(bytes_k::<8, 9>(keys, d, buf)),
                    (8, 17) => Some(bytes_k::<8, 17>(keys, d, buf)),
                    (8, 33) => Some(bytes_k::<8, 33>(keys, d, buf)),
                    (8, 65) => Some(bytes_k::<8, 65>(keys, d, buf)),
                    (8, 129) => Some(bytes_k::<8, 129>(keys, d, buf)),
                    (8, 6) => Some(bytes_k::<8, 6>(keys, d, buf)),
                    (8, 10) => Some(bytes_k::<8, 10>(keys, d, buf)),
                    (8, 18) => Some(bytes_k::<8, 18>(keys, d, buf)),
                    (8, 34) => Some(bytes_k::<8, 34>(keys, d, buf)),
                    (8, 66) => Some(bytes_k::<8, 66>(keys, d, buf)),
                    (8, 130) => Some(bytes_k::<8, 130>(keys, d, buf)),
                    (8, 12) => Some(bytes_k::<8, 12>(keys, d, buf)),
                    (8, 20) => Some(bytes_k::<8, 20>(keys, d, buf)),
                    (8, 36) => Some(bytes_k::<8, 36>(keys, d, buf)),
                    (8, 68) => Some(bytes_k::<8, 68>(keys, d, buf)),
                    (8, 132) => Some(bytes_k::<8, 132>(keys, d, buf)),
                    (8, 24) => Some(bytes_k::<8, 24>(keys, d, buf)),
                    (8, 40) => Some(bytes_k::<8, 40>(keys, d, buf)),
                    (8, 72) => Some(bytes_k::<8, 72>(keys, d, buf)),
                    (8, 136) => Some(bytes_k::<8, 136>(keys, d, buf)),
                    (8, 48) => Some(bytes_k::<8, 48>(keys, d, buf)),
                    (8, 80) => Some(bytes_k::<8, 80>(keys, d, buf)),
                    (8, 144) => Some(bytes_k::<8, 144>(keys, d, buf)),
                    (8, 96) => Some(bytes_k::<8, 96>(keys, d, buf)),
                    (8, 160) => Some(bytes_k::<8, 160>(keys, d, buf)),
                    (8, 192) => Some(bytes_k::<8, 192>(keys, d, buf)),
                    _ => None,
                }
            }

            fn bytes_k<const K: usize, const PKM: u8>(
                keys: &mut [$uint],
                d: &[Packed],
                buf: &mut Vec<MaybeUninit<$uint>>,
            ) {
                if keys.len() < SHORT_MAX {
                    let mut tables = hist_stack::<u32, K, false, _, _>(keys, |t| at::<PKM>(d, t));
                    sort_digits::<u32, 256, false, Packed>(keys, d, &mut tables, buf);
                } else {
                    let mut tables =
                        hist_const::<u32, 256, K, 4, false, _, _>(keys, |t| at::<PKM>(d, t));
                    sort_digits::<u32, 256, false, Packed>(keys, d, &mut tables, buf);
                }
            }
        }
    };
}

packed_lsd!(p32, u32, wu32);
// Dev only (feature `ab`): the 64-bit stack DLSD (`sort_stack32x64.rs`).
#[cfg(feature = "ab")]
packed_lsd!(p64, u64, wu64);
