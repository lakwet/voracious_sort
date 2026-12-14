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

/// Whether the CPU is an AMD one.
#[allow(dead_code)]
pub(crate) fn amd() -> bool { vendor() == b"AuthenticAMD" }
