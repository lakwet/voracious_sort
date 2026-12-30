//! Small arrays in place, by regions (`Config::small`, and the trials of `Config::regions`
//! without `Config::grouped`): arrays that the largest cache holds. Each thread splits a part
//! of the array in place; the regions of keys that are not in their bucket's place are
//! exchanged; the buckets are sorted where they are. No slot, no chain, no buffer per bucket:
//! what the split in place through slots sets up for each thread (a few MiB, whatever the
//! array) costs a small array more than its sort.
//!
//! No bet: the digit is the one the split through slots takes, read on every key.

use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};
use std::sync::Mutex;

use super::crew::Crew;
use super::digits::{Hist, Key, BUCKETS};
use super::gather::{sort_pieces, Below};
use super::known::Scratch;
use super::top::{others, Digit};

/// The bytes of the largest array sorted by these paths: the largest cache.
pub(super) fn max_bytes() -> usize { crate::cache::largest_bytes() }

/// A pointer the threads share: each writes or reads places of its own.
pub(super) struct Shared<T>(pub(super) *mut T);

// SAFETY: the threads touch disjoint places (see `sort`).
unsafe impl<T: Send> Send for Shared<T> {}
// SAFETY: as above.
unsafe impl<T: Send> Sync for Shared<T> {}

impl<T> Shared<T> {
    /// The pointer; a method, so that closures capture the whole value.
    pub(super) fn get(&self) -> *mut T { self.0 }
}

/// The place of the keys of digit `d` among the buckets, in the keys' order
/// (`top.first`: the digit of the smallest ones).
#[inline(always)]
fn place(d: usize, first: usize) -> usize { (d + BUCKETS - first) % BUCKETS }

/// The parts of `n` keys for `threads` threads: their ends, the last one `n`.
pub(super) fn parts(n: usize, threads: usize) -> Vec<usize> {
    (1..=threads).map(|p| (n as u128 * p as u128 / threads as u128) as usize).collect()
}

/// The low bits of the digit left out of the split of `bytes` of keys, so that
/// its buckets hold `least` bytes or more on even keys (two buckets at least);
/// none for `least` 0.
pub(super) fn merged(bytes: usize, least: usize) -> u32 {
    match least {
        0 => 0,
        least => 8 - (bytes / least).max(2).ilog2().min(8),
    }
}

/// The bit from which the keys of the bucket `b` are equal, when the digit at
/// `shift` is split without its `merged` low bits, from the value `first` on:
/// that of the bucket's first and last values of the digit; `bit`, that of all
/// the keys, for the bucket that goes past the digit's last value.
pub(super) fn bucket_bit(b: usize, merged: u32, shift: u32, first: usize, bit: u32) -> u32 {
    let (lo, hi) = ((b << merged) + first, ((b + 1) << merged) - 1 + first);
    match lo < BUCKETS && hi >= BUCKETS {
        true => bit,
        false => shift + usize::BITS - ((lo % BUCKETS) ^ (hi % BUCKETS)).leading_zeros(),
    }
}

/// How `sort_in_place` works: buckets of `least` bytes at least (0: the whole digit);
/// the buckets sorted by `known`'s passes through a copy.
#[derive(Clone, Copy, Debug)]
pub(super) struct InPlace {
    pub(super) least: usize,
    pub(super) known: bool,
}

/// Calls `work` once with each number below `tasks`, on the threads of `crew`.
pub(super) fn each(tasks: usize, crew: &Crew, work: impl Fn(usize) + Sync) {
    let taken = AtomicUsize::new(0);
    crew.run(tasks.min(crew.threads()), &|_| loop {
        let i = taken.fetch_add(1, Relaxed);
        if i >= tasks {
            break;
        }
        work(i);
    });
}

/// Splits `part` in place on the digit at `shift` without its `merged` low bits (buckets
/// in the keys' order from `first`): the keys at the head of each bucket swapped to the
/// next free place of their own, four a round, the largest bucket left for the end (the
/// others full, it holds its keys). Returns the buckets' counts.
pub(super) fn flag<T: Key>(part: &mut [T], shift: u32, first: usize, merged: u32) -> Hist {
    let place = |k: &T| place(k.digit(shift), first) >> merged;
    let hist = count_by(part, place);
    swap_by(part, place, &hist);
    hist
}

