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

/// Arrays beyond the sorting network.
#[inline(never)]
fn sort_large(arr: &mut [Key]) {
    let n = arr.len();
    chain! {
        "merge_small" if n <= MERGE_MAX => do { merge_sort(bits_of(arr), enc64, enc64) };
    }
    // Dev only (`ab_set_mid` 8): from `SEPARATE_MAX` to `MID_MAX`
    // keys the engine step at once, no order check either.
    if mid_mode() & 8 != 0 && n > SEPARATE_MAX && n <= MID_MAX {
        trace!("mid_bare");
        sort_chunk(bits_of(arr), &mut Vec::new());
        return;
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
    // The type's own steps after the order steps (f64: signed zeros,
    // integer values, the split by sign).
    if profile::hook(arr, true) {
        return;
    }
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
    // Dev only (feature `ab`, `ab_set_mid`): 1 up to `LIGHT_MAX`
    // keys, 2 from there to `MID_MAX`, the engine at once after
    // the order check (the detectors' cost, as a bound).
    let mid = mid_mode();
    if (mid & 1 != 0 && n <= LIGHT_MAX)
        || (mid & 2 != 0 && n > LIGHT_MAX && n <= MID_MAX)
    {
        trace!("mid_engine");
        sort_chunk(arr);
        return;
    }
    if n <= LIGHT_MAX && light_takes(arr, known) {
        light(arr, &sort_chunk);
        return;
    }
    path(arr, known, &detect, usize::MAX, &sort_chunk);
}
