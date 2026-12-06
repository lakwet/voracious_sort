//! Dev only (feature `ab`): the A/B copy of the 64-bit chain, one macro for
//! both types; trials go here first, behind a switch set per sort, the
//! library chain staying as measured. The trial mask 2967684 (light chain
//! with its one-way rule, rollercoaster from 2^18 keys, keys narrowed from
//! 2^22 and on a global trend, ARM few4 first and constant scan) is the
//! library's `chain64`; 0 the chain before it.

/// The trial mask of the copies (see `trial` in the macro).
pub(crate) static TRIAL64: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

macro_rules! chain64_ab {
    ($m:ident, $t:ty, $enc:ident, $d:ident, $w:ident, $r:ident, $s:ident, $signed:expr) => {
        pub(crate) mod $m {
            use std::mem::MaybeUninit;

            use crate::v2::cache::{budget, Budget};
            use crate::v2::decide::path::{can_skip_verge, merges_unpredictable, starts_with_random_runs};
            use crate::v2::decide::shape::clustered;
            use crate::v2::devour::keys::*;
            use crate::v2::devour::DevourSort;
            use crate::v2::engines::small::{merge_sort, network_sort, MERGE_MAX, NETWORK_MAX};
            use crate::v2::engines::{dlsd::$d as dd, lsd::$w as ww, roller::$r as rr};
            use crate::v2::inspect::presorted::{presorted, repair_nearly_sorted, Unsorted};
            use crate::v2::runs::merge::{self, merge_runs};
            use crate::v2::runs::verge::verge_sort_preprocessing_fast;
            use crate::v2::special::heavy::{
                dominant, heavy_sorted_by, heavy_sorted_inline, may_be_heavy, HEAVY_MIN,
            };
            use crate::v2::special::plateaus::plateaus;
            use crate::v2::special::{spread, DENSE_MIN, SAMPLE};

            /// Trial switches (a bit mask set by the A/B example before each
            /// sort, `ab_set_trial64`; 0: the library's chain): 1 narrowed keys in the engine step (span
            /// within 32 bits), 2 the reduced-buffer LSD there (33-40 bits),
            /// 4 the rollercoaster only from 2^18 keys, 8 the stack DLSD
            /// (`dlsd_stack`) instead of the heap one, 16 narrowed keys first
            /// in the detectors (before the range count), 32 up to `LIGHT_MAX`
            /// keys the engine at once after the order scan, 64 the same after
            /// the near-sorted repair, 128 the light chain of the 32-bit keys
            /// (`light`) up to `LIGHT_MAX` keys, 256 the short sort of the
            /// 32-bit keys (`short64`) up to `SHORT64_MAX` keys, 512 its short
            /// radix sort (instead of the DLSD) when the bounds are known, 1024
            /// its fixes: sorted halves and few descents left to the path, up
            /// to 256 values counted on the stack, 2048 narrowed keys from 2^22
            /// keys when 16 spread keys lie within 2^33, 4096 in the light chain
            /// the exact-digit LSD (at most 22 varying bits), 8192 in the light
            /// chain the keys narrowed to 32 bits when the sample allows, 16384
            /// in the engine step from 4096 keys with a global trend (not
            /// local) the keys narrowed to 32 bits, 32768 with such a trend the
            /// DLSD even when its sample looks clustered (Snowflake), 65536 the
            /// light chain leaves to the path the arrays whose spread pairs go
            /// 24 or more of 32 one way, 131072 the same for 24 to 29 of 32,
            /// from 30 the path only when the repair fails, 262144 few4 first in
            /// the path's detectors (ARM only), 524288 ARM: the constant-array XOR scan
            /// before `presorted`, 1048576 `few4_early` for `few4`, 2097152 the
            /// trend narrowing from 600 keys (instead of 4096; x86 only),
            /// 4194304 the constant-array XOR scan on every architecture
            /// (`constant_xor`, block size by 8388608 / 16777216), 33554432 /
            /// 67108864 / 134217728 / 268435456 the ordered scans of
            /// `presorted` by blocks of 16 / 8 / 64 / 32 pairs (`presorted_trial`),
            /// 536870912 with them the descending check fused with the reversal,
            /// 1073741824 the kept form (ARM blocks of 16, x86 the library
            /// scan; fused beyond half the largest cache), 2147483648 with a block
            /// size the fused check on two split halves (`reverse_checked_split`),
            /// 1 << 32 the heavy values extracted inline (char's
            /// `heavy_sorted_inline`), 1 << 33 a long sorted head's tail scanned
            /// before its path (char's rule).
            #[inline(always)]
            fn trial() -> u64 { super::TRIAL64.load(std::sync::atomic::Ordering::Relaxed) }

            /// The order-preserving encoding of the bits (identity for u64, the
            /// sign bit flipped for i64).
            #[inline(always)]
            fn code(k: u64) -> u64 { if $signed { k ^ 1 << 63 } else { k } }

            /// The light chain takes the array unless the spread pairs show
            /// plateaus (from 2000 keys) or, on x86, sorted runs (from 4096
            /// keys); `None`: the whole path (copy of the 32-bit chain's).
            #[inline(always)]
            fn light_known(arr: &mut [$t], known: Unsorted) -> Option<Unsorted> {
                use crate::v2::inspect::presorted::probe_pairs;
                let n = arr.len();
                // A sorted prefix of at least half the array (pipe organ): the
                // path's tail first (light: 1.7-3.7x slower on the Surface).
                if known.ascending_prefix >= n / 2 {
                    return None;
                }
                let probes = known.probes.unwrap_or_else(|| probe_pairs(arr));
                let runs = cfg!(not(target_arch = "aarch64")) && n >= 4096 && probes.ascending >= 30;
                // Mostly one way (a long sorted run beside random keys:
                // Asc10pctst, Desc10pct 6-11x slower in the light chain):
                // the whole path (Verge, repair) unless nearly sorted.
                let way = probes.ascending.max(probes.descending);
                let one_way = (trial() & 65536 != 0 && way >= 24)
                    || (trial() & 131072 != 0 && (24..30).contains(&way));
                if (n >= 2000 && probes.equal() >= 24) || runs || one_way {
                    return None;
                }
                Some(Unsorted { probes: Some(probes), ..known })
            }

            /// The light chain (copy of the 32-bit chain's): the near-sorted
            /// repair when nearly all spread pairs go one way, then few4, range,
            /// a dominant value, few, dense on the spread sample; then the
            /// engine (no plateaus, heavy, Verge).
            fn light(arr: &mut [$t], known: Unsorted, sort_chunk: &dyn Fn(&mut [$t])) -> bool {
                let n = arr.len();
                let probes = known.probes.unwrap();
                if probes.ascending >= 30 || probes.descending >= 30 {
                    if repair_nearly_sorted(arr, known).0 {
                        trace!("light_repaired");
                        return true;
                    }
                    // Not repaired (a long run beside random keys): the path.
                    if trial() & 131072 != 0 {
                        return false;
                    }
                }
                // 1 << 34: one full pass for the bounds and the varying bits
                // (vectorised): a span below n counted, at most 24 varying
                // bits sorted exactly by byte windows (no guess, every key
                // read).
                if trial() & (1 << 34) != 0 && light_full_pass(arr).is_none() {
                    return true;
                }
                let sample = spread(arr);
                if few4_any(arr, &sample) {
                    trace!("light_few4");
                    return true;
                }
                if detectors::range(arr, &sample) {
                    trace!("light_range");
                    return true;
                }
                // 1 << 35: the full pass after the sample's probes; its
                // varying bits handed to the engine (1 << 36: the short radix
                // engine, else the chain's).
                let mut varying = 0u64;
                let mut known_bounds: Option<(u64, u64)> = None;
                // 1 << 37: the full pass only when the sample proposes it (at
                // most 24 varying bits, or a span below n, among its keys).
                if trial() & (1 << 37) != 0 && sample_proposes_full_pass(&sample, n) {
                    if let None = light_full_pass(arr) {
                        return true;
                    }
                }
                // 1 << 38: the same, refined: exact windows up to 16 varying
                // bits (17-24: the DLSD's two 12-bit digits are faster), a
                // count when the span is below n / 2 or n is at most 1024
                // (distinct keys: the count pays only on duplicates), and the
                // bounds handed to the DLSD when the pass does not sort.
                if trial() & (1 << 38) != 0 && sample_proposes_full_pass(&sample, n) {
                    match light_full_pass2(arr) {
                        None => return true,
                        Some((lo, hi)) => known_bounds = Some((lo, hi)),
                    }
                }
                if trial() & (1 << 35) != 0 {
                    match light_full_pass(arr) {
                        None => return true,
                        Some(v) => varying = v,
                    }
                }
                // Up to 2048 keys, few varying bits (sample span within 2^22):
                // the bounds read, the exact-digit LSD when at most 22 bits
                // vary (Surface 601-2000: Int 0..n 0.66-0.91, TwoDup 0.66;
                // from 5000 keys 1.05-1.2 slower than the DLSD).
                if trial() & 4096 != 0 && n <= 2048 {
                    use crate::v2::devour::narrow64::{bounds, exact_lsd};
                    let (mut lo, mut hi) = (u64::MAX, 0u64);
                    for &x in sample.iter() {
                        let e = code(x as u64);
                        lo = lo.min(e);
                        hi = hi.max(e);
                    }
                    if hi - lo < 1 << 22 {
                        let b = bounds(bits_of(arr), code);
                        if exact_lsd(bits_of(arr), b, code) {
                            trace!("light_exact");
                            return true;
                        }
                    }
                }
                // Sample span within 2^32: the bounds read, the keys narrowed
                // to u32 (or u16) and sorted by that chain.
                if trial() & 8192 != 0 {
                    use crate::v2::devour::narrow64::{bounds, narrow_known};
                    let (mut lo, mut hi) = (u64::MAX, 0u64);
                    for &x in sample.iter() {
                        let e = code(x as u64);
                        lo = lo.min(e);
                        hi = hi.max(e);
                    }
                    if hi - lo <= u32::MAX as u64 && {
                        let b = bounds(bits_of(arr), code);
                        narrow_known(bits_of(arr), b, code, code)
                    } {
                        trace!("light_narrow");
                        return true;
                    }
                }
                if dominant16(&sample[..16]) {
                    trace!("light_dominant");
                    arr.sort_unstable();
                    return true;
                }
                if (distinct16(&sample) <= 6 || n >= 512) && detectors::few(arr, &sample) {
                    trace!("light_few");
                    return true;
                }
                if n >= DENSE_MIN {
                    let mut sorted = sample;
                    sorted.sort_unstable();
                    if detectors::dense(arr, &sorted) {
                        trace!("light_dense");
                        return true;
                    }
                }
                if trial() & (1 << 36) != 0 && varying != 0 {
                    trace!("light_short_radix");
                    crate::v2::engines::small::short64::short_radix64_known(
                        bits_of(arr),
                        if $signed { 1 << 63 } else { 0 },
                        varying,
                    );
                    return true;
                }
                // 1 << 39 (x86): the short radix engine when the spread sample
                // fills its top window evenly (at least half of its 64 keys
                // with distinct top bytes of the varying bits); skewed or
                // repeated keys keep the DLSD.
                if cfg!(target_arch = "x86_64") && trial() & (1 << 39) != 0 {
                    if let Some(var) = sample_spread_top(&sample) {
                        trace!("light_short_radix_x86");
                        let _ = var;
                        crate::v2::engines::small::short64::short_radix64(
                            bits_of(arr),
                            if $signed { 1 << 63 } else { 0 },
                        );
                        return true;
                    }
                }
                // The detectors above failed: the DLSD with the bounds read.
                // 1 << 40: the bounds not handed over (the usual engine step,
                // with its u32 narrowing of trends).
                if trial() & (1 << 40) != 0 {
                    known_bounds = None;
                }
                if let Some((lo, hi)) = known_bounds {
                    trace!("light_engine_known");
                    dd::dlsd_known(bits_of(arr), &mut Vec::new(), lo, hi);
                    return true;
                }
                trace!("light_engine");
                sort_chunk(arr);
                true
            }

            /// `light_full_pass` refined (see trial 1 << 38): `None` when
            /// sorted, else the bounds of the encoded keys.
            fn light_full_pass2(arr: &mut [$t]) -> Option<(u64, u64)> {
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
                    return None;
                }
                let span = hi - lo;
                let count = if trial() & (1 << 43) != 0 {
                    n <= 1024 && span < n as u64
                } else {
                    span < (n / 2) as u64 || (span < n as u64 && n <= 1024)
                };
                if count {
                    trace!("light_count");
                    crate::v2::engines::counting::exact_count(bits, lo, span as usize + 1, code, code);
                    return None;
                }
                let windows = !(cfg!(not(target_arch = "aarch64")) && trial() & (1 << 42) != 0);
                if windows && var.count_ones() <= 16 {
                    trace!("light_windows");
                    crate::v2::engines::small::windows64::sort_exact(
                        bits,
                        if $signed { 1 << 63 } else { 0 },
                        var,
                    );
                    return None;
                }
                Some((lo, hi))
            }

            /// The varying bits of the spread sample when its top byte (of
            /// those bits) takes at least 32 distinct values among its 64
            /// keys (keys spread evenly over the first window).
            fn sample_spread_top(sample: &[$t]) -> Option<u64> {
                let first = sample[0] as u64;
                let var = sample.iter().fold(0u64, |v, &x| v | (x as u64 ^ first));
                if var == 0 {
                    return None;
                }
                let top = 64 - var.leading_zeros();
                let shift = top.saturating_sub(8);
                let mut seen = [0u64; 4];
                for &x in sample.iter() {
                    let b = ((code(x as u64) >> shift) & 0xFF) as usize;
                    seen[b >> 6] |= 1 << (b & 63);
                }
                let distinct: u32 = seen.iter().map(|w| w.count_ones()).sum();
                (distinct >= 32).then_some(var)
            }

            /// The spread sample shows few varying bits or a narrow span.
            fn sample_proposes_full_pass(sample: &[$t], n: usize) -> bool {
                // 1 << 44: nothing can fire beyond 1024 keys: no sample read
                // (the 1.03-1.06 on every random distribution at 500 keys on
                // the Ryzen was this read, 64 keys for nothing).
                if trial() & (1 << 44) != 0 && n > 1024 {
                    return false;
                }
                let first = sample[0] as u64;
                let (mut lo, mut hi, mut var) = (u64::MAX, 0u64, 0u64);
                for &x in sample.iter() {
                    let b = x as u64;
                    var |= b ^ first;
                    lo = lo.min(code(b));
                    hi = hi.max(code(b));
                }
                // 1 << 41: proposed only where the refined pass acts (at most
                // 16 varying bits, a span below n / 2, or below n up to 1024
                // keys).
                if trial() & (1 << 41) != 0 {
                    let span = hi - lo;
                    // 1 << 42: x86 without the exact windows (count only).
                    let windows = !(cfg!(not(target_arch = "aarch64")) && trial() & (1 << 42) != 0);
                    // 1 << 43: the count up to 1024 keys, the windows up to
                    // 2048 (beyond, the pass was mostly wasted).
                    if trial() & (1 << 43) != 0 {
                        // 1 << 44: both up to 1024 keys (EightDup at 2000
                        // lost 1.2 to the windows).
                        let w_max = if trial() & (1 << 44) != 0 { 1024 } else { 2048 };
                        return (windows && n <= w_max && var.count_ones() <= 16)
                            || (n <= 1024 && span < n as u64);
                    }
                    return (windows && var.count_ones() <= 16)
                        || span < (n / 2) as u64
                        || (span < n as u64 && n <= 1024);
                }
                var.count_ones() <= crate::v2::engines::small::short64::EXACT_MAX
                    || hi - lo < n as u64
            }

            /// Bounds and varying bits of the encoded keys in one pass (4
            /// lanes); a span below n counted, few varying bits sorted
            /// exactly. `None`: sorted; else the varying bits.
            fn light_full_pass(arr: &mut [$t]) -> Option<u64> {
                use crate::v2::engines::small::windows64::{sort_exact, EXACT_MAX};
                let bits = bits_of(arr);
                let n = bits.len();
                let first = bits[0];
                let (mut lo, mut hi, mut var) = ([u64::MAX; 4], [0u64; 4], [0u64; 4]);
                let mut quads = bits.chunks_exact(4);
                for q in &mut quads {
                    for j in 0..4 {
                        let e = code(q[j]);
                        lo[j] = lo[j].min(e);
                        hi[j] = hi[j].max(e);
                        var[j] |= q[j] ^ first;
                    }
                }
                for &b in quads.remainder() {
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
                    return None;
                }
                if hi - lo < n as u64 {
                    trace!("light_count");
                    crate::v2::engines::counting::exact_count(bits, lo, (hi - lo) as usize + 1, code, code);
                    return None;
                }
                if var.count_ones() <= EXACT_MAX {
                    trace!("light_windows");
                    sort_exact(bits, if $signed { 1 << 63 } else { 0 }, var);
                    return None;
                }
                Some(var)
            }

            /// The short sort up to this size.
            const SHORT64_MAX: usize = 600;

            /// The short sort (copy of the 32-bit `short32`, without its x86
            /// networks and short radix): one pass for the descents and the
            /// bounds; sorted or reversed; a range of fewer than n values
            /// counted; 8 spread probes (at most 4 values, a dominant one,
            /// many duplicates); else the DLSD.
            fn short64(arr: &mut [$t]) -> bool {
                use crate::v2::engines::counting::exact_count;
                let n = arr.len();
                let (up, down, desc, e0, any_below) = short_scan(bits_of(arr));
                if desc == 0 {
                    trace!("short64_sorted");
                    return true;
                }
                if desc == n - 1 {
                    trace!("short64_reversed");
                    arr.reverse();
                    return true;
                }
                // Few descents (nearly sorted, saw teeth): the path's repair.
                if trial() & 1024 != 0 && desc < n / 16 {
                    return false;
                }
                if let Some((lo, hi)) = short_bounds(up, down, e0, any_below) {
                    if hi - lo < n as u64 {
                        if trial() & 1024 != 0 && hi - lo < 256 {
                            trace!("short64_count_stack");
                            count_stack(bits_of(arr), lo, (hi - lo) as usize + 1);
                            return true;
                        }
                        trace!("short64_count");
                        exact_count(bits_of(arr), lo, (hi - lo) as usize + 1, code, code);
                        return true;
                    }
                }
                if probe8(arr) {
                    return true;
                }
                if trial() & 512 != 0 {
                    if let Some((lo, hi)) = short_bounds(up, down, e0, any_below) {
                        trace!("short64_radix");
                        short_radix(bits_of(arr), lo, hi);
                        return true;
                    }
                }
                trace!("short64_dlsd");
                dd::dlsd(bits_of(arr));
                true
            }

            /// Keys within `lo..lo + width` (`width` at most 256) counted on the
            /// stack, written back.
            #[inline(never)]
            fn count_stack(bits: &mut [u64], lo: u64, width: usize) {
                let mut c = [0u32; 256];
                for &k in bits.iter() {
                    // SAFETY: masked to 0..256.
                    unsafe { *c.get_unchecked_mut((code(k).wrapping_sub(lo) & 255) as usize) += 1 };
                }
                let mut at = 0;
                for (v, &cnt) in c[..width].iter().enumerate() {
                    bits[at..at + cnt as usize].fill(code(lo + v as u64));
                    at += cnt as usize;
                }
            }

            /// The one pass of `short64` on raw bits: the ORs of the distances
            /// to the first key above and below it, the descents, the first
            /// key (encoded), whether a key lies below it.
            #[inline(always)]
            fn short_scan(bits: &[u64]) -> (u64, u64, usize, u64, bool) {
                let e0 = code(bits[0]);
                let (up, down, desc, any) = bits.iter().zip(&bits[1..]).fold(
                    (0u64, 0u64, 0u64, 0u64),
                    |(u, dn, d, a_), (&a, &b)| {
                        let (ea, eb) = (code(a), code(b));
                        let x = eb.wrapping_sub(e0);
                        let below = ((x as i64) >> 63) as u64;
                        (u | (x & !below), dn | (!x & below), d + (ea > eb) as u64, a_ | below)
                    },
                );
                (up, down, desc as usize, e0, any != 0)
            }

            /// Bounds of the encoded keys from the scan of `short64` (powers of
            /// two around the first key); `None` beyond 62 bits either side.
            #[inline(always)]
            fn short_bounds(up: u64, down: u64, e0: u64, any_below: bool) -> Option<(u64, u64)> {
                let tp = 64 - up.leading_zeros();
                let tn = 64 - down.leading_zeros();
                let below = if !any_below { 0 } else { 1u64 << tn };
                if tp < 63 && tn < 63 {
                    match (e0.checked_sub(below), e0.checked_add((1u64 << tp) - 1)) {
                        (Some(l), Some(h)) => Some((l, h)),
                        _ => None,
                    }
                } else {
                    None
                }
            }

            /// 8 spread probes (copy of the 32-bit chain's): at most 4 values,
            /// one of them 5 times or more and the others once: `sort_unstable`;
            /// at most 4 values: `few4_early`, else `sort_unstable`.
            #[inline(never)]
            fn probe8(arr: &mut [$t]) -> bool {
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
                    trace!("short64_dominant");
                    arr.sort_unstable();
                    return true;
                }
                if few4_early(arr, &p[..]) {
                    trace!("short64_few4");
                    return true;
                }
                trace!("short64_dups");
                arr.sort_unstable();
                true
            }

            /// `few4` giving up at the first block of 64 keys holding a key
            /// outside the representatives (copy of the 32-bit chain's).
            fn few4_early(arr: &mut [$t], sample: &[$t]) -> bool {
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

            /// The short radix sort of `short32` (x86, up to `SHORT64_MAX` keys),
            /// on raw bits whose encoded keys lie in `lo..=hi`: the top
            /// log2(n) + 3 bits of `key - lo` (at most 12), one pass up to 8
            /// bits, else 2 LSD passes, both histograms in one read, buffer and
            /// counters on the stack; then an insertion sort finishes the keys
            /// sharing a prefix (`sort_unstable` beyond 2n moves: clustered
            /// keys). No sample, no allocation (the 16-bit short LSD's approach).
            fn short_radix(bits: &mut [u64], lo: u64, hi: u64) {
                let n = bits.len();
                debug_assert!(n <= SHORT64_MAX);
                let range = hi - lo;
                if range == 0 {
                    return;
                }
                let top = 64 - range.leading_zeros();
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
            fn radix_one_pass(bits: &mut [u64], lo: u64, base: u32, p: u32) {
                let n = bits.len();
                let key = |b: u64| (code(b).wrapping_sub(lo) >> base) as usize;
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
                let mut store = [0u64; SHORT64_MAX];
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
            fn radix_two_passes(bits: &mut [u64], lo: u64, base: u32, p: u32) {
                let n = bits.len();
                let w0 = p / 2;
                let m0 = (1u64 << w0) - 1;
                let key = |b: u64| code(b).wrapping_sub(lo) >> base;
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
                let mut store = [0u64; SHORT64_MAX];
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
            fn finish_short(bits: &mut [u64], n: usize) {
                let mut moves = 0;
                let (mut i, mut test_at) = (1, 1);
                while i < n {
                    if i >= test_at && i + 16 <= n {
                        let block = &bits[i - 1..i + 16];
                        let mut in_order = true;
                        for p in 0..16 {
                            in_order &= code(block[p]) <= code(block[p + 1]);
                        }
                        if in_order {
                            i += 16;
                            continue;
                        }
                        test_at = i + 16;
                    }
                    let v = bits[i];
                    let kv = code(v);
                    if code(bits[i - 1]) > kv {
                        let mut j = i;
                        while j > 0 && code(bits[j - 1]) > kv {
                            bits[j] = bits[j - 1];
                            j -= 1;
                        }
                        bits[j] = v;
                        moves += i - j;
                        if moves > 2 * n {
                            bits.sort_unstable_by_key(|&b| code(b));
                            return;
                        }
                    }
                    i += 1;
                }
            }

            /// `few4`, or with trial 1048576 `few4_early` (u32 counters per
            /// block of 64, vectorised; out at the first block holding another
            /// value).
            #[inline(always)]
            fn few4_any(arr: &mut [$t], sample: &[$t]) -> bool {
                if trial() & 1048576 != 0 { few4_early(arr, sample) } else { few4(arr, sample) }
            }

            /// Every key equal to the first (ends and middle checked first),
            /// the XOR with the first key ORed per block of 256 (vectorised).
            #[inline]
            fn all_equal_xor(b: &[u64]) -> bool {
                let (n, f) = (b.len(), b[0]);
                if b[n - 1] != f || b[n / 2] != f {
                    return false;
                }
                let (blocks, rest) = b.as_chunks::<256>();
                for block in blocks {
                    if block.iter().fold(0, |a, &v| a | (v ^ f)) != 0 {
                        return false;
                    }
                }
                rest.iter().fold(0, |a, &v| a | (v ^ f)) == 0
            }

            /// `presorted` with its ordered scans by blocks of 16 (trial
            /// 33554432), 8 (67108864), 64 (134217728) or 32 (268435456, the
            /// copy's own block form) pairs; else the library's. With
            /// 536870912 (and a block size), the descending check fused with
            /// the reversal in explicit SIMD (NEON / AVX2; mode 3; was the
            /// first scalar form, superseded by the split one).
            #[inline(always)]
            fn presorted_trial(arr: &mut [$t]) -> Result<(), Unsorted> {
                use crate::v2::inspect::presorted::presorted_by;
                let t = trial();
                if t & 1073741824 != 0 {
                    let fused = crate::v2::inspect::presorted::fused_desc_64(arr.len());
                    return if cfg!(target_arch = "aarch64") {
                        if fused {
                            presorted_by::<16, 3, $t>(arr)
                        } else {
                            presorted_by::<16, 0, $t>(arr)
                        }
                    } else if fused {
                        presorted_by::<32, 3, $t>(arr)
                    } else {
                        presorted(arr)
                    };
                }
                let fused = t & 536870912 != 0;
                let split = t & 2147483648 != 0;
                macro_rules! by {
                    ($b:literal) => {
                        if split {
                            presorted_by::<$b, 2, $t>(arr)
                        } else if fused {
                            presorted_by::<$b, 3, $t>(arr)
                        } else {
                            presorted_by::<$b, 0, $t>(arr)
                        }
                    };
                }
                if t & 33554432 != 0 {
                    by!(16)
                } else if t & 67108864 != 0 {
                    by!(8)
                } else if t & 134217728 != 0 {
                    by!(64)
                } else if t & 268435456 != 0 {
                    by!(32)
                } else {
                    presorted(arr)
                }
            }

            /// Trial 4194304: every key equal to the first (ends and middle
            /// checked first), the XOR with the first key ORed per block, on
            /// every architecture; blocks of 256, 1024 with 16777216, or with
            /// 8388608 one block up to 1024 keys, else a head of 128 then
            /// blocks of 2048.
            #[inline]
            fn constant_xor(b: &[u64]) -> bool {
                let (n, f) = (b.len(), b[0]);
                if b[n - 1] != f || b[n / 2] != f {
                    return false;
                }
                let t = trial();
                if t & 8388608 != 0 {
                    xor_blocks::<2048>(b, f, if n <= 1024 { n } else { 128 })
                } else if t & 16777216 != 0 {
                    xor_blocks::<1024>(b, f, 0)
                } else {
                    xor_blocks::<256>(b, f, 0)
                }
            }

            /// The XOR with `f` ORed over `head` keys, then per block of `B`.
            #[inline(always)]
            fn xor_blocks<const B: usize>(b: &[u64], f: u64, head: usize) -> bool {
                let same = |s: &[u64]| s.iter().fold(0, |a, &v| a | (v ^ f)) == 0;
                let (h, tail) = b.split_at(head);
                if !same(h) {
                    return false;
                }
                let (blocks, rest) = tail.as_chunks::<B>();
                blocks.iter().all(|blk| same(blk)) && same(rest)
            }

            /// One dominant value with a long tail of distinct values on 16
            /// sample keys (copy of the 32-bit chain's).
            #[inline(always)]
            fn dominant16(s16: &[$t]) -> bool {
                let (mut v, mut votes) = (s16[0], 0usize);
                for &x in s16 {
                    if votes == 0 {
                        v = x;
                    }
                    votes = if x == v { votes + 1 } else { votes - 1 };
                }
                let count = |u: $t| s16.iter().filter(|&&x| x == u).count();
                count(v) >= 8 && s16.iter().all(|&u| u == v || count(u) < 3)
            }

            /// Distinct values among the first 16 sample keys.
            #[inline(always)]
            fn distinct16(sample: &[$t]) -> usize {
                let mut distinct = 0;
                for i in 0..16 {
                    distinct += !sample[..i].contains(&sample[i]) as usize;
                }
                distinct
            }

            /// At most 4 distinct values on the sample, each key compared with
            /// them in one pass, written back from the counts when all are
            /// among them (copy of the 32-bit chain's).
            fn few4(arr: &mut [$t], sample: &[$t]) -> bool {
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
                match k {
                    1 => few4_k::<1>(arr, &reps),
                    2 => few4_k::<2>(arr, &reps),
                    3 => few4_k::<3>(arr, &reps),
                    _ => few4_k::<4>(arr, &reps),
                }
            }

            fn few4_k<const KN: usize>(arr: &mut [$t], reps: &[$t; 4]) -> bool {
                let mut c = [0usize; KN];
                for &x in arr.iter() {
                    for j in 0..KN {
                        c[j] += (x == reps[j]) as usize;
                    }
                }
                if c.iter().sum::<usize>() != arr.len() {
                    return false;
                }
                let mut at = 0;
                for j in 0..KN {
                    arr[at..at + c[j]].fill(reps[j]);
                    at += c[j];
                }
                true
            }

            /// Light chain trials up to this size.
            const LIGHT_MAX: usize = 8192;

            /// Up to this size: `sort_unstable` (measured where it crosses the radix
            /// path).
            const SMALL: usize = 150;

            /// The rollercoaster from this size (L2 / 12: where it equals the DLSD,
            /// faster beyond).
            fn roller_min() -> usize { budget(Budget::Roller64) / 12 }

            // The range, dense and few detectors of this type, in module `detectors`.
            int_detectors!(detectors, $t, u64, $enc, $enc, super::roller_min);

            /// Sorts `arr`: a sorting network up to `NETWORK_MAX` keys, else the chain.
            pub(crate) fn sort(arr: &mut [$t]) {
                if arr.len() <= NETWORK_MAX {
                    trace!("network");
                    network_sort(bits_of(arr), $enc, $enc);
                } else {
                    sort_large(arr);
                }
            }

            /// Arrays beyond the sorting network.
            #[inline(never)]
            fn sort_large(arr: &mut [$t]) {
                let n = arr.len();
                chain! {
                    "merge_small" if n <= MERGE_MAX => do { merge_sort(bits_of(arr), $enc, $enc) };
                }
                if trial() & 4194304 != 0 {
                    if constant_xor(bits_of(arr)) {
                        trace!("equal_xor");
                        return;
                    }
                } else if trial() & 524288 != 0
                    && cfg!(target_arch = "aarch64")
                    && all_equal_xor(bits_of(arr))
                {
                    trace!("equal_xor");
                    return;
                }
                let known = match presorted_trial(arr) {
                    Ok(()) => {
                        trace!("presorted");
                        return;
                    },
                    Err(known) => known,
                };
                chain! {
                    "std_small" if n <= SMALL => do { arr.sort_unstable() };
                }
                if trial() & 256 != 0
                    && n <= SHORT64_MAX
                    && (trial() & 1024 == 0 || known.ascending_prefix < n / 2)
                    && short64(arr)
                {
                    return;
                }
                let buffer = std::cell::RefCell::new(Vec::new());
                let sort_chunk = |chunk: &mut [$t]| sort_chunk(bits_of(chunk), &mut buffer.borrow_mut());
                if trial() & 32 != 0 && n <= LIGHT_MAX {
                    trace!("light_direct");
                    sort_chunk(arr);
                    return;
                }
                if trial() & 128 != 0 && n <= LIGHT_MAX {
                    if let Some(known) = light_known(arr, known) {
                        if light(arr, known, &sort_chunk) {
                            return;
                        }
                        path(arr, Unsorted::default(), &detect, &sort_chunk);
                        return;
                    }
                }
                if trial() & 64 != 0 && n <= LIGHT_MAX {
                    if repair_nearly_sorted(arr, known).0 {
                        trace!("light_repaired");
                    } else {
                        trace!("light_engine");
                        sort_chunk(arr);
                    }
                    return;
                }
                path(arr, known, &detect, &sort_chunk);
            }

            /// The detectors, on one spread sample (sorted once, only when the detectors
            /// that need it in order are reached). `equal_pairs`: equal pairs among the
            /// probes of the near-sorted repair.
            fn detect(arr: &mut [$t], equal_pairs: usize) -> bool {
                let mut sample = spread(arr);
                chain! {
                    return true;
                    "few4" if trial() & 262144 != 0 && cfg!(target_arch = "aarch64") => try few4_any(arr, &sample);
                    "narrow" if trial() & 16 != 0 => try crate::v2::devour::narrow64::narrow(bits_of(arr), code, code);
                    "range" => try detectors::range(arr, &sample);
                    "plateaus" => try plateaus(arr, equal_pairs);
                    // One dominant value among spread ones, short array: the std
                    // partition settles the keys equal to its pivot in one pass.
                    "dominant" if arr.len() < DENSE_MIN
                        && dominant(&sample, |x, y| x == y)
                        => do { arr.sort_unstable() };
                    "few" => try detectors::few(arr, &sample);
                }
                // Heavy keys and dense ranges: the sample in order.
                if arr.len() < HEAVY_MIN || (arr.len() < DENSE_MIN && !may_be_heavy(&sample, |x, y| x == y)) {
                    return false;
                }
                sample.sort_unstable();
                chain! {
                    return true;
                    "heavy" => try if trial() & (1 << 32) != 0 {
                        heavy_sorted_inline(
                            arr,
                            &sample,
                            HEAVY_MIN,
                            &|r: &mut [$t]| sort(r),
                            |x, y| x == y,
                            |x, y| x < y,
                        )
                    } else {
                        heavy_sorted_by(
                            arr,
                            &sample,
                            HEAVY_MIN,
                            &|r: &mut [$t]| sort(r),
                            |x, y| x == y,
                            |x, y| x < y,
                        )
                    };
                    "dense" if arr.len() >= DENSE_MIN => try detectors::dense(arr, &sample);
                }
                false
            }

            /// The engine of one chunk (the whole array, or a gap between Verge's runs).
            #[inline(always)]
            fn sort_chunk(bits: &mut [u64], buffer: &mut Vec<MaybeUninit<u64>>) {
                let n = bits.len();
                // From 2^22 keys, 16 spread keys within 2^33: the bounds read,
                // the keys narrowed when their span fits 32 bits.
                if trial() & 2048 != 0 && n >= 1 << 22 {
                    use crate::v2::devour::narrow64::{bounds, narrow_known};
                    let (mut lo, mut hi) = (u64::MAX, 0u64);
                    for i in 0..16 {
                        let e = code(bits[i * (n - 1) / 15]);
                        lo = lo.min(e);
                        hi = hi.max(e);
                    }
                    if hi - lo <= 1 << 33 && narrow_known(bits, bounds(bits, code), code, code) {
                        trace!("narrow");
                        return;
                    }
                }
                // A global trend under local noise (timestamps with jitter)
                // from 4096 keys: narrowed to u32 when the span fits (the u32
                // chain has its trend LSD).
                if trial() & 16384 != 0
                    && n >= (if trial() & 2097152 != 0 && cfg!(not(target_arch = "aarch64")) { 600 } else { 4096 })
                    && {
                    use crate::v2::decide::shape::{globally_ordered, locally_ordered};
                    let (mut lo, mut hi) = (u64::MAX, 0u64);
                    for i in 0..16 {
                        let e = code(bits[i * (n - 1) / 15]);
                        lo = lo.min(e);
                        hi = hi.max(e);
                    }
                    hi - lo <= u32::MAX as u64 && globally_ordered(bits) && !locally_ordered(bits)
                } {
                    use crate::v2::devour::narrow64::{bounds, narrow_known};
                    let b = bounds(bits, code);
                    if narrow_known(bits, b, code, code) {
                        trace!("narrow_trend");
                        return;
                    }
                }
                if trial() & 3 != 0 {
                    use crate::v2::devour::narrow64::{bounds, narrow_known, reduced_lsd};
                    let b = bounds(bits, code);
                    if trial() & 1 != 0 && narrow_known(bits, b, code, code) {
                        trace!("narrow");
                        return;
                    }
                    if trial() & 2 != 0 && n >= 1 << 16 && reduced_lsd(bits, b, code, code) {
                        trace!("reduced_lsd");
                        return;
                    }
                }
                let roller_from = if trial() & 4 != 0 { roller_min().max(1 << 18) } else { roller_min() };
                if n >= roller_from {
                    trace!("roller");
                    rr::roller(bits);
                } else if trial() & 8 != 0 {
                    trace!("dlsd_stack");
                    crate::v2::engines::dlsd::$s::dlsd(bits);
                } else if trial() & 32768 != 0 && n >= DENSE_MIN && {
                    use crate::v2::decide::shape::{globally_ordered, locally_ordered};
                    globally_ordered(bits) && !locally_ordered(bits)
                } {
                    trace!("dlsd_trend");
                    dd::dlsd_with(bits, buffer);
                } else if n >= DENSE_MIN {
                    // The DLSD, unless its own sorted sample shows tight clusters.
                    if dd::dlsd_unless(bits, buffer, |sample: &[u64]| clustered(sample)) {
                        trace!("dlsd");
                    } else {
                        trace!("lsd_clustered");
                        ww::lsd(bits);
                    }
                } else {
                    trace!("dlsd");
                    dd::dlsd_with(bits, buffer);
                }
            }

            /// The radix path (copy of `decide::path`); the first matching
            /// rule wins.
            fn path(
                arr: &mut [$t],
                known: Unsorted,
                detect: &dyn Fn(&mut [$t], usize) -> bool,
                sort: &dyn Fn(&mut [$t]),
            ) {
                let n = arr.len();
                let p = known.ascending_prefix;
                chain! {
                    // A sorted prefix of at least half the array: the tail alone goes
                    // through the path, then one merge. A short tail: sorted (or
                    // reversed) as it is, else the engine.
                    "tail_first" if tail_first(n, p) => do {
                        let tail = &mut arr[p..];
                        if tail.len() >= TAIL_PATH_MIN {
                            if trial() & (1 << 33) != 0 {
                                // The tail scanned first (char's rule).
                                if let Err(known) = presorted(tail) {
                                    path(tail, known, detect, sort);
                                }
                            } else {
                                path(tail, Unsorted::default(), detect, sort);
                            }
                        } else if presorted(tail).is_err() {
                            sort(tail);
                        }
                        merge_runs(arr, &mut vec![0, p, n]);
                    };
                }
                let simd_rule = merge::simd_rule_applies::<$t>(n);
                let random_runs = !simd_rule && starts_with_random_runs(arr, p);
                let (sorted, equal_pairs) = if random_runs {
                    (false, known.probes.map_or(0, |p| p.equal()))
                } else {
                    repair_nearly_sorted(arr, known)
                };
                if random_runs {
                    trace!("random_runs");
                }
                chain! {
                    "repaired" if sorted => do {};
                    _ => try detect(arr, equal_pairs);
                    "no_verge" if random_runs || can_skip_verge(arr) => do { sort(arr) };
                }
                // Verge: the unsorted chunks are recorded, sorted after the merge rule.
                let base = arr.as_ptr() as usize;
                let chunks: std::cell::RefCell<Vec<(usize, usize)>> = std::cell::RefCell::new(Vec::new());
                let mut separators =
                    verge_sort_preprocessing_fast::<_, false>(arr, 8, &|chunk: &mut [$t], _| {
                        let start = (chunk.as_ptr() as usize - base) / std::mem::size_of::<$t>();
                        chunks.borrow_mut().push((start, chunk.len()));
                    });
                let chunks = chunks.into_inner();
                // SIMD merges: merging beats the radix sort up to a few merge levels.
                let segments = separators.len().saturating_sub(1);
                let levels = (usize::BITS - segments.saturating_sub(1).leading_zeros()) as usize;
                let simd_merge = simd_rule && levels <= merge::SIMD_LEVELS;
                let unpredictable = merges_unpredictable(arr, &separators, &chunks, levels);
                let sort_chunks = |arr: &mut [$t]| {
                    for &(start, len) in chunks.iter() {
                        sort(&mut arr[start..start + len]);
                    }
                };
                chain! {
                    "verge_whole" if unpredictable && !simd_merge => do { sort(arr) };
                    "verge_simd_merge" if unpredictable => do {
                        sort_chunks(arr);
                        merge::merge_runs_simd(arr, &mut separators);
                    };
                    "verge_merge" => do {
                        sort_chunks(arr);
                        merge_runs(arr, &mut separators);
                    };
                }
            }

            /// Tails from this length go through the whole path (repair, detectors);
            /// shorter ones go to the engine.
            const TAIL_PATH_MIN: usize = 4096;

            /// A sorted prefix of `p` keys out of `n`: the tail-first path.
            fn tail_first(n: usize, p: usize) -> bool { p >= n / 2 && p < n }

        }
    };
}

chain64_ab!(cu64, u64, id64, du64, wu64, ru64, su64, false);
chain64_ab!(ci64, i64, flip64, di64, wi64, ri64, si64, true);
