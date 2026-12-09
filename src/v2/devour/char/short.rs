// Part of the `char` macro body (`mod.rs`), included there: The short arrays: short32 and the counting on the stack.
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
        // Counted up to n values (as blazing-radix); up to 256 on the
        // stack.
        // Counted up to 2n values (the bounds are powers of two around
        // the first key: Latin text at 500 keys spans about 600).
        // Cold, 300-600 keys, Surface / Ryzen / Haswell: Digits CSV
        // 0.30-0.47, ASCII 0.46-0.68, Latin 0.54-0.74, Charset
        // 0.77-0.88, Plateaus 0.75-0.96, Cyrillic 600 0.48-0.85.
        if ((hi - lo) as usize) < 2 * n {
            if hi - lo < 256 {
                trace!("short32_count_stack");
                count_stack(bits_of(arr), lo, (hi - lo) as usize + 1);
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
    trace!("short32_dlsd");
    st_eng::dlsd(bits_of(arr));
}

/// Keys within `lo..lo + width` (`width` at most 256), counted in
/// two tables on the stack (consecutive keys alternate), written
/// back.
#[inline(never)]
fn count_stack(bits: &mut [u32], lo: u32, width: usize) {
    // Neighbours often equal (Yes / No, padding, plateaus): 4 lanes,
    // the increments of one counter would wait on each other on 2.
    if width > 4 && repeats_near(bits) {
        count_stack4(bits, lo, width);
        return;
    }
    let mut a = [0u32; 256];
    let mut b = [0u32; 256];
    let off = |k: u32| (codec(k).wrapping_sub(lo) & 255) as usize;
    if width <= 4 {
        // At most 4 values: counted by comparisons (vectorized; two
        // counters in memory would wait on their previous increment:
        // Binary at 300-600 keys 2x slower than blazing on the
        // Surface).
        let mut c = [0u32; 4];
        for &k in bits.iter() {
            let o = codec(k).wrapping_sub(lo);
            for (j, cj) in c.iter_mut().enumerate() {
                *cj += (o == j as u32) as u32;
            }
        }
        a[..4].copy_from_slice(&c);
    } else {
        let (pairs, tail) = bits.as_chunks::<2>();
        for p in pairs {
            a[off(p[0])] += 1;
            b[off(p[1])] += 1;
        }
        for &k in tail {
            a[off(k)] += 1;
        }
    }
    // Short runs by blocks of 16 (the extra copies overwritten by
    // the next runs), as `exact_count`.
    let n = bits.len();
    let mut at = 0;
    for d in 0..width {
        let c = (a[d] + b[d]) as usize;
        if c != 0 {
            let v = codec(lo + d as u32);
            let end = at + c;
            if c <= 64 && end + 16 <= n {
                let block = [v; 16];
                let mut p = at;
                while p < end {
                    bits[p..p + 16].copy_from_slice(&block);
                    p += 16;
                }
            } else {
                bits[at..end].fill(v);
            }
            at = end;
        }
    }
}
