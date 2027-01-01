//! Generators of GUID / UUID columns for the argsort (`voracious_arg().sort()`):
//! `16 * size` bytes, each key written big-endian, as Arrow stores a
//! `FixedSizeBinary(16)` (canonical `arrow.uuid`) and as a database compares
//! them (byte order, `memcmp`).
//! - Identifiers as generated: random v4; time-ordered v7 out of order (many
//!   sources) or as generated (increasing milliseconds, random below); v1
//!   (the timestamp's low 32 bits first, so byte order is not time order;
//!   few machines: node and clock sequence repeat); COMB (time in the last
//!   6 bytes); SQL Server's NEWSEQUENTIALID (v1 with little-endian fields).
//! - Database columns: foreign keys (few distinct values, uniform or Zipf),
//!   a tenant prefix (16 tenants: the first 8 bytes take 16 values), nil
//!   UUIDs as defaults among v4.
//! - Order of the input as met in practice: sorted (a column read in key
//!   order), reversed (an export sorted the other way), nearly sorted (1 %
//!   swapped: a worst case of the radix path, a best case of quicksorts,
//!   the test of the detectors), 8 sorted runs
//!   (partitions sorted apart), all equal (a filter on one key, then a sort).
//! - Other 128-bit keys: Decimal128 amounts (sign flipped), IPv6 addresses,
//!   128-bit hashes, composite keys of two 64-bit columns (tenant first),
//!   nanosecond timestamps beyond 2^64, 3D Morton codes of grouped points.

use super::int128_extra::extra_u128 as x;
use rand::RngExt;
use rayon::prelude::*;

/// Bytes per GUID.
pub const GUID_BYTES: usize = 16;

/// The keys as big-endian bytes, one after the other.
pub fn to_bytes(keys: &[u128]) -> Vec<u8> {
    let mut out = vec![0u8; keys.len() * GUID_BYTES];
    out.par_chunks_mut(GUID_BYTES)
        .zip(keys.par_iter())
        .for_each(|(b, k)| b.copy_from_slice(&k.to_be_bytes()));
    out
}

/// Random v4 keys (version and variant bits set).
fn v4_keys(size: usize) -> Vec<u128> { x::uuid_v4(size) }

/// A UUID v1: 60-bit timestamp (100 ns ticks) split as time_low (32 bits,
/// first), time_mid (16), version 1 and time_hi (12); variant, 14-bit clock
/// sequence and 48-bit node.
fn v1_key(ticks: u64, clock: u16, node: u64) -> u128 {
    let low = (ticks & 0xFFFF_FFFF) as u128;
    let mid = ((ticks >> 32) & 0xFFFF) as u128;
    let hi = ((ticks >> 48) & 0x0FFF) as u128;
    (low << 96)
        | (mid << 80)
        | (0x1 << 76)
        | (hi << 64)
        | (0x2 << 62)
        | (((clock & 0x3FFF) as u128) << 48)
        | (node & 0xFFFF_FFFF_FFFF) as u128
}

pub fn uuid_v4(size: usize) -> Vec<u8> { to_bytes(&v4_keys(size)) }
pub fn uuid_v7(size: usize) -> Vec<u8> { to_bytes(&x::uuid_v7(size)) }
pub fn uuid_v7_asc(size: usize) -> Vec<u8> { to_bytes(&x::uuid_v7_sorted(size)) }

/// UUID v1 from 4 machines (node and clock sequence fixed per machine), one
/// id every 10 ticks (1 µs) per machine, interleaved.
pub fn uuid_v1(size: usize) -> Vec<u8> {
    let mut rng = crate::generators::rng();
    let machines: Vec<(u16, u64)> = (0..4).map(|_| (rng.random(), rng.random())).collect();
    let start: u64 = 0x01EE_0000_0000_0000; // 2023, in 100 ns ticks since 1582
    let keys: Vec<u128> = (0..size)
        .map(|i| {
            let (clock, node) = machines[i % 4];
            v1_key(start + (i / 4) as u64 * 10 + rng.random_range(0..10), clock, node)
        })
        .collect();
    to_bytes(&keys)
}

/// "COMB" GUIDs (NHibernate, EF Core's sequential GUIDs): 10 random bytes,
/// then a 6-byte timestamp (one tick per id) in the last bytes, where SQL
/// Server's order looks first; in byte order the head is random.
pub fn comb(size: usize) -> Vec<u8> {
    let start: u128 = 0x0000_0190_0000_0000;
    let keys: Vec<u128> = v4_keys(size)
        .into_par_iter()
        .enumerate()
        .map(|(i, k)| (k & !((1u128 << 48) - 1)) | ((start + i as u128) & ((1 << 48) - 1)))
        .collect();
    to_bytes(&keys)
}

