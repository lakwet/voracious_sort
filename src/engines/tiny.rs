//! Arrays from two keys to a few hundred, of 32 and 64 bits: blocks sorted by the networks
//! (`micro`), then merged two by two, whole registers at a time. Everything on the stack.
//!
//! The time is the same whatever the keys and their order. Before it, only what costs less to see
//! than to sort: keys already in order (the chains' first steps, here up to `ORDER_MAX` keys), and
//! few values or a narrow range, once there are more than a few blocks to merge.

use super::counting::{exact_count, exact_count_stack};
use super::micro;
use crate::pipelines::devour::keys::Key;
use std::convert::TryFrom;
use std::mem::MaybeUninit;

/// Blocks, as a power of two, up to which the merges beat the chains' other engines on uniform
/// keys: each level reads and writes every key once more, and a register of 64-bit keys holds half
/// as many. Snapdragon X (blocks of 112 and 56 keys) and Core Ultra 9 185H (128 and 64), against
/// the chains: 32 bits, 800 keys 0.96 and 0.69 of the time; 64 bits, 160 keys 0.85 and 0.80, 200
/// keys 1.05 and 0.85, 300 keys 1.41 and 1.29.
pub(crate) const BLOCKS_LOG_32: u32 = 3;
const BLOCKS_64: usize = if cfg!(target_arch = "aarch64") { 3 } else { 4 };

/// Up to these blocks, the keys are merged faster than few values or a narrow range are looked for.
pub(crate) const FEW_BLOCKS_LOG_32: u32 = 1;
const FEW_BLOCKS_LOG_64: u32 = 1;

/// Up to this many keys (the chains' first steps start over it), the order is looked at here; up to
/// a block for the floats, that their chains take later.
const ORDER_MAX: usize = super::small::NETWORK_MAX;

/// Bytes of a buffer: the most blocks of keys, and what the networks write past them. On whole
/// cache lines: a register written over two lines then read costs more, and the place of the stack
/// changes from one run to the next.
const ROOM: usize = (128 << BLOCKS_LOG_32) * size_of::<u32>() + 64;
const _: () = assert!(ROOM >= 64 * 4 * size_of::<u64>() + 128);
const _: () =
    assert!(micro::OVER * size_of::<u32>() <= 64 && micro::OVER * size_of::<u64>() <= 128);

#[repr(align(64))]
struct Room<const BYTES: usize>(MaybeUninit<[u8; BYTES]>);

/// `ROOM` for one block only: the stack grows by less than a page.
const ROOM_ONE: usize = 640;

/// Bytes read past the keys, at most: the last two registers of NEON.
const LAST_READ: usize = 32;

/// The most keys of `merged64`, and their room.
pub(crate) const MERGED_MOST: usize = 2048;
const ROOM_MERGED: usize = MERGED_MOST * size_of::<u64>() + 128;
const _: () =
    assert!(ROOM_ONE >= 128 * size_of::<u32>() + 64 && ROOM_ONE >= 64 * size_of::<u64>() + 128);

/// The bits of a key whose order is that of unsigned integers.
trait Bits: Key + Ord + std::ops::BitXor<Output = Self> {
    /// Fewest keys per value for which they are counted faster than sorted by blocks (Snapdragon X,
    /// 300 keys of 256 values: 32 bits 2.7 ns a key counted, 1.7 by blocks; 64 bits 3.1 and 3.4).
    const KEYS_PER_VALUE: usize;
    const ALL: Self;
    /// The most keys that the networks sort at once; 0: there are none on this CPU.
    fn at_once() -> usize;
    /// `other - self`, `usize::MAX` when it does not fit.
    fn distance(self, other: Self) -> usize;
    /// One of 64 places, by a product: near keys fall far from one another.
    fn place(self) -> u32;
    /// The smallest and the largest of `keys`, each with the bits of `flip` turned over, where a
    /// vector loop finds them; `None`: a loop over the keys.
    fn ends(_keys: &[Self], _flip: Self) -> Option<(Self, Self)> { None }
    /// What the networks are told of the keys: the bits in which they may differ, the lowest ones,
    /// when knowing them pays, else all (64 bits); those flipped to compare them, `flip` (32 bits).
    fn told(keys: &[Self], flip: Self) -> Self;
    /// Sorts one block, 1 to `at_once` keys.
    ///
    /// # Safety
    /// `micro::sort_to32` and `micro::sort_to64`.
    unsafe fn sort_to(from: *const Self, to: *mut Self, n: usize, low: Self);
    /// Sorts `1 << levels` blocks and merges them: true, to `from`; false, to `to`.
    ///
    /// # Safety
    /// `micro::by_blocks32` and `micro::by_blocks64`.
    unsafe fn by_blocks(from: *mut Self, to: *mut Self, n: usize, levels: u32, low: Self) -> bool;
}

