// Part of the `chain64` macro body (`mod.rs`), included there: The light chain, the small sorts of the A/B runs, the global trend and the full pass of narrow keys.
// Not a module of its own: it sees the module header of the macro
// (imports, `Key`, the engines' aliases) and the other parts.

/// The light chain takes the array unless it starts with a sorted
/// half (pipe organ: the path's tail first; light 1.7-3.7x slower
/// on the Surface), or the spread pairs go mostly one way, show
/// plateaus (from 2000 keys) or, on x86, sorted runs (from 4096
/// keys): those take the whole path.
#[inline(always)]
fn light_takes(arr: &[Key], known: Unsorted) -> bool {
    let n = arr.len();
    if known.ascending_prefix >= n / 2 {
        return false;
    }
    let probes = known.probes.unwrap_or_else(|| probe_pairs(arr));
    let runs =
        cfg!(not(target_arch = "aarch64")) && n >= 4096 && probes.ascending >= 30;
    // Mostly one way (24 of 32 spread pairs or more: a long sorted
    // run beside random keys, saw teeth, nearly sorted keys): the
    // path's repair and Verge (Asc10pctst / Desc10pct 500-8192:
    // 6-11x slower through the light chain's engine).
    let one_way = probes.ascending.max(probes.descending) >= 24;
    !((n >= 2000 && probes.equal() >= 24) || runs || one_way)
}

/// The light chain (that of the 32-bit keys, without its repair:
/// ordered arrays take the path): few4, range, a dominant value,
/// few, dense on the spread sample; then the engine (no plateaus,
/// heavy, Verge). 151 to 8192 keys:
/// Surface 5-20 % faster on most inputs (Few 4 0.26-0.53),
/// Ryzen 102 cells faster, 7 slower of 217.
fn light(arr: &mut [Key], sort_chunk: &dyn Fn(&mut [Key])) {
    let n = arr.len();
    let sample = spread(arr);
    if few4(arr, &sample) {
        trace!("light_few4");
        return;
    }
    // The sample's bounds read once for range and the full-pass
    // proposal (cold, 500-1000 keys: Ryzen 23-34 cells of 62
    // faster, Haswell 7-32; the Surface level).
    let bounds = detectors::sample_bounds(arr[0], &sample);
    if detectors::range_by(arr, &sample, Some(&bounds)) {
        trace!("light_range");
        return;
    }
    let (lo, hi) = (code(bounds.lo as u64), code(bounds.hi as u64));
    if n <= FULL_PASS_MAX
        && proposes_full_pass(lo, hi, bounds.var as u64, n)
        && full_pass(arr)
    {
        return;
    }
    if dominant16(&sample[..16]) {
        trace!("light_dominant");
        arr.sort_unstable();
        return;
    }
    if (distinct16(&sample) <= 6 || n >= 512)
        && !(sep_mode() & 512 != 0 && few_hopeless(&sample, n))
        && detectors::few(arr, &sample)
    {
        trace!("light_few");
        return;
    }
    if n >= DENSE_MIN {
        let mut sorted = sample;
        sorted.sort_unstable();
        if detectors::dense(arr, &sorted) {
            trace!("light_dense");
            return;
        }
    }
    trace!("light_engine");
    sort_chunk(arr);
}

/// Dev only (feature `ab`): the separate small sort (150 to 3000
/// keys) on the engine `engine` (raw bits), its detectors one by
/// one behind the bits of `m`: 1 all equal, 2 presorted, 4 the
/// ordered shapes to the path (needs 2; with 512 only on a
/// `global_trend`), 8 few4, 16 range, 32 the full pass, 64 a
/// dominant value, 128 few, 256 dense; the
/// head (network, merge, `sort_unstable` to `SMALL`) as the chain.
#[cfg(feature = "ab")]
pub(crate) fn small_ab(arr: &mut [Key], engine: &dyn Fn(&mut [u64]), m: u32) {
    let n = arr.len();
    if n <= NETWORK_MAX {
        network_sort(bits_of(arr), enc64, enc64);
        return;
    }
    if n <= MERGE_MAX {
        merge_sort(bits_of(arr), enc64, enc64);
        return;
    }
    if m & 1 != 0 && all_equal_xor(bits_of(arr)) {
        return;
    }
    let mut known = None;
    if m & 2 != 0 {
        match presorted64(arr) {
            Ok(()) => return,
            Err(k) => known = Some(k),
        }
    }
    if n <= SMALL {
        arr.sort_unstable();
        return;
    }
    let chunk = |c: &mut [Key]| engine(bits_of(c));
    if m & 4 != 0 {
        if let Some(k) = known {
            if !light_takes(arr, k) && (m & 512 == 0 || global_trend(arr)) {
                path(arr, k, &detect, &chunk);
                return;
            }
        }
    }
    if m & 0x1f8 != 0 {
        let sample = spread(arr);
        if m & 8 != 0 && few4(arr, &sample) {
            return;
        }
        let bounds = detectors::sample_bounds(arr[0], &sample);
        if m & 16 != 0 && detectors::range_by(arr, &sample, Some(&bounds)) {
            return;
        }
        let (lo, hi) = (code(bounds.lo as u64), code(bounds.hi as u64));
        if m & 32 != 0
            && n <= FULL_PASS_MAX
            && proposes_full_pass(lo, hi, bounds.var as u64, n)
            && full_pass(arr)
        {
            return;
        }
        if m & 64 != 0 && dominant16(&sample[..16]) {
            arr.sort_unstable();
            return;
        }
        if m & 128 != 0
            && (distinct16(&sample) <= 6 || n >= 512)
            && detectors::few(arr, &sample)
        {
            return;
        }
        if m & 256 != 0 && n >= DENSE_MIN {
            let mut sorted = sample;
            sorted.sort_unstable();
            if detectors::dense(arr, &sorted) {
                return;
            }
        }
    }
    chunk(arr);
}