/// The keys of `part` counted by their bucket (`place`, below `BUCKETS`).
pub(super) fn count_by<T: Key>(part: &[T], place: impl Fn(&T) -> usize) -> Hist {
    let mut hist = [0usize; BUCKETS];
    let (quads, rest) = part.as_chunks::<4>();
    for q in quads {
        let d: [usize; 4] = std::array::from_fn(|i| place(&q[i]));
        d.iter().for_each(|&d| hist[d] += 1);
    }
    rest.iter().for_each(|k| hist[place(k)] += 1);
    hist
}

/// Splits `part` in place into its buckets (`place`), `hist` their counts: see `flag`. Returns the
/// buckets gone through, no more than the keys and the buckets: a round takes those still open
/// alone, each of which places a key unless the others have filled it. Nearly sorted keys may take
/// a round per key: with every bucket looked at in each, 100 000 of them took 11 ms on 4 threads
/// instead of 0.2 (Apple M2).
pub(super) fn swap_by<T: Key>(part: &mut [T], place: impl Fn(&T) -> usize, hist: &Hist) -> usize {
    assert_eq!(hist.iter().sum::<usize>(), part.len(), "gargantua: counts of another part");
    let mut heads = super::digits::offsets(hist);
    let tails: Hist = std::array::from_fn(|b| heads[b] + hist[b]);
    let largest = (0..BUCKETS).max_by_key(|&b| hist[b]).unwrap_or(0);
    let keys = part.as_mut_ptr();
    // The buckets with places left to fill, in order: the first `opened` of `open`.
    let (mut open, mut opened, mut visits) = ([0usize; BUCKETS], 0, 0);
    for b in (0..BUCKETS).filter(|&b| b != largest && hist[b] > 0) {
        (open[opened], opened) = (b, opened + 1);
    }
    while opened > 0 {
        visits += opened;
        let round = std::mem::take(&mut opened);
        for r in 0..round {
            let b = open[r];
            let (mut at, end) = (heads[b], tails[b]);
            while at + 4 <= end {
                // SAFETY: `at + 3` is below the bucket's end, in `part`; a head is below
                // its bucket's end while a key of that bucket is found out of the places
                // filled (each key is placed once: the places below a head are not read).
                unsafe {
                    let d: [usize; 4] = std::array::from_fn(|i| place(&*keys.add(at + i)));
                    for (i, &d) in d.iter().enumerate() {
                        std::ptr::swap(keys.add(at + i), keys.add(heads[d]));
                        heads[d] += 1;
                    }
                }
                at += 4;
            }
            for at in at..end {
                // SAFETY: as above, a key at a time.
                unsafe {
                    let d = place(&*keys.add(at));
                    std::ptr::swap(keys.add(at), keys.add(heads[d]));
                    heads[d] += 1;
                }
            }
            if heads[b] < end {
                (open[opened], opened) = (b, opened + 1);
            }
        }
    }
    visits
}

/// The group of each bucket, for `groups` groups (256 at most) of successive buckets
/// that hold about as many keys each: a bucket goes to the group its first key would
/// have if the keys were shared evenly; one of over two even shares to the next group, for
/// itself: it covers that one and the bucket after it starts a later one. A group of several
/// buckets is then under three even shares: less than one for its first buckets, two at most
/// for the last.
pub(super) fn groups_of(hist: &Hist, groups: usize) -> [u8; BUCKETS] {
    let n = hist.iter().sum::<usize>().max(1) as u128;
    let (mut group, mut before) = ([0u8; BUCKETS], 0usize);
    for (g, &count) in group.iter_mut().zip(hist) {
        let even = before as u128 * groups as u128 / n;
        let alone = count as u128 * groups as u128 > 2 * n;
        *g = (even + alone as u128).min(groups as u128 - 1) as u8;
        before += count;
    }
    group
}

