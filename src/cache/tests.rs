//! The sizes read from the system and the aliasing test.

use super::*;

/// The line, page and L2 sizes in their bounds; the line read on the
/// systems that report it (Windows, Linux, macOS).
#[test]
fn sizes_read() {
    let s = sizes();
    assert!(s.line.is_power_of_two() && (LINE_RANGE.0..=LINE_RANGE.1).contains(&s.line));
    assert!(s.page.is_power_of_two() && s.page >= PAGE_RANGE.0);
    assert_eq!(line_bytes(), s.line);
    if cfg!(any(windows, target_os = "linux", target_os = "macos")) {
        let line = os::line();
        assert!(line.is_some_and(|l| l.is_power_of_two() && l >= 32), "line read: {:?}", line);
        assert_eq!(Some(s.line), line, "line kept");
    }
}

/// The L1 read where the system reports it: within its range, a power of two times a
/// small factor at most the L2 (the L2 used is never under it), the same at each call.
#[cfg(feature = "voracious_multithread")]
#[test]
fn l1_read() {
    let l1 = l1_bytes();
    assert_eq!(l1, l1_bytes());
    if let Some(l1) = l1 {
        assert!((8 << 10..=1 << 20).contains(&l1) && l1 <= sizes().l2, "L1 of {} bytes", l1);
    }
    if cfg!(any(windows, target_os = "linux", target_os = "macos")) && !cfg!(miri) {
        assert!(l1.is_some(), "no L1 reported");
    }
}

/// The cores read on the systems that report them: one at least, no more than
/// the logical CPUs, one or several per core; never more threads than usable.
#[test]
fn cores_read() {
    let usable = std::thread::available_parallelism().map_or(1, |t| t.get());
    assert!((1..=usable).contains(&core_threads()));
    if cfg!(any(windows, target_os = "linux", target_os = "macos")) && !cfg!(miri) {
        let cores = os::cores();
        assert!(cores.is_some_and(|c| c > 0), "cores read: {:?}", cores);
        assert_eq!(core_threads(), usable.min(cores.unwrap()));
    }
}

/// The threads on the fast cores: one at least, no more than on every core; as many off macOS.
#[cfg(feature = "voracious_multithread")]
#[test]
fn fast_cores_read() {
    assert!((1..=core_threads()).contains(&fast_core_threads()));
    if !cfg!(target_os = "macos") {
        assert_eq!(fast_core_threads(), core_threads());
    }
}

/// The cores that share an L2: one at least, no more than the cores, on the systems that
/// report them; one while the cache size is forced.
#[test]
fn l2_cores_read() {
    assert!((1..=64).contains(&l2_cores()));
    if cfg!(any(windows, target_os = "linux")) && !cfg!(miri) {
        let shared = os::sharing(2);
        assert!(shared.is_some_and(|s| s >= 1 && Some(s) <= os::cores()), "{:?}", shared);
    }
    let _forced = crate::testing::ForcedCache::new(1 << 16);
    assert_eq!(l2_cores(), 1);
}

/// The L3 caches: one per core at most, none where the largest cache is an L2.
#[test]
fn l3_count_read() {
    let has_l3 = largest_bytes() > l2_bytes();
    assert_eq!(l3_count() > 0, has_l3);
    assert!(l3_count() <= core_threads());
    let _l2_only = crate::testing::ForcedCache::new(1 << 20);
    assert_eq!(l3_count(), 0);
    // 16 cores by 4 (Ryzen 9 3950X), one L3 for all, 12 by 8, more than there are, not told.
    let of = |cores, sharing| caches_of(cores, Some(sharing));
    assert_eq!([of(16, 4), of(16, 16), of(12, 8), of(4, 8), caches_of(16, None)], [4, 1, 1, 1, 1]);
}

/// A core's share of the largest cache: no more than that cache, no less than its share of the
/// L2; the whole cache while its size is forced.
#[test]
fn core_share_read() {
    assert!((l2_bytes() / l2_cores()..=largest_bytes()).contains(&core_share()));
    let _forced = crate::testing::ForcedCache::new(1 << 16);
    assert_eq!(core_share(), 1 << 16);
}

/// Linux: the CPUs of a list.
#[cfg(all(target_os = "linux", not(miri)))]
#[test]
fn cpu_lists_counted() {
    use super::os::list;
    let some = |cpus: &[usize]| Some(cpus.to_vec());
    assert_eq!((list("0-3"), list("5")), (some(&[0, 1, 2, 3]), some(&[5])));
    assert_eq!(list("0-3,8,10-11\n"), some(&[0, 1, 2, 3, 8, 10, 11]));
    assert_eq!((list(""), list("3-1"), list("a-b")), (None, None, None));
}

/// Linux: a core per different list of siblings, the CPUs' folders only.
#[cfg(all(target_os = "linux", not(miri)))]
#[test]
fn cores_counted() {
    use super::os::{distinct, is_cpu};
    let lists = |l: &[&str]| distinct(l.iter().map(|s| s.to_string()));
    assert_eq!((lists(&[]), lists(&["0-1", "0-1", "2-3", "2-3"]), lists(&["0", "1"])), (0, 2, 2));
    assert!(is_cpu("cpu0") && is_cpu("cpu31"));
    assert!(!is_cpu("cpu") && !is_cpu("cpufreq") && !is_cpu("cpu1x") && !is_cpu("kernel"));
}

/// `crowded`: streams one page apart all on one line position crowd it;
/// the same streams spread over the line positions do not; streams under
/// `STREAM_MIN` bytes are not counted.
#[test]
fn crowded_streams() {
    let (page, line) = (page_bytes(), line_bytes());
    let same = (0..64).map(|i| (i * page, 1 << 20));
    assert!(crowded(same), "64 streams on one line position");
    let lines = page / line;
    let spread = (0..64).map(|i| (i * page + (i % lines) * line, 1 << 20));
    assert!(!crowded(spread), "64 streams over the line positions");
    let small = (0..64).map(|i| (i * page, 512));
    assert!(!crowded(small), "small streams not counted");
}

/// Linux cache sizes as sysfs writes them; an absurd one reads as unknown
/// (the multiplication is checked) instead of overflowing.
#[cfg(all(target_os = "linux", not(miri)))]
#[test]
fn parse_size_checks_its_product() {
    use super::os::parse_size;
    assert_eq!(
        parse_size(
            "48K
"
        ),
        Some(48 << 10)
    );
    assert_eq!(parse_size("2M"), Some(2 << 20));
    assert_eq!(parse_size("1G"), Some(1 << 30));
    assert_eq!(parse_size("512"), Some(512));
    assert_eq!(parse_size(&format!("{}G", usize::MAX)), None);
    assert_eq!(parse_size("K"), None);
}

/// A GROUP_AFFINITY read at the pointer width of the target: the mask then
/// the group (8 + 2 bytes on 64-bit Windows, 4 + 2 on 32-bit).
#[cfg(all(windows, not(miri)))]
#[test]
fn group_mask_by_pointer_width() {
    use super::os::group_mask_at;
    let mut b = vec![0u8; 16];
    b[..8].copy_from_slice(&0x0000_0003_0000_00F0u64.to_le_bytes());
    if cfg!(target_pointer_width = "64") {
        b[8..10].copy_from_slice(&7u16.to_le_bytes());
        assert_eq!(group_mask_at(&b, 0), Some((0x0000_0003_0000_00F0, 7)));
    } else {
        b[4..6].copy_from_slice(&7u16.to_le_bytes());
        assert_eq!(group_mask_at(&b, 0), Some((0xF0, 7)));
    }
    assert_eq!(group_mask_at(&b[..5], 0), None);
}
