//! Large arrays on one thread, with little memory beside them. The keys are cut into buckets by
//! the highest bits where they differ, without being counted first and without a second array.
//! A bucket is a list of blocks; a block of the array whose keys were all read takes the keys
//! of the next bucket in need. A bucket that fits the cache then goes from its blocks to its
//! place in the array, sorted on the way by one or two digits taken in its highest bits: about
//! as many values as keys, so the few keys left in disorder are neighbours. A larger bucket is
//! cut again, from its blocks. Unstable.
//!
//! - `blocks`: the blocks, their numbers, the lists;
//! - `split`: the keys sent to their buckets;
//! - `digit`: the bits of a digit, those that never vary left out;
//! - `float`: the digit of a key's magnitude;
//! - `bucket`: a bucket sorted to its place;
//! - `repair`: neighbours put in order.
//!
//! Idea: an MSD split that counts nothing (F5, Arman and Loguinov, 2026); blocks used again as
//! soon as they are read, put back once (Clausecker and Schintke, 2026); one digit as wide as
//! the bucket, then a repair between neighbours (tessera-order 0.2.0, Liao, 2026).

mod blocks;
mod bucket;
mod cut;
mod digit;
mod float;
mod repair;
mod split;
#[cfg(test)] mod tests;

use super::micro::{self, OVER};
use blocks::Space;

/// The most 64-bit keys that the networks sort at once, when they may be compared as floats: they
/// differ in the bits of `low` only.
fn most64(low: u64) -> usize {
    match low >> micro::LOW {
        // Miri does not know NEON's minimum of floats.
        0 if cfg!(all(miri, target_arch = "aarch64")) => 0,
        0 => micro::most64(),
        _ => 0,
    }
}

/// A key: its bits in an unsigned word whose order is the keys' order.
pub(crate) trait Word: Copy + 'static {
    const BITS: u32;
    /// The logarithm of the keys that a small sort gets, half of them on average at least.
    const FEW_LOG: u32;
    fn wide(self) -> u64;
    /// The key of these bits.
    fn narrow(bits: u64) -> Self;
    /// Whether it comes after `other`.
    fn after(self, other: Self) -> bool;
    /// The most keys that the SIMD networks of this processor sort, when they differ in the bits of
    /// `low` only; 0: it has none for them.
    fn nets(low: u64) -> usize;
    /// Sorts by these networks the `n` keys (1 to `nets`) at `from`, to `to`.
    ///
    /// # Safety
    /// `OVER` keys more may be read at `from`, and written at `to`: what is there is lost.
    unsafe fn sort_by_nets(from: *const Self, to: *mut Self, n: usize, low: u64);
    /// Sorts so the `n` keys at `from` in `1 << levels` blocks, then merges them: true, to `from`;
    /// false, to `to`.
    ///
    /// # Safety
    /// `nets(low) << levels` places at `from` and at `to`, `n` at most, and `OVER` more at `to`.
    unsafe fn sort_by_blocks(
        from: *mut Self,
        to: *mut Self,
        n: usize,
        levels: u32,
        low: u64,
    ) -> bool;
}
macro_rules! words {
    ($($t:ty as $u:ty: $wide:expr, $narrow:expr, $after:expr, $nets:expr, $sort:expr,
        $blocks:expr;)*) => {$(
        impl Word for $t {
            const BITS: u32 = <$u>::BITS;
            // A register holds twice as many keys of 32 bits.
            const FEW_LOG: u32 = if <$u>::BITS == 32 { 6 } else { 5 };
            #[inline(always)]
            fn wide(self) -> u64 { u64::from($wide(self)) }
            #[inline(always)]
            fn narrow(bits: u64) -> Self { $narrow(bits as $u) }
            #[inline(always)]
            fn after(self, other: Self) -> bool { $after(&self, &other) }
            #[inline]
            fn nets(low: u64) -> usize { $nets(low) }
            #[inline]
            unsafe fn sort_by_nets(from: *const Self, to: *mut Self, n: usize, low: u64) {
                // SAFETY: the caller's.
                unsafe { $sort(from.cast(), to.cast(), n, low) }
            }
            #[inline]
            unsafe fn sort_by_blocks(
                from: *mut Self,
                to: *mut Self,
                n: usize,
                levels: u32,
                low: u64,
            ) -> bool {
                // SAFETY: the caller's.
                unsafe { $blocks(from.cast(), to.cast(), n, levels, low) }
            }
        }
    )*};
}
words!(
    u32 as u32: |k| k, |bits| bits, u32::gt, |_| micro::most32(), sort32::<0>,
        blocks32::<0>;
    i32 as u32: |k: i32| k as u32 ^ 1 << 31, |bits| (bits ^ 1 << 31) as i32, i32::gt,
        |_| micro::most32(), sort32::<{ 1 << 31 }>, blocks32::<{ 1 << 31 }>;
    u64 as u64: |k| k, |bits| bits, u64::gt, most64, micro::sort_to64,
        micro::by_blocks64;
    // The sign bit is one that the keys share.
    i64 as u64: |k: i64| k as u64 ^ 1 << 63, |bits| (bits ^ 1 << 63) as i64, i64::gt,
        most64, micro::sort_to64, micro::by_blocks64;
);

