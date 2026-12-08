//! Dev only (feature `ab`): the switches and helpers of this module's A/B
//! trials (set by bench-vora's examples through `v2::dev::ab_api`), out of
//! the module's main file. Never compiled for users.

#[allow(unused_imports)] use super::*;

/// Dev only (feature `ab`): `short32` skips its full scan when 8 spread
/// probes already span at least n values (the count paths cannot apply;
/// the order was settled by the order steps before). ARM only for now.
pub(crate) static AB_SKIP_SCAN: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);

/// Dev only (feature `ab`): `short_bounds` clamps a low bound below 0 to 0
/// instead of dropping the bounds (u32 keys near 0: Int 0..100, Small1, Alt16
/// never reached the count paths).
pub(crate) static AB_BOUNDS_FIX: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);

/// Dev only (feature `ab`): `short32` hands arrays whose 8 spread probes
/// span fewer than 1024 values to the direct SIMD networks (up to their 512
/// keys): narrow, near-sorted and duplicate shapes sort faster there.
pub(crate) static AB_NET_NARROW: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);

/// Dev only (feature `ab`): the form of rule A when `AB_NET_NARROW` is on:
/// 0 = span < 1024; 1 (A1) = and no value on 4 probes or more; 2 (A2) = A1
/// with span < 2n; 3 (A3) = A2 and span at least 256.
pub(crate) static AB_NET_MODE: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(0);

/// Dev only (feature `ab`): small arrays (short32, and the engine of the
/// light chain up to 2048 keys) sorted by the plain byte LSD with its buffer
/// on the stack instead of the DLSD.
pub(crate) static AB_SHORT_LSD: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);

/// Dev only (feature `ab`): from 512 keys the light chain's `few` only when
/// the first 16 sample keys hold at most 14 values (random keys show 16;
/// FakeZipf, Few 16, Few 16 late about 7-11).
pub(crate) static AB_FEW_GATE: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);

/// Dev only (feature `ab`): the 32-bit DLSD samples on ARM from small sizes
/// too and looks for composite keys (`composite_sample` -> LSD) from 257
/// keys instead of 16 384.
pub(crate) static AB_COMP_SMALL: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);

/// Dev only (feature `ab`): the LSD and the DLSD compute the exclusive
/// prefix sums of all their digit tables together (one sweep of the buckets,
/// one independent running sum per table) instead of table after table.
pub(crate) static AB_PREFIX_ILP: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);

/// Dev only (feature `ab`): the 32-bit stack DLSD's whole-key handover to
/// the byte LSD on every CPU up to this many keys (0: off).
pub(crate) static AB_WHOLE_MAX: std::sync::atomic::AtomicUsize =
    std::sync::atomic::AtomicUsize::new(0);

/// Dev only (feature `ab`): `AB_WHOLE_MAX`'s rule (1: exact whole key; 2:
/// any prefix of two passes or more) and its layout print.
pub(crate) static AB_WHOLE_MODE: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(1);

pub(crate) static AB_LSD_FAST: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(0);

pub(crate) static AB_WHOLE_DEBUG: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);

pub(crate) static AB_DOM_ASIDE: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);

/// Dev only (feature `ab`): with `AB_PROF` set, the time from `t0` to mark
/// `i` summed per mark (`ab_prof_dump` prints the means and resets).
pub(crate) static AB_PROF: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);

static AB_PROF_NS: [std::sync::atomic::AtomicU64; 8] =
    [const { std::sync::atomic::AtomicU64::new(0) }; 8];

static AB_PROF_N: [std::sync::atomic::AtomicU64; 8] =
    [const { std::sync::atomic::AtomicU64::new(0) }; 8];

#[inline(always)]
pub(crate) fn ab_prof(i: usize, t0: std::time::Instant) {
    use std::sync::atomic::Ordering::Relaxed;
    if AB_PROF.load(Relaxed) {
        AB_PROF_NS[i].fetch_add(t0.elapsed().as_nanos() as u64, Relaxed);
        AB_PROF_N[i].fetch_add(1, Relaxed);
    }
}

pub fn ab_prof_dump() -> String {
    use std::sync::atomic::Ordering::Relaxed;
    let mut out = String::new();
    for i in 0..8 {
        let (t, c) = (AB_PROF_NS[i].swap(0, Relaxed), AB_PROF_N[i].swap(0, Relaxed));
        if c > 0 {
            out += &format!(" m{}={:.0}ns(x{})", i, t as f64 / c as f64, c);
        }
    }
    out
}

/// Dev only (feature `ab`): the DLSD's sample of 32-bit keys sorted by the
/// sorting network (as the 64-bit keys) when it has at most 32 keys.
pub(crate) static AB_NET_SAMPLE: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);

/// Dev only (feature `ab`): chain32's all-equal test with 16 accumulators.
pub(crate) static AB_EQ_MODE: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(0);

/// Dev only (feature `ab`): the 32-bit stack DLSD's prefix lengthened by the
/// constant bits inside it.
pub(crate) static AB_PREFIX_VAR: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);

/// Dev only (feature `ab`): chain32's `few4` counted in 32-bit lanes.
pub(crate) static AB_FEW4_FAST: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);

/// Dev only (feature `ab`): chain32's `count_stack` writes blocks of 4 keys.
pub(crate) static AB_COUNT4: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);

/// Dev only (feature `ab`): short32's `few4_early` counted over the keys in
/// 8 lanes (Few 4 300-500: 1.08-1.12, slower).
pub(crate) static AB_FEW4E: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);
