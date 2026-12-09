// Part of the `chain32` macro body (`mod.rs`), included there: Few values and a dominant value: the vote on 16 keys, the dominant set aside, the 4-value sorts.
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

/// Whether the light chain tries `few`: below 512 keys when the
/// first 16 sample keys hold at most 6 values, from 512 always.
#[inline(always)]
fn few_gate(n: usize, distinct: usize) -> bool {
    distinct <= 6 || n >= 512
}

/// Dev only (feature `ab`): the majority vote of 16 sample keys.
#[cfg(feature = "ab")]
#[inline(always)]
fn vote16(s16: &[Key]) -> Key {
    let (mut v, mut votes) = (s16[0], 0usize);
    for &x in s16 {
        if votes == 0 {
            v = x;
        }
        votes = if x == v { votes + 1 } else { votes - 1 };
    }
    v
}

/// Dev only (feature `ab`): `v` set aside (one branchless pass:
/// the other keys compacted to the front), the others sorted by
/// the chain, then `v`'s block put back between the smaller and
/// the larger ones.
#[cfg(feature = "ab")]
fn dominant_aside(arr: &mut [Key], v: Key) {
    let n = arr.len();
    let mut r = 0;
    for j in 0..n {
        let x = arr[j];
        arr[r] = x;
        r += usize::from(x != v);
    }
    sort(&mut arr[..r]);
    let lt = arr[..r].partition_point(|&x| x < v);
    let c = n - r;
    arr.copy_within(lt..r, lt + c);
    arr[lt..lt + c].fill(v);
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
    #[cfg(feature = "ab")]
    if crate::v2::devour::AB_FEW4_FAST.load(std::sync::atomic::Ordering::Relaxed) {
        return few4_k32::<KN>(arr, reps);
    }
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

/// Dev only (feature `ab`): `few4_k` with 32-bit counters on the
/// keys' bits, 4 lanes per value (the 64-bit counters halve the
/// vector lanes; one counter per value chains its adds).
#[cfg(feature = "ab")]
#[inline(never)]
fn few4_k32<const KN: usize>(arr: &mut [Key], reps: &[Key; 4]) -> bool {
    let r: [u32; KN] = std::array::from_fn(|j| bits_of_one(reps[j]));
    let tot = {
        let bits: &[u32] = bits_of(arr);
        let mut c = [[0u32; 8]; KN];
        let (blocks, rest) = bits.as_chunks::<8>();
        for b in blocks {
            for j in 0..KN {
                for l in 0..8 {
                    c[j][l] += (b[l] == r[j]) as u32;
                }
            }
        }
        let mut tot = [0usize; KN];
        for j in 0..KN {
            tot[j] = c[j].iter().map(|&x| x as usize).sum::<usize>()
                + rest.iter().filter(|&&x| x == r[j]).count();
        }
        tot
    };
    if tot.iter().sum::<usize>() != arr.len() {
        return false;
    }
    let mut at = 0;
    for j in 0..KN {
        arr[at..at + tot[j]].fill(reps[j]);
        at += tot[j];
    }
    true
}