impl Bits for u64 {
    const ALL: u64 = u64::MAX;
    const KEYS_PER_VALUE: usize = 1;
    #[inline]
    fn at_once() -> usize { micro::most64() }
    #[inline]
    fn distance(self, other: u64) -> usize { usize::try_from(other - self).unwrap_or(usize::MAX) }
    #[inline]
    fn place(self) -> u32 { (self.wrapping_mul(0x9E37_79B9_7F4A_7C15) >> 58) as u32 }
    #[inline(always)]
    fn ends(keys: &[u64], flip: u64) -> Option<(u64, u64)> {
        super::dlsd::min_max_u64_simd(keys, flip)
    }
    /// x86 compares and exchanges floats in two instructions, integers in five (Core Ultra 9 185H,
    /// 160 to 440 keys of at most 52 bits: 0.89 to 0.91 of the time); ARM needs three.
    #[inline]
    fn told(keys: &[u64], flip: u64) -> u64 {
        debug_assert!(flip == 0, "flipped by their encoding");
        if cfg!(not(target_arch = "x86_64")) {
            return u64::MAX;
        }
        let differ = keys.iter().fold(0, |bits, key| bits | key ^ keys[0]);
        u64::MAX.checked_shr(differ.leading_zeros()).unwrap_or(0)
    }
    #[inline]
    unsafe fn by_blocks(from: *mut u64, to: *mut u64, n: usize, levels: u32, low: u64) -> bool {
        // SAFETY: the caller's.
        unsafe { micro::by_blocks64(from, to, n, levels, low) }
    }
    #[inline]
    unsafe fn sort_to(from: *const u64, to: *mut u64, n: usize, low: u64) {
        // SAFETY: the caller's.
        unsafe { micro::sort_to64(from, to, n, low) }
    }
}

impl Bits for u32 {
    const ALL: u32 = u32::MAX;
    const KEYS_PER_VALUE: usize = 1;
    #[inline]
    fn at_once() -> usize { micro::most32() }
    #[inline]
    fn distance(self, other: u32) -> usize { usize::try_from(other - self).unwrap_or(usize::MAX) }
    #[inline]
    fn place(self) -> u32 { self.wrapping_mul(0x9E37_79B9) >> 26 }
    #[inline]
    fn told(_: &[u32], flip: u32) -> u32 { flip }
    #[inline]
    unsafe fn by_blocks(from: *mut u32, to: *mut u32, n: usize, levels: u32, low: u32) -> bool {
        // SAFETY: the caller's.
        unsafe { micro::by_blocks32(from, to, n, levels, low) }
    }
    #[inline]
    unsafe fn sort_to(from: *const u32, to: *mut u32, n: usize, low: u32) {
        // SAFETY: the caller's.
        unsafe { micro::sort_to32(from, to, n, low) }
    }
}

/// The most keys that `sort32` takes in `1 << blocks_log` blocks; 0: no networks on this CPU.
#[inline]
pub(crate) fn most_keys_32(blocks_log: u32) -> usize { micro::most32() << blocks_log }

/// The most 64-bit keys in one block; 0: no networks on this CPU.
#[inline]
pub(crate) fn block_64() -> usize { micro::most64() }

/// Whether this CPU has the networks.
#[inline]
pub(crate) fn available() -> bool { micro::most64() > 0 }

