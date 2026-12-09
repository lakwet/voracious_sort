// Part of the `chain32` macro body (`mod.rs`), included there: Few values: the gate of `few` in the light chain, the dominant value set aside (dev).
// Not a module of its own: it sees the module header of the macro
// (imports, `Key`, the engines' aliases) and the other parts.

/// Whether the light chain tries `few`: below 512 keys when the
/// first 16 sample keys hold at most 6 values, from 512 always.
#[inline(always)]
fn few_gate(n: usize, distinct: usize) -> bool {
    distinct <= 6 || n >= 512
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
