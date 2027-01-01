//! How many packets (buckets) the first split makes: enough for each one to be gathered and
//! sorted in the caches of its core. With 256 whatever the size, a packet of two billion
//! 32-bit keys takes 32 MB: the threads that gather them read and write the memory once more,
//! and wait for it (Ryzen 3950X, 16 threads: 1.17 ns per key, 0.77 with 4096 packets of 2 MB).

use super::digits::{Key, BUCKETS, WIDEST};
use super::{apart, top, wc_keys_cfg, Config};

/// What decides of the packets, in bytes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Caches {
    /// A core's share of the largest cache.
    pub(super) share: usize,
    /// Its L2, 0 if other cores use it too.
    pub(super) own: usize,
    /// Whether 32-bit keys are left in `BUCKETS` packets (`Caches::here`).
    pub(super) narrow_whole: bool,
}

impl Caches {
    /// Those of this machine. On Intel cores, 32-bit keys gain nothing from more packets, up
    /// to two billion of them (Core Ultra 185H, i5-4690K: 0 to 10 % slower at the
    /// number that suits 64-bit keys, which gain 5 to 14 % there); on the others they gain
    /// as much as 64-bit keys (Ryzen 3950X, Snapdragon X, M2: 13 to 35 %).
    pub(super) fn here() -> Self {
        #[cfg(target_arch = "x86_64")]
        let narrow_whole = crate::engines::vendor::intel();
        #[cfg(not(target_arch = "x86_64"))]
        let narrow_whole = false;
        let own = if crate::cache::l2_cores() == 1 { crate::cache::l2_bytes() } else { 0 };
        Self { share: crate::cache::core_share(), own, narrow_whole }
    }

    /// Bytes of the largest packet: half of the core's share of the largest cache, the other
    /// half for the buffer that gathers it; or all of an L2 of its own, where that is more.
    /// Between 1 and 2 MB on five machines, the size of the best packets measured on
    /// each (32 and 64-bit keys, 30 million to two billion, 256 to 4096 packets).
    pub(super) fn packet(self) -> usize { (self.share / 2).max(self.own).max(1) }

    /// The most packets whose write-combining buffers, of `buffer` bytes each, take half of
    /// the core's share at most: past that they push each other out (i5-4690K, 2048 packets:
    /// 6 to 25 % slower than 1024).
    fn most(self, buffer: usize) -> usize {
        let most = self.share / 2 / buffer.max(1);
        if most == 0 {
            BUCKETS
        } else {
            (1 << most.ilog2()).clamp(BUCKETS, WIDEST)
        }
    }

    /// The packets of an array of `bytes` bytes, keys of `key` bytes: a power of two.
    pub(super) fn packets(self, bytes: usize, key: usize, buffer: usize) -> usize {
        if self.narrow_whole && key <= size_of::<u32>() {
            return BUCKETS;
        }
        bytes.div_ceil(self.packet()).next_power_of_two().clamp(BUCKETS, self.most(buffer))
    }
}

/// The bytes of `keys` as the packets of the digit at `shift` will hold them: those of an
/// array of even keys whose packets would be as large as the one a key falls in on average.
/// Keys split on their magnitude fill the values of their digit unevenly (floats between 0 and
/// 1: half of the window's values hold them all), so their packets, larger than an even
/// share, need to be that many times more. Up to `CROWDED` times the array: past that, no
/// number of packets evens the keys. The others are taken for even.
pub(super) fn crowded_bytes<T: Key>(keys: &[T], shift: u32) -> usize {
    let bytes = size_of_val(keys);
    if !T::MAGNITUDE {
        return bytes;
    }
    let sample = top::sample_of(keys, top::form_sample(keys.len()));
    let mut counts = [0usize; BUCKETS];
    let sample = apart::moved(sample, shift);
    sample.iter().for_each(|k| counts[k.digit(shift)] += 1);
    // The pairs of the sample's keys in one packet, over those there would be on even keys.
    let pairs: usize = counts.iter().map(|&c| c * c.saturating_sub(1)).sum();
    let even = (sample.len() * sample.len().saturating_sub(1) / BUCKETS).max(1);
    let crowded = bytes as u128 * pairs as u128 / even as u128;
    let crowded = crowded.clamp(bytes as u128, bytes as u128 * CROWDED);
    crowded.min(usize::MAX as u128) as usize
}

/// The largest factor of `crowded_bytes`. The time does not depend on it up to 30 million keys:
/// 1, 4 and 16 differ no more than two runs of one program do (3 and 30 million keys of 32 and
/// 64 bits, 16 threads, Ryzen 9 3950X and Core Ultra 185H).
const CROWDED: u128 = 4;

/// The buckets of the first split of `keys` on the digit at `shift`: those of the variant
/// (`Config::packets`), or as many as the caches ask for; `BUCKETS` when there is no wider digit
/// (`wider`), and for a caller who asks for a low memory (`Config::capped`: each thread keeps
/// a slot in advance per packet).
pub(super) fn buckets<T: Key>(cfg: Config, keys: &[T], shift: u32, wider: bool) -> usize {
    given(cfg, wider)
        .unwrap_or_else(|| asked::<T>(cfg, size_of_val(keys), || crowded_bytes(keys, shift)))
}

/// The buckets that do not depend on the keys, if they do not (`buckets`).
pub(super) fn given(cfg: Config, wider: bool) -> Option<usize> {
    match cfg.packets {
        _ if !wider => Some(BUCKETS),
        0 if cfg.capped > 0 => Some(BUCKETS),
        0 => None,
        packets => Some((1 << packets).clamp(BUCKETS, WIDEST)),
    }
}

/// The buckets that the caches ask for keys of `bytes` bytes, which weigh `crowded` in their
/// packets: asked for only if it can change the answer (it reads a sample of the keys).
pub(super) fn asked<T: Key>(cfg: Config, bytes: usize, crowded: impl Fn() -> usize) -> usize {
    let caches = Caches::here();
    let of = |bytes| caches.packets(bytes, size_of::<T>(), wc_keys_cfg::<T>(cfg) * size_of::<T>());
    match of(bytes.saturating_mul(CROWDED as usize)) {
        BUCKETS => BUCKETS,
        _ => of(crowded()),
    }
}
