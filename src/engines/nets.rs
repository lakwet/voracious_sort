//! Sorting networks written out: the compare-exchanges of Batcher's merge exchange on 8, 16
//! and 32 inputs, as macros that hand their pairs to another macro (the exchange of two
//! registers of the caller's key width, or a list for the tests).

// Used by the AVX2, AVX-512 and NEON networks; elsewhere, nothing does.
#![cfg_attr(
    not(any(target_arch = "x86_64", target_arch = "aarch64")),
    allow(unused_macros, unused_imports)
)]

/// The compare-exchanges of Batcher's merge exchange on 8 inputs, handed to the macro `$m`
/// with the registers `$r`: written out, so that the code is a straight line whatever the
/// compiler unrolls.
macro_rules! net8 {
    ($m:ident, $r:ident) => {
        $m!($r:
            0 1, 2 3, 4 5, 6 7, 0 2, 1 3, 4 6, 5 7, 1 2, 5 6, 0 4, 1 5, 2 6, 3 7, 2 4, 3 5,
            1 2, 3 4, 5 6,
        )
    };
}

/// The compare-exchanges of Batcher's merge exchange on 16 inputs, handed to the macro `$m`
/// with the registers `$r`: written out, so that the code is a straight line whatever the
/// compiler unrolls.
macro_rules! net16 {
    ($m:ident, $r:ident) => {
        $m!($r:
            0 1, 2 3, 4 5, 6 7, 8 9, 10 11, 12 13, 14 15, 0 2, 1 3, 4 6, 5 7, 8 10, 9 11,
            12 14, 13 15, 1 2, 5 6, 9 10, 13 14, 0 4, 1 5, 2 6, 3 7, 8 12, 9 13, 10 14, 11 15,
            2 4, 3 5, 10 12, 11 13, 1 2, 3 4, 5 6, 9 10, 11 12, 13 14, 0 8, 1 9, 2 10, 3 11,
            4 12, 5 13, 6 14, 7 15, 4 8, 5 9, 6 10, 7 11, 2 4, 3 5, 6 8, 7 9, 10 12, 11 13,
            1 2, 3 4, 5 6, 7 8, 9 10, 11 12, 13 14,
        )
    };
}

/// The compare-exchanges of Batcher's merge exchange on 32 inputs, handed to the macro `$m`
/// with the registers `$r`: written out, so that the code is a straight line whatever the
/// compiler unrolls.
macro_rules! net32 {
    ($m:ident, $r:ident) => {
        $m!($r:
            0 1, 2 3, 4 5, 6 7, 8 9, 10 11, 12 13, 14 15, 16 17, 18 19, 20 21, 22 23, 24 25,
            26 27, 28 29, 30 31, 0 2, 1 3, 4 6, 5 7, 8 10, 9 11, 12 14, 13 15, 16 18, 17 19,
            20 22, 21 23, 24 26, 25 27, 28 30, 29 31, 1 2, 5 6, 9 10, 13 14, 17 18, 21 22,
            25 26, 29 30, 0 4, 1 5, 2 6, 3 7, 8 12, 9 13, 10 14, 11 15, 16 20, 17 21, 18 22,
            19 23, 24 28, 25 29, 26 30, 27 31, 2 4, 3 5, 10 12, 11 13, 18 20, 19 21, 26 28,
            27 29, 1 2, 3 4, 5 6, 9 10, 11 12, 13 14, 17 18, 19 20, 21 22, 25 26, 27 28,
            29 30, 0 8, 1 9, 2 10, 3 11, 4 12, 5 13, 6 14, 7 15, 16 24, 17 25, 18 26, 19 27,
            20 28, 21 29, 22 30, 23 31, 4 8, 5 9, 6 10, 7 11, 20 24, 21 25, 22 26, 23 27, 2 4,
            3 5, 6 8, 7 9, 10 12, 11 13, 18 20, 19 21, 22 24, 23 25, 26 28, 27 29, 1 2, 3 4,
            5 6, 7 8, 9 10, 11 12, 13 14, 17 18, 19 20, 21 22, 23 24, 25 26, 27 28, 29 30,
            0 16, 1 17, 2 18, 3 19, 4 20, 5 21, 6 22, 7 23, 8 24, 9 25, 10 26, 11 27, 12 28,
            13 29, 14 30, 15 31, 8 16, 9 17, 10 18, 11 19, 12 20, 13 21, 14 22, 15 23, 4 8,
            5 9, 6 10, 7 11, 12 16, 13 17, 14 18, 15 19, 20 24, 21 25, 22 26, 23 27, 2 4, 3 5,
            6 8, 7 9, 10 12, 11 13, 14 16, 15 17, 18 20, 19 21, 22 24, 23 25, 26 28, 27 29,
            1 2, 3 4, 5 6, 7 8, 9 10, 11 12, 13 14, 15 16, 17 18, 19 20, 21 22, 23 24, 25 26,
            27 28, 29 30,
        )
    };
}

pub(crate) use {net16, net32, net8};
