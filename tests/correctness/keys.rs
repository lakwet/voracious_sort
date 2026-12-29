//! Integers and `char`: `devour_sort` and `RadixSort::voracious_sort`
//! against the standard sort.

use rayon::slice::ParallelSliceMut;

use crate::{quick_max, BENCH_SIZES, THRESHOLD_SIZES};

/// `devour_sort` and `voracious_sort` on one integer type or `char`: every
/// generator and the extra ones, the thresholds and the benchmark sizes,
/// extreme values.
fn check_integers<T>(
    mut gens: Vec<(&dyn Fn(usize) -> Vec<T>, &str)>,
    extra: Vec<(&'static dyn Fn(usize) -> Vec<T>, &'static str)>,
    extremes: &[T],
    ty: &str,
) where
    T: voracious_radix_sort::DevourSort + voracious_radix_sort::Sortable + std::fmt::Debug + Send,
{
    use voracious_radix_sort::{devour_sort, Voracious};
    gens.extend(extra);
    let sizes: Vec<usize> = (0..=70)
        .chain(THRESHOLD_SIZES.iter().copied())
        .chain(BENCH_SIZES.iter().copied())
        .collect();
    for &size in sizes.iter().filter(|&&n| n <= quick_max()) {
        for (gen, name) in gens.iter() {
            let mut arr = gen(size);
            let mut expected = arr.clone();
            expected.par_sort_unstable();
            let mut by_trait = arr.clone();
            devour_sort(&mut arr);
            assert!(arr == expected, "{} {} size {}", ty, name, size);
            by_trait.voracious().sort();
            assert!(by_trait == expected, "voracious_sort {} {} size {}", ty, name, size);
        }
        let mut arr: Vec<T> = (0..size)
            .map(|i| extremes[((i as u64 * 7919) % extremes.len() as u64) as usize])
            .collect();
        let mut expected = arr.clone();
        expected.par_sort_unstable();
        devour_sort(&mut arr);
        assert!(arr == expected, "{} extremes size {}", ty, size);
    }
}

/// One test per key type (`integers_<type>`), so that they run in parallel.
macro_rules! integers {
    ($test:ident, $gens:ident, $extra:expr, $extremes:expr, $name:literal) => {
        #[test]
        fn $test() {
            #[allow(unused_imports)]
            use crate::generators::{
                char::generators_char, int_extra::*, narrow_extra::*, signed_i16::generators_i16,
                signed_i32::generators_i32, signed_i64::generators_i64, signed_i8::generators_i8,
                unsigned_u16::generators_u16, unsigned_u32::generators_u32,
                unsigned_u64::generators_u64, unsigned_u8::generators_u8,
            };
            check_integers($gens(), $extra, $extremes, $name);
        }
    };
}

integers!(
    integers_u32,
    generators_u32,
    extra_u32::generators(),
    &[0u32, 1, u32::MAX, u32::MAX - 1, 1 << 31, (1 << 31) - 1],
    "u32"
);
integers!(
    integers_u64,
    generators_u64,
    {
        let mut e = extra_u64::generators();
        e.extend(crate::generators::wide64_extra::generators_u64());
        e
    },
    &[0u64, 1, u64::MAX, u64::MAX - 1, 1 << 63, (1 << 32) - 1, 1 << 32],
    "u64"
);
integers!(
    integers_i32,
    generators_i32,
    extra_i32::generators(),
    &[0i32, -1, 1, i32::MIN, i32::MAX],
    "i32"
);
integers!(
    integers_i64,
    generators_i64,
    {
        let mut e = extra_i64::generators();
        e.extend(crate::generators::wide64_extra::generators_i64());
        e
    },
    &[0i64, -1, 1, i64::MIN, i64::MAX, 1 << 32, -(1 << 32)],
    "i64"
);
integers!(integers_u16, generators_u16, extra_u16::generators(), &[0u16, 1, u16::MAX], "u16");
integers!(
    integers_i16,
    generators_i16,
    extra_i16::generators(),
    &[0i16, -1, i16::MIN, i16::MAX],
    "i16"
);
integers!(integers_u8, generators_u8, extra_u8::generators(), &[0u8, 1, u8::MAX], "u8");
integers!(integers_i8, generators_i8, extra_i8::generators(), &[0i8, -1, i8::MIN, i8::MAX], "i8");
integers!(
    integers_char,
    generators_char,
    extra_char::generators(),
    &['\0', 'a', '\u{10FFFF}', '\u{D7FF}', '\u{E000}'],
    "char"
);

/// `devour_sort` on 128-bit keys: every generator, the sizes of the other
/// integer tests (thresholds and benchmarks), extreme values.
#[test]
fn integers_u128() {
    use crate::generators::int128_extra::extra_u128;
    use crate::generators::unsigned_u128::generators_u128;
    let mut extra = extra_u128::generators();
    extra.extend(crate::generators::wide128_extra::generators_u128());
    check_integers(
        generators_u128(),
        extra,
        &[
            0u128,
            1,
            u128::MAX,
            u128::MAX - 1,
            1 << 127,
            1 << 64,
            (1 << 64) - 1,
            u64::MAX as u128 + 7,
        ],
        "u128",
    );
}

/// The same on i128.
#[test]
fn integers_i128() {
    use crate::generators::int128_extra::extra_i128;
    use crate::generators::signed_i128::generators_i128;
    let mut extra = extra_i128::generators();
    extra.extend(crate::generators::wide128_extra::generators_i128());
    check_integers(
        generators_i128(),
        extra,
        &[
            0i128,
            -1,
            1,
            i128::MIN,
            i128::MAX,
            1 << 64,
            -(1 << 64),
            i64::MIN as i128,
            i64::MAX as i128,
        ],
        "i128",
    );
}
