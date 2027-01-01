//! Shapes read on samples of the keys: ordered keys (the rollercoaster's
//! MSD pass then writes in few streams), tight clusters (the DLSD's prefix
//! would be sized for a few pairs).

use crate::pipelines::devour::keys::Key;

/// Sampled neighbours (64 pairs spread over the keys) mostly in one order:
/// sawteeth, runs.
pub(crate) fn locally_ordered<U: Copy + PartialOrd>(bits: &[U]) -> bool {
    const PAIRS: usize = 64;
    let step = bits.len() / (PAIRS + 1);
    let asc = (1..=PAIRS).filter(|&k| bits[k * step] <= bits[k * step + 1]).count();
    let desc = (1..=PAIRS).filter(|&k| bits[k * step] >= bits[k * step + 1]).count();
    asc >= PAIRS * 7 / 8 || desc >= PAIRS * 7 / 8
}

/// Sampled keys (65 spread over the slice) mostly in one order: a global
/// trend under local noise (timestamps with jitter).
pub(crate) fn globally_ordered<U: Copy + PartialOrd>(bits: &[U]) -> bool {
    const PAIRS: usize = 64;
    let step = bits.len() / (PAIRS + 1);
    let asc = (0..PAIRS).filter(|&k| bits[k * step] <= bits[(k + 1) * step]).count();
    let desc = (0..PAIRS).filter(|&k| bits[k * step] >= bits[(k + 1) * step]).count();
    asc >= PAIRS * 7 / 8 || desc >= PAIRS * 7 / 8
}

/// Whether half the neighbours of a sorted sample, or more, share many more bits than keys spread
/// over their range would: a digit of 11 bits more. The keys are in packets, or fields of a few
/// values stand before others.
pub(crate) fn packed(sample: &[u64]) -> bool {
    let shared = Shared::of(sample);
    if shared.pairs < 8 {
        return false;
    }
    let all = (sample[0] ^ sample[sample.len() - 1]).leading_zeros();
    let median = shared.of_rank(shared.pairs / 2);
    // Eight packets or more: two or three are sorted as well by the digits that skip what is
    // between.
    let apart = median.saturating_sub(11);
    if shared.under(apart) < 8 || median - all <= shared.pairs.ilog2() + 11 {
        return false;
    }
    // No packet of an eighth of the keys: set apart from the others, it is still to be sorted, and
    // each of its keys has waited for the place of the one before.
    let (mut run, mut largest) = (1, 1);
    for p in sample.windows(2) {
        run = if (p[0] ^ p[1]).leading_zeros() < apart { 1 } else { run + 1 };
        largest = largest.max(run);
    }
    largest < (sample.len() / 8).max(8)
}

/// How many bits from the top the neighbours of a sorted sample share, equal ones left out: the
/// pairs counted by this number of bits. No allocation and no sort: on a few thousand keys they
/// cost as much as a pass of the sort that the answer chooses.
struct Shared {
    by_bits: [u32; 65],
    pairs: usize,
}

impl Shared {
    #[inline(always)]
    fn of<U: Key>(sample: &[U]) -> Self {
        let mut by_bits = [0; 65];
        for p in sample.windows(2) {
            by_bits[(p[0].to_u64() ^ p[1].to_u64()).leading_zeros() as usize] += 1;
        }
        // Equal keys share their 64 bits.
        let equal = std::mem::take(&mut by_bits[64]);
        Self { by_bits, pairs: sample.len().saturating_sub(1) - equal as usize }
    }

    /// The bits shared by the pair of this rank, the pairs that share the fewest first.
    fn of_rank(&self, rank: usize) -> u32 {
        let mut before = 0;
        for (bits, &pairs) in self.by_bits.iter().enumerate() {
            before += pairs as usize;
            if before > rank {
                return bits as u32;
            }
        }
        64
    }

    /// The pairs that share fewer than `bits` bits.
    fn under(&self, bits: u32) -> u32 { self.by_bits[..bits as usize].iter().sum() }
}

/// Tight clusters (many groups of nearby keys spread over the whole
/// range): on a sorted spread sample, the bits that separate neighbours
/// are few for most pairs (the cluster) and many for the pairs that fall
/// in the same cluster. The DLSD sizes its prefix on the 95th percentile of
/// those needs, so every key pays the passes that a few pairs need, and the
/// groups left to its finish hold a whole cluster: when the 95th percentile
/// needs more than two 11-bit digits above the median, the LSD is used
/// instead (no other distribution shows more than 7 bits between the two).
/// `sample`: sorted spread sample of the keys (encoded or raw: flipping the
/// sign bit of both keys of a pair leaves their XOR unchanged), the one the
/// DLSD sizes its prefix on (`dlsd_unless`).
pub(crate) fn clustered<U: Key>(sample: &[U]) -> bool {
    let shared = Shared::of(sample);
    let m = shared.pairs;
    // The bits each pair shares from the top (the bits it needs to be told apart, minus one): their
    // 95th percentile against their median.
    m >= 8 && shared.of_rank(m * 95 / 100) > shared.of_rank(m / 2) + 22
}

#[cfg(test)] mod tests;
