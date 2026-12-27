//! Run-time detection of the x86 instruction sets, in one place.
//!
//! `x86_detected!("avx2")` is `is_x86_feature_detected!` unless the crate
//! is built with `--cfg voracious_scalar` (`RUSTFLAGS`), where it reads
//! false: the paths gated at run time fall back to the x86-64 baseline
//! (SSE2), as on a CPU without AVX2 (the baseline's own SSE2 code stays, and
//! paths gated by `target_feature` at compile time follow the build flags).
//! The CI tests that build, since no runner lacks AVX2: these are the paths
//! of every target without SIMD networks (the short arrays' radix sort of
//! 2.1.9 and 2.1.10 wrote out of its tables there, unseen).

/// Whether the x86 feature `$f` may be used (false with `voracious_scalar`).
/// (32-bit x86 has no caller: its SIMD paths are x86-64 only.)
#[cfg(any(target_arch = "x86", target_arch = "x86_64"))]
#[cfg_attr(target_arch = "x86", allow(unused_macros))]
macro_rules! x86_detected {
    ($f:tt) => {
        !cfg!(voracious_scalar) && std::arch::is_x86_feature_detected!($f)
    };
}
