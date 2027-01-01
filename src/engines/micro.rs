//! A few dozen keys sorted by comparison networks in SIMD registers, from one place to another:
//! AVX2 on x86-64, NEON on ARM64, keys of 32 and of 64 bits.
//!
//! The keys fill the registers, 2 to 28 of them, as many as they need. Each column is sorted down
//! the registers, then the columns are merged, two by two, and read one after the other.
//!
//! Neither AVX2 nor NEON has a minimum of 64-bit integers; both have one of floats. The bits that
//! the keys share are set apart, those of 2.0 take their place: what is compared are positive
//! floats, in the order of the keys. Three shared bits are enough, 010: with them, no float is
//! negative, subnormal, infinite or NaN.
//!
//! Whole registers are read and written, past the last key too: the number of keys is no branch
//! that the processor would have to guess.
//!
//! Idea: 64-bit integers compared as floats, networks of any height (F5: Arman & Loguinov, ICDE,
//! 2026).

/// The exchanges of the smaller register of each pair to the first.
macro_rules! exchange {
    ($r:ident: $($a:literal $b:literal,)*) => {
        $( ($r[$a], $r[$b]) = sorted($r[$a], $r[$b]); )*
    };
}

/// The first step of a merge of neighbour runs of `$w` lanes: the registers of each pair, the
/// second read backwards, the smaller keys to the first run.
macro_rules! fold {
    ($w:literal, $r:ident: $($a:literal $b:literal,)*) => {
        $(
            let (low, high) = sorted($r[$a], mirror::<$w>($r[$b]));
            $r[$a] = halves::<$w>(low, high);
            $r[$b] = mirror::<$w>(halves::<$w>(high, low));
        )*
    };
}

/// The next step for runs of two lanes or more: the lanes `$d` apart in each register.
macro_rules! within {
    ($d:literal, $r:ident) => {
        for v in $r.iter_mut() {
            let (low, high) = sorted(*v, exchanged::<$d>(*v));
            *v = halves::<$d>(low, high);
        }
    };
}

/// A function that sorts `n` keys in `$rows` registers: over those of two registers fewer, no more
/// than all of them. `sort`: the exchanges that sort a column; `pairs`: the registers from both
/// ends; `clean`: the exchanges that sort a column that rises then falls, or falls then rises,
/// which a fold leaves.
macro_rules! rows {
    ($feature:tt $name:ident, $rows:literal, sort [$($sort:tt)*], pairs [$($pairs:tt)*],
     clean [$($clean:tt)*]) => {
        #[target_feature(enable = $feature)]
        #[inline(never)]
        unsafe fn $name(from: *const Key, to: *mut Key, n: usize, code: Code) {
            // The last two registers only may hold other keys than these.
            let mut r: [V; $rows] = std::array::from_fn(|i| unsafe {
                // Past the keys when the last register has none: nothing is read there then.
                let p = from.wrapping_add(LANES * i);
                match i + 2 < $rows {
                    true => load(p, code),
                    false => load_part(p, n as isize - (LANES * i) as isize, code),
                }
            });
            exchange!(r: $($sort)*);
            fold!(1, r: $($pairs)*);
            exchange!(r: $($clean)*);
            if LANES > 2 {
                fold!(2, r: $($pairs)*);
                within!(1, r);
                exchange!(r: $($clean)*);
            }
            if LANES > 4 {
                fold!(4, r: $($pairs)*);
                within!(2, r);
                within!(1, r);
                exchange!(r: $($clean)*);
            }
            unsafe { write(&r, to, code) };
        }
    };
}

