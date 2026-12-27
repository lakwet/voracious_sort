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
            let r = if cfg!(target_arch = "aarch64") && n > 128 {
                let (lo, hi) = bits_of(arr)
                    .iter()
                    .fold((u32::MAX, 0u32), |(l, h), &b| (l.min(codec(b)), h.max(codec(b))));
                if ((hi - lo) as usize) < n {
                    Some((lo, hi))
                } else {
                    simd::sort(bits_of(arr), codec(0));
                    None
                }
            } else {
                simd::sort_or_range(bits_of(arr), codec(0), n)
            };
            match r {
                None => {
                    trace!("simd32_direct");
                },
                Some((lo, hi)) if hi - lo < 256 => {
                    trace!("simd32_count");
                    // SAFETY: the exact bounds of the keys (`sort_or_range`),
                    // 256 apart at most.
                    unsafe { count_stack(bits_of(arr), lo, (hi - lo) as usize + 1) };
                },
                Some((lo, hi)) => {
                    trace!("simd32_count");
                    exact_count(bits_of(arr), lo, (hi - lo) as usize + 1, codec, codec);
                },
            }
        }
    };
}
