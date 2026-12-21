//! Unit tests of `v2/engines/bytes.rs` (a child module: sees its private items).

use super::*;
use crate::v2::testing::*;

#[test]
fn counting_and_order() {
    for_each_case::<u8>(|shape, raw| {
        if raw.is_empty() {
            return;
        }
        let mut expected = raw.to_vec();
        expected.sort_unstable();
        let mut got = raw.to_vec();
        count::<0>(&mut got);
        assert!(got == expected, "u8 {} n={}", shape, raw.len());
        // i8 through its bits.
        let signed: Vec<i8> = raw.iter().map(|&x| x as i8).collect();
        let mut bits: Vec<u8> = signed.iter().map(|&x| x as u8).collect();
        count::<0x80>(&mut bits);
        let got: Vec<i8> = bits.iter().map(|&x| x as i8).collect();
        let mut expected = signed.clone();
        expected.sort_unstable();
        assert!(got == expected, "i8 {} n={}", shape, raw.len());
        // The order check: true exactly on sorted, reversed, constant.
        let mut a = raw.to_vec();
        let sorted = a.windows(2).all(|p| p[0] <= p[1]);
        let reversed = a.windows(2).all(|p| p[0] >= p[1]);
        assert_eq!(sorted_or_prefix(&mut a).is_ok(), sorted || reversed, "{}", shape);
        if sorted || reversed {
            assert!(a.windows(2).all(|p| p[0] <= p[1]), "{}", shape);
        } else {
            assert_eq!(a, raw.to_vec(), "{}", shape);
        }
    });
}

/// The size limits of the byte sort: the equal test's first block and its
/// large blocks, the order scan by blocks (`ORDER_MIN`), the fill's tiers
/// (`FIXED_MIN`) and the counters' width (u16 up to 65535 keys); at each,
/// sorted, reversed, equal, one key out of place at the very end, few values
/// and every value.
#[test]
fn size_limits() {
    let limits = [
        EQ_HEAD - 1,
        EQ_HEAD,
        EQ_HEAD + 1,
        EQ_HEAD + EQ_BLOCK - 1,
        EQ_HEAD + EQ_BLOCK,
        EQ_HEAD + EQ_BLOCK + 1,
        ORDER_MIN - 1,
        ORDER_MIN,
        ORDER_MIN + 1,
        ORDER_MIN + ORDER_BLOCK + 1,
        FIXED_MIN - 1,
        FIXED_MIN,
        FIXED_MIN + 1,
        u16::MAX as usize,
        u16::MAX as usize + 1,
    ];
    for &n in &limits {
        let mut x = n as u64 | 1;
        let mut rnd = move || {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            x
        };
        let asc: Vec<u8> = (0..n).map(|i| (i * 256 / n) as u8).collect();
        let mut last_out = asc.clone();
        *last_out.last_mut().unwrap() = 0;
        let mut equal_but_last = vec![7u8; n];
        *equal_but_last.last_mut().unwrap() = 8;
        let cases: Vec<(&str, Vec<u8>)> = vec![
            ("asc", asc.clone()),
            ("desc", asc.iter().rev().copied().collect()),
            ("equal", vec![9; n]),
            ("equal but last", equal_but_last),
            ("asc, last out", last_out),
            ("few", (0..n).map(|_| [3u8, 200, 77][(rnd() % 3) as usize]).collect()),
            ("all", (0..n).map(|_| rnd() as u8).collect()),
            // The edges of the sign (i8 127, -128, -1, 0: the blocks read
            // first and last once the sign is applied by the read order).
            (
                "sign edges",
                (0..n).map(|_| [0x7Fu8, 0x80, 0xFF, 0x00][(rnd() % 4) as usize]).collect(),
            ),
        ];
        for (shape, raw) in cases {
            let sorted = raw.windows(2).all(|p| p[0] <= p[1]);
            let reversed = raw.windows(2).all(|p| p[0] >= p[1]);
            let mut a = raw.clone();
            assert_eq!(sorted_or_prefix(&mut a).is_ok(), sorted || reversed, "{} n={}", shape, n);
            if !(sorted || reversed) {
                assert!(a == raw, "untouched {} n={}", shape, n);
            }
            let mut want = raw.clone();
            want.sort_unstable();
            let mut got = raw.clone();
            count::<0>(&mut got);
            assert!(got == want, "count u8 {} n={}", shape, n);
            let mut want: Vec<i8> = raw.iter().map(|&x| x as i8).collect();
            want.sort_unstable();
            let mut got = raw.clone();
            count::<0x80>(&mut got);
            let got: Vec<i8> = got.iter().map(|&x| x as i8).collect();
            assert!(got == want, "count i8 {} n={}", shape, n);
        }
    }
}

