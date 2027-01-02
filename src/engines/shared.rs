//! The engines written identically in several chains, defined once: macros
//! invoked in the chains' engines (`engines_32_char!` by `chain32` and
//! `char`); their items see the chain's module (`Key`, `codec`, the other
//! parts), as before. Only the functions identical token for token
//! (attributes and doc comments included) are here; the near copies
//! (`count_stack`) stay in each chain.

/// The engines identical in `chain32` and `char`.
macro_rules! engines_32_char {
    () => {
        /// `arr[..p]` and `arr[p..]` sorted: each tail key, from the first,
        /// moved into place in the sorted part before it.
        fn insert_tail(arr: &mut [Key], p: usize) {
            for i in p..arr.len() {
                let v = arr[i];
                let at = arr[..i].partition_point(|&x| x <= v);
                arr.copy_within(at..i, at + 1);
                arr[at] = v;
            }
        }

        /// The direct SIMD networks: up to 128 keys the range is checked in
        /// the registers (ARM beyond 128: a min / max pass first); within n
        /// values, counted instead.
        fn direct(arr: &mut [Key]) {
            let n = arr.len();
            if cfg!(target_arch = "aarch64") && n > 128 {
                if !counted_within(arr) {
                    trace!("simd32_direct");
                    simd::sort(bits_of(arr), codec(0));
                }
                return;
            }
            match simd::sort_or_range(bits_of(arr), codec(0), n) {
                None => {
                    trace!("simd32_direct");
                },
                Some((lo, hi)) => count_between(arr, lo, hi),
            }
        }

        /// Whether the keys lie within fewer values than there are keys, in one pass over them:
        /// then counted.
        fn counted_within(arr: &mut [Key]) -> bool {
            let (lo, hi) = bits_of(arr)
                .iter()
                .fold((u32::MAX, 0u32), |(l, h), &b| (l.min(codec(b)), h.max(codec(b))));
            let counted = ((hi - lo) as usize) < arr.len();
            if counted {
                count_between(arr, lo, hi);
            }
            counted
        }

        /// The keys counted, `lo` and `hi` their exact bounds (encoded).
        #[inline(always)]
        fn count_between(arr: &mut [Key], lo: u32, hi: u32) {
            trace!("simd32_count");
            let values = (hi - lo) as usize + 1;
            if values <= 256 {
                // SAFETY: the exact bounds of the keys, 256 values at most.
                unsafe { count_stack(bits_of(arr), lo, values) };
            } else {
                exact_count(bits_of(arr), lo, values, codec, codec);
            }
        }
    };
}
