//! A bucket sorted from its blocks to its place in the array.

use super::blocks::{List, Space};
use super::cut::common;
use super::digit::Digit;
use super::repair::{crowded, insertion, near, SHORT};
use super::{varying, Word, OVER};
use crate::engines::counting::ByteCounts;

/// Keys of a bucket under which it is sorted by insertion.
const FEW: usize = 48;

/// Keys of a bucket looked at first: random ones show there every bit that varies.
const FIRST: usize = 64;

/// The most bits of each of two digits that end a sort: nothing is then left to repair.
const EXACT: u32 = 10;

/// The logarithm of the blocks merged at most, for the keys that a digit left together: packets far
/// from one another, each of a few hundred keys. Clusters of 200 `f64`, 5000 to 100 000 keys: 0.63
/// to 0.81 of the time of a digit more (i5-4690K), 0.73 to 0.81 (Apple M2).
const BLOCKS_LOG: u32 = 2;

/// What a bucket's keys are.
struct Seen {
    /// The bits that vary (the OR of the XORs with the first key).
    vary: u64,
    in_order: bool,
}

/// Where the keys to sort are.
#[derive(Clone, Copy)]
enum Source<T> {
    /// In a bucket's blocks.
    Blocks(List),
    /// At their places of the array already, or in the buffer: so many from there on.
    Side(*const T, usize),
}

/// What the first keys of a bucket tell of its highest bits.
struct Tops {
    looked: usize,
    /// How many keys differ, and how many differ by the digit that a bucket of its size takes.
    keys: usize,
    tops: usize,
    /// The keys of the fullest eighth of their range.
    fullest: usize,
}

impl Tops {
    /// `first`: the first keys of a bucket of `keys` keys.
    fn of(first: &[u64], keys: usize) -> Self {
        let vary = first.iter().fold(0, |vary, key| vary | (key ^ first[0]));
        if vary == 0 {
            return Self { looked: first.len(), keys: 1, tops: 1, fullest: first.len() };
        }
        let log = usize::BITS - keys.leading_zeros();
        let digit = Digit::of(vary, log.min(vary.count_ones()));
        let distinct = |mut keys: Vec<u64>| {
            keys.sort_unstable();
            keys.dedup();
            keys.len()
        };
        let eighth = Digit::of(vary, 3.min(vary.count_ones()));
        let mut eighths = [0; 8];
        first.iter().for_each(|&key| eighths[eighth.pick(key)] += 1);
        let fullest = eighths.iter().copied().max().unwrap_or(0);
        let tops = distinct(first.iter().map(|&key| digit.pick(key) as u64).collect());
        Self { looked: first.len(), keys: distinct(first.to_vec()), tops, fullest }
    }

    /// Whether the keys are in a few families far from one another: the bits that tell these apart
    /// leave none, in the digit of a bucket, to sort each family. Sixteen of them at most, that a
    /// split separates; a family may be one value, many times: it is then in order.
    fn families(&self) -> bool { self.tops > 1 && 4 * self.tops <= self.looked }

    /// What to know to sort the bucket.
    fn shape(&self) -> Shape {
        // Eight in each eighth of 64 random keys; 12, 24 and 48: about twice, 4 and 8 times as
        // many.
        let narrow = usize::BITS - (self.fullest * 64 / self.looked.max(1) / 12).leading_zeros();
        Shape { clumped: self.clumped(), narrow }
    }

    /// Whether many different keys share the digit: random ones never do. The keys come by clumps,
    /// a second digit would send each clump to one place, a key after the other.
    fn clumped(&self) -> bool { 16 * (self.keys - self.tops) >= self.looked }
}

/// What the first keys of a bucket told, for its digits.
#[derive(Clone, Copy, Default)]
struct Shape {
    /// See `Tops::clumped`.
    clumped: bool,
    /// The bits that a digit has for nothing: the keys are in a half, a quarter, an eighth of their
    /// range.
    narrow: u32,
}

