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