/// Sorts raw bits of 64 bits by `encode`, whose order is that of the keys, `decode` its inverse.
/// False, nothing done: too many of them, a few values that come back over and over and lie far
/// from one another, or no networks on this CPU.
#[inline]
pub(crate) fn sort64(
    bits: &mut [u64],
    encode: impl Fn(u64) -> u64,
    decode: impl Fn(u64) -> u64,
) -> bool {
    let (n, most) = (bits.len(), u64::at_once() * BLOCKS_64);
    let few = n <= most && n > u64::at_once() << FEW_BLOCKS_LOG_64 && few_values(bits);
    // Within few values too, counted (Ryzen 9 3950X, 150 keys of 12 values: 1.5 ns each against
    // 3.7).
    match few {
        true => counted(bits, &encode, &decode, 1),
        false => sort(bits, encode, decode, 0, most, ORDER_MAX),
    }
}

/// Counts raw bits of 64 bits by `encode`, a flip of some bits or not, when they lie within fewer
/// values than there are keys, and 8 of them within `least` values at least. False, nothing done:
/// they do not.
#[inline(never)]
pub(crate) fn counted64(
    bits: &mut [u64],
    encode: impl Fn(u64) -> u64,
    decode: impl Fn(u64) -> u64,
    least: usize,
) -> bool {
    counted(bits, &encode, &decode, least)
}

/// As `sort64`, up to `MERGED_MOST` keys, for those that a radix sort reads too many times: its
/// digits leave them together (far values, each with its neighbours). 16 or 32 blocks merged take
/// less time than a sort by comparisons. False, nothing done, for a few values: this one sets them
/// aside.
#[inline]
pub(crate) fn merged64(
    bits: &mut [u64],
    encode: impl Fn(u64) -> u64,
    decode: impl Fn(u64) -> u64,
) -> bool {
    let sorted = available() && bits.len() <= MERGED_MOST && !few_values(bits);
    if sorted {
        by_blocks::<u64, ROOM_MERGED>(bits, encode, decode, 0);
    }
    sorted
}

/// One block at most of raw bits, by `encode`, whose order is that of the keys, `decode` its
/// inverse; their order is looked at first. False, nothing done: more keys, or no networks on this
/// CPU.
#[inline]
pub(crate) fn block64(
    bits: &mut [u64],
    encode: impl Fn(u64) -> u64,
    decode: impl Fn(u64) -> u64,
) -> bool {
    sort(bits, encode, decode, 0, u64::at_once(), usize::MAX)
}

/// The logarithm of the blocks that `blocks16` merges at most, and their room.
const BLOCKS_LOG_16: u32 = 1;
const ROOM_16: usize = (128 << BLOCKS_LOG_16) * size_of::<u32>() + 64;

/// As `block64`, for 16 bits, a key at least, two blocks at most: widened to 32, whose networks
/// sort them. Random keys, 50 of them: 1.0 ns a key, by a merge of two sorted halves 4.2 (Apple
/// M2).
pub(crate) fn blocks16(
    bits: &mut [u16],
    encode: impl Fn(u16) -> u16,
    decode: impl Fn(u16) -> u16,
) -> bool {
    let (n, at_once) = (bits.len(), u32::at_once());
    if n == 0 || n > at_once << BLOCKS_LOG_16 {
        return false;
    }
    if in_order_16(bits, &encode) {
        return true;
    }
    let (mut a, mut b) =
        (Room::<ROOM_16>(MaybeUninit::uninit()), Room::<ROOM_16>(MaybeUninit::uninit()));
    let (a, b) = (a.0.as_mut_ptr().cast::<u32>(), b.0.as_mut_ptr().cast::<u32>());
    let levels = n.div_ceil(at_once).next_power_of_two().trailing_zeros();
    // SAFETY: `ROOM_16` holds `at_once << BLOCKS_LOG_16` keys of 32 bits, 1 to that many, and what
    // is read and written past them; the networks are there, and the `n` sorted keys are written.
    let sorted = unsafe {
        bits.iter().enumerate().for_each(|(i, &key)| a.add(i).write(u32::from(encode(key))));
        // The networks read their last two registers whole: never memory that was not written.
        a.add(n).cast::<u8>().write_bytes(0, LAST_READ);
        let back = levels > 0 && u32::by_blocks(a, b, n, levels, 0);
        if levels == 0 {
            u32::sort_to(a, b, n, 0);
        }
        std::slice::from_raw_parts(if back { a } else { b }, n)
    };
    bits.iter_mut().zip(sorted).for_each(|(to, &key)| *to = decode(key as u16));
    true
}