/// Counts to starts.
fn starts(counts: &mut [u32]) {
    let mut sum = 0;
    counts.iter_mut().for_each(|c| sum += std::mem::replace(c, sum));
}

impl<T: Word> Space<T> {
    /// Sorts the array, whose bits `vary`, as one bucket: no blocks. `again`: other bits vary too,
    /// that repeat the highest one (`repeated`).
    pub(super) fn sort_alone(&mut self, vary: u64, again: bool) {
        let (array, keys) = (self.array(), self.ends().2.end);
        // SAFETY: the array's keys; this slice is used no more once they are sorted.
        let all = unsafe { std::slice::from_raw_parts(array, keys) };
        if keys <= FEW {
            // SAFETY: as above.
            return insertion(unsafe { std::slice::from_raw_parts_mut(array, keys) });
        }
        // Keys from all over it: its first ones may be in order.
        let step = keys / FIRST.min(keys);
        let some: Vec<u64> = all.iter().step_by(step).take(FIRST).map(|k| k.wide()).collect();
        let shape = Tops::of(&some, keys).shape();
        let source = Source::Side(array, keys);
        match again {
            // Values are not counted: a key is not told by the bits of `vary` and those of another.
            true => self.by_digits(source, keys, array, vary, shape),
            false => self.sort_to(source, keys, array, vary, shape),
        }
    }

    /// Sorts each bucket to its place, from `at` on; with each, the bits that may vary there.
    /// `vary`: those of the keys that were cut.
    pub(super) fn sort_lists(&mut self, lists: Vec<(List, u64)>, mut at: usize, vary: u64) {
        let keys: usize = lists.iter().map(|(list, _)| list.keys).sum();
        for (list, may) in lists.into_iter().filter(|(list, _)| list.keys > 0) {
            // The sample told of keys that hardly exist: a bucket has most of them still, and no
            // bit less. Cut evenly next, which takes bits away: a sort cuts a key a bounded number
            // of times, whatever its samples say.
            let even = may == vary && 4 * list.keys > 3 * keys;
            self.sort_list(list, at, may, true, even);
            at += list.keys;
        }
    }

    /// `whole`: the bucket is not one of those that `families` cut; `even`: see `Cut::new`.
    fn sort_list(&mut self, list: List, at: usize, may: u64, whole: bool, even: bool) {
        if may == 0 {
            return self.copy_home(list, at);
        }
        if list.keys * size_of::<T>() <= self.plan.finish {
            let first = self.first(list);
            let few = whole && list.keys > 1 << self.plan.widest && common(&first).is_none();
            if few && Tops::of(&first, list.keys).families() {
                return self.by_family(list, at);
            }
            return self.finish(list, at, may, &first);
        }
        // No read of the whole bucket when its first keys tell all there is to know, as in
        // `finish`.
        let first = self.look(List { keys: list.keys.min(FIRST), ..list });
        let vary = match first.vary == may && !first.in_order {
            true => may,
            false => self.look(list).vary,
        };
        match vary {
            0 => self.copy_home(list, at),
            vary => {
                #[cfg(test)]
                (self.cuts += 1);
                let lists = self.split_list(list, vary, even);
                self.sort_lists(lists, at, vary);
            },
        }
    }

    /// The first keys of the list.
    fn first(&self, list: List) -> Vec<u64> {
        let mut first = Vec::with_capacity(FIRST);
        self.blocks(List { keys: list.keys.min(FIRST), ..list }, |keys| {
            first.extend(keys.iter().map(|key| key.wide()));
        });
        first
    }

    /// Sorts a bucket of a few families of keys: each family apart first.
    fn by_family(&mut self, list: List, mut at: usize) {
        let vary = self.look(list).vary;
        let lists = self.split_list(list, vary, false);
        for (list, may) in lists.into_iter().filter(|(list, _)| list.keys > 0) {
            // Once only: these buckets, which fit the cache too, are finished.
            self.sort_list(list, at, may, false, false);
            at += list.keys;
        }
    }