/// SQL Server's NEWSEQUENTIALID (Windows UuidCreateSequential): a v1 UUID
/// of one machine, one tick per id, its first three fields stored
/// little-endian, so the byte order cycles on the lowest byte first.
pub fn sql_sequential(size: usize) -> Vec<u8> {
    let mut rng = crate::generators::rng();
    let (clock, node): (u16, u64) = (rng.random(), rng.random());
    let start: u64 = 0x01EE_0000_0000_0000;
    let keys: Vec<u128> = (0..size)
        .into_par_iter()
        .map(|i| {
            let b = v1_key(start + i as u64, clock, node).to_be_bytes();
            let mut s = b;
            s[0..4].copy_from_slice(&[b[3], b[2], b[1], b[0]]);
            s[4..6].copy_from_slice(&[b[5], b[4]]);
            s[6..8].copy_from_slice(&[b[7], b[6]]);
            u128::from_be_bytes(s)
        })
        .collect();
    to_bytes(&keys)
}

/// 8 sorted runs of v4 keys one after the other (partitions sorted apart).
pub fn runs8(size: usize) -> Vec<u8> {
    let mut k = v4_keys(size);
    let run = size.div_ceil(8).max(1);
    for c in k.chunks_mut(run) {
        c.sort_unstable();
    }
    to_bytes(&k)
}

/// Decimal128 amounts (cents, up to +-10^12 units, 5 % negative), the sign
/// bit flipped so that byte order is numeric order.
pub fn decimal128(size: usize) -> Vec<u8> {
    let keys: Vec<u128> = (0..size)
        .into_par_iter()
        .map(|_| {
            let mut rng = crate::generators::rng();
            let v = rng.random_range(0..100_000_000_000_000i128);
            let v = if rng.random_range(0..20) == 0 { -v } else { v };
            (v as u128) ^ (1 << 127)
        })
        .collect();
    to_bytes(&keys)
}

/// IPv6 addresses: 1024 /48 prefixes, a small subnet, random interface ids.
pub fn ipv6(size: usize) -> Vec<u8> { to_bytes(&x::ipv6(size)) }

/// 128-bit hashes (xxHash128, MurmurHash3, MD5): uniform.
pub fn hash128(size: usize) -> Vec<u8> {
    let keys: Vec<u128> =
        (0..size).into_par_iter().map(|_| crate::generators::rng().random::<u128>()).collect();
    to_bytes(&keys)
}

/// Composite keys (two 64-bit columns): 64 tenants above a random column.
pub fn composite(size: usize) -> Vec<u8> { to_bytes(&x::composite(size)) }

/// Nanosecond timestamps beyond 2^64 (after 2554, or a wider epoch),
/// increasing by about 1 us with local disorder.
pub fn stamps_wide(size: usize) -> Vec<u8> {
    let start: u128 = (1 << 70) + 123_456_789;
    let keys: Vec<u128> = (0..size)
        .into_par_iter()
        .map(|i| start + i as u128 * 1000 + crate::generators::rng().random_range(0..5000))
        .collect();
    to_bytes(&keys)
}

/// The bits of `v` (42 used) spread to every third position.
fn spread3(v: u64) -> u128 { (0..42).fold(0u128, |a, b| a | (((v >> b) & 1) as u128) << (3 * b)) }

/// Morton codes of 3D points (three 42-bit coordinates interleaved), the
/// points grouped around 64 centres.
pub fn morton3d(size: usize) -> Vec<u8> {
    let mut rng = crate::generators::rng();
    let mask = (1u64 << 42) - 1;
    let centres: Vec<[u64; 3]> = (0..64)
        .map(|_| {
            [rng.random::<u64>() & mask, rng.random::<u64>() & mask, rng.random::<u64>() & mask]
        })
        .collect();
    let keys: Vec<u128> = (0..size)
        .map(|_| {
            let c = centres[rng.random_range(0..64)];
            let p = c.map(|v| (v + rng.random_range(0..1u64 << 20)) & mask);
            spread3(p[0]) << 2 | spread3(p[1]) << 1 | spread3(p[2])
        })
        .collect();
    to_bytes(&keys)
}

/// Foreign keys: 1000 distinct v4 values, uniform.
pub fn fk_1000(size: usize) -> Vec<u8> {
    let values = v4_keys(1000.min(size.max(1)));
    let keys: Vec<u128> = (0..size)
        .into_par_iter()
        .map(|_| values[crate::generators::rng().random_range(0..values.len())])
        .collect();
    to_bytes(&keys)
}

