//! "Sorted and same multiset" for every key type of the public API (see
//! `src/lib.rs`): `cargo test --release` in `checks/`.

use proptest::prelude::*;
use voracious_checks::{arrays, check_by_key, check_sort, check_unstable_by_key};

macro_rules! properties {
    ($($name:ident: $t:ty),* $(,)?) => {$(
        mod $name {
            use super::*;

            proptest! {
                #[test]
                fn voracious_sort(keys in arrays::<$t>()) { check_sort(&keys)?; }

                #[test]
                fn voracious_sort_by_key(keys in arrays::<$t>()) { check_by_key(&keys)?; }

                #[test]
                fn voracious_sort_unstable_by_key(keys in arrays::<$t>()) {
                    check_unstable_by_key(&keys)?;
                }
            }
        }
    )*};
}

properties!(
    t_bool: bool,
    t_char: char,
    t_u8: u8,
    t_u16: u16,
    t_u32: u32,
    t_u64: u64,
    t_u128: u128,
    t_usize: usize,
    t_i8: i8,
    t_i16: i16,
    t_i32: i32,
    t_i64: i64,
    t_i128: i128,
    t_isize: isize,
    t_f32: f32,
    t_f64: f64,
);
