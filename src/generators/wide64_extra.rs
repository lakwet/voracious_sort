//! Generators for u64 and i64 only, added to their lists next to the shared
//! integer ones (`int_extra`): what 64-bit keys hold in real programs and the
//! 32-bit lists cannot show.
//! - Small values in a wide type: counters, sizes and indexes stored as u64
//!   (ranges 2^16, 2^24), offsets and nanosecond timestamps (2^40, 2^48):
//!   the top digits are constant.
//! - Identifiers: Snowflake ids (milliseconds, worker, sequence) arriving
//!   nearly in order.
//! - Bit patterns: the bits of positive `f64` values (sorting floats as
//!   integers), multiples of 8 (offsets), three bit fields, aligned
//!   pointers, microsecond timestamps: bits constant in every key that do
//!   not fill whole digits.

use rand::RngExt;
use rayon::prelude::*;

fn uniform_below(size: usize, bits: u32) -> Vec<u64> {
    let mask = (1u64 << bits) - 1;
    (0..size).into_par_iter().map(|_| crate::generators::rng().random::<u64>() & mask).collect()
}

fn mapped(size: usize, f: fn(u64) -> u64) -> Vec<u64> {
    (0..size).into_par_iter().map(|_| f(crate::generators::rng().random::<u64>())).collect()
}

pub fn range16(size: usize) -> Vec<u64> { uniform_below(size, 16) }
pub fn range24(size: usize) -> Vec<u64> { uniform_below(size, 24) }
pub fn range40(size: usize) -> Vec<u64> { uniform_below(size, 40) }
pub fn range48(size: usize) -> Vec<u64> { uniform_below(size, 48) }

/// Snowflake ids: (milliseconds << 22) | (worker << 12) | sequence, 4 ids per
/// millisecond from 32 workers, received in blocks of 64 out of order.
pub fn snowflake(size: usize) -> Vec<u64> {
    let mut rng = crate::generators::rng();
    let base = 1_700_000_000_000u64;
    let mut v: Vec<u64> = (0..size)
        .map(|i| {
            let ms = base + i as u64 / 4;
            (ms << 22) | (rng.random_range(0..32u64) << 12) | rng.random_range(0..4096u64)
        })
        .collect();
    for block in v.chunks_mut(64) {
        for i in (1..block.len()).rev() {
            block.swap(i, rng.random_range(0..=i));
        }
    }
    v
}

/// The bits of positive `f64` values, uniform in [0, 1000): the sign and the
/// top of the exponent are constant.
pub fn f64_bits(size: usize) -> Vec<u64> {
    (0..size)
        .into_par_iter()
        .map(|_| (crate::generators::rng().random::<f64>() * 1000.0).to_bits())
        .collect()
}

/// Multiples of 8 below 2^43 (byte offsets of 8-byte records).
pub fn mult8(size: usize) -> Vec<u64> { mapped(size, |r| (r & 0xFF_FFFF_FFFF) << 3) }

/// Three bit fields: 12 bits at 52, 20 bits at 20, 10 bits at 0.
pub fn fields(size: usize) -> Vec<u64> {
    mapped(size, |r| ((r >> 52) << 52) | ((r & 0xF_FFFF_0000_0000) >> 12) | (r & 0x3FF))
}

/// Addresses aligned on 16 bytes in a 36-bit range above a fixed base.
pub fn pointers(size: usize) -> Vec<u64> {
    mapped(size, |r| 0x7F00_0000_0000 | ((r & 0xF_FFFF_FFFF) << 4))
}

/// Timestamps in microseconds, 36 varying bits above a 2025 epoch.
pub fn micros(size: usize) -> Vec<u64> {
    mapped(size, |r| 1_764_000_000_000_000 + (r & 0xF_FFFF_FFFF))
}

type Gens<T> = Vec<(&'static dyn Fn(usize) -> Vec<T>, &'static str)>;

pub fn generators_u64() -> Gens<u64> {
    vec![
        (&range16, "-- Range 2^16 :"),
        (&range24, "-- Range 2^24 :"),
        (&range40, "-- Range 2^40 :"),
        (&range48, "-- Range 2^48 :"),
        (&snowflake, "-- Snowflake  :"),
        (&f64_bits, "-- F64 bits   :"),
        (&mult8, "-- Mult 8     :"),
        (&fields, "-- Fields 64  :"),
        (&pointers, "-- Pointers   :"),
        (&micros, "-- Micros     :"),
    ]
}

/// The same values as i64 (all positive: the sign bit constant).
pub mod signed {
    macro_rules! as_i64 {
        ($($f:ident),*) => {
            $(pub fn $f(n: usize) -> Vec<i64> {
                super::$f(n).into_iter().map(|x| x as i64).collect()
            })*
        };
    }
    as_i64!(
        range16, range24, range40, range48, snowflake, f64_bits, mult8, fields, pointers, micros
    );
}

pub fn generators_i64() -> Gens<i64> {
    use signed::*;
    vec![
        (&range16, "-- Range 2^16 :"),
        (&range24, "-- Range 2^24 :"),
        (&range40, "-- Range 2^40 :"),
        (&range48, "-- Range 2^48 :"),
        (&snowflake, "-- Snowflake  :"),
        (&f64_bits, "-- F64 bits   :"),
        (&mult8, "-- Mult 8     :"),
        (&fields, "-- Fields 64  :"),
        (&pointers, "-- Pointers   :"),
        (&micros, "-- Micros     :"),
    ]
}