/// `rows` for each height, up to the last one asked for: the exchanges, each list checked on every
/// input of zeros and ones that it may meet.
macro_rules! heights {
    ($feature:tt 2) => {
        rows!(
            $feature rows2, 2,
            sort [
                0 1,
            ],
            pairs [0 1,],
            clean [
                0 1,
            ]
        );
    };
    ($feature:tt 4) => {
        heights!($feature 2);
        rows!(
            $feature rows4, 4,
            sort [
                0 2, 1 3, 0 1, 2 3, 1 2,
            ],
            pairs [0 3, 1 2,],
            clean [
                0 2, 1 3, 0 1, 2 3,
            ]
        );
    };
    ($feature:tt 6) => {
        heights!($feature 4);
        rows!(
            $feature rows6, 6,
            sort [
                0 4, 1 5, 0 2, 1 3, 2 4, 3 5, 0 1, 2 3, 4 5, 1 4, 1 2, 3 4,
            ],
            pairs [0 5, 1 4, 2 3,],
            clean [
                0 4, 1 5, 0 2, 1 3, 2 4, 3 5, 0 1, 2 3, 4 5,
            ]
        );
    };
    ($feature:tt 8) => {
        heights!($feature 6);
        rows!(
            $feature rows8, 8,
            sort [
                0 4, 1 5, 2 6, 3 7, 0 2, 1 3, 4 6, 5 7, 2 4, 3 5, 0 1, 2 3, 4 5, 6 7, 1 4, 3 6,
                1 2, 3 4, 5 6,
            ],
            pairs [0 7, 1 6, 2 5, 3 4,],
            clean [
                0 4, 1 5, 2 6, 3 7, 0 2, 1 3, 4 6, 5 7, 0 1, 2 3, 4 5, 6 7,
            ]
        );
    };
    ($feature:tt 10) => {
        heights!($feature 8);
        rows!(
            $feature rows10, 10,
            sort [
                0 8, 1 9, 0 4, 1 5, 2 6, 3 7, 4 8, 5 9, 0 2, 1 3, 4 6, 5 7, 2 8, 3 9, 2 4, 3 5,
                6 8, 7 9, 0 1, 2 3, 4 5, 6 7, 8 9, 1 8, 1 4, 3 6, 5 8, 1 2, 3 4, 5 6, 7 8,
            ],
            pairs [0 9, 1 8, 2 7, 3 6, 4 5,],
            clean [
                0 8, 1 9, 0 4, 1 5, 2 6, 3 7, 4 8, 5 9, 0 2, 1 3, 4 6, 5 7, 2 4, 3 5, 6 8, 7 9,
                0 1, 2 3, 4 5, 6 7, 8 9,
            ]
        );
    };
    ($feature:tt 12) => {
        heights!($feature 10);
        rows!(
            $feature rows12, 12,
            sort [
                0 8, 1 9, 2 10, 3 11, 0 4, 1 5, 2 6, 3 7, 4 8, 5 9, 6 10, 7 11, 0 2, 1 3, 4 6,
                5 7, 8 10, 9 11, 2 8, 3 9, 2 4, 3 5, 6 8, 7 9, 0 1, 2 3, 4 5, 6 7, 8 9, 10 11,
                1 8, 3 10, 1 4, 3 6, 5 8, 7 10, 1 2, 3 4, 5 6, 7 8, 9 10,
            ],
            pairs [0 11, 1 10, 2 9, 3 8, 4 7, 5 6,],
            clean [
                0 8, 1 9, 2 10, 3 11, 0 4, 1 5, 2 6, 3 7, 4 8, 5 9, 6 10, 7 11, 0 2, 1 3, 4 6,
                5 7, 8 10, 9 11, 0 1, 2 3, 4 5, 6 7, 8 9, 10 11,
            ]
        );
    };
    ($feature:tt 14) => {
        heights!($feature 12);
        rows!(
            $feature rows14, 14,
            sort [
                0 8, 1 9, 2 10, 3 11, 4 12, 5 13, 0 4, 1 5, 2 6, 3 7, 8 12, 9 13, 4 8, 5 9, 6 10,
                7 11, 0 2, 1 3, 4 6, 5 7, 8 10, 9 11, 2 8, 3 9, 6 12, 7 13, 2 4, 3 5, 6 8, 7 9,
                10 12, 11 13, 0 1, 2 3, 4 5, 6 7, 8 9, 10 11, 12 13, 1 8, 3 10, 5 12, 1 4, 3 6,
                5 8, 7 10, 9 12, 1 2, 3 4, 5 6, 7 8, 9 10, 11 12,
            ],
            pairs [0 13, 1 12, 2 11, 3 10, 4 9, 5 8, 6 7,],
            clean [
                0 8, 1 9, 2 10, 3 11, 4 12, 5 13, 0 4, 1 5, 2 6, 3 7, 8 12, 9 13, 6 10, 7 11,
                0 2, 1 3, 4 6, 5 7, 8 10, 9 11, 2 4, 3 5, 6 8, 7 9, 10 12, 11 13, 0 1, 2 3, 4 5,
                6 7, 8 9, 10 11, 12 13,
            ]
        );
    };
    ($feature:tt 16) => {
        heights!($feature 14);
        rows!(
            $feature rows16, 16,
            sort [
                0 8, 1 9, 2 10, 3 11, 4 12, 5 13, 6 14, 7 15, 0 4, 1 5, 2 6, 3 7, 8 12, 9 13,
                10 14, 11 15, 4 8, 5 9, 6 10, 7 11, 0 2, 1 3, 4 6, 5 7, 8 10, 9 11, 12 14, 13 15,
                2 8, 3 9, 6 12, 7 13, 2 4, 3 5, 6 8, 7 9, 10 12, 11 13, 0 1, 2 3, 4 5, 6 7, 8 9,
                10 11, 12 13, 14 15, 1 8, 3 10, 5 12, 7 14, 1 4, 3 6, 5 8, 7 10, 9 12, 11 14,
                1 2, 3 4, 5 6, 7 8, 9 10, 11 12, 13 14,
            ],
            pairs [0 15, 1 14, 2 13, 3 12, 4 11, 5 10, 6 9, 7 8,],
            clean [
                0 8, 1 9, 2 10, 3 11, 4 12, 5 13, 6 14, 7 15, 0 4, 1 5, 2 6, 3 7, 8 12, 9 13,
                10 14, 11 15, 0 2, 1 3, 4 6, 5 7, 8 10, 9 11, 12 14, 13 15, 0 1, 2 3, 4 5, 6 7,
                8 9, 10 11, 12 13, 14 15,
            ]
        );
    };
    ($feature:tt 18) => {
        heights!($feature 16);
        rows!(
            $feature rows18, 18,
            sort [
                0 16, 1 17, 0 8, 1 9, 2 10, 3 11, 4 12, 5 13, 6 14, 7 15, 8 16, 9 17, 0 4, 1 5,
                2 6, 3 7, 8 12, 9 13, 10 14, 11 15, 4 16, 5 17, 4 8, 5 9, 6 10, 7 11, 12 16,
                13 17, 0 2, 1 3, 4 6, 5 7, 8 10, 9 11, 12 14, 13 15, 2 16, 3 17, 2 8, 3 9, 6 12,
                7 13, 10 16, 11 17, 2 4, 3 5, 6 8, 7 9, 10 12, 11 13, 14 16, 15 17, 0 1, 2 3,
                4 5, 6 7, 8 9, 10 11, 12 13, 14 15, 16 17, 1 16, 1 8, 3 10, 5 12, 7 14, 9 16,
                1 4, 3 6, 5 8, 7 10, 9 12, 11 14, 13 16, 1 2, 3 4, 5 6, 7 8, 9 10, 11 12, 13 14,
                15 16,
            ],
            pairs [0 17, 1 16, 2 15, 3 14, 4 13, 5 12, 6 11, 7 10, 8 9,],
            clean [
                0 16, 1 17, 0 8, 1 9, 2 10, 3 11, 4 12, 5 13, 6 14, 7 15, 8 16, 9 17, 0 4, 1 5,
                2 6, 3 7, 8 12, 9 13, 10 14, 11 15, 4 8, 5 9, 12 16, 13 17, 0 2, 1 3, 4 6, 5 7,
                8 10, 9 11, 12 14, 13 15, 2 4, 3 5, 6 8, 7 9, 10 12, 11 13, 14 16, 15 17, 0 1,
                2 3, 4 5, 6 7, 8 9, 10 11, 12 13, 14 15, 16 17,
            ]
        );
    };
    ($feature:tt 20) => {
        heights!($feature 18);
        rows!(
            $feature rows20, 20,
            sort [
                0 16, 1 17, 2 18, 3 19, 0 8, 1 9, 2 10, 3 11, 4 12, 5 13, 6 14, 7 15, 8 16, 9 17,
                10 18, 11 19, 0 4, 1 5, 2 6, 3 7, 8 12, 9 13, 10 14, 11 15, 4 16, 5 17, 6 18,
                7 19, 4 8, 5 9, 6 10, 7 11, 12 16, 13 17, 14 18, 15 19, 0 2, 1 3, 4 6, 5 7, 8 10,
                9 11, 12 14, 13 15, 16 18, 17 19, 2 16, 3 17, 2 8, 3 9, 6 12, 7 13, 10 16, 11 17,
                2 4, 3 5, 6 8, 7 9, 10 12, 11 13, 14 16, 15 17, 0 1, 2 3, 4 5, 6 7, 8 9, 10 11,
                12 13, 14 15, 16 17, 18 19, 1 16, 3 18, 1 8, 3 10, 5 12, 7 14, 9 16, 11 18, 1 4,
                3 6, 5 8, 7 10, 9 12, 11 14, 13 16, 15 18, 1 2, 3 4, 5 6, 7 8, 9 10, 11 12,
                13 14, 15 16, 17 18,
            ],
            pairs [0 19, 1 18, 2 17, 3 16, 4 15, 5 14, 6 13, 7 12, 8 11, 9 10,],
            clean [
                0 16, 1 17, 2 18, 3 19, 0 8, 1 9, 2 10, 3 11, 4 12, 5 13, 6 14, 7 15, 8 16, 9 17,
                10 18, 11 19, 0 4, 1 5, 2 6, 3 7, 8 12, 9 13, 10 14, 11 15, 4 8, 5 9, 6 10, 7 11,
                12 16, 13 17, 14 18, 15 19, 0 2, 1 3, 4 6, 5 7, 8 10, 9 11, 12 14, 13 15, 16 18,
                17 19, 0 1, 2 3, 4 5, 6 7, 8 9, 10 11, 12 13, 14 15, 16 17, 18 19,
            ]
        );
    };
    ($feature:tt 22) => {
        heights!($feature 20);
        rows!(
            $feature rows22, 22,
            sort [
                0 16, 1 17, 2 18, 3 19, 4 20, 5 21, 0 8, 1 9, 2 10, 3 11, 4 12, 5 13, 6 14, 7 15,
                8 16, 9 17, 10 18, 11 19, 12 20, 13 21, 0 4, 1 5, 2 6, 3 7, 8 12, 9 13, 10 14,
                11 15, 16 20, 17 21, 4 16, 5 17, 6 18, 7 19, 4 8, 5 9, 6 10, 7 11, 12 16, 13 17,
                14 18, 15 19, 0 2, 1 3, 4 6, 5 7, 8 10, 9 11, 12 14, 13 15, 16 18, 17 19, 2 16,
                3 17, 6 20, 7 21, 2 8, 3 9, 6 12, 7 13, 10 16, 11 17, 14 20, 15 21, 2 4, 3 5,
                6 8, 7 9, 10 12, 11 13, 14 16, 15 17, 18 20, 19 21, 0 1, 2 3, 4 5, 6 7, 8 9,
                10 11, 12 13, 14 15, 16 17, 18 19, 20 21, 1 16, 3 18, 5 20, 1 8, 3 10, 5 12,
                7 14, 9 16, 11 18, 13 20, 1 4, 3 6, 5 8, 7 10, 9 12, 11 14, 13 16, 15 18, 17 20,
                1 2, 3 4, 5 6, 7 8, 9 10, 11 12, 13 14, 15 16, 17 18, 19 20,
            ],
            pairs [0 21, 1 20, 2 19, 3 18, 4 17, 5 16, 6 15, 7 14, 8 13, 9 12, 10 11,],
            clean [
                0 16, 1 17, 2 18, 3 19, 4 20, 5 21, 0 8, 1 9, 2 10, 3 11, 4 12, 5 13, 6 14, 7 15,
                8 16, 9 17, 10 18, 11 19, 12 20, 13 21, 0 4, 1 5, 2 6, 3 7, 8 12, 9 13, 10 14,
                11 15, 16 20, 17 21, 6 10, 7 11, 14 18, 15 19, 0 2, 1 3, 4 6, 5 7, 8 10, 9 11,
                12 14, 13 15, 16 18, 17 19, 2 4, 3 5, 6 8, 7 9, 10 12, 11 13, 14 16, 15 17,
                18 20, 19 21, 0 1, 2 3, 4 5, 6 7, 8 9, 10 11, 12 13, 14 15, 16 17, 18 19, 20 21,
            ]
        );
    };
    ($feature:tt 24) => {
        heights!($feature 22);
        rows!(
            $feature rows24, 24,
            sort [
                0 16, 1 17, 2 18, 3 19, 4 20, 5 21, 6 22, 7 23, 0 8, 1 9, 2 10, 3 11, 4 12, 5 13,
                6 14, 7 15, 8 16, 9 17, 10 18, 11 19, 12 20, 13 21, 14 22, 15 23, 0 4, 1 5, 2 6,
                3 7, 8 12, 9 13, 10 14, 11 15, 16 20, 17 21, 18 22, 19 23, 4 16, 5 17, 6 18,
                7 19, 4 8, 5 9, 6 10, 7 11, 12 16, 13 17, 14 18, 15 19, 0 2, 1 3, 4 6, 5 7, 8 10,
                9 11, 12 14, 13 15, 16 18, 17 19, 20 22, 21 23, 2 16, 3 17, 6 20, 7 21, 2 8, 3 9,
                6 12, 7 13, 10 16, 11 17, 14 20, 15 21, 2 4, 3 5, 6 8, 7 9, 10 12, 11 13, 14 16,
                15 17, 18 20, 19 21, 0 1, 2 3, 4 5, 6 7, 8 9, 10 11, 12 13, 14 15, 16 17, 18 19,
                20 21, 22 23, 1 16, 3 18, 5 20, 7 22, 1 8, 3 10, 5 12, 7 14, 9 16, 11 18, 13 20,
                15 22, 1 4, 3 6, 5 8, 7 10, 9 12, 11 14, 13 16, 15 18, 17 20, 19 22, 1 2, 3 4,
                5 6, 7 8, 9 10, 11 12, 13 14, 15 16, 17 18, 19 20, 21 22,
            ],
            pairs [0 23, 1 22, 2 21, 3 20, 4 19, 5 18, 6 17, 7 16, 8 15, 9 14, 10 13, 11 12,],
            clean [
                0 16, 1 17, 2 18, 3 19, 4 20, 5 21, 6 22, 7 23, 0 8, 1 9, 2 10, 3 11, 4 12, 5 13,
                6 14, 7 15, 8 16, 9 17, 10 18, 11 19, 12 20, 13 21, 14 22, 15 23, 0 4, 1 5, 2 6,
                3 7, 8 12, 9 13, 10 14, 11 15, 16 20, 17 21, 18 22, 19 23, 0 2, 1 3, 4 6, 5 7,
                8 10, 9 11, 12 14, 13 15, 16 18, 17 19, 20 22, 21 23, 0 1, 2 3, 4 5, 6 7, 8 9,
                10 11, 12 13, 14 15, 16 17, 18 19, 20 21, 22 23,
            ]
        );
    };
    ($feature:tt 26) => {
        heights!($feature 24);
        rows!(
            $feature rows26, 26,
            sort [
                0 16, 1 17, 2 18, 3 19, 4 20, 5 21, 6 22, 7 23, 8 24, 9 25, 0 8, 1 9, 2 10, 3 11,
                4 12, 5 13, 6 14, 7 15, 16 24, 17 25, 8 16, 9 17, 10 18, 11 19, 12 20, 13 21,
                14 22, 15 23, 0 4, 1 5, 2 6, 3 7, 8 12, 9 13, 10 14, 11 15, 16 20, 17 21, 18 22,
                19 23, 4 16, 5 17, 6 18, 7 19, 12 24, 13 25, 4 8, 5 9, 6 10, 7 11, 12 16, 13 17,
                14 18, 15 19, 20 24, 21 25, 0 2, 1 3, 4 6, 5 7, 8 10, 9 11, 12 14, 13 15, 16 18,
                17 19, 20 22, 21 23, 2 16, 3 17, 6 20, 7 21, 10 24, 11 25, 2 8, 3 9, 6 12, 7 13,
                10 16, 11 17, 14 20, 15 21, 18 24, 19 25, 2 4, 3 5, 6 8, 7 9, 10 12, 11 13,
                14 16, 15 17, 18 20, 19 21, 22 24, 23 25, 0 1, 2 3, 4 5, 6 7, 8 9, 10 11, 12 13,
                14 15, 16 17, 18 19, 20 21, 22 23, 24 25, 1 16, 3 18, 5 20, 7 22, 9 24, 1 8,
                3 10, 5 12, 7 14, 9 16, 11 18, 13 20, 15 22, 17 24, 1 4, 3 6, 5 8, 7 10, 9 12,
                11 14, 13 16, 15 18, 17 20, 19 22, 21 24, 1 2, 3 4, 5 6, 7 8, 9 10, 11 12, 13 14,
                15 16, 17 18, 19 20, 21 22, 23 24,
            ],
            pairs [
                0 25, 1 24, 2 23, 3 22, 4 21, 5 20, 6 19, 7 18, 8 17, 9 16, 10 15, 11 14, 12 13,
            ],
            clean [
                0 16, 1 17, 2 18, 3 19, 4 20, 5 21, 6 22, 7 23, 8 24, 9 25, 0 8, 1 9, 2 10, 3 11,
                4 12, 5 13, 6 14, 7 15, 16 24, 17 25, 10 18, 11 19, 12 20, 13 21, 14 22, 15 23,
                0 4, 1 5, 2 6, 3 7, 8 12, 9 13, 10 14, 11 15, 16 20, 17 21, 18 22, 19 23, 4 8,
                5 9, 12 16, 13 17, 20 24, 21 25, 0 2, 1 3, 4 6, 5 7, 8 10, 9 11, 12 14, 13 15,
                16 18, 17 19, 20 22, 21 23, 2 4, 3 5, 6 8, 7 9, 10 12, 11 13, 14 16, 15 17,
                18 20, 19 21, 22 24, 23 25, 0 1, 2 3, 4 5, 6 7, 8 9, 10 11, 12 13, 14 15, 16 17,
                18 19, 20 21, 22 23, 24 25,
            ]
        );
    };
    ($feature:tt 28) => {
        heights!($feature 26);
        rows!(
            $feature rows28, 28,
            sort [
                0 16, 1 17, 2 18, 3 19, 4 20, 5 21, 6 22, 7 23, 8 24, 9 25, 10 26, 11 27, 0 8,
                1 9, 2 10, 3 11, 4 12, 5 13, 6 14, 7 15, 16 24, 17 25, 18 26, 19 27, 8 16, 9 17,
                10 18, 11 19, 12 20, 13 21, 14 22, 15 23, 0 4, 1 5, 2 6, 3 7, 8 12, 9 13, 10 14,
                11 15, 16 20, 17 21, 18 22, 19 23, 4 16, 5 17, 6 18, 7 19, 12 24, 13 25, 14 26,
                15 27, 4 8, 5 9, 6 10, 7 11, 12 16, 13 17, 14 18, 15 19, 20 24, 21 25, 22 26,
                23 27, 0 2, 1 3, 4 6, 5 7, 8 10, 9 11, 12 14, 13 15, 16 18, 17 19, 20 22, 21 23,
                24 26, 25 27, 2 16, 3 17, 6 20, 7 21, 10 24, 11 25, 2 8, 3 9, 6 12, 7 13, 10 16,
                11 17, 14 20, 15 21, 18 24, 19 25, 2 4, 3 5, 6 8, 7 9, 10 12, 11 13, 14 16,
                15 17, 18 20, 19 21, 22 24, 23 25, 0 1, 2 3, 4 5, 6 7, 8 9, 10 11, 12 13, 14 15,
                16 17, 18 19, 20 21, 22 23, 24 25, 26 27, 1 16, 3 18, 5 20, 7 22, 9 24, 11 26,
                1 8, 3 10, 5 12, 7 14, 9 16, 11 18, 13 20, 15 22, 17 24, 19 26, 1 4, 3 6, 5 8,
                7 10, 9 12, 11 14, 13 16, 15 18, 17 20, 19 22, 21 24, 23 26, 1 2, 3 4, 5 6, 7 8,
                9 10, 11 12, 13 14, 15 16, 17 18, 19 20, 21 22, 23 24, 25 26,
            ],
            pairs [
                0 27, 1 26, 2 25, 3 24, 4 23, 5 22, 6 21, 7 20, 8 19, 9 18, 10 17, 11 16, 12 15,
                13 14,
            ],
            clean [
                0 16, 1 17, 2 18, 3 19, 4 20, 5 21, 6 22, 7 23, 8 24, 9 25, 10 26, 11 27, 0 8,
                1 9, 2 10, 3 11, 4 12, 5 13, 6 14, 7 15, 16 24, 17 25, 18 26, 19 27, 12 20,
                13 21, 14 22, 15 23, 0 4, 1 5, 2 6, 3 7, 8 12, 9 13, 10 14, 11 15, 16 20, 17 21,
                18 22, 19 23, 4 8, 5 9, 6 10, 7 11, 12 16, 13 17, 14 18, 15 19, 20 24, 21 25,
                22 26, 23 27, 0 2, 1 3, 4 6, 5 7, 8 10, 9 11, 12 14, 13 15, 16 18, 17 19, 20 22,
                21 23, 24 26, 25 27, 0 1, 2 3, 4 5, 6 7, 8 9, 10 11, 12 13, 14 15, 16 17, 18 19,
                20 21, 22 23, 24 25, 26 27,
            ]
        );
    };
}