/// The few-values count against the tables, exact counts: around its floor
/// (the sample's `SAMPLE` cache lines), the counters' flush (255 blocks of 16
/// keys per copy), the resume and a tail shorter than a block; few values
/// (the sample's guess right), five values (more than `FEW_VALUES`: the
/// tables), the first lines on few values and the rest on all (the resume),
/// rare keys outside the values (one per two blocks: no resume) and a key
/// outside them in the last block only; every number of copies, u8 and i8.
#[test]
fn few_values_count() {
    let floor = crate::v2::detectors::special::SAMPLE * crate::v2::cache::line_bytes();
    let flush = 255 * 16;
    let mut sizes = vec![floor - 1, floor, floor + 1, floor + 15, floor + 17];
    for copies in [1, 2, 4] {
        let at = floor.max(flush * copies);
        sizes.extend([at - 1, at, at + 1, at + 16 * copies + 3, 3 * at + 5]);
    }
    sizes.push(u16::MAX as usize);
    sizes.push(u16::MAX as usize + 1);
    for &n in &sizes {
        let mut x = n as u64 | 1;
        let mut rnd = move || {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            x
        };
        let mut prefix: Vec<u8> = (0..n).map(|_| rnd() as u8).collect();
        for k in prefix.iter_mut().take(floor) {
            *k = [5u8, 6, 250][(*k % 3) as usize];
        }
        let mut last_out = vec![0x80u8; n];
        last_out[n - 1] = 1;
        let cases: Vec<(&str, Vec<u8>)> = vec![
            ("binary", (0..n).map(|_| (rnd() & 1) as u8 * 0x81).collect()),
            ("four", (0..n).map(|_| [0u8, 127, 128, 255][(rnd() % 4) as usize]).collect()),
            ("five", (0..n).map(|_| [1u8, 2, 3, 4, 5][(rnd() % 5) as usize]).collect()),
            ("prefix few", prefix),
            ("rare out", (0..n).map(|i| if i % 32 == 7 { rnd() as u8 } else { 9 }).collect()),
            ("last out", last_out),
        ];
        for (shape, keys) in cases {
            macro_rules! check {
                ($flip:expr, $sets:expr) => {
                    let want = histogram::<$flip, u32, TABLES, false>(&keys);
                    let got = histogram_few::<$flip, u32, $sets>(&keys);
                    assert!(got == want, "{} n={} flip={} copies={}", shape, n, $flip, $sets);
                };
            }
            check!(0, 1);
            check!(0x80, 1);
            check!(0, 2);
            check!(0, 4);
            if n <= u16::MAX as usize {
                let want = histogram::<0, u16, TABLES, false>(&keys);
                assert!(histogram_few::<0, u16, 1>(&keys) == want, "{} n={} u16", shape, n);
            }
        }
    }
}

/// The order scan by blocks: one inversion just after the head, at the
/// first block's boundary, inside a middle block and at the last pair, in
/// both directions; `ordered_prefix` must stop at the exact position.
#[test]
fn order_scan_positions() {
    let n = ORDER_MIN + 3 * ORDER_BLOCK + 7;
    let first_block_end = ORDER_HEAD - 1 + ORDER_BLOCK;
    for &at in &[ORDER_HEAD, ORDER_HEAD + 1, first_block_end, first_block_end + 1, n / 2, n - 1] {
        let asc: Vec<u16> = (0..n as u16).collect();
        let mut a = asc.clone();
        a.swap(at - 1, at);
        assert_eq!(ordered_prefix::<u16, false>(&a), at, "asc, inversion at {}", at);
        let mut d: Vec<u16> = asc.iter().rev().copied().collect();
        d.swap(at - 1, at);
        assert_eq!(ordered_prefix::<u16, true>(&d), at, "desc, inversion at {}", at);
        let mut s = a.clone();
        assert!(sorted_or_prefix(&mut s) == Err(at) && s == a, "untouched, inversion at {}", at);
    }
}

/// The fixed fill at every run length around its tiers (16 / 17 copies,
/// `FILL_BLOCK`, `FILL_BLOCKS_MAX`), at the start, in the middle and at the
/// end of the keys: the run written, nothing before it touched, nothing
/// written past the keys.
#[test]
fn fill_lengths() {
    let lens = [0, 1, 15, 16, 17, 63, FILL_BLOCK, FILL_BLOCK + 1, FILL_BLOCKS_MAX - 1];
    let lens = lens.iter().chain(&[FILL_BLOCKS_MAX, FILL_BLOCKS_MAX + 1, 3 * FILL_BLOCKS_MAX]);
    for &c in lens {
        for n in [c, c + 5, c + FILL_BLOCKS_MAX + 9] {
            for start in [0, (n - c) / 2, n - c] {
                for tiered in [false, true] {
                    let mut keys = vec![0xAAu8; n];
                    if tiered {
                        fill_tiered(&mut keys, start, c, 7);
                    } else {
                        fill_fixed(&mut keys, start, c, 7);
                    }
                    let what = format!("c={} n={} start={} tiered={}", c, n, start, tiered);
                    assert!(keys[..start].iter().all(|&k| k == 0xAA), "before: {}", what);
                    assert!(keys[start..start + c].iter().all(|&k| k == 7), "run: {}", what);
                    assert_eq!(keys.len(), n, "{}", what);
                }
            }
        }
    }
}

