//! Keys of both signs ordered in the floats' order. Read as signed integers,
//! the raw bits of the negatives run backwards: an ordered array crossing
//! zero (sorted but one key, a few keys swapped, a pipe organ, saw teeth) is
//! a descent then a rise there, which the integer chains' order steps (the
//! sorted half, the nearly sorted repair, the runs) do not take, so it pays
//! a whole radix sort (1000 keys sorted but the last one: 10 times the time
//! of the same keys encoded). Two answers, both reading the raw bits:
//!
//! - a prefix of half the array or more ascending in the floats' order (two
//!   run scans of the pipelines, stopped at the first break): the tail
//!   sorted, then one merge in that order (`Total`), the chains' own
//!   tail-first rule (`tail_first`);
//! - keys nearly ordered in that order (`ordered_across`, on a sample): the
//!   bits under the sign flipped on the negatives (the signed integers are
//!   then in the floats' total order), sorted by the chain, whose order
//!   steps see the order again, flipped back.

use std::cmp::Ordering;

/// Whether a prefix of `p` keys of `n` ascending in the floats' order goes
/// first: its tail sorted alone, then one merge. The chains' rule for a
/// sorted prefix (from half the array; shorter prefixes are left to the
/// chain, which reads the keys again anyway).
#[inline(always)]
pub(super) fn tail_first(n: usize, p: usize) -> bool { p >= n / 2 && p < n }

/// Raw float bits read as signed integers, compared in the floats' total
/// order (the bits under the sign flipped on the negatives): the merge of
/// the tail-first step reads the raw bits without encoding them.
#[repr(transparent)]
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) struct Total<T>(T);

macro_rules! total {
    ($t:ty, $u:ty, $as:ident) => {
        impl Total<$t> {
            /// The key in the floats' total order, as a signed integer.
            #[inline(always)]
            fn key(self) -> $t { self.0 ^ ((self.0 >> (<$t>::BITS - 1)) as $u >> 1) as $t }
        }

        impl PartialOrd for Total<$t> {
            #[inline(always)]
            fn partial_cmp(&self, o: &Self) -> Option<Ordering> { Some(self.key().cmp(&o.key())) }
            #[inline(always)]
            fn lt(&self, o: &Self) -> bool { self.key() < o.key() }
            #[inline(always)]
            fn le(&self, o: &Self) -> bool { self.key() <= o.key() }
            #[inline(always)]
            fn gt(&self, o: &Self) -> bool { self.key() > o.key() }
            #[inline(always)]
            fn ge(&self, o: &Self) -> bool { self.key() >= o.key() }
        }

        /// The raw bits as keys compared in the floats' total order.
        #[inline(always)]
        pub(super) fn $as(b: &mut [$u]) -> &mut [Total<$t>] {
            // SAFETY: `Total` is `repr(transparent)` over the signed integer,
            // which has the size and alignment of the unsigned one; every
            // bit pattern is valid for both; the slice reborrows `b`
            // exclusively.
            unsafe { std::slice::from_raw_parts_mut(b.as_mut_ptr().cast::<Total<$t>>(), b.len()) }
        }
    };
}

total!(i32, u32, as_total32);
total!(i64, u64, as_total64);

/// Keys read for the order test, evenly spaced in index order (`sample_at`).
pub(super) const ORDER_SAMPLE: usize = 64;

/// The disorder (`disorder`) of a sample of `ORDER_SAMPLE` keys at or below
/// which the keys count as ordered. Random distinct keys go down on about
/// half of the 63 pairs (standard deviation 2.3) and turn at about two inner
/// keys in three (41 of 62, deviation 3.3): 12 is more than eight deviations
/// below either.
pub(super) const ORDERED_MAX: usize = 12;

/// Position `i` of the order sample of `n` keys (at least `ORDER_SAMPLE`):
/// every `n / ORDER_SAMPLE` keys, in index order.
#[inline(always)]
pub(super) fn sample_at(i: usize, n: usize) -> usize { i * (n / ORDER_SAMPLE) }

/// The disorder of a sample and its informative pairs: the fewest of its
/// rising pairs, falling pairs and turns (inner keys whose pair before and
/// pair after go opposite ways, a tie counting as not rising), and the pairs
/// that are not ties. Sorted keys: no falling pair; reversed: no rising one;
/// a pipe organ: one turn; saw teeth: a falling pair per tooth. Loops
/// without an early exit (they vectorise).
#[inline(always)]
pub(super) fn disorder<T: PartialOrd + Copy>(v: &[T; ORDER_SAMPLE]) -> (usize, usize) {
    let (mut up, mut down, mut turns) = (0, 0, 0);
    for i in 1..ORDER_SAMPLE {
        up += (v[i - 1] < v[i]) as usize;
        down += (v[i - 1] > v[i]) as usize;
    }
    for i in 2..ORDER_SAMPLE {
        turns += ((v[i - 2] < v[i - 1]) != (v[i - 1] < v[i])) as usize;
    }
    (up.min(down).min(turns), up + down)
}

/// Whether keys sampled as signed raw bits (`raw`) and the same keys in the
/// floats' order (`float`: the negatives flipped) are ordered in the floats'
/// order rather than in the raw bits: both signs in the sample, a disorder
/// lower in the floats' order than in the raw bits, at most `ORDERED_MAX`
/// and at most a quarter of the informative pairs (random keys: about half
/// of them; many ties, as mostly zeros, leave few informative pairs).
/// Keys of one sign have the same disorder in both orders (the negatives'
/// pairs reversed: rises and falls swap, the turns stay) and random keys
/// about the same: both stay raw. A wrong guess costs time only: both paths
/// sort.
pub(super) fn ordered_across<T: PartialOrd + Copy + Default>(
    raw: &[T; ORDER_SAMPLE],
    float: &[T; ORDER_SAMPLE],
) -> bool {
    let zero = T::default();
    let negatives = raw.iter().filter(|&&x| x < zero).count();
    if negatives == 0 || negatives == ORDER_SAMPLE {
        return false;
    }
    // The floats' order first: random keys leave here, the raw order unread.
    let (f, pairs) = disorder(float);
    f <= ORDERED_MAX && 4 * f <= pairs && f < disorder(raw).0
}

#[cfg(test)] mod tests;