/// The low bits that may vary at most for 64-bit keys to be compared as floats: three are shared,
/// so that every float is positive and normal.
pub(crate) const LOW: u32 = 61;

macro_rules! width {
    ($t:ty, $most:ident, $sort_to:ident, $by_blocks:ident, $avx2:ident, $avx2_wide:ident,
     $neon:ident, $neon_wide:ident, $low:expr, $largest:expr) => {
        /// The most keys sorted at once on this CPU; 0: it has no networks for them.
        #[inline]
        pub(crate) fn $most() -> usize {
            #[cfg(target_arch = "x86_64")]
            if x86_detected!("avx2") {
                return $avx2::MAX;
            }
            #[cfg(target_arch = "aarch64")]
            return $neon::MAX;
            #[cfg(not(target_arch = "aarch64"))]
            0
        }

        /// Sorts the `n` keys at `from`, which differ in the bits of `low` only (64 bits; 32 bits:
        /// compared by `key ^ low`): `1 << levels` blocks of as many registers, `$most` keys at
        /// most, then merged two by two. True: the sorted keys are at `from`; false: at `to`.
        ///
        /// # Safety The CPU has the networks (`$most` is not 0); `$most << levels` places at least
        /// at `from` and at `to`, `OVER` more at `to`.
        #[inline]
        pub(crate) unsafe fn $by_blocks(
            from: *mut $t,
            to: *mut $t,
            n: usize,
            levels: u32,
            low: $t,
        ) -> bool {
            // SAFETY: the caller's.
            macro_rules! blocks {
                ($m:ident) => {{
                    let lanes =
                        32 / size_of::<$t>() / if cfg!(target_arch = "x86_64") { 1 } else { 2 };
                    let first = *from;
                    // As many registers in each block, by two.
                    let rows = n.div_ceil(2 * lanes << levels) * 2;
                    for i in n..(rows * lanes) << levels {
                        *from.add(i) = $largest(low);
                    }
                    for block in 0..1usize << levels {
                        let at = block * rows * lanes;
                        $m::sort_rows(from.add(at), to.add(at), rows, first, low);
                    }
                    $m::merge_blocks(to, from, rows, levels, first, low)
                }};
            }
            #[cfg(target_arch = "x86_64")]
            unsafe {
                match $low(low) {
                    true => blocks!($avx2),
                    false => blocks!($avx2_wide),
                }
            }
            #[cfg(target_arch = "aarch64")]
            unsafe {
                match $low(low) {
                    true => blocks!($neon),
                    false => blocks!($neon_wide),
                }
            }
            #[cfg(not(any(target_arch = "x86_64", target_arch = "aarch64")))]
            unreachable!("no networks: {:?} {:?} {} {} {}", from, to, n, levels, low)
        }

        /// Sorts to `to` the `n` keys at `from`, which differ in the bits of `low` only (64 bits;
        /// 32 bits: compared by `key ^ low`).
        ///
        /// # Safety 1 to `most` keys; `OVER` more may be read at `from` (not on x86-64), and
        /// written at `to`: what is there is lost. The two places are apart.
        #[inline]
        pub(crate) unsafe fn $sort_to(from: *const $t, to: *mut $t, n: usize, low: $t) {
            debug_assert!(n > 0 && n <= $most());
            #[cfg(target_arch = "x86_64")]
            // SAFETY: the caller's; `most` told that AVX2 is there.
            unsafe {
                match $low(low) {
                    true => $avx2::sort_to(from, to, n, low),
                    false => $avx2_wide::sort_to(from, to, n, low),
                }
            };
            #[cfg(target_arch = "aarch64")]
            // SAFETY: the caller's; every ARM64 CPU has NEON.
            unsafe {
                match $low(low) {
                    true => $neon::sort_to(from, to, n, low),
                    false => $neon_wide::sort_to(from, to, n, low),
                }
            };
            #[cfg(not(any(target_arch = "x86_64", target_arch = "aarch64")))]
            unreachable!("no networks: {:?} {:?} {} {:x}", from, to, n, low)
        }
    };
}

/// Keys that a sort may read or write past those it sorts: two registers of 8, but one key.
pub(crate) const OVER: usize = 15;

width!(
    u32,
    most32,
    sort_to32,
    by_blocks32,
    avx2_32,
    avx2_32,
    neon_32,
    neon_32,
    |_| true,
    |flip: u32| !flip
);
width!(
    u64,
    most64,
    sort_to64,
    by_blocks64,
    avx2_64,
    avx2_64_wide,
    neon_64,
    neon_64_wide,
    |low| low >> LOW == 0,
    |_| u64::MAX
);

/// 64-bit keys, 4 per register.
#[cfg(target_arch = "x86_64")]
mod avx2_64 {
    use std::arch::x86_64::*;

    type V = __m256d;
    /// The bits that may vary; those that the keys share; those of 2.0.
    #[derive(Clone, Copy)]
    struct Code {
        low: V,
        high: V,
        ones: V,
    }

    #[target_feature(enable = "avx2")]
    #[inline]
    fn code(first: Key, low: Key) -> Code {
        let bits = |k: u64| _mm256_castsi256_pd(_mm256_set1_epi64x(k as i64));
        Code { low: bits(low), high: bits(first & !low), ones: bits(2.0f64.to_bits()) }
    }

    /// Lane by lane, the smaller key, then the larger.
    #[target_feature(enable = "avx2")]
    #[inline]
    fn sorted(x: V, y: V) -> (V, V) { (_mm256_min_pd(x, y), _mm256_max_pd(x, y)) }

    /// The register at `p`.
    #[target_feature(enable = "avx2")]
    #[inline]
    unsafe fn load(p: *const Key, c: Code) -> V {
        _mm256_or_pd(_mm256_and_pd(unsafe { _mm256_loadu_pd(p.cast()) }, c.low), c.ones)
    }

    /// As `load`: `m` keys, none if negative, then the largest float.
    #[target_feature(enable = "avx2")]
    #[inline]
    unsafe fn load_part(p: *const Key, m: isize, c: Code) -> V {
        let at = _mm256_setr_epi64x(0, 1, 2, 3);
        let mask = _mm256_cmpgt_epi64(_mm256_set1_epi64x(m as i64), at);
        let keys = unsafe { _mm256_maskload_pd(p.cast(), mask) };
        let keys = _mm256_or_pd(_mm256_and_pd(keys, c.low), c.ones);
        _mm256_blendv_pd(_mm256_or_pd(c.low, c.ones), keys, _mm256_castsi256_pd(mask))
    }

    /// The lanes reversed within each group of `2 * W`.
    #[target_feature(enable = "avx2")]
    #[inline]
    fn mirror<const W: usize>(v: V) -> V {
        match W {
            1 => _mm256_permute_pd(v, 0b0101),
            _ => _mm256_permute4x64_pd(v, 0b00_01_10_11),
        }
    }

    /// The neighbour groups of `W` lanes exchanged.
    #[target_feature(enable = "avx2")]
    #[inline]
    fn exchanged<const W: usize>(v: V) -> V {
        match W {
            1 => mirror::<1>(v),
            _ => _mm256_permute2f128_pd(v, v, 1),
        }
    }

    /// In each group of `2 * W` lanes: the first `W` of `low`, the last `W` of `high`.
    #[target_feature(enable = "avx2")]
    #[inline]
    fn halves<const W: usize>(low: V, high: V) -> V {
        match W {
            1 => _mm256_blend_pd(low, high, 0b1010),
            _ => _mm256_blend_pd(low, high, 0b1100),
        }
    }

    /// The columns, one after the other.
    #[target_feature(enable = "avx2")]
    #[inline]
    unsafe fn write(r: &[V], to: *mut Key, c: Code) {
        let decoded = |v: V| _mm256_or_pd(_mm256_and_pd(v, c.low), c.high);
        let (fours, two) = r.as_chunks::<4>();
        for (g, q) in fours.iter().enumerate() {
            let (a, b) = (_mm256_unpacklo_pd(q[0], q[1]), _mm256_unpackhi_pd(q[0], q[1]));
            let (d, e) = (_mm256_unpacklo_pd(q[2], q[3]), _mm256_unpackhi_pd(q[2], q[3]));
            let columns = [
                _mm256_permute2f128_pd(a, d, 0x20),
                _mm256_permute2f128_pd(b, e, 0x20),
                _mm256_permute2f128_pd(a, d, 0x31),
                _mm256_permute2f128_pd(b, e, 0x31),
            ];
            for (lane, &v) in columns.iter().enumerate() {
                unsafe { _mm256_storeu_pd(to.add(lane * r.len() + 4 * g).cast(), decoded(v)) };
            }
        }
        if let [x, y] = *two {
            let (a, b) = (decoded(_mm256_unpacklo_pd(x, y)), decoded(_mm256_unpackhi_pd(x, y)));
            let columns = [
                _mm256_castpd256_pd128(a),
                _mm256_castpd256_pd128(b),
                _mm256_extractf128_pd(a, 1),
                _mm256_extractf128_pd(b, 1),
            ];
            for (lane, &v) in columns.iter().enumerate() {
                unsafe { _mm_storeu_pd(to.add(lane * r.len() + r.len() - 2).cast(), v) };
            }
        }
    }

    /// The register whose first keys are those of `x` from `N` on, then those of `y`.
    #[target_feature(enable = "avx2")]
    #[inline]
    fn after<const N: i32>(x: V, y: V) -> V {
        let middle = _mm256_permute2f128_pd(x, y, 0x21);
        match N {
            1 => _mm256_shuffle_pd(x, middle, 0b0101),
            _ => middle,
        }
    }

    /// The keys of `x` and `y` in turn.
    #[target_feature(enable = "avx2")]
    #[inline]
    fn zipped(x: V, y: V) -> (V, V) {
        let (l, h) = (_mm256_unpacklo_pd(x, y), _mm256_unpackhi_pd(x, y));
        (_mm256_permute2f128_pd(l, h, 0x20), _mm256_permute2f128_pd(l, h, 0x31))
    }

    /// The register `v` to `p`.
    #[target_feature(enable = "avx2")]
    #[inline]
    unsafe fn store(p: *mut Key, v: V, c: Code) {
        unsafe { _mm256_storeu_pd(p.cast(), _mm256_or_pd(_mm256_and_pd(v, c.low), c.high)) }
    }

    /// The key before every one, and the one after.
    fn ends(_: Key) -> (Key, Key) { (0, Key::MAX) }

    type Key = u64;
    /// Keys of a register.
    const LANES: usize = 4;
    pub(super) const MAX: usize = 16 * LANES;

    heights!("avx2" 16);

    /// The keys sorted in the fewest registers.
    #[target_feature(enable = "avx2")]
    pub(super) unsafe fn sort_to(from: *const Key, to: *mut Key, n: usize, low: Key) {
        // SAFETY: a key at least; whole registers may be read and written.
        unsafe {
            #[allow(clippy::let_unit_value)] // 64-bit integers on ARM: nothing to know.
            let code = code(*from, low);
            match n.div_ceil(2 * LANES) {
                0 | 1 => rows2(from, to, n, code),
                2 => rows4(from, to, n, code),
                3 => rows6(from, to, n, code),
                4 => rows8(from, to, n, code),
                5 => rows10(from, to, n, code),
                6 => rows12(from, to, n, code),
                7 => rows14(from, to, n, code),
                _ => rows16(from, to, n, code),
            }
        }
    }

    /// `rows` registers of keys sorted, a row after the other.
    #[target_feature(enable = "avx2")]
    #[inline]
    pub(super) unsafe fn sort_rows(
        from: *const Key,
        to: *mut Key,
        rows: usize,
        first: Key,
        low: Key,
    ) {
        // SAFETY: the caller's.
        unsafe {
            let (n, code) = (rows * LANES, code(first, low));
            match rows / 2 {
                0 | 1 => rows2(from, to, n, code),
                2 => rows4(from, to, n, code),
                3 => rows6(from, to, n, code),
                4 => rows8(from, to, n, code),
                5 => rows10(from, to, n, code),
                6 => rows12(from, to, n, code),
                7 => rows14(from, to, n, code),
                _ => rows16(from, to, n, code),
            }
        }
    }