/// Foreign keys: Zipf over 100 000 distinct v4 values (exponent 1).
pub fn fk_zipf(size: usize) -> Vec<u8> { to_bytes(&super::zipf(size, 100_000, || v4_keys(1)[0])) }

/// A tenant prefix: 16 tenants (first 8 bytes), a random v4 tail.
pub fn tenant16(size: usize) -> Vec<u8> {
    let tenants: Vec<u128> = (0..16).map(|_| crate::generators::rng().random::<u128>()).collect();
    let keys: Vec<u128> = v4_keys(size)
        .into_par_iter()
        .map(|k| {
            let t = tenants[crate::generators::rng().random_range(0..16)];
            (t & !((1u128 << 64) - 1)) | (k & ((1u128 << 64) - 1))
        })
        .collect();
    to_bytes(&keys)
}

/// 10 % nil UUIDs (defaults), the rest v4.
pub fn nil10(size: usize) -> Vec<u8> {
    let keys: Vec<u128> = v4_keys(size)
        .into_par_iter()
        .map(|k| if crate::generators::rng().random_range(0..10) == 0 { 0 } else { k })
        .collect();
    to_bytes(&keys)
}

pub fn asc(size: usize) -> Vec<u8> {
    let mut k = v4_keys(size);
    k.sort_unstable();
    to_bytes(&k)
}

pub fn desc(size: usize) -> Vec<u8> {
    let mut k = v4_keys(size);
    k.sort_unstable_by(|a, b| b.cmp(a));
    to_bytes(&k)
}

/// Sorted, then 1 % of the keys swapped at random.
pub fn almost_asc(size: usize) -> Vec<u8> {
    let mut k = v4_keys(size);
    k.sort_unstable();
    let mut rng = crate::generators::rng();
    for _ in 0..size / 100 {
        let (i, j) = (rng.random_range(0..size), rng.random_range(0..size));
        k.swap(i, j);
    }
    to_bytes(&k)
}

/// Reversed, then 1 % of the keys swapped at random.
pub fn almost_desc(size: usize) -> Vec<u8> {
    let mut k = v4_keys(size);
    k.sort_unstable_by(|a, b| b.cmp(a));
    let mut rng = crate::generators::rng();
    for _ in 0..size / 100 {
        let (i, j) = (rng.random_range(0..size), rng.random_range(0..size));
        k.swap(i, j);
    }
    to_bytes(&k)
}

pub fn equal(size: usize) -> Vec<u8> { to_bytes(&vec![v4_keys(1)[0]; size]) }

/// The GUID generators: each returns `16 * size` bytes.
pub fn generators() -> Vec<(&'static dyn Fn(usize) -> Vec<u8>, &'static str)> {
    vec![
        (&uuid_v4, "-- UUID v4    :"),
        (&uuid_v7, "-- UUID v7    :"),
        (&uuid_v7_asc, "-- UUID v7 asc:"),
        (&uuid_v1, "-- UUID v1    :"),
        (&comb, "-- COMB       :"),
        (&sql_sequential, "-- SQL seq    :"),
        (&fk_1000, "-- FK 1000    :"),
        (&fk_zipf, "-- FK Zipf    :"),
        (&tenant16, "-- Tenant 16  :"),
        (&nil10, "-- Nil 10%    :"),
        (&asc, "-- Asc        :"),
        (&desc, "-- Desc       :"),
        (&almost_asc, "-- Almost Asc :"),
        (&almost_desc, "-- Almost Desc:"),
        (&runs8, "-- Runs 8     :"),
        (&equal, "-- Equal      :"),
        (&decimal128, "-- Decimal128 :"),
        (&ipv6, "-- IPv6       :"),
        (&hash128, "-- Hash 128   :"),
        (&composite, "-- Composite  :"),
        (&stamps_wide, "-- Stamps wide:"),
        (&morton3d, "-- Morton 3D  :"),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every generator gives 16 bytes per key; byte order equals the order
    /// of the big-endian u128 keys.
    #[test]
    fn layout_and_order() {
        for (g, name) in generators() {
            let b = g(1000);
            assert_eq!(b.len(), 1000 * GUID_BYTES, "{name}");
        }
        let b = asc(1000);
        for w in b.chunks(GUID_BYTES).collect::<Vec<_>>().windows(2) {
            assert!(w[0] <= w[1]);
        }
        let k = 0x0123_4567_89AB_CDEF_0011_2233_4455_6677u128;
        assert_eq!(to_bytes(&[k])[0], 0x01);
        assert_eq!(v1_key(0x0FFF_FFFF_FFFF_FFFF, 0, 0) >> 76 & 0xF, 1);
    }
}
