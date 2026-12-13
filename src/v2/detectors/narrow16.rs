//! The detectors of the u16 / i16 chain (`narrow16!` in `devour/narrow16`), moved here from the
//! chain's parts: the macro `narrow16_detectors!`, invoked once in the chain's module, so that its
//! items see the module's header (`K`, `F`, `ord`, `enc16`) and the other parts, as when they were
//! included there.

macro_rules! narrow16_detectors {
    () => {
        // A descending array reversed.
        /// A descending array reversed (`true`), else left as it was: the scan
        /// then the reversal; on x86 with AVX2 from `SIMD_DESC_MIN` keys the SIMD
        /// check fused with the reversal (`simd_desc16`).
        #[inline(always)]
        fn desc_reversed(arr: &mut [u16]) -> bool {
            let n = arr.len();
            if n >= SIMD_DESC_MIN && crate::v2::detectors::inspect::presorted::simd_desc16() {
                if let Some(r) =
                    crate::v2::detectors::inspect::presorted::reversed_if_desc16(arr, F)
                {
                    return r;
                }
            }
            if run_win::<true>(arr) == n {
                arr.reverse();
                true
            } else {
                false
            }
        }

        // The ascending run of the short sort.
        /// Length of the ascending run from the start (`DESC`: descending), by
        /// blocks of 16 pairs from two overlapping reads, no branch inside a block
        /// (Zen 2: Sorted, Saws 20-35 % faster than blazing-radix from 1000 keys),
        /// the exact end searched in the failing block.
        #[inline(always)]
        fn run_win<const DESC: bool>(a: &[u16]) -> usize {
            let n = a.len();
            let bad = |x: u16, y: u16| if DESC { ord(x) < ord(y) } else { ord(x) > ord(y) };
            let mut i = 0;
            while i + 17 <= n {
                let x = a[i..].first_chunk::<16>().unwrap();
                let y = a[i + 1..].first_chunk::<16>().unwrap();
                let mut any = false;
                for j in 0..16 {
                    any |= bad(x[j], y[j]);
                }
                if any {
                    break;
                }
                i += 16;
            }
            while i + 1 < n && !bad(a[i], a[i + 1]) {
                i += 1;
            }
            i + 1
        }

        // The light detectors and the probes of the short sort.
        /// The detectors of the short sort from `TINY_MAX` keys and of the light
        /// chain, on the spread sample: sorts and returns `true` when one fires.
        /// 8 spread picks counted over the sample (one vectorized compare each)
        /// replace the chain's branchy questions: a repeated pick rules out random
        /// keys, three picks seen once rule out few values, and a majority value
        /// is among them (Zen 2 at 1500 keys: Zipf, Clusters, Heavy 4 0.2 ns per
        /// key faster).
        // The trailing `if` keeps its trace label (clippy sees it as a bool return
        // in builds without traces).
        #[allow(clippy::needless_bool)]
        fn light_detectors(arr: &mut [u16]) -> bool {
            let sample = spread(arr);
            if few_compare(arr, &sample) {
                trace!("few_cmp");
                return true;
            }
            if window256(arr, &sample) {
                trace!("window256");
                return true;
            }
            if sample.iter().all(|&v| v & 255 == sample[0] & 255) && flat_byte16::<u32, true>(arr) {
                trace!("flat_byte");
                return true;
            }
            let picks: [u16; 8] = std::array::from_fn(|k| sample[k * (SAMPLE / 8)]);
            let counts =
                picks.map(|u| sample.iter().map(|&x| (x == u) as u16).sum::<u16>() as usize);
            let singles = counts.iter().filter(|&&c| c == 1).count();
            if singles == 8 && looks_random(arr, &sample) {
                trace!("random_sample");
                light_lsd(arr);
                return true;
            }
            if detectors::range(keys_of(arr), &sample.map(|v| v as K)) {
                trace!("range");
                return true;
            }
            // One value holding half of the sample, the others under an eighth.
            let heavy = match (0..8).find(|&k| counts[k] >= SAMPLE / 2) {
                Some(k) => (0..8).all(|j| picks[j] == picks[k] || counts[j] < SAMPLE / 8),
                None => false,
            };
            if heavy {
                let mut sorted = sample;
                merge_sort(&mut sorted[..], enc16, enc16);
                if heavy_sorted_by(
                    arr,
                    &sorted,
                    TINY_MAX,
                    &|r: &mut [u16]| sort(r),
                    |x, y| x == y,
                    |x, y| ord(x) < ord(y),
                ) {
                    trace!("heavy_first");
                    return true;
                }
            }
            if singles < 3 && few_light(arr, &sample) {
                trace!("few");
                return true;
            }
            false
        }

        /// `few16` on the spread sample alone, its estimate without a branch:
        /// three maps of 2048 hashed bits (values seen once, twice, three times)
        /// give seen, f1 and f2 for the Chao1 estimate (the hash table's probes
        /// mispredicted on Heavy 4: 0.45 ns per key at 1500). Few values only when
        /// the sample's keys are mostly repeated (few-valued inputs: at most 5
        /// seen once in 64; Heavy 4, 4 heavy values and random keys: 17-29, where
        /// the estimate alone let some arrays count and fail).
        #[inline(never)]
        fn few_light(values: &mut [u16], sample: &[u16; SAMPLE]) -> bool {
            use crate::v2::detectors::special::{FEW_MAX, FEW_TABLE};
            let mut m = [[0u64; 32]; 3];
            for &v in sample.iter() {
                let h = ((v as u32).wrapping_mul(0x9E37_79B1) >> 21) as usize;
                let (w, b) = (h >> 6, 1u64 << (h & 63));
                let (s1, s2) = (m[0][w] & b, m[1][w] & b);
                m[2][w] |= s2;
                m[1][w] |= s1;
                m[0][w] |= b;
            }
            let (mut distinct, mut f1, mut f2) = (0usize, 0usize, 0usize);
            for w in 0..32 {
                distinct += m[0][w].count_ones() as usize;
                f1 += (m[0][w] & !m[1][w]).count_ones() as usize;
                f2 += (m[1][w] & !m[2][w]).count_ones() as usize;
            }
            if f1 > SAMPLE / 8
                || distinct > SAMPLE / 2
                || distinct + f1 * f1.saturating_sub(1) / (2 * (f2 + 1)) > FEW_MAX
            {
                trace!("few_estimate");
                return false;
            }
            detectors::few_count::<FEW_TABLE>(keys_of(values))
        }

        /// The 18 probed keys: the first 16, the middle one, the last one.
        #[inline(always)]
        fn probe18(a: &[u16]) -> [u16; 18] {
            let n = a.len();
            let mut s = [0u16; 18];
            // Dev only (feature `ab`, `AB_SPREAD16`, 2.1.10 trial): the 18 keys
            // spread over the array (runs of equal keys, Plateaus at 500-1000:
            // the first 16 keys are one or two runs, the few-values and
            // dominant guesses go wrong and recurse, 2-3x slower than std).
            #[cfg(feature = "ab")]
            if crate::v2::pipelines::devour::AB_SPREAD16.load(std::sync::atomic::Ordering::Relaxed)
            {
                return spread18(a);
            }
            s[..16].copy_from_slice(&a[..16]);
            s[16] = a[n / 2];
            s[17] = a[n - 1];
            s
        }

        /// Dev only (feature `ab`, `AB_DOM_GUARD`): the other keys go straight to
        /// the LSD when the value set aside held less than a quarter of the keys
        /// (a run mistaken for a dominant value: Plateaus asked again run after
        /// run, 2-3x slower than std at 300-1000 keys on ARM).
        #[inline(always)]
        #[allow(unused_variables)]
        fn dominant_guard(c: usize, n: usize) -> bool {
            #[cfg(feature = "ab")]
            if crate::v2::pipelines::devour::AB_DOM_GUARD.load(std::sync::atomic::Ordering::Relaxed)
            {
                return 4 * c < n;
            }
            false
        }

        /// Dev only (feature `ab`): 18 keys spread over the array.
        #[cfg(feature = "ab")]
        fn spread18(a: &[u16]) -> [u16; 18] {
            let n = a.len();
            std::array::from_fn(|i| a[i * (n - 1) / 17])
        }

        /// The probes the repetition guesses read (few values, a dominant
        /// one): dev only (`AB_SPREAD16_REP`), the spread keys, the range
        /// tests keeping the first 16 (cheaper, and exact on every key).
        #[inline(always)]
        fn rep_probes(a: &[u16], s: &[u16; 18]) -> [u16; 18] {
            #[cfg(feature = "ab")]
            if crate::v2::pipelines::devour::AB_SPREAD16_REP
                .load(std::sync::atomic::Ordering::Relaxed)
            {
                return spread18(a);
            }
            let _ = a;
            *s
        }

        /// The short sort's probes below `TINY_MAX` keys on ARM (`tiny_probe`'s,
        /// read without a branch per key; Surface at 100 keys: 44 to 21 ns): on the
        /// 18 probed keys, the range in order and rotated, the bits that vary; each
        /// key's count among them only when the first five repeat one (random
        /// keys: nearly never); then at most 4 values counted, a range of 256
        /// values, the high byte alone, one value holding 7 of the 18.
        fn short_probe(arr: &mut [u16]) -> bool {
            let s0 = probe18(arr);
            let s = rep_probes(arr, &s0);
            let mut same = false;
            for i in 0..5 {
                for j in i + 1..5 {
                    same |= s[i] == s[j];
                }
            }
            let counts = if same {
                s.map(|u| s.iter().map(|&x| (x == u) as u8).sum::<u8>())
            } else {
                [1; 18]
            };
            // Distinct values: each adds 1/c over its c keys.
            let distinct: f32 =
                if same { counts.iter().map(|&c| 1.0 / c as f32).sum() } else { 18.0 };
            if distinct < 4.5 {
                let mut reps = [s[0]; 4];
                let mut k = 1;
                for &v in &s[1..] {
                    if !reps[..k].contains(&v) {
                        reps[k] = v;
                        k += 1;
                    }
                }
                reps[..k].sort_unstable_by_key(|&v| ord(v));
                let done = match k {
                    1 => few_compare_k::<1>(arr, &reps),
                    2 => few_compare_k::<2>(arr, &reps),
                    3 => few_compare_k::<3>(arr, &reps),
                    _ => few_compare_k::<4>(arr, &reps),
                };
                if done {
                    trace!("tiny_few");
                    return true;
                }
            }
            const R: u16 = 1 << 15;
            let (mut lo, mut hi, mut rlo, mut rhi, mut varies) =
                (u16::MAX, 0u16, u16::MAX, 0u16, 0u16);
            let s = s0;
            for &v in &s {
                lo = lo.min(ord(v));
                hi = hi.max(ord(v));
                rlo = rlo.min(ord(v) ^ R);
                rhi = rhi.max(ord(v) ^ R);
                varies |= v ^ s[0];
            }
            if hi - lo <= 255 && tiny_range::<0, u16>(arr) {
                trace!("tiny_range");
                return true;
            }
            if rhi - rlo <= 255 && tiny_range::<R, u16>(arr) {
                trace!("tiny_range_rot");
                return true;
            }
            if varies & 0xFF == 0 && tiny_high(arr) {
                trace!("tiny_high");
                return true;
            }
            if counts.iter().any(|&c| c >= 7) && tiny_dominant(arr) {
                trace!("tiny_dominant");
                return true;
            }
            false
        }

        /// The short sort's probes below `TINY_MAX` keys on x86 (blazing-radix
        /// `prepare`'s questions, each giving up at once; Zen 2 at 300 keys, Unif
        /// 6 % faster than `tiny_probe`): on the 18 probed keys, at most 4 values,
        /// one byte varying, a range of 256 values (straight or across the middle
        /// of the order); each checked on every key before anything is written.
        fn cheap_probe(a: &mut [u16]) -> bool {
            let s = probe18(a);
            cheap_few(a, &s)
                || cheap_one_byte(a, &s)
                || cheap_range::<0>(a, &s)
                || cheap_range::<0x8000>(a, &s)
                || cheap_dominant(a, &s)
        }

        /// Dev only (feature `ab`, `AB_DOM16`, 2.1.10 trial on x86): one value
        /// holding 7 of the 18 probed keys set aside (`tiny_dominant`, as on
        /// ARM): Sparse 90 % / FakeZipf at 500-1000 keys lose 1.1-2.2x to std
        /// through the LSD on x86. The library: never.
        #[allow(unused_variables)]
        fn cheap_dominant(a: &mut [u16], s: &[u16; 18]) -> bool {
            #[cfg(feature = "ab")]
            // `tiny_dominant` votes and counts on the probes itself (36 steps; a
            // count of every probe among the others, 324, cost Heavy 4 5-15 % at
            // 100-300 keys on the Ryzen).
            // Only when the first five probes repeat a value (random keys:
            // nearly never; `tiny_dominant` on every failed probe cost Unif and
            // Few 16 4-8 % at 100-300 keys on the Ryzen).
            if crate::v2::pipelines::devour::AB_DOM16.load(std::sync::atomic::Ordering::Relaxed)
                && (0..5).any(|i| (i + 1..5).any(|j| s[i] == s[j]))
                && tiny_dominant(a)
            {
                trace!("cheap_dominant");
                return true;
            }
            false
        }

        /// At most 4 values among the probed keys: each key compared with them,
        /// nothing written unless every key is one of them.
        fn cheap_few(a: &mut [u16], s: &[u16; 18]) -> bool {
            let mut reps = [s[0]; 4];
            let mut k = 1;
            for &v in &s[1..] {
                if !reps[..k].contains(&v) {
                    if k == 4 {
                        return false;
                    }
                    reps[k] = v;
                    k += 1;
                }
            }
            reps[..k].sort_unstable_by_key(|&v| ord(v));
            let done = match k {
                1 => cheap_few_k::<1>(a, &reps),
                2 => cheap_few_k::<2>(a, &reps),
                3 => cheap_few_k::<3>(a, &reps),
                _ => cheap_few_k::<4>(a, &reps),
            };
            if done {
                trace!("cheap_few");
            }
            done
        }

        fn cheap_few_k<const KN: usize>(a: &mut [u16], reps: &[u16; 4]) -> bool {
            let mut c = [0usize; KN];
            for &x in a.iter() {
                for j in 0..KN {
                    c[j] += (x == reps[j]) as usize;
                }
            }
            if c.iter().sum::<usize>() != a.len() {
                return false;
            }
            let mut at = 0;
            for j in 0..KN {
                a[at..at + c[j]].fill(reps[j]);
                at += c[j];
            }
            true
        }

        /// One byte varies among the probed keys: counted while every other bit is
        /// checked in the same read; each count is one value.
        fn cheap_one_byte(a: &mut [u16], s: &[u16; 18]) -> bool {
            let first = a[0];
            let vary = s.iter().fold(0, |m, &x| m | (x ^ first));
            if vary == 0 || (vary & 0xFF != 0 && vary >> 8 != 0) {
                return false;
            }
            let done = match (vary >> 8 == 0, a.len() < LANES_MIN) {
                (true, true) => one_byte_in::<0, 1>(a),
                (true, false) => one_byte_in::<0, 4>(a),
                (false, true) => one_byte_in::<8, 1>(a),
                (false, false) => one_byte_in::<8, 4>(a),
            };
            if done {
                trace!("cheap_one_byte");
            }
            done
        }

        /// The keys within 256 values of order (`R`: the order rotated by half the
        /// domain, keys near both ends): checked on all, counted, written.
        fn cheap_range<const R: u16>(a: &mut [u16], s: &[u16; 18]) -> bool {
            let key = |x: u16| ord(x) ^ R;
            let (lo, hi) =
                s.iter().fold((u16::MAX, 0), |(l, h), &v| (l.min(key(v)), h.max(key(v))));
            if hi - lo > 255 {
                return false;
            }
            let (lo, hi) =
                a.iter().fold((u16::MAX, 0u16), |(l, h), &v| (l.min(key(v)), h.max(key(v))));
            if hi - lo > 255 {
                return false;
            }
            let digit = |x: u16| (key(x).wrapping_sub(lo) & 255) as usize;
            let c = if a.len() < LANES_MIN {
                count_lanes::<1>(a, digit)
            } else {
                count_lanes::<4>(a, digit)
            };
            // Rotated keys from R up are the smallest in order: written first.
            let span = (hi - lo) as usize + 1;
            let split = if R == 0 { 0 } else { (R.max(lo) - lo).min(span as u16) as usize };
            let mut at = 0;
            for d in (split..span).chain(0..split) {
                let m = c[d] as usize;
                crate::v2::engines::lsd::short16::put(a, at, m, ord(lo.wrapping_add(d as u16) ^ R));
                at += m;
            }
            trace!("cheap_range");
            true
        }

        /// The probes of `tiny` (18-key sample): sorts and returns `true` when one
        /// fires, else nothing written.
        fn tiny_probe(arr: &mut [u16]) -> bool {
            let n = arr.len();
            let mut reps = [arr[0]; 4];
            let (mut k, mut many) = (1, false);
            let (mut lo, mut hi) = (ord(arr[0]), ord(arr[0]));
            let mut sample_rot = [0u16; 18];
            sample_rot[17] = ord(arr[0]) ^ (1 << 15);
            let mut varies = 0u16;
            for (i, &v) in arr[1..16].iter().chain([&arr[n / 2], &arr[n - 1]]).enumerate() {
                sample_rot[i] = ord(v) ^ (1 << 15);
                varies |= v ^ arr[0];
                lo = lo.min(ord(v));
                hi = hi.max(ord(v));
                if !many && !reps[..k].contains(&v) {
                    if k == 4 {
                        many = true;
                    } else {
                        reps[k] = v;
                        k += 1;
                    }
                }
            }
            if !many {
                reps[..k].sort_unstable_by_key(|&v| ord(v));
                let done = match k {
                    1 => few_compare_k::<1>(arr, &reps),
                    2 => few_compare_k::<2>(arr, &reps),
                    3 => few_compare_k::<3>(arr, &reps),
                    _ => few_compare_k::<4>(arr, &reps),
                };
                if done {
                    trace!("tiny_few");
                    return true;
                }
            }
            if hi - lo <= 255 && tiny_range::<0, u16>(arr) {
                trace!("tiny_range");
                return true;
            }
            // Same keys rotated by half the domain: values near 0 and near 65535.
            const R: u16 = 1 << 15;
            let (rlo, rhi) =
                sample_rot.iter().fold((u16::MAX, 0), |(l, h), &v| (l.min(v), h.max(v)));
            if rhi - rlo <= 255 && tiny_range::<R, u16>(arr) {
                trace!("tiny_range_rot");
                return true;
            }
            // Only the high byte varies on the sample (Aligned).
            if varies & 0xFF == 0 && tiny_high(arr) {
                trace!("tiny_high");
                return true;
            }
            if tiny_dominant(arr) {
                trace!("tiny_dominant");
                return true;
            }
            false
        }

        // The detectors of `chain2`.
        /// `presorted` for u16 (on ARM, see `blocks16_scan`; on x86: 3-5 % slower on
        /// Zen 2 and Haswell, Sorted desc / Desc Saw 1.2-1.3; faster only on the
        /// Surface) (idea: blazing-radix's
        /// `ordered_scan`): blocks of 16 keys compared without branches, the last
        /// key of a block carried to the next (no overlapping windows, no slice to
        /// array conversion); a descending array is scanned descending, then
        /// reversed (no spread pairs, no second scan).
        fn presorted16(arr: &mut [u16]) -> Result<(), Unsorted> {
            let n = arr.len();
            let (first, last) = (arr[0], arr[n - 1]);
            if first == last
                && first == arr[n / 2]
                && arr.iter().fold(0, |d, &v| d | (v ^ first)) == 0
            {
                return Ok(());
            }
            if ord(first) <= ord(last) {
                let p = scan16::<false>(arr);
                return if p == n {
                    Ok(())
                } else {
                    Err(Unsorted { ascending_prefix: p, probes: None })
                };
            }
            if scan16::<true>(arr) == n {
                arr.reverse();
                return Ok(());
            }
            Err(Unsorted::default())
        }

        /// Length of the run in order (ascending, or descending with `DESC`) from
        /// the start: blocks of 16, the exact position searched in the failing one.
        #[inline(always)]
        fn scan16<const DESC: bool>(arr: &[u16]) -> usize {
            let ok = |a: u16, b: u16| if DESC { ord(a) >= ord(b) } else { ord(a) <= ord(b) };
            let n = arr.len();
            let mut prev = arr[0];
            let (blocks, _) = arr.as_chunks::<16>();
            let mut i = 0;
            for b in blocks {
                let mut good = ok(prev, b[0]);
                for j in 0..15 {
                    good &= ok(b[j], b[j + 1]);
                }
                if !good {
                    break;
                }
                prev = b[15];
                i += 16;
            }
            let mut j = i.max(1);
            while j < n && ok(arr[j - 1], arr[j]) {
                j += 1;
            }
            j
        }

        /// A random array, cheapest test first (see its use in `chain2`): the
        /// spread sample spans beyond what `range` counts; 16 evenly spaced keys
        /// change direction at least 5 times (random: ~9; Pipe organ, Near sorted,
        /// a sorted head: 0-2); the sample holds at most 2 repeats in 4096 hashed
        /// bits (random keys: ~0.5 by chance; Clusters, 256 values: ~7 true ones).
        fn looks_random(arr: &[u16], sample: &[u16; SAMPLE]) -> bool {
            let n = arr.len();
            let (lo, hi) =
                sample.iter().fold((u16::MAX, 0u16), |(l, h), &v| (l.min(ord(v)), h.max(ord(v))));
            if ((hi - lo) as usize) < n / crate::v2::detectors::special::RANGE_KEYS_PER_COUNTER {
                return false;
            }
            let step = n / 16;
            let mut turns = 0usize;
            for k in 1..15 {
                let (a, b, c) =
                    (ord(arr[(k - 1) * step]), ord(arr[k * step]), ord(arr[(k + 1) * step]));
                turns += ((a < b) != (b < c)) as usize;
            }
            if turns < 5 {
                return false;
            }
            let mut bits = [0u64; 64];
            let mut repeats = 0u32;
            for &v in sample.iter() {
                let h = ((v as u32).wrapping_mul(0x9E37_79B1) >> 20) as usize;
                repeats += ((bits[h >> 6] >> (h & 63)) & 1) as u32;
                bits[h >> 6] |= 1 << (h & 63);
            }
            repeats <= 2
        }

        /// Few distinct values (at most `FEW_MAX`): the sample of the shared `few`
        /// (at least 64 keys) with an estimate of the distinct values (Chao1: seen +
        /// f1 (f1 - 1) / (2 (f2 + 1)), f1 and f2 the values seen once and twice):
        /// beyond `FEW_MAX` nothing is counted, else the shared counting. Heavy 4
        /// (4 values for 60 % of the keys, the rest random) passed the
        /// half-distinct rule and counted until `FEW_MAX`, 1.6 times the LSD at
        /// 2000 keys.
        #[inline(always)]
        fn few16(values: &mut [u16], sample: &[u16; SAMPLE]) -> bool {
            few16_under(values, sample, crate::v2::detectors::special::FEW_MAX)
        }

        /// `few16` with the estimate held under `limit`.
        #[inline(never)]
        fn few16_under(values: &mut [u16], sample: &[u16; SAMPLE], limit: usize) -> bool {
            use crate::v2::detectors::special::{FEW_BIG_MIN, FEW_MAX, FEW_TABLE, FEW_TABLE_BITS};
            let n = values.len();
            let hash = |v: u16| {
                ((v as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15) >> (64 - FEW_TABLE_BITS)) as usize
            };
            // At least the 64 keys of the spread sample (Heavy 4 at 1100-1500 keys
            // 18-24 % faster than 16 as the shared `few`).
            let s = (n / 32).clamp(64, 256);
            let mut keys = [0u16; FEW_TABLE];
            let mut seen = [0u16; FEW_TABLE];
            let (mut distinct, mut f1, mut f2) = (0, 0usize, 0usize);
            for i in 0..s as u64 {
                let v = if (i as usize) < SAMPLE {
                    sample[i as usize]
                } else {
                    values[(((i.wrapping_mul(0x9E37_79B9_7F4A_7C15) >> 32) * n as u64) >> 32)
                        as usize]
                };
                let mut h = hash(v);
                while seen[h] != 0 && keys[h] != v {
                    h = (h + 1) & (FEW_TABLE - 1);
                }
                if seen[h] == 0 {
                    keys[h] = v;
                    distinct += 1;
                    if distinct > s / 2 {
                        return false;
                    }
                }
                // Values seen once (f1) and twice (f2), kept as the sample goes
                // (without a branch: a match mispredicted on repeated values).
                let c = seen[h];
                f1 = f1 + (c == 0) as usize - (c == 1) as usize;
                f2 = f2 + (c == 1) as usize - (c == 2) as usize;
                seen[h] = c + 1;
            }
            let _ = FEW_MAX;
            if distinct + f1 * f1.saturating_sub(1) / (2 * (f2 + 1)) > limit {
                trace!("few_estimate");
                return false;
            }
            if distinct > FEW_TABLE / 8 && n >= FEW_BIG_MIN {
                detectors::few_count::<{ crate::v2::detectors::special::FEW_TABLE_BIG }>(keys_of(
                    values,
                ))
            } else {
                detectors::few_count::<FEW_TABLE>(keys_of(values))
            }
        }

        /// One value holding at least 7 of 18 sampled keys
        /// (Sparse, FakeZipf): its keys counted, the others gathered in a stack
        /// buffer and sorted by the small engines or the LSD, then written: the
        /// smaller ones, the value, the larger ones. Equal keys chain the counters
        /// of a radix pass; here they are only counted.
        fn tiny_dominant(arr: &mut [u16]) -> bool {
            let n = arr.len();
            debug_assert!(n < TINY_MAX);
            // Majority vote (Boyer-Moore) on the 18 keys, then its count.
            let probes = rep_probes(arr, &probe18(arr));
            let sample = probes.iter();
            let (mut best, mut votes) = (arr[0], 0i32);
            for &v in sample.clone() {
                if votes == 0 {
                    best = v;
                }
                votes += if v == best { 1 } else { -1 };
            }
            if sample.filter(|&&v| v == best).count() < 7 {
                return false;
            }
            // Dev only (feature `ab`, `AB_DOM_CONFIRM`): the value confirmed on 18
            // keys spread over the array before anything is moved (a run among the
            // first 16 keys is not a dominant value: Plateaus): 5 of them, a value
            // holding a third of the keys or more (7 rejected FakeZipf's halves by
            // chance at some depth, 10 % slower).
            #[cfg(feature = "ab")]
            if crate::v2::pipelines::devour::AB_DOM_CONFIRM
                .load(std::sync::atomic::Ordering::Relaxed)
                && spread18(arr).iter().filter(|&&v| v == best).count() < 5
            {
                return false;
            }
            let mut buf = [0u16; TINY_MAX];
            let mut m = 0;
            for &k in arr.iter() {
                buf[m] = k;
                m += (k != best) as usize;
            }
            let c = n - m;
            let others = &mut buf[..m];
            if m <= NETWORK_MAX {
                network_sort(others, enc16, enc16);
            } else if m <= MERGE_MAX {
                merge_sort(others, enc16, enc16);
            } else if !dominant_guard(c, n) && tiny_probe(others) {
                // The other keys asked again (FakeZipf: the next value holds half of
                // them, and so on).
            } else {
                lsd16_mode::<true>(others);
            }
            let p = others.partition_point(|&k| ord(k) < ord(best));
            arr[..p].copy_from_slice(&others[..p]);
            arr[p..p + c].fill(best);
            arr[p + c..].copy_from_slice(&others[p..]);
            true
        }

        /// Keys within a window of 256 values around the spread sample's range when
        /// the sample spans at most 64 values (Range 16: 0.95-1.00 of blazing down
        /// to 0.81-0.91; a range nearly full, Small, stays faster in `range`):
        /// straight, or rotated by half the domain (values near both ends, Bimodal;
        /// The window checked by its own pass (an OR of the
        /// offsets' high bits), then 4 lanes of 32-bit counters; nothing written
        /// when a key falls outside. Then the used buckets written from the counts
        /// by 32-key stores, the empty ones skipped (Bimodal 1100-5000 keys 10-28 %
        /// faster on the Surface; rotated on Zen 2: 0.60 to 0.48 at 10k, = blazing).
        /// Idea: blazing-radix `compact_range`.
        fn window256(arr: &mut [u16], sample: &[u16; SAMPLE]) -> bool {
            const R: u16 = 1 << 15;
            let (mut lo, mut hi, mut rlo, mut rhi) = (u16::MAX, 0u16, u16::MAX, 0u16);
            for &v in sample.iter() {
                lo = lo.min(ord(v));
                hi = hi.max(ord(v));
                rlo = rlo.min(ord(v) ^ R);
                rhi = rhi.max(ord(v) ^ R);
            }
            if hi - lo <= 64 {
                let base = lo.saturating_sub((255 - (hi - lo)) / 2).min(u16::MAX - 255);
                window_count256::<0>(arr, base)
            } else if hi >> 8 == lo >> 8 {
                // One high byte on the sample (Small): the window is that block of
                // 256 values (Surface: 1100-5000 keys 18-32 % faster than `range`,
                // 10-14k 15-30 % slower, still under blazing).
                window_count256::<0>(arr, lo & 0xFF00)
            } else if rhi - rlo <= 64 {
                let base = rlo.saturating_sub((255 - (rhi - rlo)) / 2).min(u16::MAX - 255);
                window_count256::<R>(arr, base)
            } else if hi - lo <= 255 {
                // A sample within 256 values across two high bytes (i16 Small:
                // -128..126, keys around 0x8000; the sample misses an end value of
                // 255 three times in four, so a window centred on it often falls
                // short): the exact minimum and maximum first (one vectorized
                // pass), then the window from the minimum. Idea: blazing-radix
                // `compact_range` (its separate narrow reduction).
                let (lo, hi) =
                    arr.iter().fold((u16::MAX, 0u16), |(l, h), &v| (l.min(ord(v)), h.max(ord(v))));
                hi - lo <= 255 && window_count256_in::<0, false>(arr, lo.min(u16::MAX - 255))
            } else {
                false
            }
        }

        /// At most 4 distinct values in the spread sample: every key compared with
        /// them (no table; independent counts the compiler vectorizes), nothing
        /// written when a key is not among them. Idea: blazing-radix `few_values`.
        fn few_compare(arr: &mut [u16], sample: &[u16; SAMPLE]) -> bool {
            let mut reps = [sample[0]; 4];
            let mut k = 1;
            for &v in sample.iter() {
                if !reps[..k].contains(&v) {
                    if k == 4 {
                        return false;
                    }
                    reps[k] = v;
                    k += 1;
                }
            }
            reps[..k].sort_unstable_by_key(|&v| ord(v));
            match k {
                1 => few_compare_k::<1>(arr, &reps),
                2 => few_compare_k::<2>(arr, &reps),
                3 => few_compare_k::<3>(arr, &reps),
                _ => few_compare_k::<4>(arr, &reps),
            }
        }

        /// The counting pass of `few_compare` against `K` sorted values.
        #[inline(never)]
        fn few_compare_k<const KN: usize>(arr: &mut [u16], reps: &[u16; 4]) -> bool {
            let keys: [u16; KN] = std::array::from_fn(|i| reps[i]);
            let mut counts = [0usize; KN];
            // Blocks of 4096 keys: u16 counters, one check per block.
            for block in arr.chunks(4096) {
                let mut c = [0u16; KN];
                let mut miss = 0u16;
                for &v in block {
                    let mut known = 0u16;
                    for i in 0..KN {
                        let m = (v == keys[i]) as u16;
                        c[i] += m;
                        known |= m;
                    }
                    miss |= known ^ 1;
                }
                if miss != 0 {
                    return false;
                }
                for i in 0..KN {
                    counts[i] += c[i] as usize;
                }
            }
            let mut start = 0;
            for i in 0..KN {
                arr[start..start + counts[i]].fill(keys[i]);
                start += counts[i];
            }
            true
        }

        // The spread pairs of the path.
        /// Directions of 32 spread adjacent pairs (copy of `probe_pairs`, without a
        /// branch: random keys mispredicted half of them, ~50 ns at 1100 keys on
        /// Zen 2).
        fn probe_pairs16(arr: &[u16]) -> crate::v2::detectors::inspect::presorted::Probes {
            let step = (arr.len() - 1) / 32;
            let (mut ascending, mut descending) = (0, 0);
            for k in 0..32 {
                let (a, b) = (ord(arr[k * step]), ord(arr[k * step + 1]));
                ascending += (a < b) as usize;
                descending += (a > b) as usize;
            }
            crate::v2::detectors::inspect::presorted::Probes { ascending, descending }
        }
    };
}