    /// Merges to `q` the two sorted blocks of `r` registers from `p` on, which it writes over.
    ///
    /// Idea: slide merge (Arman & Loguinov, F5, 2026), the odd-even merge with the second block
    /// slid under the first, by half its length, a quarter, ... one key, so that whole registers
    /// are exchanged.
    #[target_feature(enable = "avx2")]
    #[inline]
    unsafe fn merge_slid(p: *mut Key, q: *mut Key, r: usize, code: Code, ends: (Key, Key)) {
        // SAFETY: the caller's.
        unsafe {
            match r.next_power_of_two().trailing_zeros() {
                0 | 1 => slide::<1>(p, q, r, code, ends),
                2 => slide::<2>(p, q, r, code, ends),
                3 => slide::<3>(p, q, r, code, ends),
                4 => slide::<4>(p, q, r, code, ends),
                5 => slide::<5>(p, q, r, code, ends),
                6 => slide::<6>(p, q, r, code, ends),
                7 => slide::<7>(p, q, r, code, ends),
                8 => slide::<8>(p, q, r, code, ends),
                9 => slide::<9>(p, q, r, code, ends),
                _ => unreachable!("a merge of twice {} registers", r),
            }
        }
    }

    /// `merge_slid`, `r` over `1 << (STEPS - 1)` and at most `1 << STEPS`: that many exchanges of a
    /// register of the second block, one after the other, before those between its keys.
    #[target_feature(enable = "avx2")]
    #[inline(never)]
    unsafe fn slide<const STEPS: usize>(
        p: *mut Key,
        q: *mut Key,
        r: usize,
        code: Code,
        ends: (Key, Key),
    ) {
        // SAFETY: registers under `r` of each block; the pairs of `q`, `r` of them.
        unsafe {
            let (a, b) = (p, p.add(r * LANES));
            let far = 1 << (STEPS - 1);
            for i in 0..far.min(r) {
                let (a, b) = (a.add(i * LANES), b.add(i * LANES));
                let (low, high) = sorted(load(a, code), load(b, code));
                store(a, low, code);
                store(b, high, code);
            }
            // Below every key and above: what stands before the second block, after the first.
            let least = load([ends.0; LANES].as_ptr(), code);
            let largest = load([ends.1; LANES].as_ptr(), code);
            let mut before = least;
            let (mut was0, mut a_was0) = (least, least);
            let (mut was1, mut a_was1) = (least, least);
            for j in 0..r + 2 {
                let (mut now, mut a_now) = (least, largest);
                if j < r {
                    now = load(b.add(j * LANES), code);
                    if j + far < r {
                        let (at, to) = (a.add((j + far) * LANES), b.add((j + far) * LANES));
                        let (low, high) = sorted(load(at, code), load(to, code));
                        store(to, high, code);
                        let (low, high) = sorted(now, low);
                        now = low;
                        store(at, high, code);
                        for step in 1..STEPS {
                            let at = a.add((j + (far >> step)) * LANES);
                            let (low, high) = sorted(now, load(at, code));
                            now = low;
                            store(at, high, code);
                        }
                    }
                    for step in 1..STEPS {
                        if j + far >= r && j + (far >> step) < r {
                            let at = a.add((j + (far >> step)) * LANES);
                            let (low, high) = sorted(now, load(at, code));
                            now = low;
                            store(at, high, code);
                        }
                    }
                    a_now = load(a.add(j * LANES), code);
                }
                let (b0, a0) = sorted(after::<2>(before, now), a_now);
                before = now;
                let (b1, a1) = sorted(after::<1>(was0, b0), a_was0);
                was0 = b0;
                a_was0 = a0;
                if j >= 2 {
                    let (x, y) = zipped(a_was1, after::<1>(was1, b1));
                    let to = q.add(2 * LANES * (j - 2));
                    store(to, x, code);
                    store(to.add(LANES), y, code);
                }
                was1 = b1;
                a_was1 = a1;
            }
        }
    }

    /// Merges two by two, again and again, the `1 << levels` sorted blocks of `rows` registers from
    /// `p` on, from one buffer to the other: whether the keys end in `q`.
    #[target_feature(enable = "avx2")]
    pub(super) unsafe fn merge_blocks(
        p: *mut Key,
        q: *mut Key,
        rows: usize,
        levels: u32,
        first: Key,
        low: Key,
    ) -> bool {
        #[allow(clippy::let_unit_value)] // 64-bit integers on ARM: nothing to know.
        let code = code(first, low);
        let (mut from, mut to) = (p, q);
        for level in 0..levels {
            let half = rows << level;
            for pair in 0..1usize << (levels - 1 - level) {
                let at = pair * 2 * half * LANES;
                // SAFETY: the caller's.
                unsafe { merge_slid(from.add(at), to.add(at), half, code, ends(low)) };
            }
            std::mem::swap(&mut from, &mut to);
        }
        levels % 2 == 1
    }
}

/// 64-bit keys that share no bits, 4 per register, compared as integers.
#[cfg(target_arch = "x86_64")]
mod avx2_64_wide {
    use std::arch::x86_64::*;

    type V = __m256i;
    /// The sign bit: AVX2 compares signed integers.
    type Code = V;

    #[target_feature(enable = "avx2")]
    #[inline]
    fn code(_: Key, _: Key) -> Code { _mm256_set1_epi64x(i64::MIN) }

    /// Lane by lane, the smaller key, then the larger.
    #[target_feature(enable = "avx2")]
    #[inline]
    fn sorted(x: V, y: V) -> (V, V) {
        let exchange = _mm256_and_si256(_mm256_xor_si256(x, y), _mm256_cmpgt_epi64(x, y));
        (_mm256_xor_si256(x, exchange), _mm256_xor_si256(y, exchange))
    }

    /// The register at `p`.
    #[target_feature(enable = "avx2")]
    #[inline]
    unsafe fn load(p: *const Key, c: Code) -> V {
        _mm256_xor_si256(unsafe { _mm256_loadu_si256(p.cast()) }, c)
    }

    /// As `load`: `m` keys, none if negative, then the largest key.
    #[target_feature(enable = "avx2")]
    #[inline]
    unsafe fn load_part(p: *const Key, m: isize, c: Code) -> V {
        let at = _mm256_setr_epi64x(0, 1, 2, 3);
        let mask = _mm256_cmpgt_epi64(_mm256_set1_epi64x(m as i64), at);
        let keys = _mm256_xor_si256(unsafe { _mm256_maskload_epi64(p.cast(), mask) }, c);
        _mm256_blendv_epi8(_mm256_set1_epi64x(i64::MAX), keys, mask)
    }

    /// The lanes reversed within each group of `2 * W`.
    #[target_feature(enable = "avx2")]
    #[inline]
    fn mirror<const W: usize>(v: V) -> V {
        match W {
            1 => _mm256_shuffle_epi32(v, 0b01_00_11_10),
            _ => _mm256_permute4x64_epi64(v, 0b00_01_10_11),
        }
    }

    /// The neighbour groups of `W` lanes exchanged.
    #[target_feature(enable = "avx2")]
    #[inline]
    fn exchanged<const W: usize>(v: V) -> V {
        match W {
            1 => mirror::<1>(v),
            _ => _mm256_permute2x128_si256(v, v, 1),
        }
    }

    /// In each group of `2 * W` lanes: the first `W` of `low`, the last `W` of `high`.
    #[target_feature(enable = "avx2")]
    #[inline]
    fn halves<const W: usize>(low: V, high: V) -> V {
        match W {
            1 => _mm256_blend_epi32(low, high, 0b1100_1100),
            _ => _mm256_blend_epi32(low, high, 0b1111_0000),
        }
    }

    /// The columns, one after the other.
    #[target_feature(enable = "avx2")]
    #[inline]
    unsafe fn write(r: &[V], to: *mut Key, c: Code) {
        let decoded = |v: V| _mm256_xor_si256(v, c);
        let (fours, two) = r.as_chunks::<4>();
        for (g, q) in fours.iter().enumerate() {
            let (a, b) = (_mm256_unpacklo_epi64(q[0], q[1]), _mm256_unpackhi_epi64(q[0], q[1]));
            let (d, e) = (_mm256_unpacklo_epi64(q[2], q[3]), _mm256_unpackhi_epi64(q[2], q[3]));
            let columns = [
                _mm256_permute2x128_si256(a, d, 0x20),
                _mm256_permute2x128_si256(b, e, 0x20),
                _mm256_permute2x128_si256(a, d, 0x31),
                _mm256_permute2x128_si256(b, e, 0x31),
            ];
            for (lane, &v) in columns.iter().enumerate() {
                unsafe { _mm256_storeu_si256(to.add(lane * r.len() + 4 * g).cast(), decoded(v)) };
            }
        }
        if let [x, y] = *two {
            let (a, b) =
                (decoded(_mm256_unpacklo_epi64(x, y)), decoded(_mm256_unpackhi_epi64(x, y)));
            let columns = [
                _mm256_castsi256_si128(a),
                _mm256_castsi256_si128(b),
                _mm256_extracti128_si256(a, 1),
                _mm256_extracti128_si256(b, 1),
            ];
            for (lane, &v) in columns.iter().enumerate() {
                unsafe { _mm_storeu_si128(to.add(lane * r.len() + r.len() - 2).cast(), v) };
            }
        }
    }

    /// The register whose first keys are those of `x` from `N` on, then those of `y`.
    #[target_feature(enable = "avx2")]
    #[inline]
    fn after<const N: i32>(x: V, y: V) -> V {
        let middle = _mm256_permute2x128_si256(x, y, 0x21);
        match N {
            1 => _mm256_alignr_epi8(middle, x, 8),
            _ => middle,
        }
    }

    /// The keys of `x` and `y` in turn.
    #[target_feature(enable = "avx2")]
    #[inline]
    fn zipped(x: V, y: V) -> (V, V) {
        let (l, h) = (_mm256_unpacklo_epi64(x, y), _mm256_unpackhi_epi64(x, y));
        (_mm256_permute2x128_si256(l, h, 0x20), _mm256_permute2x128_si256(l, h, 0x31))
    }

    /// The register `v` to `p`.
    #[target_feature(enable = "avx2")]
    #[inline]
    unsafe fn store(p: *mut Key, v: V, c: Code) {
        unsafe { _mm256_storeu_si256(p.cast(), _mm256_xor_si256(v, c)) }
    }

    /// The key before every one, and the one after.
    fn ends(_: Key) -> (Key, Key) { (0, Key::MAX) }

    type Key = u64;
    /// Keys of a register.
    const LANES: usize = 4;

    heights!("avx2" 16);

    /// The keys sorted in the fewest registers.
    #[target_feature(enable = "avx2")]
    pub(super) unsafe fn sort_to(from: *const Key, to: *mut Key, n: usize, low: Key) {
        // SAFETY: a key at least; whole registers may be read and written.
        unsafe {
            #[allow(clippy::let_unit_value)] // 64-bit integers on ARM: nothing to know.
            let code = code(*from, low);
            match n.div_ceil(2 * LANES) {
                0 | 1 => rows2(from, to, n, code),
                2 => rows4(from, to, n, code),
                3 => rows6(from, to, n, code),
                4 => rows8(from, to, n, code),
                5 => rows10(from, to, n, code),
                6 => rows12(from, to, n, code),
                7 => rows14(from, to, n, code),
                _ => rows16(from, to, n, code),
            }
        }
    }

    /// `rows` registers of keys sorted, a row after the other.
    #[target_feature(enable = "avx2")]
    #[inline]
    pub(super) unsafe fn sort_rows(
        from: *const Key,
        to: *mut Key,
        rows: usize,
        first: Key,
        low: Key,
    ) {
        // SAFETY: the caller's.
        unsafe {
            let (n, code) = (rows * LANES, code(first, low));
            match rows / 2 {
                0 | 1 => rows2(from, to, n, code),
                2 => rows4(from, to, n, code),
                3 => rows6(from, to, n, code),
                4 => rows8(from, to, n, code),
                5 => rows10(from, to, n, code),
                6 => rows12(from, to, n, code),
                7 => rows14(from, to, n, code),
                _ => rows16(from, to, n, code),
            }
        }
    }

