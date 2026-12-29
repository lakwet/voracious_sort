//! The engines of the u64 / i64 chain (`chain64!` in `devour/chain64`), moved here from the chain's
//! parts: the macro `chain64_engines!`, invoked once in the chain's module, so that its items see
//! the module's header (`Key`, `enc64`, `code`, the engines' aliases) and the other parts, as when
//! they were included there.

macro_rules! chain64_engines {
    () => {
        // The DLSD on the stack or the heap.
        /// Up to `LIGHT_MAX` keys on ARM: the stack DLSD (a buffer on the
        /// stack up to 4096 keys, 4 histogram lanes from 4096; cold
        /// against the heap one, Surface 4096 keys 30 cells of 62 faster,
        /// 2000 8, none slower; x86 level: Ryzen, Haswell 500 15 cells
        /// faster but 2000 21 slower). Else the heap DLSD.
        #[inline(always)]
        #[cfg_attr(not(target_arch = "aarch64"), allow(dead_code))]
        fn stack_dlsd(n: usize) -> bool { cfg!(target_arch = "aarch64") && n <= LIGHT_MAX }

        /// The DLSD below `DENSE_MIN` keys (see `stack_dlsd`).
        #[inline(always)]
        fn dlsd_small(bits: &mut [u64], buffer: &mut Vec<MaybeUninit<u64>>) {
            #[cfg(target_arch = "aarch64")]
            if stack_dlsd(bits.len()) {
                s_eng::dlsd(bits);
                return;
            }
            dd::dlsd_with(bits, buffer);
        }

        /// The DLSD unless its sorted sample is rejected (see
        /// `stack_dlsd`).
        #[inline(always)]
        fn dlsd_unless(
            bits: &mut [u64],
            buffer: &mut Vec<MaybeUninit<u64>>,
            reject: impl FnOnce(&[u64]) -> bool,
        ) -> bool {
            #[cfg(target_arch = "aarch64")]
            if stack_dlsd(bits.len()) {
                return s_eng::dlsd_unless(bits, reject);
            }
            dd::dlsd_unless(bits, buffer, reject)
        }
    };
}