    /// What the keys of the list are.
    #[inline(never)]
    fn look(&self, list: List) -> Seen {
        // SAFETY: a list has one key at least.
        let first = unsafe { *self.block(list.first) };
        let (mut last, mut seen) = (first, Seen { vary: 0, in_order: true });
        self.blocks(list, |keys| {
            seen.vary = keys.iter().fold(seen.vary, |vary, k| vary | (k.wide() ^ first.wide()));
            if seen.in_order {
                let pairs = keys[1..].iter().zip(keys);
                let ordered = pairs.fold(true, |ok, (&n, &k)| ok & !k.after(n));
                seen.in_order = ordered && !last.after(keys[0]);
                last = keys[keys.len() - 1];
            }
        });
        seen
    }

    /// Sorts a bucket that fits the cache, from its blocks to its places.
    fn finish(&mut self, list: List, at: usize, may: u64, first: &[u64]) {
        self.claim(at, list.keys);
        // SAFETY: `list.keys` places of the array, claimed: no live block lies there.
        let home = unsafe {
            std::slice::from_raw_parts_mut(
                self.array().wrapping_add(at).cast::<std::mem::MaybeUninit<T>>(),
                list.keys,
            )
        };
        let home = home.as_mut_ptr().cast::<T>();
        if list.keys > FEW && self.apart(list, home, may, first) {
            return self.drop_list(list);
        }
        // One read of the bucket at most, none when its first keys tell all there is to know:
        // every bit that may vary does, and they are not in order.
        let mut seen = self.look(List { keys: list.keys.min(FIRST), ..list });
        if seen.in_order || seen.vary != may {
            seen = self.look(list);
        }
        if list.keys <= FEW || seen.in_order {
            self.write_home(list, home);
        } else {
            let shape = Tops::of(first, list.keys).shape();
            self.sort_to(Source::Blocks(list), list.keys, home, seen.vary, shape);
        }
        self.drop_list(list);
        if list.keys <= FEW && !seen.in_order {
            // SAFETY: the places claimed, written.
            insertion(unsafe { std::slice::from_raw_parts_mut(home, list.keys) });
        }
    }

    /// When most of the first keys are one value: the keys under it to the start of `home`, those
    /// over it to the end, both sorted, the value between them. False: nothing done.
    fn apart(&mut self, list: List, home: *mut T, may: u64, first: &[u64]) -> bool {
        let Some(value) = common(first) else { return false };
        let value = T::narrow(value);
        let (mut under, mut over) = (0, list.keys);
        self.blocks(list, |keys| {
            for &key in keys {
                // SAFETY: at each key, `under` + 1 <= `over`: the keys gone to both ends are fewer
                // than those of the list, whose places are claimed.
                unsafe {
                    *home.add(under) = key;
                    *home.add(over - 1) = key;
                }
                under += usize::from(value.after(key));
                over -= usize::from(key.after(value));
            }
        });
        // SAFETY: the same places; none is read before it is written.
        unsafe { (under..over).for_each(|i| *home.add(i) = value) };
        for (from, len) in [(home, under), (home.wrapping_add(over), list.keys - over)] {
            if len > 1 {
                self.sort_to(Source::Side(from, len), len, from, may, Shape::default());
            }
        }
        true
    }

    /// The keys of the list as they are to `home`.
    fn write_home(&self, list: List, home: *mut T) {
        let mut to = home;
        self.blocks(list, |keys| {
            // SAFETY: the places claimed, as many as the list has keys.
            unsafe { std::ptr::copy_nonoverlapping(keys.as_ptr(), to, keys.len()) };
            to = to.wrapping_add(keys.len());
        });
    }