/// The counters' width: u32 from the first key on AMD x86-64 cores only
/// (the vendor read once, the same at every call).
#[test]
fn counters_width_by_vendor() {
    let first = wide_counters();
    assert_eq!(first, wide_counters());
    #[cfg(target_arch = "x86_64")]
    {
        use crate::v2::engines::vendor::{amd, intel};
        assert_eq!(first, amd());
        assert!(!(amd() && intel()));
    }
    #[cfg(not(target_arch = "x86_64"))]
    assert!(!first);
}

/// The library's count: byte loads on x86-64 with a small L2 only, word
/// reads otherwise (a large L2, or another architecture).
#[test]
fn count_mode_by_l2() {
    {
        let _small = ForcedCache::new(256 << 10);
        let want = if cfg!(target_arch = "x86_64") { COUNT_BYTE_LOADS } else { COUNT_LIBRARY };
        assert_eq!(library_count(), want);
    }
    let _large = ForcedCache::new(2 << 20);
    assert_eq!(library_count(), COUNT_LIBRARY);
}

/// The byte-load count sorts u8 and i8 at the counters' limits and on every
/// shape, with a small L2 forced (the path the small-L2 x86 cores take).
#[test]
fn byte_loads_sort() {
    let _small = ForcedCache::new(256 << 10);
    for_each_case::<u8>(|shape, raw| {
        let mut want = raw.to_vec();
        want.sort_unstable();
        let mut got = raw.to_vec();
        count_fill_with::<0, u32, COUNT_BYTE_LOADS>(&mut got);
        assert!(got == want, "u8 {} n={}", shape, raw.len());
        let mut want: Vec<i8> = raw.iter().map(|&x| x as i8).collect();
        want.sort_unstable();
        let mut bits = raw.to_vec();
        count_fill_with::<0x80, u32, COUNT_BYTE_LOADS>(&mut bits);
        let got: Vec<i8> = bits.iter().map(|&x| x as i8).collect();
        assert!(got == want, "i8 {} n={}", shape, raw.len());
    });
    let mut r = Rng(7);
    for &n in [257usize, 4095, 4096, 65535, 65536, 100_000].iter() {
        let raw: Vec<u8> = (0..n).map(|_| r.next() as u8).collect();
        let mut want = raw.clone();
        want.sort_unstable();
        let mut got = raw.clone();
        count::<0>(&mut got);
        assert!(got == want, "count u8 n={}", n);
    }
}

/// `sorted_or_prefix`: the exact ascending prefix of unsorted keys, first
/// key below or above the last (Front: the smallest key last; Middle: the
/// median last; reversed with one key out), small and block-scanned
/// lengths, against a pair-by-pair scan; nothing written then.
#[test]
fn sorted_or_prefix_gives_the_prefix() {
    let mut r = Rng(73);
    let naive = |a: &[i8]| (1..a.len()).find(|&i| a[i - 1] > a[i]).unwrap_or(a.len());
    for n in [3usize, 64, 65, ORDER_MIN - 1, ORDER_MIN, ORDER_MIN + 1, 3 * ORDER_MIN + 5] {
        let mut asc: Vec<i8> = (0..n).map(|_| r.next() as i8).collect();
        asc.sort_unstable();
        asc[0] = -128;
        asc[n - 1] = 127;
        let mut front = asc.clone();
        front[n - 1] = -128;
        let mut middle = asc.clone();
        middle[n - 1] = asc[n / 2];
        let mut desc: Vec<i8> = asc.iter().rev().copied().collect();
        desc[n / 2] = 127;
        let mut random: Vec<i8> = (0..n).map(|_| r.next() as i8).collect();
        random[0] = 100;
        random[n - 1] = -100;
        for (name, a) in [("front", front), ("middle", middle), ("desc", desc), ("random", random)]
        {
            let mut b = a.clone();
            let got = sorted_or_prefix(&mut b);
            let p = naive(&a);
            if a.windows(2).all(|w| w[0] >= w[1]) {
                assert_eq!(got, Ok(()), "{} n={}: reversed", name, n);
            } else if p < n {
                assert_eq!(got, Err(p), "{} n={}", name, n);
                assert_eq!(b, a, "{} n={}", name, n);
            }
        }
    }
}