/// `Word::sort_by_nets`, for 32 bits, `FLIP` those that the keys are compared without.
unsafe fn sort32<const FLIP: u32>(from: *const u32, to: *mut u32, n: usize, _: u64) {
    // SAFETY: the caller's.
    unsafe { micro::sort_to32(from, to, n, FLIP) }
}

/// `Word::sort_by_blocks`, for 32 bits, as `sort32`.
unsafe fn blocks32<const FLIP: u32>(
    from: *mut u32,
    to: *mut u32,
    n: usize,
    levels: u32,
    _: u64,
) -> bool {
    // SAFETY: the caller's.
    unsafe { micro::by_blocks32(from, to, n, levels, FLIP) }
}

/// The sizes of a sort.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Plan {
    /// Bytes of a block, a power of two.
    pub(crate) block: usize,
    /// Bytes of the largest bucket sorted from its blocks to its place.
    pub(crate) finish: usize,
    /// Keys of a bucket aimed at.
    pub(crate) aim: usize,
    /// The most bits of a split.
    pub(crate) most: u32,
    /// The most bits of the one digit of a bucket; over it, two digits.
    pub(crate) widest: u32,
    /// Few keys: a split looks at fewer of them, and may make fewer buckets.
    pub(crate) few: bool,
}

impl Plan {
    /// The sizes for `bytes` of keys. `finish`: the largest bucket sorted at once, a share of the
    /// cache (`cache::bucket_bytes`).
    ///
    /// 256 buckets at first: twice as many cost a third more. So 512 only when the first buckets
    /// are then small enough, and not with 256: a second cut costs still more.
    pub(crate) fn of(bytes: usize, finish: usize) -> Self {
        let most = if bytes >> 8 > finish && bytes >> 9 <= finish { 9 } else { 8 };
        Self { block: 16 << 10, finish, aim: 40_000, most, widest: 12, few: false }
    }
}

/// Few 64-bit keys, in buckets that the L1 holds, whose split takes little memory. Beside an array
/// whose pages would all be new, against the DLSD with such a buffer (Ryzen 9 3950X, random keys):
/// 20 000 to 200 000 of them 4.5 to 5.3 ns each against 6.5 to 6.8. Buckets of 2000 keys: 1.15 of
/// the time; of 8000, an exponential law takes twice as much.
const FEW: Plan =
    Plan { block: 4 << 10, finish: 64_000, aim: 4000, most: 8, widest: 12, few: true };

/// The fewest keys that `few` pays for: five of its buckets. At 17 000 it was ahead of the DLSD on
/// half the shapes.
pub(crate) const FEW_FROM: usize = 5 * FEW.aim;

/// Sorts `keys` with little memory beside them, which is not worth it when a buffer as large as the
/// array costs nothing (`cache::fresh`).
pub(crate) fn few<T: Word>(keys: &mut [T]) { sort_with(keys, FEW) }

/// Whether to run the loops of the engine compiled for the shifts by a register in one step (BMI2;
/// three before). Core Ultra 185H, a million keys: 0.87 of the time (`u32`), 0.95 (`u64`), level at
/// ten million; Ryzen 9 3950X, whose shifts were quick already: 1.02 to 1.05, so on Intel only.
#[cfg(target_arch = "x86_64")]
#[inline]
fn recent_cpu() -> bool {
    x86_detected!("bmi1") && x86_detected!("bmi2") && crate::engines::vendor::intel()
}

