//! Run-time detection of the x86 instruction sets, in one place.
//!
//! `x86_detected!("avx2")` is `is_x86_feature_detected!` unless the crate
//! is built with `--cfg voracious_scalar` (`RUSTFLAGS`), where it reads
//! false: every x86 SIMD path then falls back to its scalar path. The CI
//! tests that build, since no runner lacks AVX2: the scalar paths of x86 are
//! those of every target without SIMD networks (the short arrays' radix
//! sort of 2.1.9 and 2.1.10 wrote out of its tables there, unseen).

/// Whether the x86 feature `$f` may be used (false with `voracious_scalar`).
#[cfg(any(target_arch = "x86", target_arch = "x86_64"))]
macro_rules! x86_detected {
    ($f:tt) => {
        !cfg!(voracious_scalar) && std::arch::is_x86_feature_detected!($f)
    };
}