    /// Calls `f` on the keys, by slices.
    #[inline(always)]
    fn read_from(&self, source: Source<T>, mut f: impl FnMut(&[T])) {
        match source {
            Source::Blocks(list) => self.blocks(list, f),
            // SAFETY: the keys of the source, which the caller does not write to meanwhile.
            Source::Side(from, keys) => f(unsafe { std::slice::from_raw_parts(from, keys) }),
        }
    }

    /// Sorts the `keys` keys of the source, whose bits `vary`, to `home`, their places (where they
    /// may be already); `shape`: what its first keys told.
    fn sort_to(&mut self, source: Source<T>, keys: usize, home: *mut T, vary: u64, shape: Shape) {
        match self.counts(keys, vary) {
            true => self.count(source, keys, home, vary),
            false => self.by_digits(source, keys, home, vary, shape),
        }
    }

    /// Whether the keys have about as many values at most as they are, on the bits from the lowest
    /// that varies to the highest: the counters take no more room than the keys, which the cache
    /// holds. Identifiers, each value of a range once, 30 and 100 million `u32`: 0.5 and 0.23 of
    /// the time of two digits, whose places evict each other (Snapdragon X).
    fn counts(&self, keys: usize, vary: u64) -> bool {
        let bits = u64::BITS - vary.leading_zeros() - vary.trailing_zeros();
        bits <= usize::BITS - (keys - 1).leading_zeros()
    }

    /// Each value counted, then written as many times, with the bits that all the keys share.
    #[inline(never)]
    fn count(&mut self, source: Source<T>, keys: usize, home: *mut T, vary: u64) {
        let low = vary.trailing_zeros();
        let values = 1usize << (u64::BITS - vary.leading_zeros() - low);
        if crate::engines::counting::in_bytes(values) {
            return self.count_in_bytes(source, keys, home, (low, values));
        }
        let mut any = 0;
        let mut counts = self.zeros(values);
        let c = counts.as_mut_ptr();
        self.read_from(source, |keys| {
            any = keys[0].wide();
            for k in keys {
                // SAFETY: under `values`, the length of `counts`.
                unsafe { *c.add((k.wide() >> low) as usize & (values - 1)) += 1 }
            }
        });
        let shared = any & !((values as u64 - 1) << low);
        // SAFETY: the keys' places, which are read no more.
        let home = unsafe { std::slice::from_raw_parts_mut(home, keys) };
        let mut at = 0;
        for (value, &count) in counts.iter().enumerate() {
            let (key, count) = (T::narrow(shared | (value as u64) << low), count as usize);
            // Four at once while there is room: most runs are short, the next ones write over
            // the surplus.
            match home.get_mut(at..at + 4) {
                Some(four) if count <= 4 => four.fill(key),
                _ => home[at..at + count].fill(key),
            }
            at += count;
        }
        self.counts = counts;
    }

    /// `count`, the counters of one byte: `values` of them, from the bit `low` up.
    #[inline(never)]
    fn count_in_bytes(
        &mut self,
        source: Source<T>,
        keys: usize,
        home: *mut T,
        (low, values): (u32, usize),
    ) {
        let mut any = 0;
        let mut counts = ByteCounts::new(values);
        self.read_from(source, |keys| {
            any = keys[0].wide();
            counts.add(keys, |key| (key.wide() >> low) as usize);
        });
        let shared = any & !((values as u64 - 1) << low);
        // SAFETY: the keys' places, which are read no more.
        let home = unsafe { std::slice::from_raw_parts_mut(home, keys) };
        counts.write(home, values, |value| T::narrow(shared | (value as u64) << low));
    }

    /// The table of the counters, `values` zeros: to be given back to `self.counts`.
    fn zeros(&mut self, values: usize) -> Vec<u32> {
        let mut counts = std::mem::take(&mut self.counts);
        counts.clear();
        counts.resize(values, 0);
        counts
    }

