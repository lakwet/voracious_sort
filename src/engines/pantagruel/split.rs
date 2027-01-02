//! The keys sent to their buckets, each to the end of its bucket's last block.

use super::blocks::{List, Space};
use super::cut::{looks, Cut};
use super::Word;

/// A split under way.
struct Split<T> {
    cut: Cut,
    /// Of each bucket, where its next key goes; its first block and its last one; how many of
    /// its blocks are full.
    heads: Vec<*mut T>,
    first: Vec<u32>,
    last: Vec<u32>,
    full: Vec<usize>,
}

impl<T: Word> Split<T> {
    fn new(space: &mut Space<T>, cut: Cut) -> Self {
        let first: Vec<u32> = cut.may.iter().map(|_| space.open()).collect();
        let heads = first.iter().map(|&number| space.block(number)).collect();
        Self { heads, last: first.clone(), first, full: vec![0; cut.may.len()], cut }
    }

    /// Sends `keys` to their buckets.
    #[inline(never)]
    fn feed(&mut self, space: &mut Space<T>, keys: &[T]) {
        if let Some(value) = self.cut.around {
            let side = |key| usize::from(key >= value) + usize::from(key > value);
            return self.feed_by(space, keys, side);
        }
        let digit = self.cut.digit;
        let map = std::mem::take(&mut self.cut.map);
        // SAFETY: a value of the digit is under `values`, the length of a map.
        let of = |value: usize| usize::from(unsafe { *map.get_unchecked(value) });
        if let Some(float) = self.cut.float {
            self.feed_by(space, keys, |key| of(float.pick(key)));
            self.cut.map = map;
            return;
        }
        match (map.is_empty(), digit.is_one_run()) {
            (true, true) => self.feed_by(space, keys, |key| digit.pick_one_run(key)),
            (true, false) => self.feed_by(space, keys, |key| digit.pick(key)),
            (false, true) => self.feed_by(space, keys, |key| of(digit.pick_one_run(key))),
            (false, false) => self.feed_by(space, keys, |key| of(digit.pick(key))),
        }
        self.cut.map = map;
    }

    /// As `feed`; `pick`: the bucket of a key, from its bits.
    fn feed_by(&mut self, space: &mut Space<T>, keys: &[T], pick: impl Fn(u64) -> usize) {
        #[cfg(target_arch = "x86_64")]
        if super::recent_cpu() {
            // SAFETY: the instructions it is compiled for are there.
            return unsafe { self.feed_by_recent(space, keys, pick) };
        }
        self.feed_by_any(space, keys, pick)
    }

    /// `feed_by`, compiled for the recent x86-64 processors.
    #[cfg(target_arch = "x86_64")]
    #[target_feature(enable = "bmi1,bmi2")]
    #[inline(never)]
    unsafe fn feed_by_recent(
        &mut self,
        space: &mut Space<T>,
        keys: &[T],
        pick: impl Fn(u64) -> usize,
    ) {
        self.feed_by_body(space, keys, pick)
    }

    /// `feed_by`, for any processor.
    #[inline(never)]
    fn feed_by_any(&mut self, space: &mut Space<T>, keys: &[T], pick: impl Fn(u64) -> usize) {
        self.feed_by_body(space, keys, pick)
    }

    /// What `feed_by` does.
    #[inline(always)]
    fn feed_by_body(&mut self, space: &mut Space<T>, keys: &[T], pick: impl Fn(u64) -> usize) {
        let (eights, rest) = keys.as_chunks::<8>();
        for keys in eights {
            // The digits first: the keys then go out one after the other.
            let digits: [usize; 8] = std::array::from_fn(|i| pick(keys[i].wide()));
            if digits[0] == digits[7] && self.put_together(space, keys, digits) {
                continue;
            }
            keys.iter().zip(digits).for_each(|(&key, d)| self.put(space, key, d));
        }
        rest.iter().for_each(|&key| self.put(space, key, pick(key.wide())));
    }

