//! Gargantua: a stable LSD radix sort, 8-bit digits, in place up to a
//! constant pool (the array plus `AUX_MAX` slots, whatever n).
//! Idea: slice-scrambled LSD (Liu, Arman, Loguinov, IEEE BigData, 2025).
//!
//! The array is cut into slots of K keys; a pass reads the slots of the
//! previous pass in order and appends each key to its bucket through a small
//! write-combining buffer per bucket; a bucket is a chain of slots popped
//! from a free stack, and an input slot goes back on that stack once read,
//! so the slots in use never exceed the keys' own plus a few partial ones per
//! bucket. The last pass knows each key's final position (prefix sums) and
//! writes output slice j into whatever slot it pops on first touch; a final
//! un-scramble moves the slices home (`unscramble`, by copies in this
//! version; page remapping later).
//!
//! First version: single thread, plain Rust (no SIMD, no prefetch), unsigned
//! keys (`digits::Key`). Not compiled for users (A/B and tests only).

mod digits;
mod place;
mod scatter;
mod slots;
mod split;
mod unscramble;

#[cfg(test)] mod tests;

pub(crate) use digits::Key;
use digits::{active_digits, histograms, BUCKETS};
use scatter::Scatter;
use slots::Slots;
use split::Chains;

/// Bytes of a slot: a multiple of every page size (4 KiB x86 / Windows ARM,
/// 16 KiB Apple) so the remapping version can move slots as whole pages; 16
/// KiB spreads the jump to the next slot (a hardware prefetch stream broken)
/// and the free stack's work over 4096 u32 keys. To measure from 4 to 64 KiB.
const SLOT_BYTES: usize = 16 << 10;

/// Bytes of a bucket's write-combining buffer: four staging lines (256
/// bytes), a burst of whole lines per flush. The 256 buffers take 64 KiB: within
/// the L1 of the Snapdragon X and Apple M, the L2 elsewhere. To measure
/// against one or two lines.
const WC_BYTES: usize = 4 * super::STAGING_LINE;

/// Auxiliary slots needed by any pass. At the moment a bucket pops a slot,
/// every slot in use holds K keys except: on the input side the last slot of
/// each previous bucket's chain (256) plus the slot being read (1); on the
/// output side at most two per bucket (512): a split bucket's last slot, or
/// in the last pass the slot holding a bucket's write frontier and the one
/// holding its last position (shared with the next bucket). So the slots in
/// use stay below n / K + 769, and the array's floor(n / K) slots plus 769
/// auxiliary ones always leave one free.
const AUX_MAX: usize = 3 * BUCKETS + 1;

/// Keys of a slot for key type `T` (a power of two for the primitive keys).
fn slot_keys<T>() -> usize { SLOT_BYTES / size_of::<T>() }

/// Keys of a bucket's write-combining buffer for key type `T`.
fn wc_keys<T>() -> usize { WC_BYTES / size_of::<T>() }

/// Auxiliary slots for n keys in slots of k: `AUX_MAX`, or fewer for small
/// arrays: every slot in use holds a key (but the one being read), so
/// n + 1 slots in all always suffice.
fn aux_slots(n: usize, k: usize) -> usize { AUX_MAX.min(n + 1 - n / k) }

/// Sorts `keys` (stable LSD; default slot and buffer sizes).
pub(crate) fn sort<T: Key>(keys: &mut [T]) { sort_with(keys, slot_keys::<T>(), wc_keys::<T>()) }

/// Sorts `keys` with slots of `k` keys and buffers of `w` keys (powers of
/// two, w <= k: a flush then never crosses a slot).
fn sort_with<T: Key>(keys: &mut [T], k: usize, w: usize) {
    assert!(k.is_power_of_two() && w.is_power_of_two() && w <= k, "gargantua: k {} w {}", k, w);
    let n = keys.len();
    if n < 2 {
        return;
    }
    assert!(n / k + AUX_MAX < u32::MAX as usize, "gargantua: too many slots");
    let hist = histograms(keys);
    let digits = active_digits(&hist, n);
    let Some((&last, splits)) = digits.split_last() else { return };
    let mut slots = Slots::new(keys, k.trailing_zeros(), aux_slots(n, k));
    let mut sc = Scatter::new(w.trailing_zeros());
    let mut cur = Chains { lists: vec![slots.first_chain()] };
    let mut counts = vec![n];
    let mut next = Chains::new();
    for &b in splits {
        split::split_pass(&cur.lists, &counts, 8 * b as u32, &mut sc, &mut slots, &mut next);
        std::mem::swap(&mut cur, &mut next);
        counts = hist[b].to_vec();
    }
    let shift = 8 * last as u32;
    let mut src = place::place_pass(&cur.lists, &counts, shift, &hist[last], &mut sc, &mut slots);
    #[cfg(feature = "ab")]
    let t = std::time::Instant::now();
    unscramble::unscramble(&mut slots, &mut src);
    #[cfg(feature = "ab")]
    UNSCRAMBLE_NS.store(t.elapsed().as_nanos() as u64, std::sync::atomic::Ordering::Relaxed);
}

/// Dev only (feature `ab`): the time of the last sort's un-scramble, in ns (the part the page
/// remapping is meant to remove), read by `ab_gargantua_unscramble_ns`.
#[cfg(feature = "ab")]
pub(crate) static UNSCRAMBLE_NS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