    /// Merges to `q` the two sorted blocks of `r` registers from `p` on, which it writes over.
    ///
    /// Idea: slide merge (Arman & Loguinov, F5, 2026), the odd-even merge with the second block
    /// slid under the first, by half its length, a quarter, ... one key, so that whole registers
    /// are exchanged.
    #[target_feature(enable = "avx2")]
    #[inline]
    unsafe fn merge_slid(p: *mut Key, q: *mut Key, r: usize, code: Code, ends: (Key, Key)) {
        // SAFETY: the caller's.
        unsafe {
            match r.next_power_of_two().trailing_zeros() {
                0 | 1 => slide::<1>(p, q, r, code, ends),
                2 => slide::<2>(p, q, r, code, ends),
                3 => slide::<3>(p, q, r, code, ends),
                4 => slide::<4>(p, q, r, code, ends),
                5 => slide::<5>(p, q, r, code, ends),
                6 => slide::<6>(p, q, r, code, ends),
                7 => slide::<7>(p, q, r, code, ends),
                8 => slide::<8>(p, q, r, code, ends),
                9 => slide::<9>(p, q, r, code, ends),
                _ => unreachable!("a merge of twice {} registers", r),
            }
        }
    }

    /// `merge_slid`, `r` over `1 << (STEPS - 1)` and at most `1 << STEPS`: that many exchanges of a
    /// register of the second block, one after the other, before those between its keys.
    #[target_feature(enable = "avx2")]
    #[inline(never)]
    unsafe fn slide<const STEPS: usize>(
        p: *mut Key,
        q: *mut Key,
        r: usize,
        code: Code,
        ends: (Key, Key),
    ) {
        // SAFETY: registers under `r` of each block; the pairs of `q`, `r` of them.
        unsafe {
            let (a, b) = (p, p.add(r * LANES));
            let far = 1 << (STEPS - 1);
            for i in 0..far.min(r) {
                let (a, b) = (a.add(i * LANES), b.add(i * LANES));
                let (low, high) = sorted(load(a, code), load(b, code));
                store(a, low, code);
                store(b, high, code);
            }
            // Below every key and above: what stands before the second block, after the first.
            let least = load([ends.0; LANES].as_ptr(), code);
            let largest = load([ends.1; LANES].as_ptr(), code);
            let mut before = least;
            let (mut was0, mut a_was0) = (least, least);
            let (mut was1, mut a_was1) = (least, least);
            for j in 0..r + 2 {
                let (mut now, mut a_now) = (least, largest);
                if j < r {
                    now = load(b.add(j * LANES), code);
                    if j + far < r {
                        let (at, to) = (a.add((j + far) * LANES), b.add((j + far) * LANES));
                        let (low, high) = sorted(load(at, code), load(to, code));
                        store(to, high, code);
                        let (low, high) = sorted(now, low);
                        now = low;
                        store(at, high, code);
                        for step in 1..STEPS {
                            let at = a.add((j + (far >> step)) * LANES);
                            let (low, high) = sorted(now, load(at, code));
                            now = low;
                            store(at, high, code);
                        }
                    }
                    for step in 1..STEPS {
                        if j + far >= r && j + (far >> step) < r {
                            let at = a.add((j + (far >> step)) * LANES);
                            let (low, high) = sorted(now, load(at, code));
                            now = low;
                            store(at, high, code);
                        }
                    }
                    a_now = load(a.add(j * LANES), code);
                }
                let (b0, a0) = sorted(after::<2>(before, now), a_now);
                before = now;
                let (b1, a1) = sorted(after::<1>(was0, b0), a_was0);
                was0 = b0;
                a_was0 = a0;
                if j >= 2 {
                    let (x, y) = zipped(a_was1, after::<1>(was1, b1));
                    let to = q.add(2 * LANES * (j - 2));
                    store(to, x, code);
                    store(to.add(LANES), y, code);
                }
                was1 = b1;
                a_was1 = a1;
            }
        }
    }

    /// Merges two by two, again and again, the `1 << levels` sorted blocks of `rows` registers from
    /// `p` on, from one buffer to the other: whether the keys end in `q`.
    #[target_feature(enable = "avx2")]
    pub(super) unsafe fn merge_blocks(
        p: *mut Key,
        q: *mut Key,
        rows: usize,
        levels: u32,
        first: Key,
        low: Key,
    ) -> bool {
        #[allow(clippy::let_unit_value)] // 64-bit integers on ARM: nothing to know.
        let code = code(first, low);
        let (mut from, mut to) = (p, q);
        for level in 0..levels {
            let half = rows << level;
            for pair in 0..1usize << (levels - 1 - level) {
                let at = pair * 2 * half * LANES;
                // SAFETY: the caller's.
                unsafe { merge_slid(from.add(at), to.add(at), half, code, ends(low)) };
            }
            std::mem::swap(&mut from, &mut to);
        }
        levels % 2 == 1
    }
}

/// 32-bit keys, 8 per register.
#[cfg(target_arch = "x86_64")]
mod avx2_32 {
    use std::arch::x86_64::*;

    type V = __m256i;
    /// The bits flipped in every key: `key ^ flip` is compared.
    type Code = V;

    #[target_feature(enable = "avx2")]
    #[inline]
    fn code(_: Key, flip: Key) -> Code { _mm256_set1_epi32(flip as i32) }

    /// Lane by lane, the smaller key, then the larger.
    #[target_feature(enable = "avx2")]
    #[inline]
    fn sorted(x: V, y: V) -> (V, V) { (_mm256_min_epu32(x, y), _mm256_max_epu32(x, y)) }

    /// The register at `p`.
    #[target_feature(enable = "avx2")]
    #[inline]
    unsafe fn load(p: *const Key, flip: Code) -> V {
        _mm256_xor_si256(unsafe { _mm256_loadu_si256(p.cast()) }, flip)
    }

    /// As `load`: `m` keys, none if negative, then the largest one.
    #[target_feature(enable = "avx2")]
    #[inline]
    unsafe fn load_part(p: *const Key, m: isize, flip: Code) -> V {
        let at = _mm256_setr_epi32(0, 1, 2, 3, 4, 5, 6, 7);
        let mask = _mm256_cmpgt_epi32(_mm256_set1_epi32(m as i32), at);
        // Ones where there is no key.
        let none = _mm256_xor_si256(mask, _mm256_set1_epi32(-1));
        let keys = unsafe { _mm256_maskload_epi32(p.cast(), mask) };
        _mm256_or_si256(_mm256_xor_si256(keys, flip), none)
    }

    /// The lanes reversed within each group of `2 * W`.
    #[target_feature(enable = "avx2")]
    #[inline]
    fn mirror<const W: usize>(v: V) -> V {
        match W {
            1 => _mm256_shuffle_epi32(v, 0b10_11_00_01),
            2 => _mm256_shuffle_epi32(v, 0b00_01_10_11),
            _ => _mm256_permute4x64_epi64(_mm256_shuffle_epi32(v, 0b00_01_10_11), 0b01_00_11_10),
        }
    }

    /// The neighbour groups of `W` lanes exchanged.
    #[target_feature(enable = "avx2")]
    #[inline]
    fn exchanged<const W: usize>(v: V) -> V {
        match W {
            1 => mirror::<1>(v),
            2 => _mm256_shuffle_epi32(v, 0b01_00_11_10),
            _ => _mm256_permute4x64_epi64(v, 0b01_00_11_10),
        }
    }

    /// In each group of `2 * W` lanes: the first `W` of `low`, the last `W` of `high`.
    #[target_feature(enable = "avx2")]
    #[inline]
    fn halves<const W: usize>(low: V, high: V) -> V {
        match W {
            1 => _mm256_blend_epi32(low, high, 0b1010_1010),
            2 => _mm256_blend_epi32(low, high, 0b1100_1100),
            _ => _mm256_blend_epi32(low, high, 0b1111_0000),
        }
    }

    /// The columns, one after the other.
    #[target_feature(enable = "avx2")]
    #[inline]
    unsafe fn write(r: &[V], to: *mut Key, flip: Code) {
        let (fours, two) = r.as_chunks::<4>();
        for (g, q) in fours.iter().enumerate() {
            let (a, b) = (_mm256_unpacklo_epi32(q[0], q[1]), _mm256_unpackhi_epi32(q[0], q[1]));
            let (d, e) = (_mm256_unpacklo_epi32(q[2], q[3]), _mm256_unpackhi_epi32(q[2], q[3]));
            let columns = [
                _mm256_unpacklo_epi64(a, d),
                _mm256_unpackhi_epi64(a, d),
                _mm256_unpacklo_epi64(b, e),
                _mm256_unpackhi_epi64(b, e),
            ];
            for (lane, &v) in columns.iter().enumerate() {
                let v = _mm256_xor_si256(v, flip);
                unsafe {
                    let at = to.add(lane * r.len() + 4 * g);
                    _mm_storeu_si128(at.cast(), _mm256_castsi256_si128(v));
                    let at = at.add(4 * r.len());
                    _mm_storeu_si128(at.cast(), _mm256_extracti128_si256(v, 1));
                }
            }
        }
        if let [x, y] = *two {
            let (x, y) = (_mm256_xor_si256(x, flip), _mm256_xor_si256(y, flip));
            let (a, b) = (_mm256_unpacklo_epi32(x, y), _mm256_unpackhi_epi32(x, y));
            for (half, v) in [
                _mm256_castsi256_si128(a),
                _mm256_castsi256_si128(b),
                _mm256_extracti128_si256(a, 1),
                _mm256_extracti128_si256(b, 1),
            ]
            .iter()
            .enumerate()
            {
                unsafe {
                    let at = to.add(2 * half * r.len() + r.len() - 2);
                    _mm_storel_epi64(at.cast(), *v);
                    _mm_storel_epi64(at.add(r.len()).cast(), _mm_unpackhi_epi64(*v, *v));
                }
            }
        }
    }

    /// The register whose first keys are those of `x` from `N` on, then those of `y`.
    #[target_feature(enable = "avx2")]
    #[inline]
    fn after<const N: i32>(x: V, y: V) -> V {
        let middle = _mm256_permute2x128_si256(x, y, 0x21);
        match N {
            1 => _mm256_alignr_epi8(middle, x, 4),
            2 => _mm256_alignr_epi8(middle, x, 8),
            _ => middle,
        }
    }

    /// The keys of `x` and `y` in turn.
    #[target_feature(enable = "avx2")]
    #[inline]
    fn zipped(x: V, y: V) -> (V, V) {
        let (l, h) = (_mm256_unpacklo_epi32(x, y), _mm256_unpackhi_epi32(x, y));
        (_mm256_permute2x128_si256(l, h, 0x20), _mm256_permute2x128_si256(l, h, 0x31))
    }

    /// The register `v` to `p`.
    #[target_feature(enable = "avx2")]
    #[inline]
    unsafe fn store(p: *mut Key, v: V, flip: Code) {
        unsafe { _mm256_storeu_si256(p.cast(), _mm256_xor_si256(v, flip)) }
    }

    /// The key before every one, and the one after.
    fn ends(flip: Key) -> (Key, Key) { (flip, !flip) }

    type Key = u32;
    /// Keys of a register.
    const LANES: usize = 8;
    pub(super) const MAX: usize = 16 * LANES;

    heights!("avx2" 16);

    /// The keys sorted in the fewest registers.
    #[target_feature(enable = "avx2")]
    pub(super) unsafe fn sort_to(from: *const Key, to: *mut Key, n: usize, low: Key) {
        // SAFETY: a key at least; whole registers may be read and written.
        unsafe {
            #[allow(clippy::let_unit_value)] // 64-bit integers on ARM: nothing to know.
            let code = code(*from, low);
            match n.div_ceil(2 * LANES) {
                0 | 1 => rows2(from, to, n, code),
                2 => rows4(from, to, n, code),
                3 => rows6(from, to, n, code),
                4 => rows8(from, to, n, code),
                5 => rows10(from, to, n, code),
                6 => rows12(from, to, n, code),
                7 => rows14(from, to, n, code),
                _ => rows16(from, to, n, code),
            }
        }
    }

    /// `rows` registers of keys sorted, a row after the other.
    #[target_feature(enable = "avx2")]
    #[inline]
    pub(super) unsafe fn sort_rows(
        from: *const Key,
        to: *mut Key,
        rows: usize,
        first: Key,
        low: Key,
    ) {
        // SAFETY: the caller's.
        unsafe {
            let (n, code) = (rows * LANES, code(first, low));
            match rows / 2 {
                0 | 1 => rows2(from, to, n, code),
                2 => rows4(from, to, n, code),
                3 => rows6(from, to, n, code),
                4 => rows8(from, to, n, code),
                5 => rows10(from, to, n, code),
                6 => rows12(from, to, n, code),
                7 => rows14(from, to, n, code),
                _ => rows16(from, to, n, code),
            }
        }
    }

