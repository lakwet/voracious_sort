// Part of the `chain32` macro body (`mod.rs`), included there: The short arrays: short32, the order
// of its questions.
// Not a module of its own: it sees the module header of the macro
// (imports, `Key`, the engines' aliases) and the other parts.

/// The short sort (up to `SHORT32_MAX` keys), few questions. One
/// pass: the bounds (ORs of the distances to the first key); a range
/// of at most n values counted; 8 spread probes (at most 4 values, a
/// dominant one, many duplicates); x86: the SIMD networks, then the
/// short radix sort up to `SHORT_MAX` keys; else the DLSD.
pub(crate) fn short32(arr: &mut [Key]) {
    let n = arr.len();
    let narrow = profile::NET_NARROW
        && n <= simd::SIMD_MAX
        && simd::available()
        && net_narrow(bits_of(arr));
    if narrow && cfg!(not(target_arch = "aarch64")) {
        trace!("short32_net");
        direct(arr);
        return;
    }
    // ARM: narrow keys counted, or sorted as the wide ones. The networks of `direct` are behind
    // the radix sort there (Snapdragon X, 450 and 500 keys: 4.2 ns each against 2.1).
    if narrow && counted_within(arr) {
        return;
    }
    if cfg!(target_arch = "aarch64")
        && (narrow || (profile::SKIP_SCAN && probes_wide(bits_of(arr))))
    {
        if probe8(arr) {
            return;
        }
        if tiny(arr, BLOCKS_LOG) {
            return;
        }
        trace!("short32_dlsd");
        small_dlsd(bits_of(arr));
        return;
    }
    let (up, down, e0, any_below, max) = short_scan(bits_of(arr));
    let bounds = short_bounds(up, down, e0, any_below, max);
    if let Some((lo, hi)) = bounds {
        // Counted up to n values; up to 256 on the
        // stack.
        if ((hi - lo) as usize) < n {
            if hi - lo < 256 {
                trace!("short32_count_stack");
                // SAFETY: `short_bounds` holds every key (proved by Kani),
                // 256 apart at most.
                unsafe { count_stack(bits_of(arr), lo, (hi - lo) as usize + 1) };
                return;
            }
            trace!("short32_count");
            exact_count(bits_of(arr), lo, (hi - lo) as usize + 1, codec, codec);
            return;
        }
    }
    // 8 spread probes only here (wide keys): Binary, Sparse, Few 4
    // 1.4-2.1x faster at 300-500 keys.
    if probe8(arr) || tiny(arr, BLOCKS_LOG) {
        return;
    }
    // ARM: no networks here (the NEON merges of blocks lose to the
    // DLSD from 200 keys on the Surface).
    if cfg!(not(target_arch = "aarch64")) && n <= simd::SIMD_MAX && simd::available() {
        trace!("short32_simd");
        simd::sort(bits_of(arr), codec(0));
        return;
    }
    if let Some((lo, hi)) = bounds {
        if cfg!(not(target_arch = "aarch64")) && n <= SHORT_MAX {
            trace!("short32_short");
            short_radix(bits_of(arr), lo, hi);
            return;
        }
    }
    trace!("short32_dlsd");
    small_dlsd(bits_of(arr));
}
