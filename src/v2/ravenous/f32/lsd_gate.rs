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

/// The large arrays' gate at every size on x86 (10k-30k 0.89-0.95, NaN 5 %
/// 0.65-0.78 on the Ryzen, the Core Ultra 185H and the Haswell), on ARM
/// from `CHUNK_MIN_ARM` keys (10k-30k Normale / Small / Unif +- 1.04-1.10
/// slower through the LSD on the Surface).
const CHUNK_ANY_SIZE: bool = !cfg!(target_arch = "aarch64");
const CHUNK_MIN_ARM: usize = 1 << 16;

/// `CHUNK_MIN_ARM` (dev builds: the ARM thresholds' trial).
#[inline(always)]
fn chunk_min_arm() -> usize {
    #[cfg(feature = "ab")]
    return super::ab_flags::or(&super::ab_flags::AB_CHUNK_MIN, CHUNK_MIN_ARM);
    #[cfg(not(feature = "ab"))]
    CHUNK_MIN_ARM
}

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

/// Large arrays (the engine point of each chunk): x86 at every size, ARM from
/// `CHUNK_MIN_ARM` keys or when the sample holds a NaN (NaN 5 %: the NaNs
/// stretch the raw span, the DLSD's prefix saves nothing; 10k-30k 1.33-1.55
/// -> 1.06-1.09).
pub(super) fn chunk(bits: &mut [u32]) -> bool {
    let n = bits.len();
    (SMALL_MIN..=MAX_KEYS).contains(&n)
        && (CHUNK_ANY_SIZE || n >= chunk_min_arm() || has_nan(bits))
        && takes(bits)
        && sorted(bits)
}

/// The byte LSD, its buffer on the stack up to 1024 keys; always true.
fn sorted(bits: &mut [u32]) -> bool {
    trace!("f32_lsd");
    #[cfg(feature = "ab")]
    if super::ab_flags::AB_LSD_AUTO.load(std::sync::atomic::Ordering::Relaxed) != 0 {
        wi32::lsd(bits);
        return true;
    }
    wi32::lsd_bytes(bits);
    true
}

/// A NaN among the first 64 keys.
#[inline(always)]
fn has_nan(bits: &[u32]) -> bool {
    bits.len() >= 64 && bits[..64].iter().any(|&x| x & 0x7FFF_FFFF > 0x7F80_0000)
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
