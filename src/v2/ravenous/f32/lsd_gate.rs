//! The byte LSD for signed keys of few exponents. Keys of both signs spread
//! their raw bits over the whole i32 range: the DLSD saves no bit there,
//! while a narrow range of exponents leaves the low bytes random, the case
//! of the plain byte LSD (Normale, Small, Unif +-, NaN 5 %, Inf subn: 1k
//! lost 11 -> 6 cells; 100k-200k NaN 5 % 0.71-0.74 of the time, Unif +-
//! 0.91). Bimodal (one exponent per side) and Magnitudes (40 exponents) stay
//! with the DLSD.

use super::ORDERED_TURNS;
use crate::v2::engines::lsd::wi32;

/// Sizes of the small arrays' gate: from 257 keys (Few 16 / Heavy 4 at 500
/// reach short32's DLSD, the LSD 1.16 there; the hashed distinct estimate
/// then keeps them) to the large arrays' engine point.
const SMALL_MIN: usize = 257;

/// The large arrays' gate up to this many keys (beyond, the chain's own
/// engines: the DLSD's prefix pays again, the rollercoaster on ARM).
const MAX_KEYS: usize = 1 << 18;

/// ARM: beyond the stack buffer, the LSD with its own digit choice (11-bit
/// digits when they save a pass and their streams fit the caches) instead
/// of byte digits. With byte digits the gate had to wait for 64k keys on
/// the Surface (10k-30k 1.04-1.10 slower than the DLSD); with its own
/// digits it pays at every size: Surface 10k-200k lost cells 3-6 -> 1-2
/// (two-sign shapes 0.79-0.92 of the time), M2 20k-200k likewise. x86
/// keeps byte digits pending the Core Ultra 185H (Ryzen 20k-200k lost or
/// tied 5-9 -> 0-4; Haswell 10k-50k 1.10-1.30 slower).
const OWN_DIGITS: bool = cfg!(target_arch = "aarch64");

/// The byte LSD's stack buffer (`wi32::lsd_bytes`).
const STACK_KEYS: usize = 1024;

/// Widest range of exponents taken (zeros, subnormals, infinities and NaNs
/// left out).
const EXP_SPAN: u32 = 24;

/// Distinct values estimated among the 64 sample keys from which the gate
/// takes them (fewer: the chain's few-values paths do better).
const MIN_DISTINCT_BITS: u32 = 32;

/// Small arrays (`short32`'s DLSD, the light chain's end).
pub(super) fn small(bits: &mut [u32]) -> bool {
    (SMALL_MIN..=MAX_KEYS).contains(&bits.len()) && takes(bits) && sorted(bits)
}

/// Large arrays (the engine point of each chunk, x86 and ARM at every
/// size: x86 10k-30k 0.89-0.95, NaN 5 % 0.65-0.78 on the Ryzen, the Core
/// Ultra 185H and the Haswell): the same gate.
pub(super) fn chunk(bits: &mut [u32]) -> bool { small(bits) }

/// The LSD: byte digits, their buffer on the stack up to `STACK_KEYS` keys;
/// beyond, on ARM, its own digit choice. Always true.
pub(super) fn sorted(bits: &mut [u32]) -> bool {
    trace!("f32_lsd");
    if own_digits() && bits.len() > STACK_KEYS {
        trace!("f32_lsd_own_digits");
        wi32::lsd(bits);
    } else {
        wi32::lsd_bytes(bits);
    }
    true
}

/// `OWN_DIGITS` (dev builds: the x86 trial, `AB_LSD_AUTO`).
#[inline(always)]
fn own_digits() -> bool {
    #[cfg(feature = "ab")]
    if super::ab_flags::AB_LSD_AUTO.load(std::sync::atomic::Ordering::Relaxed) != 0 {
        return true;
    }
    OWN_DIGITS
}

/// The first 64 keys (contiguous: 64 keys spread over a cold array touch
/// every line in an order the prefetcher does not follow) hold both signs,
/// exponents spanning 2 to `EXP_SPAN`, enough distinct values, and are not
/// ordered.
pub(super) fn takes(bits: &[u32]) -> bool {
    let v: &[u32] = &bits[..64];
    let neg: u32 = v.iter().map(|&x| x >> 31).sum();
    if neg == 0 || neg == 64 {
        return false;
    }
    let (mut lo, mut hi) = (255u32, 0u32);
    for &x in v {
        let e = (x >> 23) & 0xFF;
        let special = (e == 0) | (e == 0xFF);
        lo = lo.min(if special { 255 } else { e });
        hi = hi.max(if special { 0 } else { e });
    }
    if hi < lo + 2 || hi > lo + EXP_SPAN {
        return false;
    }
    // Distinct values: the 64 keys hashed into a 64-bit bitmap, its popcount
    // (64 distinct keys fill ~41 bits, 16 ~14); in a register, no dependency
    // through memory.
    let mut map = 0u64;
    for &x in v {
        map |= 1 << (x.wrapping_mul(0x9E37_79B1) >> 26);
    }
    if map.count_ones() < MIN_DISTINCT_BITS {
        return false;
    }
    let o = |x: u32| x as i32;
    let mut turns = 0usize;
    for i in 2..64 {
        turns += ((o(v[i - 2]) < o(v[i - 1])) != (o(v[i - 1]) < o(v[i]))) as usize;
    }
    turns > ORDERED_TURNS
}
