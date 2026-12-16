// Part of the `chain64` macro body (`mod.rs`), included there: The light chain.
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
    if n >= DENSE_MIN && detectors::dense_possible(n, &sample) {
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

/// Up to this size the light chain reads every key once when the
/// sample proposes it (`full_pass`); beyond, the pass was mostly
/// wasted (EightDup 2000: 1.2).
const FULL_PASS_MAX: usize = 1024;
