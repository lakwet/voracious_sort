//! Slices of arrays of a fixed length: every shape of `generators::arrays`, every kind of
//! element, on one thread and on several, against the standard sort.

use crate::generators::arrays::{made, order, Element, SHAPES};
use crate::quick_max;
use voracious_radix_sort::Voracious;

/// `sort` on the arrays of every shape, of a few sizes.
fn check<E: Element, const N: usize>(name: &str, sort: &dyn Fn(&mut [[E; N]])) {
    for shape in SHAPES {
        for n in [0, 1, 2, 65, 1_000, 40_000, 70_001, 300_000] {
            if n > quick_max() {
                continue;
            }
            let arr: Vec<[E; N]> = (0..n).map(|i| made(shape, i, n)).collect();
            let (mut got, mut want) = (arr.clone(), arr);
            want.sort_unstable_by(order);
            sort(&mut got);
            // The floats' order tells their bits apart: equal means the same.
            let same = got.iter().zip(&want).all(|(a, b)| order(a, b).is_eq());
            assert!(
                same,
                "[{}; {}] {}, {} of them, {}",
                std::any::type_name::<E>(),
                N,
                shape,
                n,
                name
            );
        }
    }
}

macro_rules! arrays {
    ($($test:ident: [$($t:ty, $n:literal);*])*) => {$(
        #[test]
        fn $test() {
            $(
                check::<$t, $n>("one thread", &|arr| arr.voracious().sort());
                #[cfg(feature = "multithread")]
                {
                    let threads = |low| move |arr: &mut [[$t; $n]]| {
                        arr.voracious_mt().threads(8).low_memory(low).sort()
                    };
                    check::<$t, $n>("the pool's threads", &|arr| arr.voracious_mt().sort());
                    check::<$t, $n>("8 threads", &threads(false));
                    check::<$t, $n>("8 threads, low memory", &threads(true));
                }
            )*
        }
    )*};
}
arrays!(
    arrays_u32: [u32, 2; u32, 3; u32, 4]
    arrays_u64: [u64, 2; u64, 3]
    arrays_signed: [i32, 2; i32, 4; i64, 2; i64, 4]
    arrays_f32: [f32, 2; f32, 3]
    arrays_f64: [f64, 2; f64, 3; f64, 4]
    arrays_narrow: [u8, 16; u8, 32; u16, 8]
);
