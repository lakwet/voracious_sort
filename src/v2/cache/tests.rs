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
