//! The un-scramble, by copies: output slice j moves to array slot j, the
//! head's and the tail's slices to the array's head and tail; on one thread (tests, dev
//! builds), `unscramble_mt` on several. The version with page remapping will
//! replace this file.
//!
//! `src[j]` is the slot holding slice j: a permutation's worth of array
//! slots plus some auxiliary ones. An array slot no slice comes from is free:
//! from it, a chain (fill it from its slice's slot, which frees that one,
//! and so on) ends at an auxiliary slot. The slices left then form pure
//! cycles among array slots, rotated through a free auxiliary slot.

#[cfg(any(test, feature = "ab"))] use super::slots::Slots;

/// Moves every output slice home (`src`: the slot of each).
#[cfg(any(test, feature = "ab"))]
pub(super) fn unscramble<T: Copy>(slots: &mut Slots<'_, T>, src: &[u32]) {
    let src = &mut slots.store_ends(src).to_vec();
    place_chains(slots, src);
    place_cycles(slots, src);
}

/// For each array slot, whether a slice still lives in it.
pub(super) fn sources(src: &[u32]) -> Vec<bool> {
    let mut used = vec![false; src.len()];
    for &s in src.iter().filter(|&&s| (s as usize) < src.len()) {
        used[s as usize] = true;
    }
    used
}

/// Fills every free array slot, following each chain to its auxiliary end.
#[cfg(any(test, feature = "ab"))]
pub(super) fn place_chains<T: Copy>(slots: &mut Slots<'_, T>, src: &mut [u32]) {
    let used = sources(src);
    for p in (0..src.len()).filter(|&p| !used[p]) {
        follow(slots, src, p);
    }
}

/// The chain from the free array slot `first`.
#[cfg(any(test, feature = "ab"))]
fn follow<T: Copy>(slots: &mut Slots<'_, T>, src: &mut [u32], first: usize) {
    let mut dst = first;
    loop {
        let s = src[dst];
        slots.copy_slot(s, dst as u32);
        src[dst] = dst as u32;
        if s as usize >= src.len() {
            return;
        }
        dst = s as usize;
    }
}

/// Rotates the cycles left (all auxiliary slots are free by then: the
/// first one is the temporary).
#[cfg(any(test, feature = "ab"))]
pub(super) fn place_cycles<T: Copy>(slots: &mut Slots<'_, T>, src: &mut [u32]) {
    let temp = src.len() as u32;
    for j in 0..src.len() {
        if src[j] as usize != j {
            rotate(slots, src, j, temp);
        }
    }
}

/// The cycle through array slot `first`.
#[cfg(any(test, feature = "ab"))]
fn rotate<T: Copy>(slots: &mut Slots<'_, T>, src: &mut [u32], first: usize, temp: u32) {
    slots.copy_slot(first as u32, temp);
    let mut dst = first;
    loop {
        let s = src[dst] as usize;
        src[dst] = dst as u32;
        if s == first {
            slots.copy_slot(temp, dst as u32);
            return;
        }
        slots.copy_slot(s as u32, dst as u32);
        dst = s;
    }
}