    /// One digit or two of the highest bits that vary, about two values per key; then the keys of
    /// one value put in order, if bits are left.
    fn by_digits(&mut self, source: Source<T>, keys: usize, home: *mut T, vary: u64, shape: Shape) {
        let log = usize::BITS - (keys - 1).leading_zeros();
        let all = vary.count_ones();
        if two_digits_do(keys, vary) {
            // Every bit in two small digits: nothing to repair.
            let digit = Digit::of(vary, all);
            if digit.bits == all {
                return self.by_two(source, keys, home, digit);
            }
        }
        // Clumps: a digit that tells them apart, a counter per key about.
        let bits = match shape.clumped {
            true => (log + 1).min(self.plan.widest),
            false => (log + shape.narrow).saturating_sub(T::FEW_LOG),
        };
        let split = Digit::of(vary, bits.clamp(1, all));
        if log > T::FEW_LOG && T::nets(split.below()) > 0 {
            self.by_nets(source, keys, home, split);
        } else if shape.clumped {
            let digit = Digit::of(vary, (log + 1).min(self.plan.widest).min(all));
            self.one_digit(source, keys, home, digit);
            self.settle_under(home, keys, digit, all);
        } else {
            // Small counters cost next to nothing: a run of a few hundred keys gets 16 values per
            // key, and nearly nothing is left to repair.
            let bits = match log < self.plan.widest {
                true => log + 4,
                false => (log + 2).max(2 * EXACT),
            };
            let digit = Digit::of(vary, bits.min(all));
            self.by_two(source, keys, home, digit);
            self.settle_under(home, keys, digit, all);
        }
    }

    /// The keys to the buffer by one digit, then those of each value to their places, sorted by the
    /// networks on the way; too many of a value: by digits again.
    fn by_nets(&mut self, source: Source<T>, keys: usize, home: *mut T, digit: Digit) {
        self.room.reserve(keys);
        let room = self.room.as_mut_ptr().cast::<T>();
        self.one_digit(source, keys, room, digit);
        // The counters tell where each value ends; both are out of the way of what comes next.
        let ends = std::mem::take(&mut self.counts);
        let spare = std::mem::take(&mut self.spare);
        let held = std::mem::replace(&mut self.room, spare);
        let (low, most) = (digit.below(), T::nets(digit.below()));
        let mut from = 0;
        for &end in &ends {
            let end = end as usize;
            let n = end - from;
            if n == 0 {
                continue;
            }
            // SAFETY: the `n` keys of a value, written in the buffer; their places, which nothing
            // reads any more. `OVER` more are in the buffer, and those places are written later,
            // by the next values.
            unsafe {
                let (out, to) = (room.add(from), home.add(from));
                if n <= most && end + OVER <= keys {
                    T::sort_by_nets(out, to, n, low);
                } else {
                    self.sort_run(out, to, n);
                }
            }
            from = end;
        }
        self.counts = ends;
        self.spare = std::mem::replace(&mut self.room, held);
    }

    /// `two_digits` on the bits of `digit`.
    fn by_two(&mut self, source: Source<T>, keys: usize, home: *mut T, digit: Digit) {
        match digit.is_one_run() {
            true => self.two_digits(source, keys, home, digit.bits, |key| digit.pick_one_run(key)),
            false => self.two_digits(source, keys, home, digit.bits, |key| digit.pick(key)),
        }
    }

    /// `settle`, if bits are left under `digit`, of the `all` that vary.
    fn settle_under(&mut self, home: *mut T, keys: usize, digit: Digit, all: u32) {
        if digit.bits < all {
            self.settle(home, keys, digit.shift);
        }
    }

