//! 128-bit keys built from the 64-bit distributions (the common list, `int_extra` and
//! `wide64_extra`), next to the shapes proper to 128 bits (`int128_extra`: UUID, IPv6,
//! nanosecond stamps...). Two liftings:
//! - "64": the 64-bit value as a 128-bit key, high half constant (a u128 / i128 that
//!   never leaves the 64-bit range: the common case in practice). Shapes whose order
//!   pattern `int128_extra` already has (Asc, Zipf, Heavy 4...) are left out.
//! - "tenant": 64 random high halves (tenants, shards, table ids) above the 64-bit
//!   value, for the shapes of real composite keys (stamps, ids, pointers, ranges).

use rand::RngExt;

type Gens<T> = Vec<(&'static dyn Fn(usize) -> Vec<T>, &'static str)>;

/// Order shapes `int128_extra` already covers (same pattern at any width).
const IN_128: &[&str] = &[
    "Asc",
    "Desc",
    "Equal",
    "Almost Asc",
    "Asc rnd tail",
    "Runs 8",
    "Pipe Organ",
    "Few 16",
    "Heavy 4",
    "Sparse 90%",
    "Zipf",
    "Clusters",
    "Bimodal",
];

/// 64-bit shapes lifted with tenants above them.
const TENANT: &[&str] =
    &["Unif", "Timestamps", "Snowflake", "Micros", "Pointers", "Range 2^40", "Mult 8"];

/// The short name of a generator label (`-- Name  :` -> `Name`).
fn short(label: &str) -> &str { label.trim_start_matches("--").trim_end_matches(':').trim() }

fn leak_label(name: &str, tag: &str) -> &'static str {
    Box::leak(format!("-- {name} {tag}:").into_boxed_str())
}

/// Every 64-bit distribution of `T64`, lifted to `T128` by `lift` (value -> key).
fn lifted<T64: 'static, T128: 'static>(gens: Gens<T64>, lift: fn(T64) -> T128) -> Gens<T128> {
    let mut out: Gens<T128> = Vec::new();
    for (g, label) in gens {
        let name = short(label);
        if IN_128.contains(&name) {
            continue;
        }
        let f: &'static dyn Fn(usize) -> Vec<T128> =
            Box::leak(Box::new(move |n| g(n).into_iter().map(lift).collect()));
        out.push((f, leak_label(name, "64")));
    }
    out
}

/// The `TENANT` shapes of `gens`, each value under one of 64 random high halves.
fn tenants<T64: 'static, T128: 'static>(
    gens: &Gens<T64>,
    low: fn(T64) -> u64,
    key: fn(u128) -> T128,
) -> Gens<T128> {
    let mut out: Gens<T128> = Vec::new();
    for &(g, label) in gens {
        let name = short(label);
        if !TENANT.contains(&name) {
            continue;
        }
        let f: &'static dyn Fn(usize) -> Vec<T128> = Box::leak(Box::new(move |n| {
            let mut rng = crate::generators::rng();
            let highs: Vec<u128> = (0..64).map(|_| (rng.random::<u64>() as u128) << 64).collect();
            g(n).into_iter().map(|v| key(highs[rng.random_range(0..64)] | low(v) as u128)).collect()
        }));
        out.push((f, leak_label(name, "tenant")));
    }
    out
}

/// The 64-bit lists of one type, in the order of the 64-bit benches.
fn all64_u() -> Gens<u64> {
    let mut g = crate::generators::unsigned_u64::generators_u64();
    g.extend(crate::generators::int_extra::extra_u64::generators());
    g.extend(crate::generators::wide64_extra::generators_u64());
    g
}

fn all64_i() -> Gens<i64> {
    let mut g = crate::generators::signed_i64::generators_i64();
    g.extend(crate::generators::int_extra::extra_i64::generators());
    g.extend(crate::generators::wide64_extra::generators_i64());
    g
}

/// u128: the 64-bit shapes lifted ("64", "tenant"), to add to the 128-bit lists.
pub fn generators_u128() -> Gens<u128> {
    let g = all64_u();
    let mut out = tenants(&g, |v| v, |k| k);
    out.splice(0..0, lifted(g, |v| v as u128));
    out
}

/// i128: the same from the i64 shapes (negative values keep their sign).
pub fn generators_i128() -> Gens<i128> {
    let g = all64_i();
    let mut out = tenants(&g, |v| v as u64, |k| k as i128);
    out.splice(0..0, lifted(g, |v| v as i128));
    out
}