/// The bits that vary among `keys` (the OR of their XORs with the first), read until they all
/// do: a few keys at random are enough.
fn varying<T: Word>(keys: &[T]) -> u64 {
    let Some(first) = keys.first() else { return 0 };
    let (first, all) = (first.wide(), u64::MAX >> (u64::BITS - T::BITS));
    let mut vary = 0;
    for keys in keys.chunks(1024) {
        vary = keys.iter().fold(vary, |vary, k| vary | (k.wide() ^ first));
        if vary == all {
            break;
        }
    }
    vary
}

/// The bits that only repeat the highest one that varies, the other way round: right under it, in
/// every key. Such are those of the small numbers on both sides of zero, where every bit turns over
/// between -1 and 0. A digit made of them would tell the highest bit again and again.
fn repeated<T: Word>(keys: &[T], vary: u64) -> u64 {
    let high = u64::BITS - 1 - vary.leading_zeros();
    let under = (1 << high) - 1;
    // Under the highest bit, what is not its contrary.
    let own = |all, key: u64| all | (key ^ (key >> high & 1).wrapping_sub(1));
    // The bits of `under` over the highest of these.
    let over = |all: u64| {
        let own = all & under;
        under & !(u64::MAX.checked_shr(own.leading_zeros()).unwrap_or(0))
    };
    let step = (keys.len() / 64).max(1);
    match over(keys.iter().step_by(step).fold(0, |all, k| own(all, k.wide()))).count_ones() {
        // Not worth a read of the keys.
        0..=3 => 0,
        _ => over(keys.iter().fold(0, |all, k| own(all, k.wide()))),
    }
}

/// Sorts `keys`, made for large arrays whose order nothing tells (the detectors come first);
/// `finish`: see `Plan::of`.
pub(crate) fn sort<T: Word>(keys: &mut [T], finish: usize) {
    sort_with(keys, Plan::of(size_of_val(keys), finish))
}

/// The fewest 32-bit integers for which this engine beats those that read an array of `cache`
/// bytes, the largest cache, several times: once and a half what it holds. Against them, all
/// shapes, faster / level / slower: Snapdragon X (12 MiB) 3 million `u32` 19 / 28 / 2, 10 million
/// 17 / 31 / 1; Core Ultra 185H (24 MiB) 3 million 17 / 25 / 7, 10 million 17 / 27 / 5, 100 million
/// 10 / 2 / 1 (random keys 0.75 of the time). Never with a small L2 (i5-4690K, 256 KiB: level at
/// best, 100 million random keys 1.2). With large pages too (Apple M2, L2 of 16 MiB): 5 million 15
/// / 30 / 4, 30 million 12 / 35 / 2, keys in clusters 1.4 of the time.
pub(crate) fn from_32(cache: usize, small_l2: bool) -> usize {
    match small_l2 {
        true => usize::MAX,
        false => cache / 2 * 3 / size_of::<u32>(),
    }
}

/// Times the keys aimed at in a bucket, up to which `one_bucket` pays (Snapdragon X, keys in
/// packets, against the LSD of the whole key: 10 000 to 100 000 keys 0.74 to 0.89 of the time, 200
/// 000 level or more).
const ALONE: usize = 3;

/// The most keys that `one_bucket` takes.
pub(crate) fn one_bucket_most() -> usize { ALONE * Plan::of(0, 1).aim }

/// Sorts `keys`, few enough for the cache, as one bucket: for keys in packets far from one another.
/// One digit sends each packet apart, then each is sorted on its own bits.
pub(crate) fn one_bucket<T: Word>(keys: &mut [T]) {
    let vary = varying(keys);
    if vary == 0 {
        return;
    }
    let again = repeated(keys, vary);
    Space::new(keys, Plan::of(0, usize::MAX)).sort_alone(vary & !again, again != 0);
}

/// As `sort`, with these sizes.
pub(crate) fn sort_with<T: Word>(keys: &mut [T], plan: Plan) {
    let vary = varying(keys);
    if vary == 0 {
        return;
    }
    let vary = vary & !repeated(keys, vary);
    let mut space = Space::new(keys, plan);
    let lists = space.split_array(vary);
    space.sort_lists(lists, 0, vary);
}