    /// Sorts `keys` keys at their places `home`, in order by their bits from `shift` up: neighbours
    /// by insertion, but where many share these bits, by digits again.
    fn settle(&mut self, home: *mut T, keys: usize, shift: u32) {
        // SAFETY: the keys' places, written; this slice is used no more after the insertion.
        let sorted = unsafe { std::slice::from_raw_parts_mut(home, keys) };
        if !crowded(sorted, shift) && near(sorted) {
            return;
        }
        let mut from = 0;
        while from < keys {
            // SAFETY: as above, the keys not settled yet.
            let rest = unsafe { std::slice::from_raw_parts_mut(home.add(from), keys - from) };
            let value = rest[0].wide() >> shift;
            let len = rest.iter().position(|k| k.wide() >> shift != value).unwrap_or(rest.len());
            let run = rest.as_mut_ptr();
            self.sort_run(run, run, len);
            from += len;
        }
    }

    /// Sorts the `n` keys at `from`, that a digit left together, to `to`, their places: the same
    /// ones, or apart.
    pub(super) fn sort_run(&mut self, from: *const T, to: *mut T, n: usize) {
        self.sort_run_by(from, to, n, true)
    }

    /// As `sort_run`; `asked`: a value that most of the keys have is looked for, and set aside.
    fn sort_run_by(&mut self, from: *const T, to: *mut T, n: usize, asked: bool) {
        if n <= SHORT {
            // SAFETY: the keys, their places.
            unsafe {
                std::ptr::copy(from, to, n);
                return insertion(std::slice::from_raw_parts_mut(to, n));
            }
        }
        // SAFETY: the keys; this slice is used no more where they are sorted below.
        let run = unsafe { std::slice::from_raw_parts(from, n) };
        let some: [u64; 16] = std::array::from_fn(|i| run[i * n / 16].wide());
        let vary = varying(run);
        if vary == 0 {
            // SAFETY: as above.
            unsafe { std::ptr::copy(from, to, n) };
        } else if self.by_blocks(from, to, n, vary) {
            // Sorted there.
        } else if let Some(value) = common(&some).filter(|_| asked) {
            let (under, over) = self.around(from, to, n, T::narrow(value));
            // Each turn sets a quarter of the keys aside, or leaves the next one to a digit: 16
            // keys may all lie, and a turn for each nine keys would be a stack as deep as the run.
            let asked = 4 * (n - under - over) >= n;
            self.sort_run_by(to, to, under, asked);
            let to = to.wrapping_add(n - over);
            self.sort_run_by(to, to, over, asked);
        } else {
            // Fewer bits vary at each turn. Keys left together fill a part of their range only.
            let shape = Shape { clumped: false, narrow: 1 };
            self.sort_to(Source::Side(from, n), n, to, vary, shape);
        }
    }

    /// Sorts the `n` keys at `from`, whose bits `vary`, to `to`, their places, the same or apart:
    /// blocks of the networks, merged. False, nothing done: too many keys, or no networks for them.
    fn by_blocks(&mut self, from: *const T, to: *mut T, n: usize, vary: u64) -> bool {
        let low = u64::MAX >> vary.leading_zeros();
        let most = T::nets(low);
        // Few bits left: counted, or sorted by two small digits, at less cost.
        if n > most << BLOCKS_LOG || self.counts(n, vary) || two_digits_do(n, vary) {
            return false;
        }
        let levels = n.div_ceil(most).next_power_of_two().trailing_zeros();
        let places = (most << levels) + OVER;
        self.room.clear();
        self.room.reserve(2 * places);
        let a = self.room.as_mut_ptr().cast::<T>();
        // SAFETY: `places` from `a` on, as many from `b` on; the keys, and their places, out of
        // both.
        unsafe {
            let b = a.add(places);
            a.copy_from_nonoverlapping(from, n);
            let sorted = if T::sort_by_blocks(a, b, n, levels, low) { a } else { b };
            to.copy_from_nonoverlapping(sorted, n);
        }
        true
    }

