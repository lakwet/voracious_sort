//! Dev only (feature `ab`): the A/B copy of the stack DLSD. The steps are
//! the library's (`dlsd_stack_parts!`); this entry adds the trials, each
//! behind its switch (env, read once):
//! - on the sorted sample, before min / max: the cut of two far packs
//!   (`AB_GAP`), composite keys to the LSD (`AB_COMP`, `AB_GAP2`), the
//!   switch to the LSD, the routing by foreseen passes (`AB_ROUTE`);
//! - in `dlsd_rec`: the user's packed bits (`AB_PACK`: packed LSD;
//!   `AB_PACKD`: packed prefix), two balanced exact digits (`AB_PLAN`,
//!   `AB_PLAN2`), the low constant bits left out of the prefix;
//! - `DV`: the oracle of DLSD variants (1 blazing's windows, 2 the same on
//!   packed bits, 6 the packed prefix).

macro_rules! ab_switch {
    ($name:ident, $env:literal) => {
        /// Trial switch (env, read once).
        fn $name() -> bool {
            static S: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
            *S.get_or_init(|| std::env::var($env).is_ok_and(|v| v == "1"))
        }
    };
}

macro_rules! dlsd_sort_stack_ab {
    ($uint:ty, $alias_min:path) => {
        dlsd_stack_parts!($uint, $alias_min, true);
        dlsd_windows!($uint);

        ab_switch!(comp_on, "AB_COMP");
        ab_switch!(gap_on, "AB_GAP");
        ab_switch!(gap2_on, "AB_GAP2");
        ab_switch!(plan_on, "AB_PLAN");
        ab_switch!(plan2_switch, "AB_PLAN2");
        ab_switch!(pack_on, "AB_PACK");
        ab_switch!(packd_on, "AB_PACKD");
        ab_switch!(route_switch, "AB_ROUTE");

        /// `AB_PLAN2`, off in the old-CPU profile (mixed on the Haswell).
        fn plan2_on() -> bool { plan2_switch() && !crate::v2::engines::lsd::ab_old_on() }

        /// `AB_ROUTE`; in the old-CPU profile from 20 000 keys (wins there on
        /// the Haswell, loses at 1k-5k: Unif, Zipf, Runs 1.11-1.29).
        fn route_on(n: usize) -> bool {
            route_switch() || (crate::v2::engines::lsd::ab_old_on() && n >= 20_000)
        }

        /// Dev only (oracle of DLSD variants): the variant run by `dlsd_rec`.
        pub(crate) static DV: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(0);

        #[inline(always)]
        fn dv() -> u8 { DV.load(std::sync::atomic::Ordering::Relaxed) }

        /// Sorts raw bits.
        pub(crate) fn dlsd(bits: &mut [$uint]) {
            if bits.len() > u32::MAX as usize {
                w::lsd(bits);
                return;
            }
            let n = bits.len();
            let sampled = cfg!(not(target_arch = "aarch64")) || route_on(n) || comp_on() || gap_on();
            if !sampled || n <= small_limit() {
                with_scratch(bits);
                return;
            }
            let mut stack = [MaybeUninit::<$uint>::uninit(); STACK_KEYS];
            let mut heap = Vec::new();
            let mut scratch = Scratch { stack: &mut stack[..n.min(STACK_KEYS)], heap: &mut heap };
            let mut sst = [0 as $uint; STACK_SAMPLE];
            let mut sheap: Vec<$uint> = Vec::new();
            let sample = sorted_sample(bits, &mut sst, &mut sheap);
            if gap_split(bits, &mut scratch, sample) || sample_to_lsd(bits, sample) {
                return;
            }
            dlsd_rec::<true>(bits, &mut scratch, Some(sample), None);
        }

        /// Sorts encoded keys and writes them back decoded, `scratch` (at
        /// least as long as `keys`) as the buffer.
        #[allow(dead_code)]
        pub(crate) fn dlsd_encoded_in(keys: &mut [$uint], scratch: &mut [MaybeUninit<$uint>]) {
            debug_assert!(scratch.len() >= keys.len());
            let mut heap = Vec::new();
            let mut scratch = Scratch { stack: scratch, heap: &mut heap };
            dlsd_rec::<false>(keys, &mut scratch, None, None);
        }

        /// The spread sample of the encoded keys, sorted.
        #[inline(always)]
        fn sorted_sample<'a>(
            bits: &[$uint],
            stack: &'a mut [$uint; STACK_SAMPLE],
            heap: &'a mut Vec<$uint>,
        ) -> &'a mut [$uint] {
            let n = bits.len();
            let sample = sample_slots(stack, heap, sample_size(n));
            for (i, slot) in sample.iter_mut().enumerate() {
                *slot = w::encode_key(bits[spread_position(i, n)]);
            }
            sample.sort_unstable();
            sample
        }

        /// Trial (AB_GAP=1): two narrow packs far apart (Bimodal): cut at the
        /// middle of the widest gap of the sample, each side sorted alone
        /// (its own narrow range).
        fn gap_split(bits: &mut [$uint], scratch: &mut Scratch, sample: &[$uint]) -> bool {
            let (smin, smax) = (sample[0], sample[sample.len() - 1]);
            if !gap_on() || smax == smin {
                return false;
            }
            let (mut g, mut at) = (0 as $uint, 0);
            for i in 1..sample.len() {
                let d = sample[i] - sample[i - 1];
                if d > g {
                    g = d;
                    at = i;
                }
            }
            let total = smax - smin;
            if at == 0 || sample[at - 1] - smin > total >> 8 || smax - sample[at] > total >> 8 {
                return false;
            }
            trace!("gap_split");
            let j = partition_at(bits, sample[at - 1] + g / 2);
            let (lo, hi) = bits.split_at_mut(j);
            dlsd_rec::<true>(lo, scratch, None, None);
            dlsd_rec::<true>(hi, scratch, None, None);
            true
        }

        /// Branch-free partition: keys whose encoding is at most `t` first;
        /// returns their count.
        fn partition_at(bits: &mut [$uint], t: $uint) -> usize {
            let mut j = 0;
            for i in 0..bits.len() {
                let x = bits[i];
                let c = w::encode_key(x) <= t;
                bits[i] = bits[j];
                bits[j] = x;
                j += c as usize;
            }
            j
        }

        /// Decisions on the sorted sample that send the keys to the LSD:
        /// composite keys (AB_COMP), an exact prefix over nearly the whole
        /// key (x86), the routing by foreseen passes (AB_ROUTE).
        fn sample_to_lsd(bits: &mut [$uint], sample: &mut [$uint]) -> bool {
            let n = bits.len();
            // Trial (AB_COMP=1): composite keys from 16 384 keys, seen on this
            // sample (free: it is taken anyway); kept on x86 below 65 536
            // keys, up to 262 144 with AB_GAP2 (ARM with AB_GAP).
            let comp_max = if gap2_on() { 262_144 } else { 65_536 };
            if comp_on()
                && (cfg!(not(target_arch = "aarch64")) || gap_on())
                && (16_384..comp_max).contains(&n)
                && composite_sample(sample)
            {
                trace!("lsd_composite_s");
                w::lsd(bits);
                return true;
            }
            let (smin, smax) = (sample[0], sample[sample.len() - 1]);
            if smax == smin {
                return false;
            }
            let top = <$uint>::BITS - (smax - smin).leading_zeros();
            let l = Layout::new(sample_prefix(sample, smin, n, top), top, n);
            if whole_key_to_lsd::<true>(&l, top) {
                trace!("dlsd_to_lsd");
                w::lsd(bits);
                return true;
            }
            if route_on(n) && lsd_passes(sample) <= l.digits + (!l.exact) as usize {
                trace!("route_lsd");
                w::lsd(bits);
                return true;
            }
            false
        }

        /// Prefix length from the sorted sample, relative to its smallest key.
        fn sample_prefix(sample: &[$uint], smin: $uint, n: usize, top: u32) -> u32 {
            let mut st = [0 as $uint; STACK_SAMPLE];
            let mut heap: Vec<$uint> = Vec::new();
            let rel = sample_slots(&mut st, &mut heap, sample.len());
            for (r, &k) in rel.iter_mut().zip(sample.iter()) {
                *r = k - smin;
            }
            prefix_from_sample(rel, n, top)
        }

        /// Passes the LSD would make, foreseen on the sample (digits that
        /// vary, bytes or 11 bits as it would choose).
        fn lsd_passes(sample: &[$uint]) -> usize {
            let diff = sample.iter().fold(0 as $uint, |a, &k| a | (k ^ sample[0]));
            let passes = |step: u32| {
                let mask = <$uint>::MAX >> (<$uint>::BITS - step);
                (0..<$uint>::BITS).step_by(step as usize).filter(|&s| (diff >> s) & mask != 0).count()
            };
            if diff.count_ones() >= 20 { passes(11).min(passes(8)) } else { passes(8) }
        }

        /// Composite keys on a sorted sample of encoded keys: 8 to 64
        /// distinct high halves spanning at least 16 times their count, at
        /// least 4 groups of two keys or more, uniform low halves in 3
        /// groups of 4.
        fn composite_sample(k: &[$uint]) -> bool {
            let half = <$uint>::BITS / 2;
            let low_mask = ((1 as $uint) << half) - 1;
            let s = k.len();
            let (mut distinct, mut groups, mut wide) = (1usize, 0usize, 0usize);
            let mut start = 0;
            for i in 1..=s {
                if i == s || k[i] >> half != k[start] >> half {
                    if i - start >= 2 {
                        groups += 1;
                        let spread = (k[i - 1] & low_mask) - (k[start] & low_mask);
                        wide += (spread >= (1 as $uint) << (half - 2)) as usize;
                    }
                    if i < s {
                        distinct += 1;
                        start = i;
                    }
                }
            }
            let span = ((k[s - 1] >> half) - (k[0] >> half)) as usize;
            (8..=64).contains(&distinct) && span >= 16 * distinct && groups >= 4 && wide * 4 >= groups * 3
        }

        /// `RAW`: `keys` hold raw bits, else encoded keys; output: raw bits.
        /// `pre`: the sorted spread sample of the encoded keys, when taken.
        fn dlsd_rec<const RAW: bool>(
            keys: &mut [$uint],
            scratch: &mut Scratch,
            pre: Option<&mut [$uint]>,
            known: Option<($uint, $uint)>,
        ) {
            let n = keys.len();
            if n <= small_limit() {
                sort_small::<RAW>(keys);
                return;
            }
            let (min, max, var) = match known {
                Some((a, b)) => (a, b, 0),
                None => min_max_var::<RAW>(keys),
            };
            let range = max - min;
            if range == 0 {
                if !RAW {
                    decode_all(keys);
                }
                return;
            }
            let top = <$uint>::BITS - range.leading_zeros();
            // The low bits equal in every key are left out of the prefix.
            let low = if var == 0 { 0 } else { var.trailing_zeros().min(top - 1) };
            if trials::<RAW>(keys, scratch, min, var, low, top) {
                return;
            }
            let layout = Layout::above(prefix_bits::<RAW>(keys, min, top, pre), top, n, low);
            if whole_key_to_lsd::<RAW>(&layout, top) {
                trace!("dlsd_to_lsd");
                w::lsd(keys);
                return;
            }
            sort_prefix::<RAW>(keys, scratch, min, &layout);
        }

        /// The trials of `dlsd_rec`, in order; `true` when one sorted the keys.
        fn trials<const RAW: bool>(
            keys: &mut [$uint],
            scratch: &mut Scratch,
            min: $uint,
            var: $uint,
            low: u32,
            top: u32,
        ) -> bool {
            try_pack::<RAW>(keys, var)
                || try_variant::<RAW>(keys, scratch, var, min, top)
                || (packd_on() && var != 0 && packed_dlsd::<RAW>(keys, scratch, var))
                || try_plan::<RAW>(keys, scratch, min, low, top)
        }

        /// Trial (AB_PACK=1, the user's idea): the varying bits form pieces
        /// such that packing them in the digits saves a pass: the packed LSD,
        /// up to 2^20 keys (below 8192 keys, two packed passes at most);
        /// dense keys above 65 536 stay (the DLSD's one wide pass).
        fn try_pack<const RAW: bool>(keys: &mut [$uint], var: $uint) -> bool {
            let n = keys.len();
            let dense = n > 65_536 && var.count_ones() <= usize::BITS - n.leading_zeros();
            if !pack_on() || n > 1 << 20 || var == 0 || dense {
                return false;
            }
            let Some(passes) = crate::v2::engines::lsd::pack_ab::p32::saves_vs_span(var as u32, n) else {
                return false;
            };
            // Below 8192 keys the DLSD beats three packed passes (Bitfield
            // 1k-5k 1.06-1.17 on the Surface); two pay (EightDup 0.71-0.77).
            if n < 8192 && passes > 2 {
                return false;
            }
            trace!("pack");
            packed::<RAW>(keys, var);
            true
        }

        /// Trial (AB_PACK=1) where the chain takes the LSD (beyond the DLSD's
        /// sizes): the packed LSD when it makes fewer passes, up to 2^20
        /// keys; `false`: nothing done (one read of the keys for the mask).
        pub(crate) fn packed_big(bits: &mut [$uint]) -> bool {
            if !pack_on() || bits.len() > 1 << 20 {
                return false;
            }
            let (_, _, var) = min_max_var::<true>(bits);
            let n = bits.len();
            // x86: dense keys stay with the LSD (EightDup 1M 1.05-1.07 on the
            // Ryzen; 0.89-0.96 on the Surface).
            let dense = var.count_ones() <= usize::BITS - n.leading_zeros();
            if var == 0
                || (cfg!(not(target_arch = "aarch64")) && dense)
                || !crate::v2::engines::lsd::pack_ab::p32::saves_at_lsd(var as u32, n)
            {
                return false;
            }
            packed::<true>(bits, var);
            true
        }

        /// The packed LSD on the encoded keys, output raw.
        fn packed<const RAW: bool>(keys: &mut [$uint], var: $uint) {
            for k in keys.iter_mut() {
                *k = enc::<RAW>(*k);
            }
            // SAFETY: `$uint` is u32 here (the copy's two instances).
            let k32 = unsafe { std::slice::from_raw_parts_mut(keys.as_mut_ptr() as *mut u32, keys.len()) };
            if !crate::v2::engines::lsd::pack_ab::p32::lsd(k32, var as u32) {
                crate::v2::engines::lsd::wu32::lsd(k32);
            }
            decode_all(keys);
        }

        /// Trials (AB_PLAN=1 up to 8192 keys, x86; AB_PLAN2=1 above, every
        /// architecture): 17 to 22 varying bits above the low constant ones:
        /// the DLSD's passes in two balanced exact digits (the radix grid:
        /// 0.65-0.95 of the best engine). Up to 8192 keys at least two keys
        /// per bucket (700-1000 keys with 2048 buckets lost 1.1-1.6x); above,
        /// dense keys (at most log2(n) + 1 varying bits) stay.
        fn try_plan<const RAW: bool>(
            keys: &mut [$uint],
            scratch: &mut Scratch,
            min: $uint,
            low: u32,
            top: u32,
        ) -> bool {
            let n = keys.len();
            let b = top - low;
            let log_n = usize::BITS - 1 - n.leading_zeros();
            let small = plan_on() && cfg!(not(target_arch = "aarch64")) && n <= 8192 && b.div_ceil(2) < log_n;
            let big = plan2_on() && n > 8192 && b > log_n + 1;
            if !(17..=22).contains(&b) || !(small || big) {
                return false;
            }
            if small {
                trace!("plan2");
            } else {
                trace!("plan2_big");
            }
            let width = b.div_ceil(2);
            let buckets = 1usize << width;
            let layout = Layout { width, digits: 2, base: low, buckets, mask: (buckets - 1) as $uint, exact: true };
            sort_prefix::<RAW>(keys, scratch, min, &layout);
            true
        }

        /// The oracle's variants (`DV`): 1 blazing's windows, 2 the same on
        /// packed bits, 3 / 4 the top byte first (after its histogram / always),
        /// 6 the packed prefix from the sample.
        fn try_variant<const RAW: bool>(
            keys: &mut [$uint],
            scratch: &mut Scratch,
            var: $uint,
            min: $uint,
            top: u32,
        ) -> bool {
            if var == 0 {
                return false;
            }
            match dv() {
                3 | 4 => top_byte_first::<RAW>(keys, scratch, min, top, dv() == 4),
                1 | 2 => {
                    let (specs, r, exact, cov) = blazing_windows(var, keys.len(), dv() == 2);
                    sort_windows::<RAW>(keys, scratch, &specs, r, exact, |k| k & cov);
                    true
                },
                6 => packed_dlsd::<RAW>(keys, scratch, var),
                _ => false,
            }
        }

        /// The user's idea (the engine corrected after the histogram): count
        /// the top 8 bits of `key - min`; when few buckets hold keys (at most
        /// n / 64: packs, Clusters, Bimodal), or always with `force`, one pass
        /// on them, then each bucket sorted on its own range (the DLSD's
        /// finish of its groups). `false`: nothing done (one read spent).
        fn top_byte_first<const RAW: bool>(
            keys: &mut [$uint],
            scratch: &mut Scratch,
            min: $uint,
            top: u32,
            force: bool,
        ) -> bool {
            let n = keys.len();
            let width = top.min(8);
            let base = top - width;
            if !force && occupied_top::<RAW>(keys, min, base, width) * 64 > n {
                return false;
            }
            trace!("top_byte");
            let buckets = 1usize << width;
            let mask = (buckets - 1) as $uint;
            let layout = Layout { width, digits: 1, base, buckets, mask, exact: base == 0 };
            sort_prefix::<RAW>(keys, scratch, min, &layout);
            true
        }

        /// Buckets holding keys among the `width` bits of `key - min` at `base`.
        fn occupied_top<const RAW: bool>(keys: &[$uint], min: $uint, base: u32, width: u32) -> usize {
            let mut c = [0u32; 256];
            let mask = ((1usize << width) - 1) as $uint;
            for &v in keys.iter() {
                c[((enc::<RAW>(v).wrapping_sub(min) >> base) & mask) as usize] += 1;
            }
            c.iter().filter(|&&x| x != 0).count()
        }

    };
}