/// Exchanges the regions of `keys` that are not in their bucket's place, from the
/// `graph` of the parts' counts (`global`: the buckets' sizes): with `paired`, the
/// regions two buckets hold of each other first, by all the threads; the others by
/// the calling thread, the largest bucket first. Returns the buckets' ends.
fn exchange<T: Key>(
    keys: &mut [T],
    mut graph: super::regions::RegionsGraph,
    global: &[usize],
    paired: bool,
    crew: &Crew,
) -> Vec<usize> {
    use super::regions::{swap_countries, Swap};
    let buckets = global.len();
    if paired {
        // Each exchange brings its keys home, so no other one touches them.
        let swaps: Vec<Swap> = (0..buckets).flat_map(|b| graph.two_cycle(b)).collect();
        super::crew::mark("pairs");
        let home = Shared(keys.as_mut_ptr());
        each(swaps.len(), crew, |i| {
            let (len, (_, a), (_, b)) = swaps[i];
            // SAFETY: two regions of `len` keys of the array, each in the place of the
            // other's bucket, that the graph gives to this exchange alone.
            unsafe { std::ptr::swap_nonoverlapping(home.get().add(a), home.get().add(b), len) };
        });
    }
    let mut bucket_ends = vec![0usize; buckets];
    let (mut countries, mut rest, mut at) = (Vec::with_capacity(buckets), &mut *keys, 0);
    for (b, &count) in global.iter().enumerate() {
        let (country, tail) = rest.split_at_mut(count);
        countries.push((b, country, at));
        (rest, at) = (tail, at + count);
        bucket_ends[b] = at;
    }
    countries.sort_unstable_by_key(|(_, c, _)| c.len());
    let mut map = vec![0usize; buckets];
    countries.iter().enumerate().for_each(|(i, &(b, _, _))| map[b] = i);
    while let Some((b, broker, offset)) = countries.pop() {
        swap_countries(graph.two_cycle(b), broker, &mut countries, &map, offset);
        swap_countries(graph.two_path(b), broker, &mut countries, &map, offset);
    }
    super::crew::mark("exchanges");
    bucket_ends
}

/// Sorts `keys`, covered by `top`'s digit, in place on the threads of `crew`
/// (`Config::grouped`): as many parts as groups of the digit's values, one per thread,
/// the groups of about as many keys each (`groups_of`, from the counts of
/// every key); each part split in place into the groups; the regions exchanged: a
/// part holds of a group what that group's place holds of the part's own, so nearly
/// all go two by two, by all the threads (`exchange`); each group, then at home,
/// sorted by `leaf`, but those of more than `most` keys, left as they are and returned: one
/// thread each would keep the others waiting. The copies of a value are not counted
/// (`top::others`): `leaf` sets them apart in a pass, in less time than another split takes.
/// With each group returned, the digit that all its keys have, if it is a single bucket: always
/// from three even shares on (`groups_of`).
/// Idea: Regions sort (Obeya, Kahssay, Fan, Shun, SPAA, 2019).
pub(super) fn sort_grouped<T: Key>(
    keys: &mut [T],
    top: Digit,
    crew: &Crew,
    most: usize,
    leaf: &(impl Fn(&mut [T]) + Sync),
) -> Vec<(std::ops::Range<usize>, Option<usize>)> {
    use super::regions::RegionsGraph;
    let n = keys.len();
    let groups = crew.threads().min(n).clamp(1, BUCKETS);
    let ends = parts(n, groups);
    let range = |p: usize| if p == 0 { 0..ends[0] } else { ends[p - 1]..ends[p] };
    let Digit { shift, first } = top;
    let place = |k: &T| place(k.digit(shift), first);
    // Each part's keys counted by the digit, then the groups from all the counts.
    let counts: Vec<Mutex<Hist>> = (0..groups).map(|_| Mutex::new([0; BUCKETS])).collect();
    each(groups, crew, |p| {
        *counts[p].lock().expect("gargantua: lock") = count_by(&keys[range(p)], place);
    });
    let counts: Vec<Hist> =
        counts.into_iter().map(|c| c.into_inner().expect("gargantua: lock")).collect();
    let all: Hist = std::array::from_fn(|b| counts.iter().map(|c| c[b]).sum());
    let group = groups_of(&all, groups);
    let by_group = |hist: &Hist| {
        let mut sums = [0usize; BUCKETS];
        hist.iter().zip(&group).for_each(|(&count, &g)| sums[g as usize] += count);
        sums
    };
    let counts: Vec<Hist> = counts.iter().map(by_group).collect();
    super::crew::mark("groups");
    // Each part split into the groups.
    let home = Shared(keys.as_mut_ptr());
    each(groups, crew, |p| {
        let at = range(p);
        // SAFETY: the parts are disjoint ranges of the array, each taken by one task.
        let part = unsafe { std::slice::from_raw_parts_mut(home.get().add(at.start), at.len()) };
        swap_by(part, |k| group[place(k)] as usize, &counts[p]);
    });
    let counts: Vec<Vec<usize>> = counts.iter().map(|c| c[..groups].to_vec()).collect();
    let mut graph = RegionsGraph::new(groups);
    let global = graph.build(&counts);
    super::crew::mark("graph");
    let group_ends = exchange(keys, graph, &global, true, crew);
    // Each group sorted where it is.
    let home = Shared(keys.as_mut_ptr());
    let place = |g: usize| if g == 0 { 0 } else { group_ends[g - 1] }..group_ends[g];
    let left = Mutex::new(Vec::new());
    each(groups, crew, |g| {
        let at = place(g);
        // SAFETY: the group's own places of the array; each task takes a group once.
        let group = unsafe { std::slice::from_raw_parts_mut(home.get().add(at.start), at.len()) };
        if group.len() > most && others(group) > most {
            left.lock().expect("gargantua: lock").push(at);
        } else {
            leaf(group);
        }
    });
    let digit = |at: &std::ops::Range<usize>| {
        let g = group_ends.partition_point(|&end| end <= at.start);
        let mut held = (0..BUCKETS).filter(|&b| group[b] as usize == g && all[b] > 0);
        held.next().filter(|_| held.next().is_none()).map(|b| (first + b) % BUCKETS)
    };
    let left = left.into_inner().expect("gargantua: lock");
    left.into_iter().map(|at| (at.clone(), digit(&at))).collect()
}

