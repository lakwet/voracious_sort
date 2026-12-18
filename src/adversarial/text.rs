//! Against the detectors of `char` (`detectors/char.rs`: the short
//! bounds, the block of 256 code points counted with its outliers set
//! aside, the widened count): code points only (below 0x110000, no
//! surrogates), the far keys of the other generators being folded there.

use super::{spread_position, Rng};

/// A valid code point at or above `c` (the surrogates skipped).
fn code_point(c: u32) -> u32 {
    let c = c % 0x11_0000;
    if (0xD800..0xE000).contains(&c) {
        0xE000
    } else {
        c
    }
}

/// A block of 256 code points and 1 to 3 code points 0x8000 or more away
/// from it, at the start, the end, the middle or a position no sample
/// reads. Attacks the short bounds of `char` and the counting on the stack
/// they feed (`count_stack4`, which counts only the block).
pub fn char_far(n: usize, seed: u64) -> Vec<(&'static str, Vec<u32>)> {
    if n == 0 {
        return Vec::new();
    }
    let mut r = Rng(seed | 1);
    let mut out = Vec::new();
    for base in [0x20u32, 0x400, 0x4E00] {
        let block: Vec<u32> = (0..n).map(|_| code_point(base + (r.next() % 256) as u32)).collect();
        for count in 1..=3usize {
            let mut a = block.clone();
            for j in 0..count {
                let at = match j {
                    0 => n - 1,
                    1 => r.next() as usize % n,
                    _ => n / 2,
                };
                a[at] = code_point(base + 0x8000 + (r.next() % 0x1_0000) as u32);
            }
            out.push(("char far", a));
        }
    }
    out
}

/// A text block (256 code points) and 9, `n / 16` and `n / 16 + 1`
/// outliers (emoji) away from the spread positions. Attacks the count of
/// the block with its outliers set aside (`byte_count`): past 8 outliers
/// it widens (`widen_count`), past `n / 16` it gives up.
pub fn char_block_outliers(n: usize, seed: u64) -> Vec<(&'static str, Vec<u32>)> {
    if n < 1024 {
        return Vec::new();
    }
    let mut r = Rng(seed | 1);
    let sampled: std::collections::BTreeSet<usize> =
        (0..64).map(|i| spread_position(i, n)).collect();
    let mut out = Vec::new();
    for count in [9usize, n / 16, n / 16 + 1] {
        let mut a: Vec<u32> = (0..n).map(|_| 0x400 + (r.next() % 256) as u32).collect();
        let mut placed = 0;
        let mut i = 1;
        while placed < count {
            let at = ((i as u64 * 7919) % n as u64) as usize;
            if !sampled.contains(&at) && a[at] < 0x1_0000 {
                a[at] = 0x1_F600 + (r.next() % 80) as u32;
                placed += 1;
            }
            i += 1;
        }
        out.push(("char block outliers", a));
    }
    out
}
