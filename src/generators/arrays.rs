//! Generators of slices of arrays of a fixed length (`[u64; 2]`, `[f32; 3]`...): even elements,
//! and what programs sort: rows of a table, edges of a graph, points, dates, digests. The same
//! arrays at each call.

use std::cmp::Ordering;

/// `i` scrambled: 64 even bits.
pub fn bits(i: u64) -> u64 {
    let z = i.wrapping_add(55).wrapping_mul(0x9E37_79B9_7F4A_7C15);
    let z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    let z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ (z >> 31)
}

/// The elements of the arrays.
pub trait Element: Copy + Send + Sync + std::fmt::Debug + 'static {
    /// The element of 64 even bits.
    fn of(bits: u64) -> Self;
    /// The element of a whole number, wrapped if its type is too narrow.
    fn whole(x: i64) -> Self;
    /// The element of a measure: a float as it is, an integer in thousandths.
    fn real(x: f64) -> Self;
    /// The order of the sorts (`total_cmp` for the floats).
    fn order(&self, other: &Self) -> Ordering;
}
macro_rules! elements {
    ($($t:ty: $of:expr, $real:expr, $order:expr;)*) => {$(
        impl Element for $t {
            fn of(bits: u64) -> Self { $of(bits) }
            fn whole(x: i64) -> Self { x as $t }
            fn real(x: f64) -> Self { $real(x) }
            #[inline(always)]
            fn order(&self, other: &Self) -> Ordering { $order(self, other) }
        }
    )*};
}
/// Thousandths from the middle of the unsigned types' range, or from 0.
fn thousandths(x: f64) -> i64 { (x * 1000.0) as i64 }
elements!(
    u8: |b| b as u8, |x| (128 + thousandths(x) / 1000) as u8, u8::cmp;
    u16: |b| b as u16, |x| ((1 << 15) + thousandths(x)) as u16, u16::cmp;
    u32: |b| b as u32, |x| ((1 << 31) + thousandths(x)) as u32, u32::cmp;
    u64: |b| b, |x| ((1u64 << 63) as i64 ^ thousandths(x)) as u64, u64::cmp;
    i32: |b| b as i32, |x| thousandths(x) as i32, i32::cmp;
    i64: |b| b as i64, thousandths, i64::cmp;
    f32: |b| (b as i64 >> 32) as f32 / 1e6, |x| x as f32, f32::total_cmp;
    f64: |b| b as i64 as f64 / 1e15, |x| x, f64::total_cmp;
);

/// The order of two arrays: that of their first elements that differ.
pub fn order<E: Element, const N: usize>(a: &[E; N], b: &[E; N]) -> Ordering {
    let unequal = |(x, y): (&E, &E)| Some(x.order(y)).filter(|o| o.is_ne());
    a.iter().zip(b).find_map(unequal).unwrap_or(Ordering::Equal)
}

/// The shapes of `made`.
pub const SHAPES: [&str; 17] = [
    "Unif",
    "First_100",
    "Small_100",
    "Last",
    "Almost",
    "Equal",
    "Sorted",
    "Reversed",
    "Events",
    "Edges",
    "Log",
    "Points",
    "Normal",
    "Dates",
    "Linked",
    "Prefix",
    "Counts",
];

/// One of `m` values, the value of rank r about once in r times the logarithm of `m`: 0 first.
pub fn zipf(bits: u64, m: u64) -> u64 {
    let even = (bits >> 11) as f64 / (1u64 << 53) as f64;
    (((m as f64).ln() * even).exp() as u64 - 1).min(m - 1)
}

/// A number of mean 0 and of standard deviation 1.
pub fn normal(bits_a: u64, bits_b: u64) -> f64 {
    let even = |b: u64| ((b >> 11) as f64 + 0.5) / (1u64 << 53) as f64;
    (-2.0 * even(bits_a).ln()).sqrt() * (std::f64::consts::TAU * even(bits_b)).cos()
}

/// The array `i` of `n` of a shape.
pub fn made<E: Element, const N: usize>(shape: &str, i: usize, n: usize) -> [E; N] {
    let at = |j: usize| bits((i * N + j) as u64);
    // Bits of the whole array, apart from its elements'.
    let own = |k: u64| bits(1 << 60 | k << 50 | i as u64);
    let whole = |x: u64| E::whole(x as i64);
    let (i64, n64) = (i as u64, n as u64);
    std::array::from_fn(|j| match shape {
        "Unif" => E::of(at(j)),
        // A few values first (a category, a day), the others even.
        "First_100" if j == 0 => whole(at(j) % 100),
        "First_100" => E::of(at(j)),
        // Every element among a hundred values.
        "Small_100" => whole(at(j) % 100),
        // All equal but the last element.
        "Last" if j + 1 < N => whole(7),
        "Last" => E::of(at(j)),
        // In order, one array in a hundred elsewhere.
        "Almost" if own(0) % 100 == 0 => E::of(at(j)),
        "Almost" if j == 0 => whole(i64 * 100 / n64),
        "Almost" if j == 1 => whole(i64 % (n64 / 100).max(1) * 100 / n64),
        "Almost" => whole(7),
        "Equal" => whole(j as u64),
        "Sorted" | "Reversed" => {
            let i = if shape == "Sorted" { i64 } else { n64 - 1 - i64 };
            if j == 0 {
                whole(i * 120 / n64)
            } else {
                whole(i * 120 % n64 * 120 / n64)
            }
        },
        // (user, time, ...): a table in the order of time, some users far more active.
        "Events" if j == 0 => whole(zipf(own(0), n64 / 20 + 2)),
        "Events" if j == 1 => whole(i64 * 3 + own(1) % 3),
        "Events" => E::of(at(j)),
        // (source, destination, ...) of the edges of a graph: a few nodes in most of them, their
        // numbers without order.
        "Edges" if j < 2 => whole(bits(zipf(own(j as u64), n64 / 8 + 2)) % (n64 / 8 + 2)),
        "Edges" => whole(at(j) % 1000),
        // (time, count, ...) as they are written: nearly in order.
        "Log" if j == 0 => whole((i64 + own(0) % 50) / 7),
        "Log" if j == 1 => whole(i64 % 1000),
        "Log" => E::of(at(j)),
        // Coordinates around 20 places.
        "Points" => {
            let place = own(0) % 20;
            let center = (bits(place * 8 + j as u64 % 8) % 2000) as f64 / 10.0 - 100.0;
            E::real(center + normal(at(j), own(j as u64 + 1)))
        },
        // Every element around 0, of both signs.
        "Normal" => E::real(40.0 * normal(at(j), own(j as u64 + 1))),
        // (year, month, day, hour...).
        "Dates" => whole(match j % 4 {
            0 => (2000 + at(j) % 26) % if size_of::<E>() == 1 { 100 } else { u64::MAX },
            1 => 1 + at(j) % 12,
            2 => 1 + at(j) % 28,
            _ => at(j) % 24,
        }),
        // Each element near the first one: a start and its end, a value and its copy.
        "Linked" if j == 0 => whole(own(0) % n64.max(2) * 16),
        "Linked" => whole(own(0) % n64.max(2) * 16 + at(j) % 16),
        // The first half among a thousand starts, a few in most arrays; the end even.
        "Prefix" if j < N.div_ceil(2) => E::of(bits(zipf(own(0), 1000) * 64 + j as u64)),
        "Prefix" => E::of(at(j)),
        // (rare values first, small counts): most arrays start by 0.
        "Counts" if own(0) % 20 > 0 && j + 1 < N => whole(0),
        "Counts" => whole(zipf(at(j), 10_000)),
        _ => panic!("no shape {}", shape),
    })
}
