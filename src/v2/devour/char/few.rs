// Part of the `char` macro body (`mod.rs`), included there: Few values and a dominant value: the vote on 16 keys, the 4-value sorts.
// Not a module of its own: it sees the module header of the macro
// (imports, `Key`, the engines' aliases) and the other parts.

/// One dominant value with a long tail of distinct values (Sparse)
/// on 16 sample keys: the majority vote, its count at least 8 and
/// no other value 3 times or more (FakeZipf repeats a second value:
/// left to `few`). The full `dominant` on the 64 keys cost up to
/// 0.8 ns per key at 250 keys.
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

/// At most 4 distinct values on the sample (Binary, Few 4): each key
/// compared with them in one pass (no branch per key), the keys
/// written back from the counts when they are all among them (else
/// nothing written). Port of the 16-bit `cheap_few`; idea of
/// blazing-radix (a sample proposes at most four keys, verified by a
/// full scan before any write).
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
    // u32 counters per block of 2^16 keys: twice the vector lanes
    // of usize ones (cold, Yes / No 10k-10M: Ryzen 0.50-0.88,
    // Surface 0.51-0.71, Haswell 0.53-0.95).
    for block in arr.chunks(1 << 16) {
        let mut b = [0u32; KN];
        for &x in block {
            for j in 0..KN {
                b[j] += (x == reps[j]) as u32;
            }
        }
        for j in 0..KN {
            c[j] += b[j] as usize;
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
