// Part of the `chain64` macro body (`mod.rs`), included there: The separate small sort.
// Not a module of its own: it sees the module header of the macro
// (imports, `Key`, the engines' aliases) and the other parts.

/// The separate small sort (`SMALL` to `SEPARATE_MAX` keys, after
/// the constant and presorted checks): from `PATH_FROM` keys the
/// ordered shapes the light chain leaves to the path, when they
/// also show a `global_trend`, go to the path; everything else to
/// the small engine (`sort_small64.rs`), no other detector: its
/// own min / max and sample count the spans below n and the few
/// values. Built from the bare engine, detectors added while they
/// pay (Axelle's plan: one sort per size band). Cold, against the
/// best rival per cell (cells won of 62, 300 / 500 / 1000 / 2000 /
/// 3000 keys), against the light chain: Ryzen 23 / 26-29 / 21-38
/// / 36 / 34-38 (light chain 13-16 / 20 / 19 / 20 / 24), Surface
/// 21 / 27 / 36 / 35 / 36 (11 / 20 / 19 / 32 / 40: ARM stops at
/// 2048).
fn separate(arr: &mut [Key], known: Unsorted) {
    let n = arr.len();
    let engine = |c: &mut [Key]| sm_eng::dlsd(bits_of(c));
    // A sorted half to the path: the ascending prefix (known), else, below
    // `PATH_FROM`, either end either way (`sorted_end_half`; the ascending
    // prefix already known not scanned again). Cold, against the best rival
    // per cell, 300 / 500 keys: Ryzen u64 +3 / +3 cells (two code placements
    // +2 / +3), i64 +1 / +2; Surface +2 / +3 (u64), +2 / +1 (i64); Core
    // Ultra level (Asc / Desc 10pct st 0.27-0.43 of the time, the rivals
    // still ahead). 1000 keys and more unchanged.
    let half = known.ascending_prefix >= n / 2
        || (n < PATH_FROM && sorted_end_half(arr, known.ascending_prefix > 0));
    if half || (n >= PATH_FROM && !light_takes(arr, known) && global_trend(arr)) {
        trace!("separate_path");
        path(arr, known, &detect, &engine);
        return;
    }
    trace!("separate");
    engine(arr);
}
