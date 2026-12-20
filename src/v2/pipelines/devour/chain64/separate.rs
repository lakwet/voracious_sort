// Part of the `chain64` macro body (`mod.rs`), included there: The separate small sort and its trial modes (repeated keys, mid-size mode).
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
    let m = sep_mode();
    let path_from = if m & 1 != 0 { 0 } else { PATH_FROM };
    let half = m & 2 != 0
        && (known.ascending_prefix >= n / 2
            || (m & 2048 != 0
                && (m & 4096 == 0 || n < PATH_FROM)
                && sorted_end_half(
                    arr,
                    m & 4096 != 0 && known.ascending_prefix > 0,
                    m & 8192 != 0,
                )));
    if half || (n >= path_from && !light_takes(arr, known) && global_trend(arr)) {
        trace!("separate_path");
        path(arr, known, &detect, &engine);
        return;
    }
    let light_from = match m {
        m if m & 4 != 0 => 0,
        m if m & 8 != 0 => 1000,
        m if m & 16 != 0 => 2000,
        _ => usize::MAX,
    };
    if n >= light_from {
        trace!("separate_light");
        light(arr, &engine);
        return;
    }
    let dups = match m {
        m if m & 32 != 0 => 2,
        m if m & 64 != 0 => 4,
        _ => 0,
    };
    // 32768 / 65536 / 131072: the arrays whose generic prefix
    // takes 5 / 4 / 6 digits or more declined too; 16384: the
    // declined arrays to `sort_unstable` (repeated or skewed
    // keys, 500 keys: std 1.4-2.2 ns per key on Sparse / FakeZipf
    // against 3.6-4.0, 6.2 on Clusters against 10.6).
    let prefix_out = match m {
        m if m & 65536 != 0 => 4,
        m if m & 32768 != 0 => 5,
        m if m & 131072 != 0 => 6,
        _ => 0,
    };
    // 262144: the prefix decided on the sample, before min / max;
    // 2097152: the prefix decline up to 1024 keys only (the whole band on
    // small-L2 cores, `prefix_refusal_capped`); 524288 /
    // 1048576: one value on 1 / 2 or 1 / 4 of the sample declined.
    let prefix_out = if m & 2097152 != 0
        && crate::v2::pipelines::devour::chain64::prefix_refusal_capped(n)
    {
        0
    } else {
        prefix_out
    };
    let dominant = match m {
        m if m & 524288 != 0 => 2,
        m if m & 1048576 != 0 => 4,
        _ => 0,
    };
    if (dups != 0 || prefix_out != 0 || dominant != 0) && (m & 256 == 0 || n >= 1000) {
        trace!("separate");
        use self::sm_eng::{
            DECLINE_DOMINANT, DECLINE_PREFIX, DUPS_LATE, PREFIX_EARLY,
        };
        let late = if m & 1024 != 0 { DUPS_LATE } else { 0 };
        let out = prefix_out * DECLINE_PREFIX;
        let early = if m & 262144 != 0 { PREFIX_EARLY } else { 0 };
        let flags = dups | late | out | early | (dominant * DECLINE_DOMINANT);
        if !sm_eng::dlsd_unless_dups(bits_of(arr), flags) {
            trace!("separate_dups");
            if m & 16384 != 0 || (m & 128 != 0 && n < REPEATED_STD_MAX) {
                trace!("separate_std");
                arr.sort_unstable();
            } else if m & 128 != 0 {
                repeated(arr, &engine);
            } else {
                light(arr, &engine);
            }
        }
        return;
    }
    trace!("separate");
    engine(arr);
}

/// The arrays the small engine declines (repeated keys in its
/// sample; bit 128, from `REPEATED_STD_MAX` keys): the light chain's
/// detectors of repeated values only (few4, a dominant value, few),
/// then the engine.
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