    /// Merges to `q` the two sorted blocks of `r` registers from `p` on, which it writes over.
    ///
    /// Idea: slide merge (Arman & Loguinov, F5, 2026), the odd-even merge with the second block
    /// slid under the first, by half its length, a quarter, ... one key, so that whole registers
    /// are exchanged.
    #[target_feature(enable = "avx2")]
    #[inline]
    unsafe fn merge_slid(p: *mut Key, q: *mut Key, r: usize, code: Code, ends: (Key, Key)) {
        // SAFETY: the caller's.
        unsafe {
            match r.next_power_of_two().trailing_zeros() {
                0 | 1 => slide::<1>(p, q, r, code, ends),
                2 => slide::<2>(p, q, r, code, ends),
                3 => slide::<3>(p, q, r, code, ends),
                4 => slide::<4>(p, q, r, code, ends),
                5 => slide::<5>(p, q, r, code, ends),
                6 => slide::<6>(p, q, r, code, ends),
                7 => slide::<7>(p, q, r, code, ends),
                8 => slide::<8>(p, q, r, code, ends),
                9 => slide::<9>(p, q, r, code, ends),
                _ => unreachable!("a merge of twice {} registers", r),
            }
        }
    }

    /// `merge_slid`, `r` over `1 << (STEPS - 1)` and at most `1 << STEPS`: that many exchanges of a
    /// register of the second block, one after the other, before those between its keys.
    #[target_feature(enable = "avx2")]
    #[inline(never)]
    unsafe fn slide<const STEPS: usize>(
        p: *mut Key,
        q: *mut Key,
        r: usize,
        code: Code,
        ends: (Key, Key),
    ) {
        // SAFETY: registers under `r` of each block; the pairs of `q`, `r` of them.
        unsafe {
            let (a, b) = (p, p.add(r * LANES));
            let far = 1 << (STEPS - 1);
            for i in 0..far.min(r) {
                let (a, b) = (a.add(i * LANES), b.add(i * LANES));
                let (low, high) = sorted(load(a, code), load(b, code));
                store(a, low, code);
                store(b, high, code);
            }
            // Below every key and above: what stands before the second block, after the first.
            let least = load([ends.0; LANES].as_ptr(), code);
            let largest = load([ends.1; LANES].as_ptr(), code);
            let mut before = least;
            let (mut was0, mut a_was0) = (least, least);
            let (mut was1, mut a_was1) = (least, least);
            let (mut was2, mut a_was2) = (least, least);
            for j in 0..r + 3 {
                let (mut now, mut a_now) = (least, largest);
                if j < r {
                    now = load(b.add(j * LANES), code);
                    if j + far < r {
                        let (at, to) = (a.add((j + far) * LANES), b.add((j + far) * LANES));
                        let (low, high) = sorted(load(at, code), load(to, code));
                        store(to, high, code);
                        let (low, high) = sorted(now, low);
                        now = low;
                        store(at, high, code);
                        for step in 1..STEPS {
                            let at = a.add((j + (far >> step)) * LANES);
                            let (low, high) = sorted(now, load(at, code));
                            now = low;
                            store(at, high, code);
                        }
                    }
                    for step in 1..STEPS {
                        if j + far >= r && j + (far >> step) < r {
                            let at = a.add((j + (far >> step)) * LANES);
                            let (low, high) = sorted(now, load(at, code));
                            now = low;
                            store(at, high, code);
                        }
                    }
                    a_now = load(a.add(j * LANES), code);
                }
                let (b0, a0) = sorted(after::<4>(before, now), a_now);
                before = now;
                let (b1, a1) = sorted(after::<2>(was0, b0), a_was0);
                was0 = b0;
                a_was0 = a0;
                let (b2, a2) = sorted(after::<1>(was1, b1), a_was1);
                was1 = b1;
                a_was1 = a1;
                if j >= 3 {
                    let (x, y) = zipped(a_was2, after::<1>(was2, b2));
                    let to = q.add(2 * LANES * (j - 3));
                    store(to, x, code);
                    store(to.add(LANES), y, code);
                }
                was2 = b2;
                a_was2 = a2;
            }
        }
    }

    /// Merges two by two, again and again, the `1 << levels` sorted blocks of `rows` registers from
    /// `p` on, from one buffer to the other: whether the keys end in `q`.
    #[target_feature(enable = "avx2")]
    pub(super) unsafe fn merge_blocks(
        p: *mut Key,
        q: *mut Key,
        rows: usize,
        levels: u32,
        first: Key,
        low: Key,
    ) -> bool {
        #[allow(clippy::let_unit_value)] // 64-bit integers on ARM: nothing to know.
        let code = code(first, low);
        let (mut from, mut to) = (p, q);
        for level in 0..levels {
            let half = rows << level;
            for pair in 0..1usize << (levels - 1 - level) {
                let at = pair * 2 * half * LANES;
                // SAFETY: the caller's.
                unsafe { merge_slid(from.add(at), to.add(at), half, code, ends(low)) };
            }
            std::mem::swap(&mut from, &mut to);
        }
        levels % 2 == 1
    }
}

/// 64-bit keys, 2 per register.
#[cfg(target_arch = "aarch64")]
mod neon_64 {
    use std::arch::aarch64::*;

    type V = float64x2_t;
    /// The bits that may vary; those that the keys share; those of 2.0.
    #[derive(Clone, Copy)]
    struct Code {
        low: uint64x2_t,
        high: uint64x2_t,
        ones: uint64x2_t,
    }

    #[target_feature(enable = "neon")]
    #[inline]
    fn code(first: Key, low: Key) -> Code {
        let bits = |k: u64| vdupq_n_u64(k);
        Code { low: bits(low), high: bits(first & !low), ones: bits(2.0f64.to_bits()) }
    }

    /// Lane by lane, the smaller key, then the larger.
    #[target_feature(enable = "neon")]
    #[inline]
    fn sorted(x: V, y: V) -> (V, V) { (vminq_f64(x, y), vmaxq_f64(x, y)) }

    /// The register at `p`.
    #[target_feature(enable = "neon")]
    #[inline]
    unsafe fn load(p: *const Key, c: Code) -> V {
        // The bits of `low` from the keys, the others from 2.0.
        vreinterpretq_f64_u64(vbslq_u64(c.low, unsafe { vld1q_u64(p) }, c.ones))
    }

    /// As `load`: `m` keys, none if negative, then the largest float.
    #[target_feature(enable = "neon")]
    #[inline]
    unsafe fn load_part(p: *const Key, m: isize, c: Code) -> V {
        let at = unsafe { vld1q_s64([0i64, 1].as_ptr()) };
        let none = vcgeq_s64(at, vdupq_n_s64(m as i64));
        let keys = vorrq_u64(unsafe { vld1q_u64(p) }, none);
        vreinterpretq_f64_u64(vbslq_u64(c.low, keys, c.ones))
    }

    /// The lanes reversed.
    #[target_feature(enable = "neon")]
    #[inline]
    fn mirror<const W: usize>(v: V) -> V { vextq_f64(v, v, 1) }

    /// The lanes exchanged.
    #[target_feature(enable = "neon")]
    #[inline]
    fn exchanged<const W: usize>(v: V) -> V { mirror::<W>(v) }

    /// The first lane of `low`, the last of `high`.
    #[target_feature(enable = "neon")]
    #[inline]
    fn halves<const W: usize>(low: V, high: V) -> V { vcopyq_laneq_f64::<1, 1>(low, high) }

    /// The columns, one after the other.
    #[target_feature(enable = "neon")]
    #[inline]
    unsafe fn write(r: &[V], to: *mut Key, c: Code) {
        let decoded = |v: V| vbslq_u64(c.low, vreinterpretq_u64_f64(v), c.high);
        for (g, q) in r.as_chunks::<2>().0.iter().enumerate() {
            unsafe {
                vst1q_u64(to.add(2 * g), decoded(vzip1q_f64(q[0], q[1])));
                vst1q_u64(to.add(2 * g + r.len()), decoded(vzip2q_f64(q[0], q[1])));
            }
        }
    }

    /// The register whose first keys are those of `x` from `N` on, then those of `y`.
    #[target_feature(enable = "neon")]
    #[inline]
    fn after<const N: i32>(x: V, y: V) -> V { vextq_f64::<N>(x, y) }

    /// The keys of `x` and `y` in turn.
    #[target_feature(enable = "neon")]
    #[inline]
    fn zipped(x: V, y: V) -> (V, V) { (vzip1q_f64(x, y), vzip2q_f64(x, y)) }

    /// The register `v` to `p`.
    #[target_feature(enable = "neon")]
    #[inline]
    unsafe fn store(p: *mut Key, v: V, c: Code) {
        unsafe { vst1q_u64(p, vbslq_u64(c.low, vreinterpretq_u64_f64(v), c.high)) }
    }

    /// The key before every one, and the one after.
    fn ends(_: Key) -> (Key, Key) { (0, Key::MAX) }

    type Key = u64;
    /// Keys of a register.
    const LANES: usize = 2;
    pub(super) const MAX: usize = 28 * LANES;

    heights!("neon" 28);

    /// The keys sorted in the fewest registers.
    #[target_feature(enable = "neon")]
    pub(super) unsafe fn sort_to(from: *const Key, to: *mut Key, n: usize, low: Key) {
        // SAFETY: a key at least; whole registers may be read and written.
        unsafe {
            #[allow(clippy::let_unit_value)] // 64-bit integers on ARM: nothing to know.
            let code = code(*from, low);
            match n.div_ceil(2 * LANES) {
                0 | 1 => rows2(from, to, n, code),
                2 => rows4(from, to, n, code),
                3 => rows6(from, to, n, code),
                4 => rows8(from, to, n, code),
                5 => rows10(from, to, n, code),
                6 => rows12(from, to, n, code),
                7 => rows14(from, to, n, code),
                8 => rows16(from, to, n, code),
                9 => rows18(from, to, n, code),
                10 => rows20(from, to, n, code),
                11 => rows22(from, to, n, code),
                12 => rows24(from, to, n, code),
                13 => rows26(from, to, n, code),
                _ => rows28(from, to, n, code),
            }
        }
    }

    /// `rows` registers of keys sorted, a row after the other.
    #[target_feature(enable = "neon")]
    #[inline]
    pub(super) unsafe fn sort_rows(
        from: *const Key,
        to: *mut Key,
        rows: usize,
        first: Key,
        low: Key,
    ) {
        // SAFETY: the caller's.
        unsafe {
            let (n, code) = (rows * LANES, code(first, low));
            match rows / 2 {
                0 | 1 => rows2(from, to, n, code),
                2 => rows4(from, to, n, code),
                3 => rows6(from, to, n, code),
                4 => rows8(from, to, n, code),
                5 => rows10(from, to, n, code),
                6 => rows12(from, to, n, code),
                7 => rows14(from, to, n, code),
                8 => rows16(from, to, n, code),
                9 => rows18(from, to, n, code),
                10 => rows20(from, to, n, code),
                11 => rows22(from, to, n, code),
                12 => rows24(from, to, n, code),
                13 => rows26(from, to, n, code),
                _ => rows28(from, to, n, code),
            }
        }
    }

    /// Merges to `q` the two sorted blocks of `r` registers from `p` on, which it writes over.
    ///
    /// Idea: slide merge (Arman & Loguinov, F5, 2026), the odd-even merge with the second block
    /// slid under the first, by half its length, a quarter, ... one key, so that whole registers
    /// are exchanged.
    #[target_feature(enable = "neon")]
    #[inline]
    unsafe fn merge_slid(p: *mut Key, q: *mut Key, r: usize, code: Code, ends: (Key, Key)) {
        // SAFETY: the caller's.
        unsafe {
            match r.next_power_of_two().trailing_zeros() {
                0 | 1 => slide::<1>(p, q, r, code, ends),
                2 => slide::<2>(p, q, r, code, ends),
                3 => slide::<3>(p, q, r, code, ends),
                4 => slide::<4>(p, q, r, code, ends),
                5 => slide::<5>(p, q, r, code, ends),
                6 => slide::<6>(p, q, r, code, ends),
                7 => slide::<7>(p, q, r, code, ends),
                8 => slide::<8>(p, q, r, code, ends),
                9 => slide::<9>(p, q, r, code, ends),
                _ => unreachable!("a merge of twice {} registers", r),
            }
        }
    }