/// Sorts `keys`, equal from `bit` up and covered by `top`'s digit, in place on the
/// threads of `crew` (trial, `Config::regions`): each thread splits its part of the
/// array on `top` where it is (`flag`); the regions of keys that are not in their
/// bucket's place are then exchanged two by two; the buckets are sorted where they
/// are, one thread each: by `leaf`, or with `known` through a copy of one bucket.
/// Beside the array: the parts' counts, and a bucket per thread at most.
/// Idea: Regions sort (Obeya, Kahssay, Fan, Shun, SPAA, 2019).
pub(super) fn sort_in_place<T: Key>(
    keys: &mut [T],
    top: Digit,
    bit: u32,
    how: InPlace,
    crew: &Crew,
    leaf: &(impl Fn(&mut [T]) + Sync),
) {
    use super::regions::RegionsGraph;
    let InPlace { least, known } = how;
    let n = keys.len();
    let threads = crew.threads().min(n).max(1);
    let ends = parts(n, threads);
    let part = |p: usize| if p == 0 { 0..ends[0] } else { ends[p - 1]..ends[p] };
    let Digit { shift, first } = top;
    let merged = merged(size_of_val(keys), least);
    let buckets = BUCKETS >> merged;
    let counts: Vec<Mutex<Vec<usize>>> = (0..ends.len()).map(|_| Mutex::new(Vec::new())).collect();
    let home = Shared(keys.as_mut_ptr());
    each(ends.len(), crew, |p| {
        let range = part(p);
        // SAFETY: the parts are disjoint ranges of the array, each taken by one task.
        let part =
            unsafe { std::slice::from_raw_parts_mut(home.get().add(range.start), range.len()) };
        let hist = flag(part, shift, first, merged);
        *counts[p].lock().expect("gargantua: lock") = hist[..buckets].to_vec();
    });
    let counts: Vec<Vec<usize>> =
        counts.into_iter().map(|c| c.into_inner().expect("gargantua: lock")).collect();
    let mut graph = RegionsGraph::new(buckets);
    let global = graph.build(&counts);
    super::crew::mark("graph");
    let bucket_ends = exchange(keys, graph, &global, false, crew);
    // The buckets sorted where they are, taken one by one by the threads.
    let below = |b| {
        let bit = bucket_bit(b, merged, shift, first, bit);
        Below { bit, split: false, huge: false, known }
    };
    let (taken, home) = (AtomicUsize::new(0), Shared(keys.as_mut_ptr()));
    crew.run(threads, &|_| {
        let (mut scratch, mut copy) = (Scratch::new(), Vec::new());
        loop {
            let b = taken.fetch_add(1, Relaxed);
            if b >= buckets {
                break;
            }
            let (start, end) = (if b == 0 { 0 } else { bucket_ends[b - 1] }, bucket_ends[b]);
            // SAFETY: the bucket's own places of the array; each thread takes a bucket once.
            let out = unsafe { std::slice::from_raw_parts_mut(home.get().add(start), end - start) };
            if !known || out.len() <= T::small_max() {
                leaf(out);
                continue;
            }
            copy.clear();
            copy.extend_from_slice(out);
            let read = |_, f: &mut dyn FnMut(&[T])| f(&copy);
            sort_pieces(read, out, below(b), &mut scratch, leaf);
        }
    });
}