/// 17 keys at even positions mostly going one way (12 of their 16
/// pairs): a sorted array with some disorder (Middle, Front,
/// Asc10pct: the path's work), not many short runs (saw teeth,
/// Runs: the engine's, their points falling in different runs).
fn global_trend(arr: &[Key]) -> bool {
    let n = arr.len();
    let (mut up, mut down) = (0, 0);
    for i in 0..16 {
        let (a, b) = (arr[i * n / 17], arr[(i + 1) * n / 17]);
        up += (a < b) as usize;
        down += (a > b) as usize;
    }
    up >= 12 || down >= 12
}

/// Up to this size the light chain reads every key once when the
/// sample proposes it (`full_pass`); beyond, the pass was mostly
/// wasted (EightDup 2000: 1.2).
const FULL_PASS_MAX: usize = 1024;

/// The spread sample (its encoded bounds `lo`, `hi` and varying
/// bits `var`) proposes the full pass: at most `EXACT_MAX` varying
/// bits (aarch64: the exact windows; on x86 the DLSD's two 12-bit
/// digits are as fast), or a span below n (a count). Random keys
/// show about 64 varying bits: no pass.
#[inline(always)]
fn proposes_full_pass(lo: u64, hi: u64, var: u64, n: usize) -> bool {
    use crate::v2::engines::small::windows64::EXACT_MAX;
    (cfg!(target_arch = "aarch64") && var.count_ones() <= EXACT_MAX)
        || hi - lo < n as u64
}

/// One pass over the keys (4 lanes): bounds and varying bits. A
/// span below n is counted, at most `EXACT_MAX` varying bits are
/// sorted exactly by byte windows (aarch64). Returns whether the
/// keys are sorted. The sample only proposed: every key is read,
/// nothing is bet. Cold, 500-1000 keys, against the DLSD: TwoDup /
/// EightDup 0.4-0.6, Int 0..n 0.7 (Surface, Haswell; the Ryzen's
/// DLSD is as fast as the count on 1000 distinct keys: 1.14 there,
/// the one cell lost); Normale 10 / Range 2^16 / Timestamps
/// 0.85-0.95 on the Surface (x86: the windows lose 1.1-1.3 to
/// the DLSD, hence aarch64 only).
fn full_pass(arr: &mut [Key]) -> bool {
    use crate::v2::engines::small::windows64::{sort_exact, EXACT_MAX};
    let bits = bits_of(arr);
    let n = bits.len();
    let first = bits[0];
    let (mut lo, mut hi, mut var) = ([u64::MAX; 4], [0u64; 4], [0u64; 4]);
    let (quads, rest) = bits.as_chunks::<4>();
    for q in quads {
        for j in 0..4 {
            let e = code(q[j]);
            lo[j] = lo[j].min(e);
            hi[j] = hi[j].max(e);
            var[j] |= q[j] ^ first;
        }
    }
    for &b in rest {
        let e = code(b);
        lo[0] = lo[0].min(e);
        hi[0] = hi[0].max(e);
        var[0] |= b ^ first;
    }
    let lo = lo.iter().copied().min().unwrap();
    let hi = hi.iter().copied().max().unwrap();
    let var = var[0] | var[1] | var[2] | var[3];
    if var == 0 {
        trace!("light_equal");
        return true;
    }
    if hi - lo < n as u64 {
        trace!("light_count");
        let width = (hi - lo) as usize + 1;
        crate::v2::engines::counting::exact_count(bits, lo, width, code, code);
        return true;
    }
    if cfg!(target_arch = "aarch64") && var.count_ones() <= EXACT_MAX {
        trace!("light_windows");
        // The flip of the encoding (the sign bit for i64).
        sort_exact(bits, code(0), var);
        return true;
    }
    false
}
