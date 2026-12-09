// Part of the `chain32` macro body (`mod.rs`), included there: Small steps of the chain: few values on the sample, the probes, a sorted head with a short tail, the large keys to the DLSD, the equal tests (OR of the XORs), the type's detectors.
// Not a module of its own: it sees the module header of the macro
// (imports, `Key`, the engines' aliases) and the other parts.

/// `few` that also gives up on a heavy-hitter
/// sample: at most 8 values repeated and the values seen once
/// foreseeing more than `FEW_MAX` distinct values (their share of
/// the sample, times n: Heavy 4 at 1k-5k, whose failed counting
/// pass cost ~1.1 ns per key); then the library's counting pass.
fn few_sampled(values: &mut [Key], sample: &[Key; crate::v2::detectors::special::SAMPLE]) -> bool {
    use crate::v2::detectors::special::{FEW_BIG_MIN, FEW_MAX, FEW_MIN, FEW_TABLE, FEW_TABLE_BITS, SAMPLE};
    let n = values.len();
    if n < FEW_MIN || n > u32::MAX as usize {
        return false;
    }
    let hash = |v: Key| {
        ((bits_of_one(v) as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15) >> (64 - FEW_TABLE_BITS))
            as usize
    };
    let s = (n / 32).clamp(16, 256);
    let mut keys = [0 as Key; FEW_TABLE];
    let mut seen = [0u8; FEW_TABLE];
    let (mut distinct, mut once) = (0, 0usize);
    for i in 0..s as u64 {
        let v = if (i as usize) < SAMPLE {
            sample[i as usize]
        } else {
            values[(((i.wrapping_mul(0x9E37_79B9_7F4A_7C15) >> 32) * n as u64) >> 32) as usize]
        };
        let mut h = hash(v);
        while seen[h] != 0 && keys[h] != v {
            h = (h + 1) & (FEW_TABLE - 1);
        }
        // Values seen once, kept as the sample goes (no scan).
        match seen[h] {
            0 => {
                keys[h] = v;
                distinct += 1;
                once += 1;
                if distinct > s / 2 {
                    return false;
                }
            },
            1 => once -= 1,
            _ => {},
        }
        seen[h] = seen[h].saturating_add(1);
    }
    // A heavy-hitter shape: few values repeated (at most 8), the
    // rest seen once (Int 0..100 repeats dozens of values a little:
    // its singletons do not foresee a tail).
    if once * n > FEW_MAX * s && distinct - once <= 8 {
        return false;
    }
    if distinct > FEW_TABLE / 8 && n >= FEW_BIG_MIN {
        detectors::few_count::<{ crate::v2::detectors::special::FEW_TABLE_BIG }>(values)
    } else {
        detectors::few_count::<FEW_TABLE>(values)
    }
}

/// The key's bits as an unsigned value (the hash of `few`).
#[inline(always)]
fn bits_of_one(v: Key) -> u32 { v as u32 }

/// The 8 spread probes hold at most 4 values spanning at least n
/// (Few 4, Sparse; not a narrow range like Binary, left to the
/// range count): out at the 5th distinct value (random keys:
/// after about 5 reads; the full fold cost 2 % at 500 keys on the
/// Haswell).
#[inline]
fn few_probes(b: &[u32]) -> bool {
    let n = b.len();
    let mut vals = [0u32; 4];
    let mut k = 0;
    for i in 0..8 {
        let e = codec(b[i * (n - 1) / 7]);
        if !vals[..k].contains(&e) {
            if k == 4 {
                return false;
            }
            vals[k] = e;
            k += 1;
        }
    }
    let (lo, hi) = vals[..k].iter().fold((u32::MAX, 0), |(l, h), &e| (l.min(e), h.max(e)));
    (hi - lo) as usize >= n
}

/// A sorted head `arr[..p]` of at least half the array and a tail
/// of at most `TAIL_INSERT_MAX` keys: the tail sorted, then
/// inserted key by key; `false`: nothing done.
fn order_tail(arr: &mut [Key], known: Unsorted) -> bool {
    let (n, p) = (arr.len(), known.ascending_prefix);
    if p < n / 2 || p >= n {
        return false;
    }
    let tail = &mut arr[p..];
    if tail.len() <= TAIL_INSERT_MAX {
        if presorted(tail).is_err() {
            tail.sort_unstable();
        }
        trace!("order_insert");
        insert_tail(arr, p);
        return true;
    }
    false
}


/// Beyond `DLSD_MAX` keys (the LSD's range): `key - min` within
/// `BIG_BITS` on 256 spread keys (one bit of margin) → the DLSD;
/// `true` when the keys are sorted.
fn big_to_dlsd(bits: &mut [u32]) -> bool {
    if crate::v2::cache::old_intel() {
        return false;
    }
    let step = bits.len() / 256;
    let (lo, hi) = (0..256).fold((u32::MAX, 0u32), |(l, h), i| {
        let e = codec(bits[i * step]);
        (l.min(e), h.max(e))
    });
    if 32 - (hi - lo).leading_zeros() + 1 > big_bits() {
        return false;
    }
    st_eng::dlsd(bits);
    true
}


/// `arr[..p]` and `arr[p..]` sorted: each tail key, from the first,
/// moved into place in the sorted part before it.
fn insert_tail(arr: &mut [Key], p: usize) {
    for i in p..arr.len() {
        let v = arr[i];
        let at = arr[..i].partition_point(|&x| x <= v);
        arr.copy_within(at..i, at + 1);
        arr[at] = v;
    }
}

/// Every key equal to the first (ends and middle checked first).
#[inline]
fn all_equal_xor(b: &[u32]) -> bool {
    let (n, f) = (b.len(), b[0]);
    if b[n - 1] != f || b[n / 2] != f {
        return false;
    }
    #[cfg(feature = "ab")]
    if crate::v2::devour::AB_EQ_MODE.load(std::sync::atomic::Ordering::Relaxed) == 1 {
        return all_equal_wide(b, f);
    }
    let (blocks, rest) = b.as_chunks::<256>();
    for block in blocks {
        if block.iter().fold(0, |a, &v| a | (v ^ f)) != 0 {
            return false;
        }
    }
    rest.iter().fold(0, |a, &v| a | (v ^ f)) == 0
}

/// Dev only (feature `ab`): `all_equal_xor` with 16 independent
/// accumulators (4 NEON / 2 AVX2 registers: the single
/// accumulator's OR chain read 40 KB in 600 ns, blazing 360 ns).
#[cfg(feature = "ab")]
#[inline(always)]
fn all_equal_wide(b: &[u32], f: u32) -> bool {
    let (blocks, rest) = b.as_chunks::<256>();
    for block in blocks {
        let mut acc = [0u32; 16];
        for c in block.as_chunks::<16>().0 {
            for j in 0..16 {
                acc[j] |= c[j] ^ f;
            }
        }
        if acc.iter().fold(0, |a, &v| a | v) != 0 {
            return false;
        }
    }
    rest.iter().fold(0, |a, &v| a | (v ^ f)) == 0
}

/// The rollercoaster from this size (the L2 bytes; for its memory, n instead of 2n).
fn roller_min() -> usize { budget(Budget::Roller32) }

// The range, dense and few detectors of this type, in module `detectors`.
int_detectors!(detectors, Key, u32, codec, codec, super::roller_min);