    /// `merge_slid`, `r` over `1 << (STEPS - 1)` and at most `1 << STEPS`: that many exchanges of a
    /// register of the second block, one after the other, before those between its keys.
    #[target_feature(enable = "neon")]
    #[inline(never)]
    unsafe fn slide<const STEPS: usize>(
        p: *mut Key,
        q: *mut Key,
        r: usize,
        code: Code,
        ends: (Key, Key),
    ) {
        // SAFETY: registers under `r` of each block; the pairs of `q`, `r` of them.
        unsafe {
            let (a, b) = (p, p.add(r * LANES));
            let far = 1 << (STEPS - 1);
            for i in 0..far.min(r) {
                let (a, b) = (a.add(i * LANES), b.add(i * LANES));
                let (low, high) = sorted(load(a, code), load(b, code));
                store(a, low, code);
                store(b, high, code);
            }
            // Below every key and above: what stands before the second block, after the first.
            let least = load([ends.0; LANES].as_ptr(), code);
            let largest = load([ends.1; LANES].as_ptr(), code);
            let mut before = least;
            let (mut was0, mut a_was0) = (least, least);
            for j in 0..r + 1 {
                let (mut now, mut a_now) = (least, largest);
                if j < r {
                    now = load(b.add(j * LANES), code);
                    if j + far < r {
                        let (at, to) = (a.add((j + far) * LANES), b.add((j + far) * LANES));
                        let (low, high) = sorted(load(at, code), load(to, code));
                        store(to, high, code);
                        let (low, high) = sorted(now, low);
                        now = low;
                        store(at, high, code);
                        for step in 1..STEPS {
                            let at = a.add((j + (far >> step)) * LANES);
                            let (low, high) = sorted(now, load(at, code));
                            now = low;
                            store(at, high, code);
                        }
                    }
                    for step in 1..STEPS {
                        if j + far >= r && j + (far >> step) < r {
                            let at = a.add((j + (far >> step)) * LANES);
                            let (low, high) = sorted(now, load(at, code));
                            now = low;
                            store(at, high, code);
                        }
                    }
                    a_now = load(a.add(j * LANES), code);
                }
                let (b0, a0) = sorted(after::<1>(before, now), a_now);
                before = now;
                if j >= 1 {
                    let (x, y) = zipped(a_was0, after::<1>(was0, b0));
                    let to = q.add(2 * LANES * (j - 1));
                    store(to, x, code);
                    store(to.add(LANES), y, code);
                }
                was0 = b0;
                a_was0 = a0;
            }
        }
    }

    /// Merges two by two, again and again, the `1 << levels` sorted blocks of `rows` registers from
    /// `p` on, from one buffer to the other: whether the keys end in `q`.
    #[target_feature(enable = "neon")]
    pub(super) unsafe fn merge_blocks(
        p: *mut Key,
        q: *mut Key,
        rows: usize,
        levels: u32,
        first: Key,
        low: Key,
    ) -> bool {
        #[allow(clippy::let_unit_value)] // 64-bit integers on ARM: nothing to know.
        let code = code(first, low);
        let (mut from, mut to) = (p, q);
        for level in 0..levels {
            let half = rows << level;
            for pair in 0..1usize << (levels - 1 - level) {
                let at = pair * 2 * half * LANES;
                // SAFETY: the caller's.
                unsafe { merge_slid(from.add(at), to.add(at), half, code, ends(low)) };
            }
            std::mem::swap(&mut from, &mut to);
        }
        levels % 2 == 1
    }
}

/// 64-bit keys that share no bits, 2 per register, compared as integers.
#[cfg(target_arch = "aarch64")]
mod neon_64_wide {
    use std::arch::aarch64::*;

    type V = uint64x2_t;
    /// Nothing: the keys are compared as they are.
    type Code = ();

    #[target_feature(enable = "neon")]
    #[inline]
    fn code(_: Key, _: Key) -> Code {}

    /// Lane by lane, the smaller key, then the larger.
    #[target_feature(enable = "neon")]
    #[inline]
    fn sorted(x: V, y: V) -> (V, V) {
        let after = vcgtq_u64(x, y);
        (vbslq_u64(after, y, x), vbslq_u64(after, x, y))
    }

    /// The register at `p`.
    #[target_feature(enable = "neon")]
    #[inline]
    unsafe fn load(p: *const Key, _: Code) -> V { unsafe { vld1q_u64(p) } }

    /// As `load`: `m` keys, none if negative, then the largest key.
    #[target_feature(enable = "neon")]
    #[inline]
    unsafe fn load_part(p: *const Key, m: isize, _: Code) -> V {
        let at = unsafe { vld1q_s64([0i64, 1].as_ptr()) };
        let none = vcgeq_s64(at, vdupq_n_s64(m as i64));
        vorrq_u64(unsafe { vld1q_u64(p) }, none)
    }

    /// The lanes reversed.
    #[target_feature(enable = "neon")]
    #[inline]
    fn mirror<const W: usize>(v: V) -> V { vextq_u64(v, v, 1) }

    /// The lanes exchanged.
    #[target_feature(enable = "neon")]
    #[inline]
    fn exchanged<const W: usize>(v: V) -> V { mirror::<W>(v) }

    /// The first lane of `low`, the last of `high`.
    #[target_feature(enable = "neon")]
    #[inline]
    fn halves<const W: usize>(low: V, high: V) -> V { vcopyq_laneq_u64::<1, 1>(low, high) }

    /// The columns, one after the other.
    #[target_feature(enable = "neon")]
    #[inline]
    unsafe fn write(r: &[V], to: *mut Key, _: Code) {
        for (g, q) in r.as_chunks::<2>().0.iter().enumerate() {
            unsafe {
                vst1q_u64(to.add(2 * g), vzip1q_u64(q[0], q[1]));
                vst1q_u64(to.add(2 * g + r.len()), vzip2q_u64(q[0], q[1]));
            }
        }
    }

    /// The register whose first keys are those of `x` from `N` on, then those of `y`.
    #[target_feature(enable = "neon")]
    #[inline]
    fn after<const N: i32>(x: V, y: V) -> V { vextq_u64::<N>(x, y) }

    /// The keys of `x` and `y` in turn.
    #[target_feature(enable = "neon")]
    #[inline]
    fn zipped(x: V, y: V) -> (V, V) { (vzip1q_u64(x, y), vzip2q_u64(x, y)) }

    /// The register `v` to `p`.
    #[target_feature(enable = "neon")]
    #[inline]
    unsafe fn store(p: *mut Key, v: V, _: Code) { unsafe { vst1q_u64(p, v) } }

    /// The key before every one, and the one after.
    fn ends(_: Key) -> (Key, Key) { (0, Key::MAX) }

    type Key = u64;
    /// Keys of a register.
    const LANES: usize = 2;

    heights!("neon" 28);

    /// The keys sorted in the fewest registers.
    #[target_feature(enable = "neon")]
    pub(super) unsafe fn sort_to(from: *const Key, to: *mut Key, n: usize, low: Key) {
        // SAFETY: a key at least; whole registers may be read and written.
        unsafe {
            #[allow(clippy::let_unit_value)] // 64-bit integers on ARM: nothing to know.
            let code = code(*from, low);
            match n.div_ceil(2 * LANES) {
                0 | 1 => rows2(from, to, n, code),
                2 => rows4(from, to, n, code),
                3 => rows6(from, to, n, code),
                4 => rows8(from, to, n, code),
                5 => rows10(from, to, n, code),
                6 => rows12(from, to, n, code),
                7 => rows14(from, to, n, code),
                8 => rows16(from, to, n, code),
                9 => rows18(from, to, n, code),
                10 => rows20(from, to, n, code),
                11 => rows22(from, to, n, code),
                12 => rows24(from, to, n, code),
                13 => rows26(from, to, n, code),
                _ => rows28(from, to, n, code),
            }
        }
    }

    /// `rows` registers of keys sorted, a row after the other.
    #[target_feature(enable = "neon")]
    #[inline]
    pub(super) unsafe fn sort_rows(
        from: *const Key,
        to: *mut Key,
        rows: usize,
        first: Key,
        low: Key,
    ) {
        // SAFETY: the caller's.
        unsafe {
            let (n, code) = (rows * LANES, code(first, low));
            match rows / 2 {
                0 | 1 => rows2(from, to, n, code),
                2 => rows4(from, to, n, code),
                3 => rows6(from, to, n, code),
                4 => rows8(from, to, n, code),
                5 => rows10(from, to, n, code),
                6 => rows12(from, to, n, code),
                7 => rows14(from, to, n, code),
                8 => rows16(from, to, n, code),
                9 => rows18(from, to, n, code),
                10 => rows20(from, to, n, code),
                11 => rows22(from, to, n, code),
                12 => rows24(from, to, n, code),
                13 => rows26(from, to, n, code),
                _ => rows28(from, to, n, code),
            }
        }
    }

    /// Merges to `q` the two sorted blocks of `r` registers from `p` on, which it writes over.
    ///
    /// Idea: slide merge (Arman & Loguinov, F5, 2026), the odd-even merge with the second block
    /// slid under the first, by half its length, a quarter, ... one key, so that whole registers
    /// are exchanged.
    #[target_feature(enable = "neon")]
    #[inline]
    unsafe fn merge_slid(p: *mut Key, q: *mut Key, r: usize, code: Code, ends: (Key, Key)) {
        // SAFETY: the caller's.
        unsafe {
            match r.next_power_of_two().trailing_zeros() {
                0 | 1 => slide::<1>(p, q, r, code, ends),
                2 => slide::<2>(p, q, r, code, ends),
                3 => slide::<3>(p, q, r, code, ends),
                4 => slide::<4>(p, q, r, code, ends),
                5 => slide::<5>(p, q, r, code, ends),
                6 => slide::<6>(p, q, r, code, ends),
                7 => slide::<7>(p, q, r, code, ends),
                8 => slide::<8>(p, q, r, code, ends),
                9 => slide::<9>(p, q, r, code, ends),
                _ => unreachable!("a merge of twice {} registers", r),
            }
        }
    }

    /// `merge_slid`, `r` over `1 << (STEPS - 1)` and at most `1 << STEPS`: that many exchanges of a
    /// register of the second block, one after the other, before those between its keys.
    #[target_feature(enable = "neon")]
    #[inline(never)]
    unsafe fn slide<const STEPS: usize>(
        p: *mut Key,
        q: *mut Key,
        r: usize,
        code: Code,
        ends: (Key, Key),
    ) {
        // SAFETY: registers under `r` of each block; the pairs of `q`, `r` of them.
        unsafe {
            let (a, b) = (p, p.add(r * LANES));
            let far = 1 << (STEPS - 1);
            for i in 0..far.min(r) {
                let (a, b) = (a.add(i * LANES), b.add(i * LANES));
                let (low, high) = sorted(load(a, code), load(b, code));
                store(a, low, code);
                store(b, high, code);
            }
            // Below every key and above: what stands before the second block, after the first.
            let least = load([ends.0; LANES].as_ptr(), code);
            let largest = load([ends.1; LANES].as_ptr(), code);
            let mut before = least;
            let (mut was0, mut a_was0) = (least, least);
            for j in 0..r + 1 {
                let (mut now, mut a_now) = (least, largest);
                if j < r {
                    now = load(b.add(j * LANES), code);
                    if j + far < r {
                        let (at, to) = (a.add((j + far) * LANES), b.add((j + far) * LANES));
                        let (low, high) = sorted(load(at, code), load(to, code));
                        store(to, high, code);
                        let (low, high) = sorted(now, low);
                        now = low;
                        store(at, high, code);
                        for step in 1..STEPS {
                            let at = a.add((j + (far >> step)) * LANES);
                            let (low, high) = sorted(now, load(at, code));
                            now = low;
                            store(at, high, code);
                        }
                    }
                    for step in 1..STEPS {
                        if j + far >= r && j + (far >> step) < r {
                            let at = a.add((j + (far >> step)) * LANES);
                            let (low, high) = sorted(now, load(at, code));
                            now = low;
                            store(at, high, code);
                        }
                    }
                    a_now = load(a.add(j * LANES), code);
                }
                let (b0, a0) = sorted(after::<1>(before, now), a_now);
                before = now;
                if j >= 1 {
                    let (x, y) = zipped(a_was0, after::<1>(was0, b0));
                    let to = q.add(2 * LANES * (j - 1));
                    store(to, x, code);
                    store(to.add(LANES), y, code);
                }
                was0 = b0;
                a_was0 = a0;
            }
        }
    }

