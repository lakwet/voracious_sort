// Part of the `chain32` macro body (`mod.rs`), included there: The short arrays: short32, its probes, bounds and scan, the counting on the stack, the short radix passes.
// Not a module of its own: it sees the module header of the macro
// (imports, `Key`, the engines' aliases) and the other parts.

/// The short sort (up to `SHORT32_MAX` keys), few questions. One
/// pass: the descents and the bounds (ORs of the distances to the
/// first key); sorted or reversed (no descent, or all); a range of
/// at most n values counted; 8 spread probes (at most 4 values, a
/// dominant one, many duplicates); x86: the SIMD networks, then the
/// short radix sort up to `SHORT_MAX` keys; else the DLSD.
fn short32(arr: &mut [Key]) {
    let n = arr.len();
    if (profile::NET_NARROW || ab_flag!(AB_NET_NARROW))
        && n <= simd::SIMD_MAX
        && simd::available()
        && net_narrow(bits_of(arr))
    {
        trace!("short32_net");
        direct(arr);
        return;
    }
    if cfg!(target_arch = "aarch64")
        && (profile::SKIP_SCAN || ab_flag!(AB_SKIP_SCAN))
        && probes_wide(bits_of(arr))
    {
        if probe8(arr) {
            return;
        }
        trace!("short32_dlsd");
        small_dlsd(bits_of(arr));
        return;
    }
    let (up, down, desc, e0, any_below) = short_scan(bits_of(arr));
    if desc == 0 {
        trace!("short32_sorted");
        return;
    }
    if desc == n - 1 {
        trace!("short32_reversed");
        arr.reverse();
        return;
    }
    let bounds = short_bounds(up, down, e0, any_below);
    if let Some((lo, hi)) = bounds {
        // Counted up to n values (as blazing-radix); up to 256 on the
        // stack.
        if ((hi - lo) as usize) < n {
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

/// The DLSD of the small arrays (or the type's own engine).
#[inline(always)]
fn small_dlsd(bits: &mut [u32]) {
    if profile::small_engine(bits) {
        return;
    }
    st_eng::dlsd(bits);
}

/// Rule A on 8 spread probes: a span under 1024 values (the SIMD
/// networks beat `short32` there up to 512 keys: Composite 0.72-0.78,
/// Clusters 0.76-0.84, Exponential 0.68-0.74).
#[inline(always)]
pub(crate) fn net_narrow(bits: &[u32]) -> bool { (probes_span(bits) as usize) < 1024 }

/// Span of 8 spread keys (encoded).
#[inline(always)]
fn probes_span(bits: &[u32]) -> u32 {
    let step = bits.len() / 8;
    let (mut lo, mut hi) = (codec(bits[0]), codec(bits[0]));
    for i in 1..8 {
        let e = codec(bits[i * step]);
        lo = lo.min(e);
        hi = hi.max(e);
    }
    hi - lo
}

/// 8 spread keys (encoded) spanning at
/// least n values: the whole array does too (the sample's span is
/// a lower bound), so no count path of `short32` can apply.
#[inline(always)]
pub(crate) fn probes_wide(bits: &[u32]) -> bool {
    let n = bits.len();
    let step = n / 8;
    let (mut lo, mut hi) = (codec(bits[0]), codec(bits[0]));
    for i in 1..8 {
        let e = codec(bits[i * step]);
        lo = lo.min(e);
        hi = hi.max(e);
    }
    (hi - lo) as usize >= n
}

/// The one pass of `short32` on raw bits: the ORs of the distances
/// to the first key above and below it, the descents, the first
/// key (encoded), whether a key lies below it.
#[inline(always)]
fn short_scan(bits: &[u32]) -> (u32, u32, usize, u32, bool) {
    let e0 = codec(bits[0]);
    let (up, down, desc, any) = bits.iter().zip(&bits[1..]).fold(
        (0u32, 0u32, 0u32, 0u32),
        |(u, dn, d, a_), (&a, &b)| {
            let (ea, eb) = (codec(a), codec(b));
            let x = eb.wrapping_sub(e0);
            let below = ((x as i32) >> 31) as u32;
            (u | (x & !below), dn | (!x & below), d + (ea > eb) as u32, a_ | below)
        },
    );
    (up, down, desc as usize, e0, any != 0)
}

/// Bounds of the encoded keys from the scan of `short32` (powers of
/// two around the first key); `None` beyond 30 bits either side.
#[inline(always)]
pub(crate) fn short_bounds(
    up: u32,
    down: u32,
    e0: u32,
    any_below: bool,
) -> Option<(u32, u32)> {
    let tp = 32 - up.leading_zeros();
    let tn = 32 - down.leading_zeros();
    // No key below the first one: the low bound is the first key
    // (`e0 - 1` underflowed at 0 and dropped the bounds: saws, Int
    // 0..n starting at their minimum).
    let below = if !any_below { 0 } else { 1u32 << tn };
    if tp < 31 && tn < 31 {
        let low = if profile::BOUNDS_FIX || ab_flag!(AB_BOUNDS_FIX) {
            Some(e0.saturating_sub(below))
        } else {
            e0.checked_sub(below)
        };
        match (low, e0.checked_add((1u32 << tp) - 1)) {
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
    // Dev only (feature `ab`, `AB_COUNT4`): blocks of 4 keys (one
    // 16-byte store), at least one per value (no test on the
    // count), while 4 keys fit before the end (Small1 / Pipe
    // Organ at 500: ~2 keys per value, 64-byte blocks wrote 8x).
    #[cfg(feature = "ab")]
    // At most 2 keys per value on average (Small1, Pipe Organ;
    // Int 0..100 at 500, 5 per value: 1.08-1.13).
    if crate::v2::devour::AB_COUNT4.load(std::sync::atomic::Ordering::Relaxed)
        && n <= 2 * width
    {
        let mut d = 0;
        while d < width {
            let c = (a[d] + b[d]) as usize;
            let v = codec(lo + d as u32);
            let end = at + c;
            if end + 16 > n || at + 8 > n {
                break;
            }
            // 8 keys always (two 16-byte stores, no test: a loop
            // of 1 or 2 rounds mispredicted per value, Int 0..100
            // at 500 1.75x), blocks of 16 past 8 keys (a test
            // predictable per shape).
            bits[at..at + 8].copy_from_slice(&[v; 8]);
            if c > 8 {
                let block = [v; 16];
                let mut p = at + 8;
                while p < end {
                    bits[p..p + 16].copy_from_slice(&block);
                    p += 16;
                }
            }
            at = end;
            d += 1;
        }
        while d < width {
            let c = (a[d] + b[d]) as usize;
            bits[at..at + c].fill(codec(lo + d as u32));
            at += c;
            d += 1;
        }
        return;
    }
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
        #[cfg(feature = "ab")]
        if crate::v2::devour::AB_DOM_ASIDE.load(std::sync::atomic::Ordering::Relaxed) {
            let j = (0..k).max_by_key(|&j| cnt[j]).unwrap();
            dominant_aside(arr, vals[j]);
            return true;
        }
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

/// The short radix sort of `short32` (x86, up to `SHORT_MAX` keys),
/// on raw bits whose encoded keys lie in `lo..=hi`: the top
/// log2(n) + 3 bits of `key - lo` (at most 12), one pass up to 8
/// bits, else 2 LSD passes, both histograms in one read, buffer and
/// counters on the stack; then an insertion sort finishes the keys
/// sharing a prefix (`sort_unstable` beyond 2n moves: clustered
/// keys). No sample, no allocation (the 16-bit short LSD's approach).
fn short_radix(bits: &mut [u32], lo: u32, hi: u32) {
    let n = bits.len();
    debug_assert!(n <= SHORT_MAX);
    let range = hi - lo;
    if range == 0 {
        return;
    }
    let top = 32 - range.leading_zeros();
    let log_n = usize::BITS - n.leading_zeros();
    let p = (log_n + 3).min(top);
    let base = top - p;
    // At most 8 bits: one pass (a counting sort that moves the keys:
    // a range of 256 values at 150 keys, where writing the values
    // back from 256 counters costs 2.5x).
    if p <= 8 {
        radix_one_pass(bits, lo, base, p);
    } else {
        radix_two_passes(bits, lo, base, p);
    }
}

/// `short_radix` in one pass: the top `p` (at most 8) bits of
/// `key - lo` counted, the keys moved; the insertion finish
/// unless the digit covers the whole key.
#[inline(always)]
fn radix_one_pass(bits: &mut [u32], lo: u32, base: u32, p: u32) {
    let n = bits.len();
    let key = |b: u32| (codec(b).wrapping_sub(lo) >> base) as usize;
    let mut c = [0u32; 256];
    let c = &mut c[..1 << p];
    for &b in bits.iter() {
        // SAFETY: key < 2^p <= 256.
        unsafe { *c.get_unchecked_mut(key(b)) += 1 };
    }
    let mut sum = 0;
    for x in c.iter_mut() {
        let v = *x;
        *x = sum;
        sum += v;
    }
    let mut store = [0u32; SHORT_MAX];
    let buf = &mut store[..n];
    // SAFETY: as above; each head plus its keys written is below n.
    unsafe {
        for &b in bits.iter() {
            let at = c.get_unchecked_mut(key(b));
            *buf.get_unchecked_mut(*at as usize) = b;
            *at += 1;
        }
    }
    bits.copy_from_slice(buf);
    if base > 0 {
        finish_short(bits, n);
    }
}

/// `short_radix` in two LSD passes on the top `p` (9 to 12) bits of
/// `key - lo`, both histograms in one read; the insertion finish
/// unless the digits cover the whole key.
#[inline(always)]
fn radix_two_passes(bits: &mut [u32], lo: u32, base: u32, p: u32) {
    let n = bits.len();
    let w0 = p / 2;
    let m0 = (1u32 << w0) - 1;
    let key = |b: u32| codec(b).wrapping_sub(lo) >> base;
    let (mut c0, mut c1) = ([0u32; 128], [0u32; 128]);
    for &b in bits.iter() {
        let k = key(b);
        // SAFETY: k < 2^p, p <= 12, so both digits are below 128.
        unsafe {
            *c0.get_unchecked_mut((k & m0) as usize) += 1;
            *c1.get_unchecked_mut((k >> w0) as usize) += 1;
        }
    }
    let (mut s0, mut s1) = (0u32, 0u32);
    for d in 0..128 {
        let (a, b) = (c0[d], c1[d]);
        c0[d] = s0;
        c1[d] = s1;
        s0 += a;
        s1 += b;
    }
    let mut store = [0u32; SHORT_MAX];
    let buf = &mut store[..n];
    // SAFETY (both passes): the digits are below 128 (above); each
    // head plus the keys of its bucket already written is below n.
    unsafe {
        for &b in bits.iter() {
            let d = (key(b) & m0) as usize;
            let at = c0.get_unchecked_mut(d);
            *buf.get_unchecked_mut(*at as usize) = b;
            *at += 1;
        }
        for &b in buf.iter() {
            let d = (key(b) >> w0) as usize;
            let at = c1.get_unchecked_mut(d);
            *bits.get_unchecked_mut(*at as usize) = b;
            *at += 1;
        }
    }
    if base == 0 {
        return;
    }
    finish_short(bits, n);
}

/// The insertion finish of the short radix sort: a block of 16
/// keys in order passed in one test; `sort_unstable` beyond 2n moves.
fn finish_short(bits: &mut [u32], n: usize) {
    let mut moves = 0;
    let (mut i, mut test_at) = (1, 1);
    while i < n {
        if i >= test_at && i + 16 <= n {
            let block = &bits[i - 1..i + 16];
            let mut in_order = true;
            for p in 0..16 {
                in_order &= codec(block[p]) <= codec(block[p + 1]);
            }
            if in_order {
                i += 16;
                continue;
            }
            test_at = i + 16;
        }
        let v = bits[i];
        let kv = codec(v);
        if codec(bits[i - 1]) > kv {
            let mut j = i;
            while j > 0 && codec(bits[j - 1]) > kv {
                bits[j] = bits[j - 1];
                j -= 1;
            }
            bits[j] = v;
            moves += i - j;
            if moves > 2 * n {
                bits.sort_unstable_by_key(|&b| codec(b));
                return;
            }
        }
        i += 1;
    }
}