/// Dev only (feature `ab`): the mid-size trial mode (`ab_set_mid`;
/// 0 in the library), see `sort_large`.
#[inline(always)]
fn mid_mode() -> u32 {
    #[cfg(feature = "ab")]
    {
        super::AB_MID.load(std::sync::atomic::Ordering::Relaxed)
    }
    #[cfg(not(feature = "ab"))]
    {
        0
    }
}

/// Dev only: the upper size of the mid-size trial's bit 2.
#[cfg_attr(not(feature = "ab"), allow(dead_code))]
const MID_MAX: usize = 1 << 15;

/// The mode of the separate small sort: `LIBRARY_SEP` (with
/// `REPEATS` when the profile declines repeated keys), or (dev only,
/// feature `ab`) the trial mode set by `ab_set_sep`.
#[inline(always)]
pub(crate) fn sep_mode() -> u32 {
    #[cfg(feature = "ab")]
    {
        let m = super::AB_SEP.load(std::sync::atomic::Ordering::Relaxed);
        if m != 0 {
            return m;
        }
    }
    if profile::repeats_declined() {
        LIBRARY_SEP & !16384 | REPEATS
    } else {
        LIBRARY_SEP
    }
}

/// The repeated keys declined (profile `repeats_declined`): 64 four
/// equal neighbours or more in the engine's sorted sample (16 keys up
/// to 4096: a few values each drawn about once in 16 show that many,
/// spread keys none), 128 the declined arrays below
/// `REPEATED_STD_MAX` keys to `sort_unstable`, from there to the
/// repeated values' detectors (`repeated`). 16384 off: its other
/// declines (one dominant value, a long prefix) take that route too.
pub(crate) const REPEATS: u32 = 64 | 128;

/// Below this size the arrays declined for repeated keys go to
/// `sort_unstable`: log2(n) <= 10 comparisons a key, the bound of the
/// prefix decline on x86 (2097152); the few count's spread sample and
/// table cost more there (f64, cold, 700-1000 keys: Few 16 0.74-0.76
/// of the time through the standard sort against 1.04-1.07 through the
/// detectors, Heavy 4 0.82-0.92 against 1.10-1.29; with 512 as bound,
/// 7 cells of 59 lost at 700 keys on the three machines).
const REPEATED_STD_MAX: usize = 1024;

/// The library's mode of the separate small sort (bits of
/// `separate`): 2 a sorted half to the path, 2048 at either end and
/// either way (`sorted_end_half`), 4096 that scan only below
/// `PATH_FROM`, the ascending prefix already known not scanned
/// again. Cold, against the best rival per cell, 300 / 500 keys:
/// Ryzen u64 +3 / +3 cells (two code placements +2 / +3), i64
/// +1 / +2; Surface +2 / +3 (u64), +2 / +1 (i64); Core Ultra
/// level (Asc / Desc 10pct st 0.27-0.43 of the time, the rivals
/// still ahead). 1000 keys and more unchanged.
/// And the arrays the small engine declines to `sort_unstable`
/// (16384): one value on half its sample or more (524288: the
/// standard sort's partition settles the keys equal to its pivot in
/// one pass), or a prefix of 6 digits or more (131072: the standard
/// sort's log2(n) comparisons a key against 6 radix passes and
/// more), on x86 up to 1024 keys only (2097152: log2(n) <= 10;
/// beyond, the engine stays faster on the Ryzen 9 3950X: Clusters /
/// Bimodal 1500-3000 1.05-1.39 when declined), except on small-L2
/// cores (`prefix_refusal_capped`: the i5-4690K gains in the whole
/// band); ARM in the whole band (Surface, cold, 300-3000: Clusters
/// 0.65-0.89, Exponential 0.54-0.79). Ryzen, cold, two placements:
/// Sparse 90 % 500-3000 0.50-0.58, FakeZipf 0.73-0.84, Exponential /
/// Bimodal / Clusters 500-700 0.72-0.95.
const LIBRARY_SEP: u32 = 2 | 2048 | 4096 | 16384 | 131072 | 524288
    | if cfg!(target_arch = "aarch64") { 0 } else { 2097152 };