/// Dev only: DLSD digits made of windows of the key (blazing's windows, the
/// user's packed bits), sorted with the DLSD's steps (`dlsd_stack_parts!`).
macro_rules! dlsd_windows {
    ($uint:ty) => {
        /// Smallest and largest key (encoded when `RAW`) and the bits that
        /// vary (an OR of each key XOR the first).
        #[inline(always)]
        fn min_max_var<const RAW: bool>(keys: &[$uint]) -> ($uint, $uint, $uint) {
            let first = enc::<RAW>(keys[0]);
            let (mut min, mut max, mut var) = (<$uint>::MAX, 0 as $uint, 0 as $uint);
            for &v in keys.iter() {
                let k = enc::<RAW>(v);
                min = min.min(k);
                max = max.max(k);
                var |= k ^ first;
            }
            (min, max, var)
        }

        /// Digit of up to `P` pieces: `OR of (k >> s) & m` (m in place in
        /// the digit).
        type Spec = [(u32, $uint); 3];

        /// Sorts by the window digits `specs` (lowest first, `r` buckets at
        /// most) with the DLSD's histograms and passes, then (unless `exact`)
        /// its finish on the groups equal on `group_of`.
        fn sort_windows<const RAW: bool>(
            keys: &mut [$uint],
            scratch: &mut Scratch,
            specs: &[Spec],
            r: usize,
            exact: bool,
            group_of: impl Fn($uint) -> $uint,
        ) {
            let full = |t: usize, k: $uint| {
                let s = &specs[t];
                (((k >> s[0].0) & s[0].1) | ((k >> s[1].0) & s[1].1) | ((k >> s[2].0) & s[2].1)) as usize
            };
            let mut stack = std::mem::MaybeUninit::<[u32; STACK_COUNTERS]>::uninit();
            let mut heap: Vec<u32> = Vec::new();
            let tables = count_by::<RAW>(keys, |k| k, full, r, specs.len(), &mut stack, &mut heap);
            let pass = |t: usize| {
                let sp = specs[t];
                move |k: $uint| (((k >> sp[0].0) & sp[0].1) | ((k >> sp[1].0) & sp[1].1) | ((k >> sp[2].0) & sp[2].1)) as usize
            };
            scatter_passes_by::<RAW, _>(keys, scratch, tables, full, pass, r, specs.len(), exact);
            if !exact && !finish_by_insertion(keys) {
                finish_groups_by(keys, scratch, group_of);
            }
        }

        /// Runs of the varying bits `var`: (shift in the key, length, position
        /// in the packed key), lowest first.
        fn var_runs(var: $uint) -> Vec<(u32, u32, u32)> {
            let mut out = Vec::new();
            let (mut bit, mut at) = (0u32, 0u32);
            while bit < <$uint>::BITS && (var >> bit) != 0 {
                let s = bit + (var >> bit).trailing_zeros();
                let l = (!(var >> s)).trailing_zeros().min(<$uint>::BITS - s);
                out.push((s, l, at));
                at += l;
                bit = s + l;
            }
            out
        }

        /// The key packed: its varying bits only, in order.
        #[inline(always)]
        fn pack_key(k: $uint, runs: &[(u32, u32, u32)]) -> $uint {
            runs.iter().fold(0 as $uint, |a, &(s, l, at)| a | (((k >> s) & (((1u64 << l) - 1) as $uint)) << at))
        }

        /// The digit of the packed bits `lo..hi` as pieces of the key;
        /// `None` beyond three pieces.
        fn packed_spec(runs: &[(u32, u32, u32)], lo: u32, hi: u32) -> Option<Spec> {
            let mut spec: Spec = [(0, 0 as $uint); 3];
            let mut c = 0;
            for &(s, len, at) in runs {
                let (a, b) = (at.max(lo), (at + len).min(hi));
                if a < b {
                    if c == 3 {
                        return None;
                    }
                    let out = a - lo;
                    spec[c] = (s + (a - at) - out, (((1u64 << (b - a)) - 1) as $uint) << out);
                    c += 1;
                }
            }
            Some(spec)
        }

        /// Windows as blazing chooses them (the ideas, not its code): from
        /// the bits that vary, windows of 8 or 9 bits (at most log2(n), at
        /// least 4), each at the highest varying bit not yet covered, until
        /// log2(n) + 3 varying bits are covered. `pack`: windows of varying
        /// bits only. Returns the digits (lowest first), the buckets, whether
        /// every varying bit is covered, the mask of the covered bits.
        #[allow(dead_code)]
        fn blazing_windows(var: $uint, n: usize, pack: bool) -> (Vec<Spec>, usize, bool, $uint) {
            let need = (usize::BITS - n.leading_zeros()) + 3;
            let cap = (usize::BITS - 1 - n.leading_zeros()).clamp(4, 9);
            let runs = var_runs(var);
            let pop = var.count_ones();
            let (mut wins, mut covered, mut got, mut rest) = (Vec::new(), 0 as $uint, 0u32, var);
            while got < need && rest != 0 {
                let w = (if need - got > 8 { 9 } else { 8 }).min(cap);
                if pack {
                    // The next w varying bits from the top (packed positions).
                    let hi = pop - got;
                    let lo = hi.saturating_sub(w);
                    if let Some(spec) = packed_spec(&runs, lo, hi) {
                        wins.push(spec);
                        for &(s, len, at) in runs.iter() {
                            let (a, b) = (at.max(lo), (at + len).min(hi));
                            if a < b {
                                let m = (((1u64 << (b - a)) - 1) as $uint) << (s + a - at);
                                covered |= m;
                                rest &= !m;
                            }
                        }
                        got += hi - lo;
                        continue;
                    }
                }
                let hb = <$uint>::BITS - 1 - rest.leading_zeros();
                let w = w.min(hb + 1);
                let lo = hb + 1 - w;
                let m = (((1u64 << w) - 1) as $uint) << lo;
                wins.push([(lo, ((1u64 << w) - 1) as $uint), (0, 0 as $uint), (0, 0 as $uint)]);
                covered |= m;
                got += (rest & m).count_ones();
                rest &= !m;
            }
            wins.reverse();
            (wins, 1 << 9, rest == 0, covered)
        }

        /// Trial (AB_PACKD=1 or `DV` 6, the user's idea in the DLSD): when the
        /// varying bits form two pieces or more, the prefix and its digits on
        /// the varying bits only (each digit up to three pieces), the prefix
        /// length from the sample of packed keys. `false`: nothing done.
        fn packed_dlsd<const RAW: bool>(keys: &mut [$uint], scratch: &mut Scratch, var: $uint) -> bool {
            let n = keys.len();
            let runs = var_runs(var);
            // Worth it only when the gaps remove a digit's worth of bits (8)
            // from the span (Normale i64 around zero: many pieces, few gaps).
            let span = <$uint>::BITS - var.leading_zeros() - var.trailing_zeros();
            if runs.len() < 2 || runs.len() > 8 || span - var.count_ones() < 8 {
                return false;
            }
            let mut st = [0 as $uint; STACK_SAMPLE];
            let mut heap: Vec<$uint> = Vec::new();
            let sample = sample_slots(&mut st, &mut heap, sample_size(n));
            for (i, slot) in sample.iter_mut().enumerate() {
                *slot = pack_key(enc::<RAW>(keys[spread_position(i, n)]), &runs);
            }
            sample.sort_unstable();
            let l = Layout::new(prefix_from_sample(sample, n, var.count_ones()), var.count_ones(), n);
            let mut specs = Vec::new();
            for t in 0..l.digits as u32 {
                match packed_spec(&runs, l.base + t * l.width, l.base + (t + 1) * l.width) {
                    Some(s) => specs.push(s),
                    None => return false,
                }
            }
            trace!("packd");
            let base = l.base;
            sort_windows::<RAW>(keys, scratch, &specs, l.buckets, l.exact, |k| pack_key(k, &runs) >> base);
            true
        }
    };
}

