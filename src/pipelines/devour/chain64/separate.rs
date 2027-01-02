// Part of the `chain64` macro body (`mod.rs`), included there: The separate small
// sort and its declined arrays.
// Not a module of its own: it sees the module header of the macro
// (imports, `Key`, the engines' aliases) and the other parts.

/// The separate small sort (`SMALL` to `SEPARATE_MAX` keys, after the constant and presorted
/// checks): from `PATH_FROM` keys the long runs of one key are set in order as runs, and the
/// ordered shapes the light chain leaves to the path, when they also show a `global_trend`, go to
/// the path; up to `MERGED_MOST` keys, those within a narrow range are counted; everything else to
/// the small engine (`sort_small64.rs`): its own min / max and sample count the spans up to n and
/// the few values. Against the light chain, cold, 300 to 3000 keys: up to twice as many cells
/// won over the best other crate (Ryzen 9 3950X, Snapdragon X).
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
    let mut known = known;
    if !half && n >= PATH_FROM {
        let probes = known.probes.unwrap_or_else(|| probe_pairs(arr));
        known.probes = Some(probes);
        if plateaus(arr, probes.equal()) {
            trace!("separate_plateaus");
            return;
        }
    }
    if half || (n >= PATH_FROM && !light_takes(arr, known) && global_trend(arr)) {
        trace!("separate_path");
        path(arr, known, &detect, usize::MAX, &engine);
        return;
    }
    // Integers within a narrow range: counted before any sample is taken (Ryzen 9 3950X and
    // i5-4690K, 260 to 1000 keys, 7 shapes: 0.7 to 0.95 of the time). Not when 8 of them lie within
    // 4 values: two values alone, or one that most keys have, which the engine sets apart faster.
    if n <= MERGED_MOST && crate::engines::tiny::counted64(bits_of(arr), enc64, enc64, 5) {
        trace!("separate_counted");
        return;
    }
    trace!("separate");
    use self::sm_eng::DECLINE_PREFIX;
    let merged = n <= MERGED_MOST && crate::engines::tiny::available();
    let digits = match merged {
        true => PREFIX_MERGED + usize::from(n > MERGED_LEVEL),
        false => PREFIX_REFUSED,
    };
    let repeats = if profile::repeats_declined() { REPEATS } else { 0 };
    let capped = !merged
        && cfg!(not(target_arch = "aarch64"))
        && crate::pipelines::devour::chain64::prefix_refusal_capped(n);
    let prefix = if capped { 0 } else { digits * DECLINE_PREFIX };
    if !sm_eng::dlsd_unless_dups(bits_of(arr), repeats | prefix) {
        trace!("separate_dups");
        if crate::engines::tiny::merged64(bits_of(arr), enc64, enc64) {
            trace!("separate_merged");
            return;
        }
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
/// for a long prefix too.
const REPEATS: usize = 4;

/// Below this size the arrays declined for repeated keys go to
/// `sort_unstable`: log2(n) <= 10 comparisons a key, the bound of the
/// prefix decline on x86 (`prefix_refusal_capped`); the few count's spread
/// sample and table cost more there (f64, cold, 700-1000 keys: Few 16
/// 0.74-0.76 of the time through the standard sort against 1.04-1.07 through
/// the detectors, Heavy 4 0.82-0.92 against 1.10-1.29; with 512 as bound,
/// 7 cells of 59 lost at 700 keys on the three machines).
const REPEATED_STD_MAX: usize = 1024;

/// The arrays the small engine declines, to `sort_unstable`: a prefix of `PREFIX_REFUSED` digits
/// or more (the standard sort's log2(n) comparisons a key against 6 radix passes and more): in the
/// whole band on ARM and on small-L2 cores (`prefix_refusal_capped`), up to 1024 keys on the
/// others. Cold, clusters and bells: 0.54-0.95 of the engine's time where it declines.
const PREFIX_REFUSED: usize = 6;

/// As `PREFIX_REFUSED` where blocks sorted by the networks are merged instead (`tiny::merged64`);
/// over `MERGED_LEVEL` keys they are merged once more, which costs about what one more digit does
/// (2000 `f64` of both signs, four digits or merged: 4.7 and 5.3 ns a key, Apple M2).
const PREFIX_MERGED: usize = 4;
const MERGED_LEVEL: usize = 1024;
