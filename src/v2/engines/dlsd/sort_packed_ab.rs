//! Dev only (feature `ab`): DLSD digits made of windows of the key
//! (blazing's windows, the user's packed bits) and the 64-bit DLSD with the
//! packed prefix (`du64x` / `di64x`, engine `dv6` of ab_u32), on the DLSD's
//! steps (`dlsd_stack_parts!`).

macro_rules! dlsd_windows {
    ($uint:ty) => {
        dlsd_min_max_var!($uint);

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
                (((k >> s[0].0) & s[0].1) | ((k >> s[1].0) & s[1].1) | ((k >> s[2].0) & s[2].1))
                    as usize
            };
            let mut stack = std::mem::MaybeUninit::<[u32; STACK_COUNTERS]>::uninit();
            let mut heap: Vec<u32> = Vec::new();
            let tables = count_by::<RAW>(keys, |k| k, full, r, specs.len(), &mut stack, &mut heap);
            let pass = |t: usize| {
                let sp = specs[t];
                move |k: $uint| {
                    (((k >> sp[0].0) & sp[0].1)
                        | ((k >> sp[1].0) & sp[1].1)
                        | ((k >> sp[2].0) & sp[2].1)) as usize
                }
            };
            scatter_passes_by::<RAW, _>(keys, scratch, tables, full, pass, r, specs.len(), exact);
            if !exact && !finish_by_insertion::<false>(keys) {
                finish_groups_by::<false>(keys, scratch, group_of);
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
            runs.iter().fold(0 as $uint, |a, &(s, l, at)| {
                a | (((k >> s) & (((1u64 << l) - 1) as $uint)) << at)
            })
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

        /// Trial (`dv6`, the user's idea in the DLSD): when the
        /// varying bits form two pieces or more, the prefix and its digits on
        /// the varying bits only (each digit up to three pieces), the prefix
        /// length from the sample of packed keys. `false`: nothing done.
        fn packed_dlsd<const RAW: bool>(
            keys: &mut [$uint],
            scratch: &mut Scratch,
            var: $uint,
        ) -> bool {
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
            let l =
                Layout::new(prefix_from_sample(sample, n, var.count_ones()), var.count_ones(), n);
            let mut specs = Vec::new();
            for t in 0..l.digits as u32 {
                match packed_spec(&runs, l.base + t * l.width, l.base + (t + 1) * l.width) {
                    Some(s) => specs.push(s),
                    None => return false,
                }
            }
            trace!("packd");
            let base = l.base;
            sort_windows::<RAW>(keys, scratch, &specs, l.buckets, l.exact, |k| {
                pack_key(k, &runs) >> base
            });
            true
        }
    };
}

/// Dev only: the 64-bit DLSD with the user's packed prefix (engine `dv6`):
/// when the varying bits form two pieces or more, the prefix and its digits
/// on them only; else the library's steps.
#[cfg(feature = "ab")]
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