/// `in_order`, for 16 bits: flags as wide as the keys, for as many in a register.
#[inline(always)]
fn in_order_16(bits: &mut [u16], encode: &impl Fn(u16) -> u16) -> bool {
    let next = bits.get(1..).unwrap_or(&[]);
    let (falls, rises) = bits.iter().zip(next).fold((0u16, 0u16), |(falls, rises), (&a, &b)| {
        let (a, b) = (encode(a), encode(b));
        (falls | u16::from(a > b), rises | u16::from(a < b))
    });
    if falls != 0 && rises == 0 {
        bits.reverse();
    }
    falls == 0 || rises == 0
}

/// As `block64`, for 32 bits.
#[inline]
pub(crate) fn block32(
    bits: &mut [u32],
    encode: impl Fn(u32) -> u32,
    decode: impl Fn(u32) -> u32,
) -> bool {
    sort(bits, encode, decode, 0, u32::at_once(), usize::MAX)
}

/// Sorts raw bits of 32 bits by `key ^ flip`. False, nothing done: more keys than `1 << blocks_log`
/// blocks (at most `BLOCKS_LOG_32`), or no networks on this CPU.
#[inline]
pub(crate) fn sort32(bits: &mut [u32], flip: u32, blocks_log: u32) -> bool {
    debug_assert!(blocks_log <= BLOCKS_LOG_32);
    sort(bits, |key| key, |key| key, flip, most_keys_32(blocks_log), ORDER_MAX)
}

/// At most `most` keys sorted by `encode(key) ^ flip`; up to `look` of them, their order is looked
/// at.
#[inline(always)]
fn sort<T: Bits>(
    bits: &mut [T],
    encode: impl Fn(T) -> T,
    decode: impl Fn(T) -> T,
    flip: T,
    most: usize,
    look: usize,
) -> bool {
    let (code, key) = (|bits| encode(bits) ^ flip, |code: T| decode(code ^ flip));
    let (n, at_once) = (bits.len(), T::at_once());
    if n > most || at_once == 0 {
        return false;
    }
    if n > at_once {
        if counted(bits, &code, &key, 1) {
            return true;
        }
        by_blocks::<T, ROOM>(bits, encode, decode, flip);
    } else if n > look || !in_order(bits, &code) {
        one_block(bits, encode, decode, flip);
    }
    true
}

/// More than a block of keys within few values, `KEYS_PER_VALUE` keys for each one or more:
/// counted. The bounds are read on 8 spread keys first, on all of them when these ones are near
/// enough, and not within fewer values than `least`.
#[inline(always)]
fn counted<T: Bits>(
    bits: &mut [T],
    encode: &impl Fn(T) -> T,
    decode: &impl Fn(T) -> T,
    least: usize,
) -> bool {
    let n = bits.len();
    let bounds = |(low, high): (T, T), key: T| (low.min(encode(key)), high.max(encode(key)));
    let first = encode(bits[0]);
    let spread = (1..8).fold((first, first), |b, i| bounds(b, bits[i * (n - 1) / 7]));
    // Fewer values than `least` among these ones: fewer among all, or one that most keys have.
    let seen = spread.0.distance(spread.1);
    if seen >= n / T::KEYS_PER_VALUE || seen.saturating_add(1) < least {
        return false;
    }
    // An encoding that turns bits over, and nothing else.
    let (zero, one) = (T::from_u64(0), T::from_u64(1));
    let flips = encode(one) == one ^ encode(zero) && encode(T::ALL) == T::ALL ^ encode(zero);
    let ends = if flips { T::ends(bits, encode(zero)) } else { None };
    let (low, high) = ends.unwrap_or_else(|| bits.iter().fold(spread, |b, &key| bounds(b, key)));
    let width = low.distance(high);
    let narrow = width < n / T::KEYS_PER_VALUE;
    if narrow && exact_count_stack(bits, low, width + 1, encode, decode).is_none() {
        exact_count(bits, low, width + 1, encode, decode);
    }
    narrow
}