    /// The `n` keys at `from` to `to`, the same place or apart: those under `value` first, then
    /// those equal, then those over it. How many are under, how many over.
    fn around(&mut self, from: *const T, to: *mut T, n: usize, value: T) -> (usize, usize) {
        self.spare.reserve(n);
        let aside = self.spare.as_mut_ptr().cast::<T>();
        let (mut under, mut over) = (0, 0);
        // SAFETY: `n` keys, as many places, a buffer with room for as many; `under` never passes
        // the key that is read.
        unsafe {
            for i in 0..n {
                let key = *from.add(i);
                *to.add(under) = key;
                *aside.add(over) = key;
                under += usize::from(value.after(key));
                over += usize::from(key.after(value));
            }
            (under..n - over).for_each(|i| *to.add(i) = value);
            std::ptr::copy_nonoverlapping(aside, to.add(n - over), over);
        }
        (under, over)
    }

    /// The keys of the source to their places by one digit.
    fn one_digit(&mut self, source: Source<T>, keys: usize, home: *mut T, digit: Digit) {
        let source = self.out_of_home(source, home);
        match digit.is_one_run() {
            true => self.place_by(source, keys, home, digit.values(), |k| digit.pick_one_run(k)),
            false => self.place_by(source, keys, home, digit.values(), |k| digit.pick(k)),
        }
    }

    /// As `one_digit`, the digit of `values` values that `pick` takes; the source is not at `home`.
    fn place_by(
        &mut self,
        source: Source<T>,
        keys: usize,
        home: *mut T,
        values: usize,
        pick: impl Fn(u64) -> usize,
    ) {
        #[cfg(target_arch = "x86_64")]
        if super::recent_cpu() {
            // SAFETY: the instructions it is compiled for are there.
            return unsafe { self.place_by_recent(source, keys, home, values, pick) };
        }
        self.place_by_any(source, keys, home, values, pick)
    }

    /// `place_by`, compiled for the recent x86-64 processors.
    #[cfg(target_arch = "x86_64")]
    #[target_feature(enable = "bmi1,bmi2")]
    #[inline(never)]
    unsafe fn place_by_recent(
        &mut self,
        source: Source<T>,
        keys: usize,
        home: *mut T,
        values: usize,
        pick: impl Fn(u64) -> usize,
    ) {
        self.place_by_body(source, keys, home, values, pick)
    }

    /// `place_by`, for any processor.
    #[inline(never)]
    fn place_by_any(
        &mut self,
        source: Source<T>,
        keys: usize,
        home: *mut T,
        values: usize,
        pick: impl Fn(u64) -> usize,
    ) {
        self.place_by_body(source, keys, home, values, pick)
    }

    /// What `place_by` does.
    #[inline(always)]
    fn place_by_body(
        &mut self,
        source: Source<T>,
        keys: usize,
        home: *mut T,
        values: usize,
        pick: impl Fn(u64) -> usize,
    ) {
        let mut counts = self.zeros(values);
        let c = counts.as_mut_ptr();
        // SAFETY (both loops): a digit is under `values`, the length of `counts`; the places
        // are the keys', none of the source is there, and the counts are those of the same keys.
        self.read_from(source, |keys| {
            keys.iter().for_each(|k| unsafe { *c.add(pick(k.wide())) += 1 })
        });
        starts(&mut counts);
        let c = counts.as_mut_ptr();
        self.read_from(source, |keys| {
            for &key in keys {
                unsafe { place(home, c.add(pick(key.wide())), key) }
            }
        });
        debug_assert_eq!(counts.last().map(|&end| end as usize), Some(keys));
        self.counts = counts;
    }

    /// The source, copied to the buffer if it lies at `home`.
    fn out_of_home(&mut self, source: Source<T>, home: *const T) -> Source<T> {
        match source {
            Source::Side(from, keys) if from == home => {
                self.room.clear();
                self.room.reserve(keys);
                let room = self.room.as_mut_ptr().cast::<T>();
                // SAFETY: the keys of the source, to a buffer with room for them.
                unsafe { std::ptr::copy_nonoverlapping(from, room, keys) };
                Source::Side(room, keys)
            },
            source => source,
        }
    }

