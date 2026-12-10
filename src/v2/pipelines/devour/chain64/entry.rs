// Part of the `chain64` macro body (`mod.rs`), included there: The entry: sort and the large arrays.
// Not a module of its own: it sees the module header of the macro
// (imports, `Key`, the engines' aliases) and the other parts.

/// Sorts `arr`: a sorting network up to `NETWORK_MAX` keys, else
/// the chain.
pub(crate) fn sort(arr: &mut [Key]) {
    if arr.len() <= NETWORK_MAX {
        trace!("network");
        network_sort(bits_of(arr), enc64, enc64);
    } else {
        sort_large(arr);
    }
}

/// Arrays beyond the sorting network.
#[inline(never)]
fn sort_large(arr: &mut [Key]) {
    let n = arr.len();
    chain! {
        "merge_small" if n <= MERGE_MAX => do { merge_sort(bits_of(arr), enc64, enc64) };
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
    chain! {
        "std_small" if n <= SMALL => do { arr.sort_unstable() };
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
    path(arr, known, &detect, &sort_chunk);
}
