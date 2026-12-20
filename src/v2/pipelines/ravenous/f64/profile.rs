//! The float profile of the 64-bit chain instance `cf64` (see
//! `devour::profile64`): its choices for f64 raw bits.

use crate::v2::pipelines::devour::profile64::int64::ROLLER_FROM_ARM;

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
    if crate::v2::cache::large_pages() {
        ROLLER_FROM_ARM
    } else {
        ROLLER_FROM_ARM_F64
    }
}

/// The float steps after the order steps.
#[inline(always)]
pub(crate) fn hook(a: &mut [i64]) -> bool { super::hook::float_steps(a) }