    /// As `one_digit`, in two passes: the lower half of the digit (`bits` bits, those that `pick`
    /// takes) into the buffer, then the upper half to the places.
    fn two_digits(
        &mut self,
        source: Source<T>,
        keys: usize,
        home: *mut T,
        bits: u32,
        pick: impl Fn(u64) -> usize,
    ) {
        #[cfg(target_arch = "x86_64")]
        if super::recent_cpu() {
            // SAFETY: the instructions it is compiled for are there.
            return unsafe { self.two_digits_recent(source, keys, home, bits, pick) };
        }
        self.two_digits_any(source, keys, home, bits, pick)
    }

    /// `two_digits`, compiled for the recent x86-64 processors.
    #[cfg(target_arch = "x86_64")]
    #[target_feature(enable = "bmi1,bmi2")]
    #[inline(never)]
    unsafe fn two_digits_recent(
        &mut self,
        source: Source<T>,
        keys: usize,
        home: *mut T,
        bits: u32,
        pick: impl Fn(u64) -> usize,
    ) {
        self.two_digits_body(source, keys, home, bits, pick)
    }

    /// `two_digits`, for any processor.
    #[inline(never)]
    fn two_digits_any(
        &mut self,
        source: Source<T>,
        keys: usize,
        home: *mut T,
        bits: u32,
        pick: impl Fn(u64) -> usize,
    ) {
        self.two_digits_body(source, keys, home, bits, pick)
    }

    /// What `two_digits` does.
    #[inline(always)]
    fn two_digits_body(
        &mut self,
        source: Source<T>,
        keys: usize,
        home: *mut T,
        bits: u32,
        pick: impl Fn(u64) -> usize,
    ) {
        let lower = bits.div_ceil(2);
        let (low, high) = ((1usize << lower) - 1, (1usize << (bits - lower)) - 1);
        let mut counts = self.zeros(low + 1 + high + 1);
        self.room.reserve(keys);
        let room = self.room.as_mut_ptr().cast::<T>();
        let (a, b) = counts.split_at_mut(low + 1);
        let (pa, pb) = (a.as_mut_ptr(), b.as_mut_ptr());
        // SAFETY (the three loops): a digit is `low` at most, or `high`; the buffer has room for
        // the keys, the source is read no more when their places are written, and the counts are
        // those of the same keys.
        self.read_from(source, |keys| {
            for k in keys {
                let digits = pick(k.wide());
                unsafe {
                    *pa.add(digits & low) += 1;
                    *pb.add(digits >> lower & high) += 1;
                }
            }
        });
        starts(a);
        starts(b);
        let (pa, pb) = (a.as_mut_ptr(), b.as_mut_ptr());
        self.read_from(source, |keys| {
            for &key in keys {
                unsafe { place(room, pa.add(pick(key.wide()) & low), key) }
            }
        });
        for i in 0..keys {
            unsafe {
                let key = *room.add(i);
                place(home, pb.add(pick(key.wide()) >> lower & high), key);
            }
        }
        self.counts = counts;
    }
}

/// Whether two digits small enough for `keys` keys, two at least, hold every bit of `vary`.
fn two_digits_do(keys: usize, vary: u64) -> bool {
    let log = usize::BITS - (keys - 1).leading_zeros();
    vary.count_ones() <= 2 * (log.min(EXACT + 1) - 1)
}

/// Writes `key` at the next place of its value, told by its counter.
///
/// # Safety
/// `counter` is valid, and the place it tells is one of the room that `to` starts.
#[inline(always)]
unsafe fn place<T>(to: *mut T, counter: *mut u32, key: T) {
    // SAFETY: the contract.
    unsafe {
        to.add(*counter as usize).write(key);
        *counter += 1;
    }
}
