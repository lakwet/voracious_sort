//! The float profile of the 64-bit chain instance `cf64` (see
//! `devour::profile64`): its choices for f64 raw bits.

use crate::pipelines::devour::profile64::int64::ROLLER_FROM_ARM;

/// ARM with 4 KiB pages, the raw bits of f64 keys (18-bit digits, the
/// negatives flipped next to the positives): the rollercoaster from 2^17
/// keys. Cold on the Snapdragon X, against `ROLLER_FROM_ARM`: 150k / 200k /
/// 250k / 300k 17 / 18 / 20 / 20 cells of 25 faster (1.1-1.6x), 1-2 slower
/// (Bimodal, Unif bits 1.04-1.11); from 2^16 mixed (70k 8 faster, 9 slower:
/// the keys spread over the whole range, Magnitudes, Unif bits, Zipf
/// 1.1-1.4).
const ROLLER_FROM_ARM_F64: usize = 1 << 17;

/// The ARM threshold: `ROLLER_FROM_ARM_F64` with 4 KiB pages, the integers'
/// `ROLLER_FROM_ARM` with large pages (Apple M2, 16 KiB: the DLSD's write
/// streams stay within reach of the TLB; 2^17 there 150k-300k 14-20 cells of
/// 25 slower, 1.04-1.71x, as the Snapdragon X with the f32 profile).
#[inline(always)]
pub(crate) fn roller_from_arm() -> usize {
    if crate::cache::large_pages() {
        ROLLER_FROM_ARM
    } else {
        ROLLER_FROM_ARM_F64
    }
}

/// The float steps after the order steps; `own`: the chain's own engines follow.
#[inline(always)]
pub(crate) fn hook(a: &mut [i64], own: bool) -> bool { super::hook::float_steps(a, own) }

/// The separate small sort declines the arrays whose engine sample shows
/// repeated keys (`separate`'s `REPEATS`): a few values of f64 keys spread
/// over the whole 64 bits, where the engine's prefix takes 3 or 4 digits
/// instead of a count. Cold, against the best rival per cell, 500 / 700 /
/// 1000 / 1500 / 2000 keys, cells won: Snapdragon X 41-44 / 47-48 / 50-52 /
/// 54-56 / 54-57, Apple M2 42-43 / 50 / 52 / 54-55 / 54-57, i5-4690K 51-50
/// / 52-54 / 54-57 / 54-57 / 54-57 (Few 16 0.42-0.84 of the time, FakeZipf
/// 0.65-0.85; Zipf below 1024 keys 1.12-1.20, Sparse 90 % / Heavy 4 from
/// 1500 1.03-1.09).
#[inline(always)]
pub(crate) fn repeats_declined() -> bool { true }
