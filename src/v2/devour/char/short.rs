// Part of the `char` macro body (`mod.rs`), included there: The short arrays: short32, its scan and bounds, the counting on the stack, the probes.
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

/// The one pass of `short32` on raw bits: the ORs of the distances
/// to the first key above and below it, the first key (encoded),
/// whether a key lies below it.
#[inline(always)]
fn short_scan(bits: &[u32]) -> (u32, u32, u32, bool) {
    let e0 = codec(bits[0]);
    let (up, down, any) =
        bits[1..].iter().fold((0u32, 0u32, 0u32), |(u, dn, a_), &b| {
            let x = codec(b).wrapping_sub(e0);
            let below = ((x as i32) >> 31) as u32;
            (u | (x & !below), dn | (!x & below), a_ | below)
        });
    (up, down, e0, any != 0)
}

/// Bounds of the encoded keys from the scan of `short32` (powers of
/// two around the first key); `None` beyond 30 bits either side.
#[inline(always)]
fn short_bounds(up: u32, down: u32, e0: u32, any_below: bool) -> Option<(u32, u32)> {
    let tp = 32 - up.leading_zeros();
    let tn = 32 - down.leading_zeros();
    // No key below the first one: the low bound is the first key
    // (`e0 - 1` underflowed at 0 and dropped the bounds: saws, Int
    // 0..n starting at their minimum).
    let below = if !any_below { 0 } else { 1u32 << tn };
    if tp < 31 && tn < 31 {
        // The low bound clamped to 0: code points are never negative,
        // and text holds the newline (10) near it (dropping the bounds
        // there sent text to the DLSD: Digits CSV 500 2x slower).
        match (Some(e0.saturating_sub(below)), e0.checked_add((1u32 << tp) - 1)) {
            (Some(l), Some(h)) => Some((l, h)),
            _ => None,
        }
    } else {
        None
    }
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

/// 8 spread probes, given up at the 5th value. One value 5 times or
/// more and the others once (Sparse): `sort_unstable`. At most 4
/// values: `few4_early`, else many duplicates (FakeZipf):
/// `sort_unstable` (its partitions set the keys equal to the pivot
/// aside at once).
#[inline(never)]
fn probe8(arr: &mut [Key]) -> bool {
    let n = arr.len();
    let mut p = [arr[0]; 8];
    for i in 0..8 {
        p[i] = arr[i * (n - 1) / 7];
    }
    let mut vals = [p[0]; 4];
    let mut cnt = [0usize; 4];
    let mut k = 0;
    for &x in p.iter() {
        match vals[..k].iter().position(|&v| v == x) {
            Some(j) => cnt[j] += 1,
            None if k < 4 => {
                vals[k] = x;
                cnt[k] = 1;
                k += 1;
            },
            None => return false,
        }
    }
    let top = *cnt[..k].iter().max().unwrap();
    if top >= 5 && top + (k - 1) == 8 {
        trace!("short32_dominant");
        arr.sort_unstable();
        return true;
    }
    if few4_early(arr, &p[..]) {
        trace!("short32_few4");
        return true;
    }
    trace!("short32_dups");
    arr.sort_unstable();
    true
}

/// `few4` giving up at the first block of 64 keys holding a key
/// outside the representatives (`few4` reads every key first). The 4
/// comparisons of a key without a `j < k` test (missing values padded
/// with copies, their counts ignored), u32 counters per block:
/// vectorized (Few 4 at 300-600 keys was 1.6-1.8x slower than
/// blazing on the Surface).
fn few4_early(arr: &mut [Key], sample: &[Key]) -> bool {
    let mut reps = [sample[0]; 4];
    let mut k = 1;
    for &v in &sample[1..] {
        if !reps[..k].contains(&v) {
            if k == 4 {
                return false;
            }
            reps[k] = v;
            k += 1;
        }
    }
    reps[..k].sort_unstable();
    let mut c = [0usize; 4];
    let pad = reps[0];
    for r in reps[k..].iter_mut() {
        *r = pad;
    }
    for chunk in arr.chunks(64) {
        let mut cc = [0u32; 4];
        for &x in chunk {
            for j in 0..4 {
                cc[j] += (x == reps[j]) as u32;
            }
        }
        let hit: u32 = cc[..k].iter().sum();
        if hit as usize != chunk.len() {
            return false;
        }
        for j in 0..k {
            c[j] += cc[j] as usize;
        }
    }
    let mut at = 0;
    for j in 0..k {
        arr[at..at + c[j]].fill(reps[j]);
        at += c[j];
    }
    true
}
