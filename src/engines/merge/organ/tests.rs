use super::*;
use crate::testing::Rng;

/// Every peak of small arrays, few values and many, sorted; a key out of order leaves the keys as
/// they were.
#[test]
fn organ_sorts() {
    let mut r = Rng(88);
    for n in (1..70).chain([500, 1023, ORGAN_MOST]) {
        for peak in (1..=n).step_by(if n < 70 { 1 } else { 41 }) {
            for values in [1, 3, 1 << 40] {
                let mut keys: Vec<u64> = (0..n).map(|_| r.next() % values).collect();
                keys[..peak].sort_unstable();
                keys[peak..].sort_unstable_by(|a, b| b.cmp(a));
                // The peak as `organ` is told it: the longest rise.
                let rise = 1 + keys.windows(2).take_while(|p| p[0] <= p[1]).count();
                let falls = keys[rise - 1..].windows(2).all(|p| p[0] >= p[1]);
                let (mut got, mut want) = (keys.clone(), keys.clone());
                want.sort_unstable();
                assert_eq!(organ(&mut got, rise), falls, "{} keys, {}", n, rise);
                assert!(got == if falls { want } else { keys }, "{} keys, peak {}", n, rise);
            }
        }
    }
    let mut keys: Vec<u32> = (0..100).chain((0..100).rev()).collect();
    keys[150] = 200;
    let before = keys.clone();
    assert!(!organ(&mut keys, 100) && keys == before);
    let mut long = vec![1u8; ORGAN_MOST + 1];
    assert!(!organ(&mut long, 1), "too many keys");
}

/// A quarter of the keys at least on each side of the peak: else nothing is done.
#[test]
fn organ_quarters() {
    for (peak, done) in [(1, false), (24, false), (25, true), (75, true), (76, false), (100, false)]
    {
        let keys: Vec<u32> = (100..100 + peak).chain((0..100 - peak).rev()).collect();
        let (mut got, mut want) = (keys.clone(), keys.clone());
        want.sort_unstable();
        assert_eq!(quarters(&mut got, peak as usize), done, "peak {}", peak);
        assert!(got == if done { want } else { keys }, "peak {}", peak);
    }
}

/// A few sizes for Miri.
#[test]
fn miri_organ() {
    for (n, peak) in [(1, 1), (5, 3), (64, 32), (101, 75), (130, 130)] {
        let mut keys: Vec<u64> = (0..peak).chain((0..n - peak).rev()).map(|k| k * 3).collect();
        let mut want = keys.clone();
        want.sort_unstable();
        assert!(organ(&mut keys, peak as usize) && keys == want, "{} keys, {}", n, peak);
    }
}
