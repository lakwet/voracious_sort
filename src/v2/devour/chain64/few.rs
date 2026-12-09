// Part of the `chain64` macro body (`mod.rs`), included there: The equal and order tests, few values and a dominant value, the detectors of the larger arrays.
// Not a module of its own: it sees the module header of the macro
// (imports, `Key`, the engines' aliases) and the other parts.

/// Every key equal to the first (ends and middle checked first),
/// the XOR with the first key ORed per block of `CONSTANT_BLOCK`
/// (vectorised; a 64-bit `==` is no SSE2 instruction). Cold Equal
/// 10k-10M against the comparisons of `presorted`: Ryzen
/// 0.76-0.87, level with the fastest rival; Haswell 0.88-0.92
/// from 600k.
#[inline]
fn all_equal_xor(b: &[u64]) -> bool {
    let (n, f) = (b.len(), b[0]);
    if b[n - 1] != f || b[n / 2] != f {
        return false;
    }
    let (blocks, rest) = b.as_chunks::<CONSTANT_BLOCK>();
    for block in blocks {
        if block.iter().fold(0, |a, &v| a | (v ^ f)) != 0 {
            return false;
        }
    }
    rest.iter().fold(0, |a, &v| a | (v ^ f)) == 0
}

/// `presorted` for 64-bit keys. On ARM its ordered scans by blocks
/// of 16 pairs (Surface cold Asc 500-50k 0.65-0.95, Desc
/// 0.81-0.95; x86 keeps 32: 16 neutral on the Ryzen, Asc
/// 1.13-1.26 on the Haswell). A descending array reversed and
/// checked in one pass instead of two, in explicit SIMD, where
/// `fused_desc_64` says (x86 AVX2 always, ARM beyond 512 KiB).
#[inline(always)]
fn presorted64(arr: &mut [Key]) -> Result<(), Unsorted> {
    let fused = crate::v2::detectors::inspect::presorted::fused_desc_64(arr.len());
    if cfg!(target_arch = "aarch64") {
        if fused {
            presorted_by::<16, 3, Key>(arr)
        } else {
            presorted_by::<16, 0, Key>(arr)
        }
    } else if fused {
        presorted_by::<32, 3, Key>(arr)
    } else {
        presorted(arr)
    }
}

/// One dominant value with a long tail of distinct values on 16
/// sample keys: the majority vote, its count at least 8 and no
/// other value 3 times or more.
#[inline(always)]
fn dominant16(s16: &[Key]) -> bool {
    let (mut v, mut votes) = (s16[0], 0usize);
    for &x in s16 {
        if votes == 0 {
            v = x;
        }
        votes = if x == v { votes + 1 } else { votes - 1 };
    }
    let count = |u: Key| s16.iter().filter(|&&x| x == u).count();
    count(v) >= 8 && s16.iter().all(|&u| u == v || count(u) < 3)
}

/// Distinct values among the first 16 sample keys.
#[inline(always)]
fn distinct16(sample: &[Key]) -> usize {
    let mut distinct = 0;
    for i in 0..16 {
        distinct += !sample[..i].contains(&sample[i]) as usize;
    }
    distinct
}

/// At most 4 distinct values on the sample (Binary, Few 4): each
/// key compared with them in one pass, the keys written back from
/// the counts when they are all among them (else nothing written).
fn few4(arr: &mut [Key], sample: &[Key]) -> bool {
    let mut reps = [sample[0]; 4];
    let mut k = 1;
    for &v in &sample[1..] {
        if !reps[..k].contains(&v) {
            if k == 4 {
                return false;
            }
            reps[k] = v;
            k += 1;
        }
    }
    reps[..k].sort_unstable();
    match k {
        1 => few4_k::<1>(arr, &reps),
        2 => few4_k::<2>(arr, &reps),
        3 => few4_k::<3>(arr, &reps),
        _ => few4_k::<4>(arr, &reps),
    }
}

fn few4_k<const KN: usize>(arr: &mut [Key], reps: &[Key; 4]) -> bool {
    let mut c = [0usize; KN];
    for &x in arr.iter() {
        for j in 0..KN {
            c[j] += (x == reps[j]) as usize;
        }
    }
    if c.iter().sum::<usize>() != arr.len() {
        return false;
    }
    let mut at = 0;
    for j in 0..KN {
        arr[at..at + c[j]].fill(reps[j]);
        at += c[j];
    }
    true
}

/// The detectors, on one spread sample (sorted once, only when the
/// detectors that need it in order are reached). `equal_pairs`:
/// equal pairs among the probes of the near-sorted repair.
fn detect(arr: &mut [Key], equal_pairs: usize) -> bool {
    let mut sample = spread(arr);
    chain! {
        return true;
        // ARM: at most 4 values counted by comparisons first
        // (Surface cold 10k-1M: Binary 0.51-0.68, Few 4 0.56-0.71;
        // the Ryzen's range count is faster: 1.22-1.43 there).
        "few4" if cfg!(target_arch = "aarch64") => try few4(arr, &sample);
        "range" => try detectors::range(arr, &sample);
        "plateaus" => try plateaus(arr, equal_pairs);
        // One dominant value among spread ones, short array: the
        // std partition settles the keys equal to its pivot in one
        // pass.
        "dominant" if arr.len() < DENSE_MIN
            && dominant(&sample, |x, y| x == y)
            => do { arr.sort_unstable() };
        "few" => try detectors::few(arr, &sample);
    }
    // Heavy keys and dense ranges: the sample in order.
    if arr.len() < HEAVY_MIN
        || (arr.len() < DENSE_MIN && !may_be_heavy(&sample, |x, y| x == y))
    {
        return false;
    }
    sample.sort_unstable();
    chain! {
        return true;
        "heavy" => try heavy_sorted_by(
            arr,
            &sample,
            HEAVY_MIN,
            &|r: &mut [Key]| sort(r),
            |x, y| x == y,
            |x, y| x < y,
        );
        "dense" if arr.len() >= DENSE_MIN => try detectors::dense(arr, &sample);
    }
    false
}
