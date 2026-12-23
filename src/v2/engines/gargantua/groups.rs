//! A large bucket split into groups on its way from its slots to a thread's
//! private buffer (`gather.rs`), in one read of its keys: no count comes
//! first, each group grows by chunks taken from the buffer as it goes. The
//! sort of a group then reads its chunks.

use super::digits::{Key, BUCKETS};

/// Bytes of a chunk: a quarter of a page, so that the groups' first write
/// positions, a chunk apart, do not all share the same sets of the first
/// cache (whose ways are a page); small next to a group of
/// `gather::SPLIT_BYTES` (64 chunks), since each group leaves one unfinished,
/// large next to the cost of taking one.
const CHUNK_BYTES: usize = 1 << 10;

/// Keys of a chunk: a power of two (`add` tells a full chunk by the low bits of its position),
/// fewer than `CHUNK_BYTES` hold when a key's size is none (24 bytes: 32 keys).
fn chunk<T>() -> usize { super::keys_in::<T>(CHUNK_BYTES) }

/// The keys a buffer holds for a bucket of `n` split on `bits` bits: each
/// group leaves at most one chunk unused.
pub(super) fn capacity<T>(n: usize, bits: u32) -> usize {
    (n.div_ceil(chunk::<T>()) + (1 << bits)) * chunk::<T>()
}

/// The groups of one bucket at a time.
pub(super) struct Groups {
    /// Each group's next position in the buffer.
    heads: [usize; BUCKETS],
    /// Each group's chunks, by their first position.
    chunks: Vec<Vec<usize>>,
    /// The first position no chunk holds.
    free: usize,
    shift: u32,
    mask: usize,
}

impl Groups {
    pub(super) fn new() -> Self {
        let chunks = vec![Vec::new(); BUCKETS];
        Self { heads: [0; BUCKETS], chunks, free: 0, shift: 0, mask: 0 }
    }

    /// Starts a bucket split on the `bits` bits (8 at most) from `shift` up.
    pub(super) fn start<T>(&mut self, shift: u32, bits: u32) {
        let groups = 1 << bits;
        (self.shift, self.mask, self.free) = (shift, groups - 1, 0);
        for (g, chunks) in self.chunks[..groups].iter_mut().enumerate() {
            chunks.clear();
            chunks.push(g * chunk::<T>());
            self.heads[g] = g * chunk::<T>();
            self.free += chunk::<T>();
        }
    }

    /// Adds the keys of `input` to their groups in `buf` (`capacity` keys for
    /// the whole bucket).
    #[inline(never)]
    pub(super) fn add<T: Key>(&mut self, input: &[T], buf: &mut [T]) {
        let last = chunk::<T>() - 1;
        for &k in input {
            let g = k.high(self.shift) as usize & self.mask & (BUCKETS - 1);
            let at = self.heads[g];
            buf[at] = k;
            self.heads[g] = at + 1;
            if at & last == last {
                self.grow::<T>(g);
            }
        }
    }

    /// The next chunk of group `g`, whose last one is full.
    #[cold]
    fn grow<T>(&mut self, g: usize) {
        self.chunks[g].push(self.free);
        self.heads[g] = self.free;
        self.free += chunk::<T>();
    }

    /// The groups of the bucket.
    pub(super) fn count(&self) -> usize { self.mask + 1 }

    /// The keys of group `g`.
    pub(super) fn len<T>(&self, g: usize) -> usize {
        let chunks = &self.chunks[g];
        let last = chunks[chunks.len() - 1];
        (chunks.len() - 1) * chunk::<T>() + self.heads[g] - last
    }

    /// Calls `f` on the keys of group `g`, chunk by chunk.
    pub(super) fn read<T: Key>(&self, g: usize, buf: &[T], f: &mut dyn FnMut(&[T])) {
        let (last, full) = self.chunks[g].split_last().expect("gargantua: a group's chunk");
        full.iter().for_each(|&at| f(&buf[at..at + chunk::<T>()]));
        if self.heads[g] > *last {
            f(&buf[*last..self.heads[g]]);
        }
    }
}
