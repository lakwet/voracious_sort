// Part of the `chain64` macro body (`mod.rs`), included there: The separate small sort and its trial modes (repeated keys, sorted end, Chao1 guard, mid-size mode).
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
    // 2097152: the prefix decline up to 1024 keys only; 524288 /
    // 1048576: one value on 1 / 2 or 1 / 4 of the sample declined.
    let prefix_out = if m & 2097152 != 0 && n > 1024 { 0 } else { prefix_out };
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
            if m & 16384 != 0 {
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

/// Dev only (feature `ab`): the arrays the small engine declines
/// (repeated keys in its sample): the light chain's detectors of
/// repeated values only (few4, a dominant value, few), then the
/// engine.
fn repeated(arr: &mut [Key], engine: &dyn Fn(&mut [Key])) {
    let n = arr.len();
    let sample = spread(arr);
    if few4(arr, &sample) {
        trace!("light_few4");
        return;
    }
    if dominant16(&sample[..16]) {
        trace!("light_dominant");
        arr.sort_unstable();
        return;
    }
    if (distinct16(&sample) <= 6 || n >= 512) && detectors::few(arr, &sample) {
        trace!("light_few");
        return;
    }
    trace!("light_engine");
    engine(arr);
}

/// Half the array or more sorted at one end, either way (a
/// descending prefix: Desc 10pct; a sorted suffix after random
/// keys: Asc / Desc 10pct st), the presorted
/// check having seen only an ascending prefix. Three spread pairs
/// first (end, quarter, middle), then the scan to the first break.
/// `asc_known`: the ascending prefix already measured (presorted),
/// not scanned again; `pairs`: the adjacent pairs at the quarter
/// and the middle tested too (they must go the same way).
fn sorted_end_half(arr: &[Key], asc_known: bool, pairs: bool) -> bool {
    use crate::v2::runs::verge::scan::{
        explore_backward_asc, explore_backward_desc, explore_forward_asc,
        explore_forward_desc,
    };
    let n = arr.len();
    let (h, q, l) = (n / 2, n / 4, n - 1);
    let ge = |a: usize, b: usize| arr[a] >= arr[b];
    let le = |a: usize, b: usize| arr[a] <= arr[b];
    // The adjacent pairs at the quarter and near the middle of
    // the prefix (`front`) or of the suffix, when `pairs`.
    let front =
        |f: &dyn Fn(usize, usize) -> bool| !pairs || (f(q - 1, q) && f(h - 2, h - 1));
    let back = |f: &dyn Fn(usize, usize) -> bool| {
        !pairs || (f(l - q, l - q + 1) && f(l - h + 1, l - h + 2))
    };
    (ge(0, 1)
        && ge(1, q)
        && ge(q, h)
        && front(&ge)
        && explore_forward_desc(arr, 0) >= h)
        || (!asc_known
            && le(0, 1)
            && le(1, q)
            && le(q, h)
            && front(&le)
            && explore_forward_asc(arr, 0) >= h)
        || (le(l - 1, l)
            && le(l - q, l - 1)
            && le(l - h, l - q)
            && back(&le)
            && n - explore_backward_asc(arr, l, 0) >= h)
        || (ge(l - 1, l)
            && ge(l - q, l - 1)
            && ge(l - h, l - q)
            && back(&ge)
            && n - explore_backward_desc(arr, l, 0) >= h)
}

/// Dev only (feature `ab`): more than `FEW_MAX` values for sure
/// (Chao1, a lower bound of the number of values from the
/// spread sample's d values, f1 seen once, f2 twice:
/// `d + f1 (f1 - 1) / 2 (f2 + 1)`). Heavy 4 (40 % random keys) passes `few`'s
/// half-distinct test, then fails its count after ~640 keys and
/// a 12 KiB table; a sample's singletons alone (Good-Turing)
/// also rejected EightDup 2048, whose values repeat a few times.
fn few_hopeless(sample: &[Key; SAMPLE], _n: usize) -> bool {
    const SLOTS: usize = 2 * SAMPLE;
    let mut keys = [0 as Key; SLOTS];
    let mut counts = [0u8; SLOTS];
    for &v in sample {
        let mut h = ((v as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15) >> 57) as usize;
        while counts[h] != 0 && keys[h] != v {
            h = (h + 1) & (SLOTS - 1);
        }
        keys[h] = v;
        counts[h] += 1;
    }
    let seen = |k: u8| counts.iter().filter(|&&c| c == k).count();
    let (d, f1, f2) = (SLOTS - seen(0), seen(1), seen(2));
    d + f1 * f1.saturating_sub(1) / (2 * (f2 + 1)) > crate::v2::detectors::special::FEW_MAX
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

/// The mode of the separate small sort: `LIBRARY_SEP`, or (dev
/// only, feature `ab`) the trial mode set by `ab_set_sep`.
#[inline(always)]
fn sep_mode() -> u32 {
    #[cfg(feature = "ab")]
    {
        let m = super::AB_SEP.load(std::sync::atomic::Ordering::Relaxed);
        if m != 0 {
            return m;
        }
    }
    LIBRARY_SEP
}

/// The library's mode of the separate small sort (bits of
/// `separate`): 2 a sorted half to the path, 2048 at either end and
/// either way (`sorted_end_half`), 4096 that scan only below
/// `PATH_FROM`, the ascending prefix already known not scanned
/// again. Cold, against the best rival per cell, 300 / 500 keys:
/// Ryzen u64 +3 / +3 cells (two code placements +2 / +3), i64
/// +1 / +2; Surface +2 / +3 (u64), +2 / +1 (i64); Core Ultra
/// level (Asc / Desc 10pct st 0.27-0.43 of the time, the rivals
/// still ahead). 1000 keys and more unchanged.
const LIBRARY_SEP: u32 = 2 | 2048 | 4096;
