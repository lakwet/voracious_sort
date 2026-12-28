//! The CPU's vendor (cpuid leaf 0), read once: choices that differ between
//! Intel and AMD cores of the same instruction set (the BMI2 twins of the
//! DLSD and the LSD on Intel; the byte count's counters on AMD).

/// The 12-byte vendor string (`GenuineIntel`, `AuthenticAMD`...), read once.
fn vendor() -> &'static [u8; 12] {
    static VENDOR: std::sync::OnceLock<[u8; 12]> = std::sync::OnceLock::new();
    VENDOR.get_or_init(|| {
        // Miri cannot run cpuid (inline assembly): an unknown vendor there,
        // the default paths (the other choices rest on safe code: the width
        // of counters, which of two compiled copies runs).
        if cfg!(miri) {
            return [0; 12];
        }
        // SAFETY: cpuid leaf 0 exists on every x86-64 CPU.
        #[allow(unused_unsafe)]
        let id = unsafe { std::arch::x86_64::__cpuid(0) };
        let mut v = [0u8; 12];
        v[..4].copy_from_slice(&id.ebx.to_le_bytes());
        v[4..8].copy_from_slice(&id.edx.to_le_bytes());
        v[8..].copy_from_slice(&id.ecx.to_le_bytes());
        v
    })
}

/// Whether the CPU is an Intel one.
#[allow(dead_code)]
pub(crate) fn intel() -> bool { vendor() == b"GenuineIntel" }

/// Whether the CPU has cores of two kinds, fast ones and small ones, and says so (the hybrid
/// flag of the Intel ones since Alder Lake): threads that share equal work then wait for the
/// slowest core.
#[cfg_attr(not(feature = "voracious_multithread"), allow(dead_code))]
pub(crate) fn uneven_cores() -> bool {
    static UNEVEN: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *UNEVEN.get_or_init(|| {
        if cfg!(miri) {
            return false;
        }
        // SAFETY: cpuid leaves 0 and, when the first says it exists, 7.
        #[allow(unused_unsafe)]
        let flags = unsafe {
            let most = std::arch::x86_64::__cpuid(0).eax;
            (most >= 7).then(|| std::arch::x86_64::__cpuid_count(7, 0).edx)
        };
        flags.is_some_and(|edx| edx >> 15 & 1 == 1)
    })
}

/// Whether the CPU is an AMD one.
#[allow(dead_code)]
pub(crate) fn amd() -> bool { vendor() == b"AuthenticAMD" }
