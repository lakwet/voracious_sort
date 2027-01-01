// Part of the `chain64` macro body (`mod.rs`), included there: The entry: sort and the large
// arrays.
// Not a module of its own: it sees the module header of the macro
// (imports, `Key`, the engines' aliases) and the other parts.

/// Sorts `arr`: a sorting network up to `NETWORK_MAX` keys, else
/// the chain.
pub(crate) fn sort(arr: &mut [Key]) {
    if arr.len() > NETWORK_MAX {
        sort_large(arr);
    } else if !tiny(arr) {
        trace!("network");
        network_sort(bits_of(arr), enc64, enc64);
    }
}

/// The chain of the large arrays with `engine` in place of its own engines (which
/// take a buffer as large as the array): the order steps, the type's own ones, the
/// detectors, the runs merged.
#[allow(dead_code)] // the 32-bit and 64-bit types that need it only
pub(crate) fn sort_with(arr: &mut [Key], engine: &dyn Fn(&mut [Key])) {
    sort_merging(arr, usize::MAX, engine)
}

/// As `sort_with`, `engine` a sort on several threads: runs merged up to `most` levels only.
#[allow(dead_code)] // as `sort_with`
pub(crate) fn sort_merging(arr: &mut [Key], most: usize, engine: &dyn Fn(&mut [Key])) {
    if all_equal_xor(bits_of(arr)) {
        return;
    }
    let Err(known) = presorted64(arr) else { return };
    if !profile::hook(arr, false) {
        path(arr, known, &detect, most, engine);
    }
}

/// The blocks sorted by the networks then merged (`engines::tiny`): false, nothing done, when the
/// array is not small enough for them.
#[inline(always)]
fn tiny(arr: &mut [Key]) -> bool {
    let sorted = crate::engines::tiny::sort64(bits_of(arr), enc64, enc64);
    if sorted {
        trace!("tiny");
    }
    sorted
}

/// Arrays beyond the sorting network.
#[inline(never)]
fn sort_large(arr: &mut [Key]) {
    let n = arr.len();
    chain! {
        "merge_small" if n <= MERGE_MAX && !crate::engines::tiny::available() => do {
            merge_sort(bits_of(arr), enc64, enc64)
        };
    }
    // A constant array found by the OR of the XORs with the
    // first key, per block of `CONSTANT_BLOCK` (vectorised),
    // before the comparisons of `presorted`.
    if all_equal_xor(bits_of(arr)) {
        trace!("equal_xor");
        return;
    }
    let known = match presorted64(arr) {
        Ok(()) => {
            trace!("presorted");
            return;
        },
        Err(known) => known,
    };
    // A rise then a fall, a quarter of the keys each at least: one merge from both ends (a shorter
    // tail goes in by itself; random keys: `ascending_prefix` is a few keys).
    if n > crate::engines::tiny::block_64() && merge::quarters(arr, known.ascending_prefix) {
        trace!("organ");
        return;
    }
    // A sorted head of half the array: its tail first, then one merge (the whole path).
    let head = known.ascending_prefix >= n / 2;
    if (!head || n <= crate::engines::tiny::block_64()) && tiny(arr) {
        return;
    }
    // The type's own steps after the order steps (f64: signed zeros,
    // integer values, the split by sign).
    if profile::hook(arr, true) {
        return;
    }
    chain! {
        "std_small" if n <= SMALL && !head => do { arr.sort_unstable() };
    }
    if n <= SEPARATE_MAX {
        separate(arr, known);
        return;
    }
    let buffer = std::cell::RefCell::new(Vec::new());
    let sort_chunk =
        |chunk: &mut [Key]| sort_chunk(bits_of(chunk), &mut buffer.borrow_mut());
    if n <= LIGHT_MAX && light_takes(arr, known) {
        light(arr, &sort_chunk);
        return;
    }
    path(arr, known, &detect, usize::MAX, &sort_chunk);
}
