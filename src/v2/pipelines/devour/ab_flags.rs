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

/// Dev only (feature `ab`): the LSD and the DLSD compute the exclusive
/// prefix sums of all their digit tables together (one sweep of the buckets,
/// one independent running sum per table) instead of table after table.
pub(crate) static AB_PREFIX_ILP: std::sync::atomic::AtomicBool =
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

/// Dev only (feature `ab`): chain32's all-equal test with 16 accumulators
/// (mode 1; 0: the library's).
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

/// Dev only (feature `ab`): the 8-bit trials of `engines::bytes` (the
/// `v2eq<mask>` columns, `ab_set_bytes8`): the all-equal check by large
/// blocks (`AB_EQ8`), the order scan by blocks of 1024 from 4096 keys
/// (`AB_ORD8`), the fill by fixed blocks (`AB_FILL8`) and its shapes (`T` a
/// first tier of 16 bytes, `N` fixed blocks from 4096 keys only (with `T`:
/// the tier below), `C` runs of 65-256 by the blocks they need, `B` only the
/// present values of each block of 16), the histogram's variant (`AB_HIST8`).
pub(crate) static AB_EQ8: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
pub(crate) static AB_ORD8: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
pub(crate) static AB_FILL8: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
pub(crate) static AB_FILL8T: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
pub(crate) static AB_FILL8N: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
pub(crate) static AB_FILL8C: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
pub(crate) static AB_FILL8B: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
pub(crate) static AB_HIST8: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(0);
/// `A`: the fill's tier from the keys per present value (with `T`).
pub(crate) static AB_FILL8A: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
/// The byte count from 33 keys (no small merge).
pub(crate) static AB_SMALL8: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
/// `place` fills the values back when few are distinct.
pub(crate) static AB_PLACE8F: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
/// Dev only: 8-bit arrays of at most this many keys go to the rank sort
/// (`engines::small::rank`; 0: never). Bits 15-17 of `ab_set_bytes8`.
pub(crate) static AB_RANK8: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
/// The rank sort from two full blocks (32 keys) only (bit 18).
pub(crate) static AB_RANK8F: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
/// The rank sort without its order guard (bit 19).
pub(crate) static AB_RANK8D: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
/// The rank sort compiled with AVX2 on x86-64 CPUs that have it (bit 20).
pub(crate) static AB_RANK8A: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
/// The rank sort's order guard on the keys themselves (bit 21).
pub(crate) static AB_RANK8K: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
/// The few-values histogram's sample spread over the first `SAMPLE` cache
/// lines only (bit 22), not over the whole array.
pub(crate) static AB_FEW8P: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
