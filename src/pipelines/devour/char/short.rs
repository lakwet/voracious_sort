// Part of the `char` macro body (`mod.rs`), included there: The short arrays: short32, the order of
// its questions.
// Not a module of its own: it sees the module header of the macro
// (imports, `Key`, the engines' aliases) and the other parts.

/// The short sort (up to `SHORT32_MAX` keys), few questions. One
/// pass: the bounds (ORs of the distances to the first key); a
/// range of at most n values counted; 8 spread probes (at most 4
/// values, a dominant one, many duplicates); else the DLSD. Sorted
/// and reversed arrays never get here (`order_steps`), nor, on x86
/// with AVX2, arrays of at most `DIRECT_MAX` keys (`direct`).
fn short32(arr: &mut [Key]) {
    let n = arr.len();
    let (up, down, e0, any_below) = short_scan(bits_of(arr));
    if let Some((lo, hi)) = short_bounds(up, down, e0, any_below) {
        // Counted up to n values; up to 256 on the
        // stack.
        // Counted up to 2n values (the bounds are powers of two around
        // the first key: Latin text at 500 keys spans about 600).
        // Cold, 300-600 keys, Surface / Ryzen / Haswell: Digits CSV
        // 0.30-0.47, ASCII 0.46-0.68, Latin 0.54-0.74, Charset
        // 0.77-0.88, Plateaus 0.75-0.96, Cyrillic 600 0.48-0.85.
        if ((hi - lo) as usize) < 2 * n {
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
    trace!("short32_dlsd");
    st_eng::dlsd(bits_of(arr));
}
