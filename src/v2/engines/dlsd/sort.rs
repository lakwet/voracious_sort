//! The DLSD of the other key widths (u64 / i64, 128-bit keys, floats): the
//! steps of `dlsd_stack_parts!` (`sort_stack.rs`) with the scratch on the
//! heap (the caller's buffer) and two histogram lanes; 128-bit keys within a
//! 64-bit range narrowed first.

macro_rules! dlsd_sort {
    ($uint:ty, $alias_min:path $(; twin $twin:ident)? $(; tf $tf:literal)?) => {
        dlsd_stack_parts!($uint, $alias_min, false $(; tf $tf)?);

        /// Sorts raw bits (the twins: called through `dlsd_with` only).
        #[allow(dead_code)]
        $(#[target_feature(enable = $tf)])?
        pub(crate) fn dlsd(bits: &mut [$uint]) {
            let mut scratch = Vec::new();
            dlsd_with(bits, &mut scratch);
        }

        /// `dlsd` with a reusable scratch buffer.
        $(#[target_feature(enable = $tf)])?
        pub(crate) fn dlsd_with(bits: &mut [$uint], scratch: &mut Vec<MaybeUninit<$uint>>) {
            $(
                #[cfg(all(target_arch = "x86_64", not(target_feature = "bmi2")))]
                if super::bmi2() {
                    // SAFETY: the CPU has BMI2 (detected at run time).
                    return unsafe { super::$twin::dlsd_with(bits, scratch) };
                }
            )?
            if bits.len() > u32::MAX as usize {
                w::lsd(bits);
                return;
            }
            dlsd_rec::<true>(bits, &mut Scratch { stack: &mut [], heap: scratch }, None, None);
        }

        /// `dlsd_with`, unless `reject` refuses the sorted spread sample of the
        /// encoded keys that sizes the prefix (the caller's own decision read
        /// on the same sample). Returns whether the keys were sorted.
        #[allow(dead_code)]
        $(#[target_feature(enable = $tf)])?
        pub(crate) fn dlsd_unless<F: FnOnce(&[$uint]) -> bool>(
            bits: &mut [$uint],
            scratch: &mut Vec<MaybeUninit<$uint>>,
            reject: F,
        ) -> bool {
            $(
                #[cfg(all(target_arch = "x86_64", not(target_feature = "bmi2")))]
                if super::bmi2() {
                    // SAFETY: the CPU has BMI2 (detected at run time).
                    return unsafe { super::$twin::dlsd_unless(bits, scratch, reject) };
                }
            )?
            let n = bits.len();
            if n > u32::MAX as usize || n <= SMALL {
                dlsd_with(bits, scratch);
                return true;
            }
            let mut stack = [0 as $uint; STACK_SAMPLE];
            let mut heap: Vec<$uint> = Vec::new();
            let sample = sample_slots(&mut stack, &mut heap, sample_size(n));
            for (i, slot) in sample.iter_mut().enumerate() {
                *slot = w::encode_key(bits[spread_position(i, n)]);
            }
            sort_sample(sample);
            if reject(sample) {
                return false;
            }
            dlsd_rec::<true>(
                bits,
                &mut Scratch { stack: &mut [], heap: scratch },
                Some(sample),
                None,
            );
            true
        }

        /// Sorts already encoded keys and writes them back decoded.
        $(#[target_feature(enable = $tf)])?
        pub(crate) fn dlsd_encoded(keys: &mut [$uint], scratch: &mut Vec<MaybeUninit<$uint>>) {
            $(
                #[cfg(all(target_arch = "x86_64", not(target_feature = "bmi2")))]
                if super::bmi2() {
                    // SAFETY: the CPU has BMI2 (detected at run time).
                    return unsafe { super::$twin::dlsd_encoded(keys, scratch) };
                }
            )?
            if keys.len() > u32::MAX as usize {
                w::lsd_encoded(keys, scratch);
                return;
            }
            dlsd_rec::<false>(keys, &mut Scratch { stack: &mut [], heap: scratch }, None, None);
        }

        /// `RAW`: `keys` hold raw bits, else encoded keys; output: raw bits.
        /// `pre`: the sorted spread sample of the encoded keys, when taken.
        $(#[target_feature(enable = $tf)])?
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
            let (min, max) = known.unwrap_or_else(|| min_max::<RAW>(keys));
            let range = max - min;
            if range == 0 {
                if !RAW {
                    decode_all(keys);
                }
                return;
            }
            // 128-bit keys within a 64-bit range: sorted as 64- or 32-bit keys.
            if <$uint as WideNarrow>::narrow(keys, min, range, RAW, w::encode_key, w::decode_key) {
                return;
            }
            let top = <$uint>::BITS - range.leading_zeros();
            let layout = Layout::new(prefix_bits::<RAW>(keys, min, top, pre), top, n);
            // Dev only (feature `ab`, env `DLSD_DEBUG=1`): the layout of each call.
            #[cfg(feature = "ab")]
            {
                static D: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
                if *D.get_or_init(|| std::env::var("DLSD_DEBUG").is_ok()) {
                    eprintln!(
                        "dlsd n {} top {} width {} digits {} base {} exact {}",
                        n, top, layout.width, layout.digits, layout.base, layout.exact
                    );
                }
            }
            sort_prefix::<RAW>(keys, scratch, min, &layout);
        }
    };
}