/// Dev only: the 64-bit DLSD with the user's packed prefix (`DV` 6 of the
/// u32 copy): when the varying bits form two pieces or more, the prefix and
/// its digits on them only; else the library's steps.
macro_rules! dlsd_sort_packed {
    ($uint:ty, $alias_min:path) => {
        dlsd_stack_parts!($uint, $alias_min, false);
        dlsd_windows!($uint);

        /// Sorts raw bits.
        pub(crate) fn dlsd(bits: &mut [$uint]) {
            let mut heap = Vec::new();
            dlsd_rec::<true>(bits, &mut Scratch { stack: &mut [], heap: &mut heap }, None, None);
        }

        /// `RAW`: `keys` hold raw bits, else encoded keys; output: raw bits.
        fn dlsd_rec<const RAW: bool>(
            keys: &mut [$uint],
            scratch: &mut Scratch,
            pre: Option<&mut [$uint]>,
            _known: Option<($uint, $uint)>,
        ) {
            let n = keys.len();
            if n <= small_limit() {
                sort_small::<RAW>(keys);
                return;
            }
            let (min, max, var) = min_max_var::<RAW>(keys);
            if max == min {
                if !RAW {
                    decode_all(keys);
                }
                return;
            }
            // From 8192 keys (Fields 64 at 1k: 1.20-1.25 slower on the Surface).
            if n >= 8192 && packed_dlsd::<RAW>(keys, scratch, var) {
                return;
            }
            let top = <$uint>::BITS - (max - min).leading_zeros();
            let layout = Layout::new(prefix_bits::<RAW>(keys, min, top, pre), top, n);
            sort_prefix::<RAW>(keys, scratch, min, &layout);
        }
    };
}