    /// The eight keys at once, when they all go to one bucket whose last block has room for them:
    /// one by one, each would wait for the place of the one before. False: nothing done.
    #[inline(always)]
    fn put_together(&mut self, space: &Space<T>, keys: &[T; 8], digits: [usize; 8]) -> bool {
        let block = space.block_keys() * size_of::<T>();
        let head = self.heads[digits[0]];
        let room = block - (head as usize & (block - 1));
        let fits = room > size_of_val(keys) && digits.iter().all(|&d| d == digits[0]);
        if fits {
            // SAFETY: as in `put`, eight places and one more before the end of the block.
            unsafe { head.cast::<[T; 8]>().write(*keys) };
            self.heads[digits[0]] = head.wrapping_add(8);
        }
        fits
    }

    /// `key` to the bucket `d`.
    #[inline(always)]
    fn put(&mut self, space: &mut Space<T>, key: T, d: usize) {
        debug_assert!(d < self.heads.len());
        // SAFETY: a bucket of the cut is under `heads`' length; the head is
        // in the last block of its bucket, not full (`more` after its last key), which is live
        // and written here only.
        let next = unsafe {
            let head = self.heads.get_unchecked_mut(d);
            **head = key;
            *head = head.add(1);
            *head
        };
        // A block starts at a multiple of its size, a power of two: its end is one too. By a mask:
        // the compiler, which does not know the size, would divide.
        if next as usize & (space.block_keys() * size_of::<T>() - 1) == 0 {
            self.more(space, d);
        }
    }

    /// The last block of the bucket `d` is full: one more.
    #[cold]
    #[inline(never)]
    fn more(&mut self, space: &mut Space<T>, d: usize) {
        let number = space.open();
        space.follow(self.last[d], number);
        self.last[d] = number;
        self.full[d] += 1;
        self.heads[d] = space.block(number);
    }

    /// The buckets, each with the bits that may vary there. The blocks begun for no key are free
    /// again.
    fn close(self, space: &mut Space<T>) -> Vec<(List, u64)> {
        let k = space.block_keys();
        let list = |d: usize| {
            let start = space.block(self.last[d]);
            let begun = (self.heads[d] as usize - start as usize) / size_of::<T>();
            if begun == 0 {
                space.release(self.last[d]);
            }
            (List { first: self.first[d], keys: self.full[d] * k + begun }, self.cut.may[d])
        };
        (0..self.first.len()).map(list).collect()
    }
}

impl<T: Word> Space<T> {
    /// The first split: the ends of the array, then its blocks, each free once read. The
    /// buckets, each with the bits that may vary there.
    pub(super) fn split_array(&mut self, vary: u64) -> Vec<(List, u64)> {
        let (head, blocks, tail) = self.ends();
        let keys = tail.end;
        let array = self.array();
        // SAFETY: keys of the array, written by none yet.
        let looked = |i: usize| unsafe { *array.add(i) }.wide();
        let step = keys.div_ceil(looks(keys, self.plan.few));
        let sample: Vec<u64> = (0..keys).step_by(step).map(looked).collect();
        let cut = Cut::new(&self.plan, keys, vary, &sample, false);
        let mut split = Split::new(self, cut);
        for end in [head, tail] {
            // SAFETY: keys of the array out of its whole blocks: nothing is written there yet.
            let keys = unsafe {
                std::slice::from_raw_parts(self.array().wrapping_add(end.start), end.len())
            };
            split.feed(self, keys);
        }
        for block in 0..blocks {
            // Read, then free: its keys are out before another bucket takes it.
            let keys = self.unread(block);
            split.feed(self, keys);
            self.read(block);
        }
        split.close(self)
    }

    /// A bucket too large for the cache, cut again from its blocks: as `split_array`; `even`: see
    /// `Cut::new`.
    pub(super) fn split_list(&mut self, list: List, vary: u64, even: bool) -> Vec<(List, u64)> {
        let looks = looks(list.keys, self.plan.few);
        let (step, mut sample) = (list.keys.div_ceil(looks), Vec::with_capacity(looks));
        self.blocks(list, |keys| sample.extend(keys.iter().step_by(step).map(|k| k.wide())));
        let cut = Cut::new(&self.plan, list.keys, vary, &sample, even);
        let mut split = Split::new(self, cut);
        self.drain(list, |space, keys| split.feed(space, keys));
        split.close(self)
    }
}
