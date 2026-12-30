// Part of the `chain64` macro body (`mod.rs`), included there: The separate small
// sort and its declined arrays.
// Not a module of its own: it sees the module header of the macro
// (imports, `Key`, the engines' aliases) and the other parts.

/// The separate small sort (`SMALL` to `SEPARATE_MAX` keys, after
/// the constant and presorted checks): from `PATH_FROM` keys the
/// ordered shapes the light chain leaves to the path, when they
/// also show a `global_trend`, go to the path; everything else to
/// the small engine (`sort_small64.rs`), no other detector: its
/// own min / max and sample count the spans below n and the few
/// values. Built from the bare engine, detectors added while they
/// pay (one sort per size band). Cold, against the
/// best rival per cell (cells won of 62, 300 / 500 / 1000 / 2000 /
/// 3000 keys), against the light chain: Ryzen 23 / 26-29 / 21-38
/// / 36 / 34-38 (light chain 13-16 / 20 / 19 / 20 / 24), Surface
/// 21 / 27 / 36 / 35 / 36 (11 / 20 / 19 / 32 / 40: ARM stops at
/// 2048).
fn separate(arr: &mut [Key], known: Unsorted) {
    let n = arr.len();
    let engine = |c: &mut [Key]| sm_eng::dlsd(bits_of(c));
    // A sorted half to the path, at either end and either way; the scan
    // only below `PATH_FROM`, the ascending prefix already known not
    // scanned again. Cold, against the best rival per cell, 300 / 500 keys:
    // Ryzen u64 +3 / +3 cells (two code placements +2 / +3), i64 +1 / +2;
    // Surface +2 / +3 (u64), +2 / +1 (i64); Core Ultra level (Asc / Desc
    // 10pct st 0.27-0.43 of the time, the rivals still ahead).
    let half = known.ascending_prefix >= n / 2
        || (n < PATH_FROM && sorted_end_half(arr, known.ascending_prefix > 0));
    if half || (n >= PATH_FROM && !light_takes(arr, known) && global_trend(arr)) {
        trace!("separate_path");
        path(arr, known, &detect, usize::MAX, &engine);
        return;
    }
    trace!("separate");
    use self::sm_eng::{DECLINE_DOMINANT, DECLINE_PREFIX};
    let repeats = if profile::repeats_declined() { REPEATS } else { 0 };
    let capped = cfg!(not(target_arch = "aarch64"))
        && crate::pipelines::devour::chain64::prefix_refusal_capped(n);
    let prefix = if capped { 0 } else { PREFIX_REFUSED * DECLINE_PREFIX };
    let declines = repeats | prefix | (DOMINANT_SHARE * DECLINE_DOMINANT);
    if !sm_eng::dlsd_unless_dups(bits_of(arr), declines) {
        trace!("separate_dups");
        if !profile::repeats_declined() || n < REPEATED_STD_MAX {
            trace!("separate_std");
            arr.sort_unstable();
        } else {
            repeated(arr, &engine);
        }
    }
}

/// The arrays the small engine declines from `REPEATED_STD_MAX` keys on, where
/// the profile declines repeated keys: the light chain's detectors of repeated
/// values only (few4, a dominant value, few), then the engine.
fn repeated(arr: &mut [Key], engine: &dyn Fn(&mut [Key])) {
    if !repeated_values(arr) {
        trace!("light_engine");
        engine(arr);
    }
}

/// The light chain's detectors of repeated values (few4, a dominant
/// value, few); true when one sorted the keys.
pub(crate) fn repeated_values(arr: &mut [Key]) -> bool {
    let n = arr.len();
    let sample = spread(arr);
    if few4(arr, &sample) {
        trace!("light_few4");
        return true;
    }
    if dominant16(&sample[..16]) {
        trace!("light_dominant");
        arr.sort_unstable();
        return true;
    }
    let few = (distinct16(&sample) <= 6 || n >= 512) && detectors::few(arr, &sample);
    if few {
        trace!("light_few");
    }
    few
}

/// The repeated keys declined (profile `repeats_declined`): four equal
/// neighbours or more in the engine's sorted sample (16 keys up to 4096: a few
/// values each drawn about once in 16 show that many, spread keys none). The
/// declined arrays below `REPEATED_STD_MAX` keys to `sort_unstable`, from
/// there to the repeated values' detectors (`repeated`), the arrays declined
/// for one dominant value or a long prefix too.
const REPEATS: usize = 4;

/// Below this size the arrays declined for repeated keys go to
/// `sort_unstable`: log2(n) <= 10 comparisons a key, the bound of the
/// prefix decline on x86 (`prefix_refusal_capped`); the few count's spread
/// sample and table cost more there (f64, cold, 700-1000 keys: Few 16
/// 0.74-0.76 of the time through the standard sort against 1.04-1.07 through
/// the detectors, Heavy 4 0.82-0.92 against 1.10-1.29; with 512 as bound,
/// 7 cells of 59 lost at 700 keys on the three machines).
const REPEATED_STD_MAX: usize = 1024;

/// The arrays the small engine declines, to `sort_unstable`: one value on
/// half its sample or more (`DOMINANT_SHARE`: the standard sort's partition
/// settles the keys equal to its pivot in one pass), or a prefix of
/// `PREFIX_REFUSED` digits or more (the standard sort's log2(n) comparisons a
/// key against 6 radix passes and more), on x86 up to 1024 keys only
/// (log2(n) <= 10; beyond, the engine stays faster on the Ryzen 9 3950X:
/// Clusters / Bimodal 1500-3000 1.05-1.39 when declined), except on small-L2
/// cores (`prefix_refusal_capped`: the i5-4690K gains in the whole band); ARM
/// in the whole band (Surface, cold, 300-3000: Clusters 0.65-0.89,
/// Exponential 0.54-0.79). Ryzen, cold, two placements: Sparse 90 % 500-3000
/// 0.50-0.58, FakeZipf 0.73-0.84, Exponential / Bimodal / Clusters 500-700
/// 0.72-0.95.
const PREFIX_REFUSED: usize = 6;
const DOMINANT_SHARE: usize = 2;
