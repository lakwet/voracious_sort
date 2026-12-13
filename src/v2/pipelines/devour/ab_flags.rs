//! Dev only (feature `ab`): the switches and helpers of this module's A/B
//! trials (set by bench-vora's examples through `v2::dev::ab_api`), out of
//! the module's main file. Never compiled for users.

#[allow(unused_imports)] use super::*;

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

/// Dev only (feature `ab`): the 8-bit trials of `engines::bytes` still
/// pending (the `v2eq<mask>` columns, `ab_set_bytes8`), `AB_HIST8`: 2 the
/// tables filled by byte loads, 6 / 7 the vector count of few values with
/// 2 / 4 copies of its counters; 0 the library.
pub(crate) static AB_HIST8: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(0);

/// Dev only (feature `ab`, bit 12 of `ab_set_bytes8`, `v2eq4096`): the 16-bit
/// short sort's 18 probes spread over the array instead of the first 16 keys.
pub(crate) static AB_SPREAD16: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);

/// Dev only (feature `ab`, bit 13 of `ab_set_bytes8`, `v2eq8192`): the x86
/// 16-bit short sort's probes set a dominant value aside (`cheap_dominant`).
pub(crate) static AB_DOM16: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);

/// Dev only (feature `ab`, bit 14 of `ab_set_bytes8`, `v2eq16384`): the 16-bit
/// short sort's repetition guesses read spread probes, the range tests the
/// first 16 keys.
pub(crate) static AB_SPREAD16_REP: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);

/// Dev only (feature `ab`, bit 15 of `ab_set_bytes8`, `v2eq32768`): the 16-bit
/// short sort's dominant value asks the probes again only when it held a
/// quarter of the keys or more.
pub(crate) static AB_DOM_GUARD: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);

/// Dev only (feature `ab`, bit 16 of `ab_set_bytes8`, `v2eq65536`): the 16-bit
/// short sort's dominant value confirmed on spread probes before it is moved.
pub(crate) static AB_DOM_CONFIRM: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);

/// Dev only (feature `ab`, bit 17 of `ab_set_bytes8`, `v2eq131072`): the 32-bit
/// light chain counts a narrow range before trying the near-sorted repair.
pub(crate) static AB_LIGHT_RANGE_FIRST: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);

/// Dev only (feature `ab`, bit 18 of `ab_set_bytes8`, `v2eq262144`): the window
/// count's first table on the stack.
pub(crate) static AB_WIN_STACK: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);

/// Dev only (feature `ab`, bit 19 of `ab_set_bytes8`, `v2eq524288`): the window
/// count's 4 lanes only when keys repeat nearby.
pub(crate) static AB_WIN_LANES: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);

/// Dev only (feature `ab`, bit 20 of `ab_set_bytes8`, `v2eq1048576`): the 32-bit
/// light chain with its reads shared (`light_shared`).
pub(crate) static AB_LIGHT_SHARED: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);