/// Whether the keys were in order, or in the reverse one: they are reversed then. Every pair is
/// read, without a branch: there are few, and random keys leave at no foreseeable place.
#[inline(always)]
fn in_order<T: Bits>(bits: &mut [T], encode: &impl Fn(T) -> T) -> bool {
    let next = bits.get(1..).unwrap_or(&[]);
    let (falls, rises) = bits.iter().zip(next).fold((0u32, 0u32), |(falls, rises), (&a, &b)| {
        let (a, b) = (encode(a), encode(b));
        (falls | u32::from(a > b), rises | u32::from(a < b))
    });
    if falls != 0 && rises == 0 {
        bits.reverse();
    }
    falls == 0 || rises == 0
}

/// Whether 32 keys spread over the array fall on 16 of 64 places at most: 16 values always do, keys
/// at random fall on 25 of them (standard deviation: 2).
#[inline]
fn few_values<T: Bits>(bits: &[T]) -> bool {
    let places = (0..32).fold(0u64, |seen, i| seen | 1 << bits[i * (bits.len() - 1) / 31].place());
    places.count_ones() <= 16
}

/// `sort`, 1 to `at_once` keys. x86-64: read where they are, as the networks read nothing past
/// them; a copy is a few small writes, for which the large read that follows would wait.
#[inline(never)]
fn one_block<T: Bits>(bits: &mut [T], encode: impl Fn(T) -> T, decode: impl Fn(T) -> T, flip: T) {
    let n = bits.len();
    let (mut a, mut b) =
        (Room::<ROOM_ONE>(MaybeUninit::uninit()), Room::<ROOM_ONE>(MaybeUninit::uninit()));
    let (a, b) = (a.0.as_mut_ptr().cast::<T>(), b.0.as_mut_ptr().cast::<T>());
    // SAFETY: `ROOM_ONE` holds the keys and what is read and written past them; the `n` sorted keys
    // are written.
    let sorted = unsafe {
        let keys = if cfg!(target_arch = "x86_64") {
            bits.iter_mut().for_each(|key| *key = encode(*key));
            bits.as_ptr()
        } else {
            bits.iter().enumerate().for_each(|(i, &key)| a.add(i).write(encode(key)));
            // The networks read their last two registers whole: never memory that was not written.
            a.add(n).cast::<u8>().write_bytes(0, LAST_READ);
            a.cast_const()
        };
        let told = T::told(std::slice::from_raw_parts(keys, n), flip);
        T::sort_to(keys, b, n, told);
        std::slice::from_raw_parts(b, n)
    };
    bits.iter_mut().zip(sorted).for_each(|(to, &key)| *to = decode(key));
}

/// `sort`, one key or more, as many as a buffer of `BYTES` holds with what is written past them.
#[inline(never)]
fn by_blocks<T: Bits, const BYTES: usize>(
    bits: &mut [T],
    encode: impl Fn(T) -> T,
    decode: impl Fn(T) -> T,
    flip: T,
) {
    let n = bits.len();
    let (mut a, mut b) =
        (Room::<BYTES>(MaybeUninit::uninit()), Room::<BYTES>(MaybeUninit::uninit()));
    let (a, b) = (a.0.as_mut_ptr().cast::<T>(), b.0.as_mut_ptr().cast::<T>());
    // SAFETY: the caller's `BYTES` hold the keys.
    let keys = unsafe {
        bits.iter().enumerate().for_each(|(i, &key)| a.add(i).write(encode(key)));
        std::slice::from_raw_parts(a, n)
    };
    let told = T::told(keys, flip);
    let levels = n.div_ceil(T::at_once()).next_power_of_two().trailing_zeros();
    // SAFETY: blocks of `at_once` keys at most, `1 << levels` of them, for which there is room; the
    // `n` keys are written, there or here.
    let sorted = unsafe {
        let sorted = if T::by_blocks(a, b, n, levels, told) { a } else { b };
        std::slice::from_raw_parts(sorted, n)
    };
    bits.iter_mut().zip(sorted).for_each(|(to, &key)| *to = decode(key));
}

#[cfg(test)] mod tests;