    /// Merges two by two, again and again, the `1 << levels` sorted blocks of `rows` registers from
    /// `p` on, from one buffer to the other: whether the keys end in `q`.
    #[target_feature(enable = "neon")]
    pub(super) unsafe fn merge_blocks(
        p: *mut Key,
        q: *mut Key,
        rows: usize,
        levels: u32,
        first: Key,
        low: Key,
    ) -> bool {
        #[allow(clippy::let_unit_value)] // 64-bit integers on ARM: nothing to know.
        let code = code(first, low);
        let (mut from, mut to) = (p, q);
        for level in 0..levels {
            let half = rows << level;
            for pair in 0..1usize << (levels - 1 - level) {
                let at = pair * 2 * half * LANES;
                // SAFETY: the caller's.
                unsafe { merge_slid(from.add(at), to.add(at), half, code, ends(low)) };
            }
            std::mem::swap(&mut from, &mut to);
        }
        levels % 2 == 1
    }
}

/// 32-bit keys, 4 per register.
#[cfg(target_arch = "aarch64")]
mod neon_32 {
    use std::arch::aarch64::*;

    type V = uint32x4_t;
    /// The bits flipped in every key: `key ^ flip` is compared.
    type Code = V;

    #[target_feature(enable = "neon")]
    #[inline]
    fn code(_: Key, flip: Key) -> Code { vdupq_n_u32(flip) }

    /// Lane by lane, the smaller key, then the larger.
    #[target_feature(enable = "neon")]
    #[inline]
    fn sorted(x: V, y: V) -> (V, V) { (vminq_u32(x, y), vmaxq_u32(x, y)) }

    /// The register at `p`.
    #[target_feature(enable = "neon")]
    #[inline]
    unsafe fn load(p: *const Key, flip: Code) -> V { veorq_u32(unsafe { vld1q_u32(p) }, flip) }

    /// As `load`: `m` keys, none if negative, then the largest one.
    #[target_feature(enable = "neon")]
    #[inline]
    unsafe fn load_part(p: *const Key, m: isize, flip: Code) -> V {
        let at = unsafe { vld1q_s32([0i32, 1, 2, 3].as_ptr()) };
        vorrq_u32(unsafe { load(p, flip) }, vcgeq_s32(at, vdupq_n_s32(m as i32)))
    }

    /// The lanes reversed within each group of `2 * W`.
    #[target_feature(enable = "neon")]
    #[inline]
    fn mirror<const W: usize>(v: V) -> V {
        let pairs = vrev64q_u32(v);
        match W {
            1 => pairs,
            _ => vextq_u32(pairs, pairs, 2),
        }
    }

    /// The neighbour groups of `W` lanes exchanged.
    #[target_feature(enable = "neon")]
    #[inline]
    fn exchanged<const W: usize>(v: V) -> V {
        match W {
            1 => vrev64q_u32(v),
            _ => vextq_u32(v, v, 2),
        }
    }

    /// In each group of `2 * W` lanes: the first `W` of `low`, the last `W` of `high`.
    #[target_feature(enable = "neon")]
    #[inline]
    fn halves<const W: usize>(low: V, high: V) -> V {
        match W {
            1 => vtrn1q_u32(low, vrev64q_u32(high)),
            _ => vreinterpretq_u32_u64(vcopyq_laneq_u64::<1, 1>(
                vreinterpretq_u64_u32(low),
                vreinterpretq_u64_u32(high),
            )),
        }
    }

    /// The columns, one after the other.
    #[target_feature(enable = "neon")]
    #[inline]
    unsafe fn write(r: &[V], to: *mut Key, flip: Code) {
        let (fours, two) = r.as_chunks::<4>();
        for (g, q) in fours.iter().enumerate() {
            let (a, b) = (vzip1q_u32(q[0], q[2]), vzip2q_u32(q[0], q[2]));
            let (d, e) = (vzip1q_u32(q[1], q[3]), vzip2q_u32(q[1], q[3]));
            let columns = [vzip1q_u32(a, d), vzip2q_u32(a, d), vzip1q_u32(b, e), vzip2q_u32(b, e)];
            for (lane, &v) in columns.iter().enumerate() {
                unsafe { store(to.add(lane * r.len() + 4 * g), v, flip) };
            }
        }
        if let [x, y] = *two {
            let (x, y) = (veorq_u32(x, flip), veorq_u32(y, flip));
            let (a, b) = (vzip1q_u32(x, y), vzip2q_u32(x, y));
            let columns = [vget_low_u32(a), vget_high_u32(a), vget_low_u32(b), vget_high_u32(b)];
            for (lane, &v) in columns.iter().enumerate() {
                unsafe { vst1_u32(to.add(lane * r.len() + r.len() - 2), v) };
            }
        }
    }

    /// The register whose first keys are those of `x` from `N` on, then those of `y`.
    #[target_feature(enable = "neon")]
    #[inline]
    fn after<const N: i32>(x: V, y: V) -> V { vextq_u32::<N>(x, y) }

    /// The keys of `x` and `y` in turn.
    #[target_feature(enable = "neon")]
    #[inline]
    fn zipped(x: V, y: V) -> (V, V) { (vzip1q_u32(x, y), vzip2q_u32(x, y)) }

    /// The register `v` to `p`.
    #[target_feature(enable = "neon")]
    #[inline]
    unsafe fn store(p: *mut Key, v: V, flip: Code) { unsafe { vst1q_u32(p, veorq_u32(v, flip)) } }

    /// The key before every one, and the one after.
    fn ends(flip: Key) -> (Key, Key) { (flip, !flip) }

    type Key = u32;
    /// Keys of a register.
    const LANES: usize = 4;
    pub(super) const MAX: usize = 28 * LANES;

    heights!("neon" 28);

    /// The keys sorted in the fewest registers.
    #[target_feature(enable = "neon")]
    pub(super) unsafe fn sort_to(from: *const Key, to: *mut Key, n: usize, low: Key) {
        // SAFETY: a key at least; whole registers may be read and written.
        unsafe {
            #[allow(clippy::let_unit_value)] // 64-bit integers on ARM: nothing to know.
            let code = code(*from, low);
            match n.div_ceil(2 * LANES) {
                0 | 1 => rows2(from, to, n, code),
                2 => rows4(from, to, n, code),
                3 => rows6(from, to, n, code),
                4 => rows8(from, to, n, code),
                5 => rows10(from, to, n, code),
                6 => rows12(from, to, n, code),
                7 => rows14(from, to, n, code),
                8 => rows16(from, to, n, code),
                9 => rows18(from, to, n, code),
                10 => rows20(from, to, n, code),
                11 => rows22(from, to, n, code),
                12 => rows24(from, to, n, code),
                13 => rows26(from, to, n, code),
                _ => rows28(from, to, n, code),
            }
        }
    }

    /// `rows` registers of keys sorted, a row after the other.
    #[target_feature(enable = "neon")]
    #[inline]
    pub(super) unsafe fn sort_rows(
        from: *const Key,
        to: *mut Key,
        rows: usize,
        first: Key,
        low: Key,
    ) {
        // SAFETY: the caller's.
        unsafe {
            let (n, code) = (rows * LANES, code(first, low));
            match rows / 2 {
                0 | 1 => rows2(from, to, n, code),
                2 => rows4(from, to, n, code),
                3 => rows6(from, to, n, code),
                4 => rows8(from, to, n, code),
                5 => rows10(from, to, n, code),
                6 => rows12(from, to, n, code),
                7 => rows14(from, to, n, code),
                8 => rows16(from, to, n, code),
                9 => rows18(from, to, n, code),
                10 => rows20(from, to, n, code),
                11 => rows22(from, to, n, code),
                12 => rows24(from, to, n, code),
                13 => rows26(from, to, n, code),
                _ => rows28(from, to, n, code),
            }
        }
    }

    /// Merges to `q` the two sorted blocks of `r` registers from `p` on, which it writes over.
    ///
    /// Idea: slide merge (Arman & Loguinov, F5, 2026), the odd-even merge with the second block
    /// slid under the first, by half its length, a quarter, ... one key, so that whole registers
    /// are exchanged.
    #[target_feature(enable = "neon")]
    #[inline]
    unsafe fn merge_slid(p: *mut Key, q: *mut Key, r: usize, code: Code, ends: (Key, Key)) {
        // SAFETY: the caller's.
        unsafe {
            match r.next_power_of_two().trailing_zeros() {
                0 | 1 => slide::<1>(p, q, r, code, ends),
                2 => slide::<2>(p, q, r, code, ends),
                3 => slide::<3>(p, q, r, code, ends),
                4 => slide::<4>(p, q, r, code, ends),
                5 => slide::<5>(p, q, r, code, ends),
                6 => slide::<6>(p, q, r, code, ends),
                7 => slide::<7>(p, q, r, code, ends),
                8 => slide::<8>(p, q, r, code, ends),
                9 => slide::<9>(p, q, r, code, ends),
                _ => unreachable!("a merge of twice {} registers", r),
            }
        }
    }

    /// `merge_slid`, `r` over `1 << (STEPS - 1)` and at most `1 << STEPS`: that many exchanges of a
    /// register of the second block, one after the other, before those between its keys.
    #[target_feature(enable = "neon")]
    #[inline(never)]
    unsafe fn slide<const STEPS: usize>(
        p: *mut Key,
        q: *mut Key,
        r: usize,
        code: Code,
        ends: (Key, Key),
    ) {
        // SAFETY: registers under `r` of each block; the pairs of `q`, `r` of them.
        unsafe {
            let (a, b) = (p, p.add(r * LANES));
            let far = 1 << (STEPS - 1);
            for i in 0..far.min(r) {
                let (a, b) = (a.add(i * LANES), b.add(i * LANES));
                let (low, high) = sorted(load(a, code), load(b, code));
                store(a, low, code);
                store(b, high, code);
            }
            // Below every key and above: what stands before the second block, after the first.
            let least = load([ends.0; LANES].as_ptr(), code);
            let largest = load([ends.1; LANES].as_ptr(), code);
            let mut before = least;
            let (mut was0, mut a_was0) = (least, least);
            let (mut was1, mut a_was1) = (least, least);
            for j in 0..r + 2 {
                let (mut now, mut a_now) = (least, largest);
                if j < r {
                    now = load(b.add(j * LANES), code);
                    if j + far < r {
                        let (at, to) = (a.add((j + far) * LANES), b.add((j + far) * LANES));
                        let (low, high) = sorted(load(at, code), load(to, code));
                        store(to, high, code);
                        let (low, high) = sorted(now, low);
                        now = low;
                        store(at, high, code);
                        for step in 1..STEPS {
                            let at = a.add((j + (far >> step)) * LANES);
                            let (low, high) = sorted(now, load(at, code));
                            now = low;
                            store(at, high, code);
                        }
                    }
                    for step in 1..STEPS {
                        if j + far >= r && j + (far >> step) < r {
                            let at = a.add((j + (far >> step)) * LANES);
                            let (low, high) = sorted(now, load(at, code));
                            now = low;
                            store(at, high, code);
                        }
                    }
                    a_now = load(a.add(j * LANES), code);
                }
                let (b0, a0) = sorted(after::<2>(before, now), a_now);
                before = now;
                let (b1, a1) = sorted(after::<1>(was0, b0), a_was0);
                was0 = b0;
                a_was0 = a0;
                if j >= 2 {
                    let (x, y) = zipped(a_was1, after::<1>(was1, b1));
                    let to = q.add(2 * LANES * (j - 2));
                    store(to, x, code);
                    store(to.add(LANES), y, code);
                }
                was1 = b1;
                a_was1 = a1;
            }
        }
    }

    /// Merges two by two, again and again, the `1 << levels` sorted blocks of `rows` registers from
    /// `p` on, from one buffer to the other: whether the keys end in `q`.
    #[target_feature(enable = "neon")]
    pub(super) unsafe fn merge_blocks(
        p: *mut Key,
        q: *mut Key,
        rows: usize,
        levels: u32,
        first: Key,
        low: Key,
    ) -> bool {
        #[allow(clippy::let_unit_value)] // 64-bit integers on ARM: nothing to know.
        let code = code(first, low);
        let (mut from, mut to) = (p, q);
        for level in 0..levels {
            let half = rows << level;
            for pair in 0..1usize << (levels - 1 - level) {
                let at = pair * 2 * half * LANES;
                // SAFETY: the caller's.
                unsafe { merge_slid(from.add(at), to.add(at), half, code, ends(low)) };
            }
            std::mem::swap(&mut from, &mut to);
        }
        levels % 2 == 1
    }
}

#[cfg(test)] mod tests;
