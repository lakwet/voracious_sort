// Part of the `char` macro body (`mod.rs`), included there: Small steps of the chain: the insertion of a short tail, the rollercoaster's size, the type's range, dense and few detectors (its detectors in `detectors/char.rs`).
// Not a module of its own: it sees the module header of the macro
// (imports, `Key`, the engines' aliases) and the other parts.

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

/// The rollercoaster from this size (the L2 bytes; for its memory, n instead of 2n).
fn roller_min() -> usize { budget(Budget::Roller32) }

// The range, dense and few detectors of this type, in module `detectors`.
int_detectors!(detectors, Key, u32, codec, codec, super::roller_min, runs);
