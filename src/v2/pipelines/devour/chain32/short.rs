// Part of the `chain32` macro body (`mod.rs`), included there: The short arrays: short32, the order of its questions.
// Not a module of its own: it sees the module header of the macro
// (imports, `Key`, the engines' aliases) and the other parts.

/// The short sort (up to `SHORT32_MAX` keys), few questions. One
/// pass: the bounds (ORs of the distances to the first key); a range
/// of at most n values counted; 8 spread probes (at most 4 values, a
/// dominant one, many duplicates); x86: the SIMD networks, then the
/// short radix sort up to `SHORT_MAX` keys; else the DLSD.
pub(crate) fn short32(arr: &mut [Key]) {
    let n = arr.len();
    if profile::NET_NARROW
        && n <= simd::SIMD_MAX
        && simd::available()
        && net_narrow(bits_of(arr))
    {
        trace!("short32_net");
        direct(arr);
        return;
    }
    if cfg!(target_arch = "aarch64")
        && profile::SKIP_SCAN
        && probes_wide(bits_of(arr))
    {
        if probe8(arr) {
            return;
        }
        trace!("short32_dlsd");
        small_dlsd(bits_of(arr));
        return;
    }
    #[cfg(feature = "ab")]
    let scanned = if crate::v2::pipelines::devour::ab_sample_old() {
        let (up, down, desc, e0, any_below, max) = short_scan_desc(bits_of(arr));
        if desc == 0 {
            trace!("short32_sorted");
            return;
        }
        if desc == n - 1 {
            trace!("short32_reversed");
            arr.reverse();
            return;
        }
        (up, down, e0, any_below, max)
    } else {
        short_scan(bits_of(arr))
    };
    #[cfg(not(feature = "ab"))]
    let scanned = short_scan(bits_of(arr));
    let (up, down, e0, any_below, max) = scanned;
    let bounds = short_bounds(up, down, e0, any_below, max);
    if let Some((lo, hi)) = bounds {
        // Counted up to n values (as blazing-radix); up to 256 on the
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
    if probe8(arr) {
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
