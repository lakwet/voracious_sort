//! Where a split cuts: into buckets of one width when the keys are spread evenly, into narrower
//! ones where they are dense otherwise. A sample tells; when it is wrong, buckets are larger or
//! smaller than wanted, and the sort is right all the same.

use std::collections::BinaryHeap;

use super::digit::Digit;
use super::float::{Float, VALUES};
use super::Plan;

/// Keys to look at among `keys`: about one in a thousand, enough for 256 buckets to have 16 each,
/// not so many that sorting them shows. `few`: one in 64, when there are not many buckets.
pub(super) fn looks(keys: usize, few: bool) -> usize {
    match few {
        true => (keys / 64).clamp(1 << 8, 1 << 12),
        false => (keys / 1024).clamp(1 << 12, 1 << 14),
    }
}

/// The bits looked at to cut unevenly, as few as do: a table of a page to begin with, which the L1
/// holds; of 256 KiB at most, for floats, whose exponent takes the first 11 or 12.
const FINE: [u32; 4] = [12, 14, 16, 18];

/// The most buckets of an uneven cut: a byte tells the bucket of a value.
const MOST: usize = 1 << u8::BITS;

/// The fewest bits of a split; of one of few keys.
const LEAST: [u32; 2] = [5, 3];

/// How many times the mean a bucket holds before the keys are uneven: twice is common in a sample
/// of 16 keys per bucket. Unless it holds no more than the keys aimed at: nothing is then to be
/// gained. Three times the aim was let through at first: a fifth of a million floats of both signs,
/// half of them in each of two buckets, passed for even (Snapdragon X, 10 ns a key for 5.4 once
/// cut).
const UNEVEN: usize = 3;

/// The buckets of a split.
pub(super) struct Cut {
    pub(super) digit: Digit,
    /// The bucket of each value of the digit; empty: the value itself.
    pub(super) map: Vec<u8>,
    /// Of each bucket, the bits that may vary there.
    pub(super) may: Vec<u64>,
    /// The digit is this one: keys over many orders of magnitude.
    pub(super) float: Option<Float>,
    /// A value that most keys have: three buckets, the keys under it, equal, over it.
    pub(super) around: Option<u64>,
}

/// Values of the digit side by side: all those of the same upper bits.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
struct Node {
    /// Keys of the sample there: the first field, by which nodes compare.
    seen: usize,
    values: usize,
    from: usize,
}

impl Cut {
    /// The buckets of `keys` keys whose bits `vary`; `sample`: the bits of some
    /// of them. `even`: whatever the sample tells, buckets of one width, where fewer bits vary.
    pub(super) fn new(plan: &Plan, keys: usize, vary: u64, sample: &[u64], even: bool) -> Self {
        if let Some(value) = common(sample).filter(|_| !even) {
            let digit = Digit::of(vary, 1);
            return Self {
                digit,
                map: Vec::new(),
                may: vec![vary, 0, vary],
                float: None,
                around: Some(value),
            };
        }
        let bits = keys.div_ceil(plan.aim).next_power_of_two().trailing_zeros();
        // Fewer buckets than `LEAST` says: a read and a write of the keys for too little.
        let bits = bits
            .clamp(LEAST[usize::from(plan.few)].min(plan.most), plan.most)
            .min(vary.count_ones());
        let level = Digit::of(vary, bits);
        // A share of the sample, from a number of keys.
        let share = |of: usize| (of as u64 * sample.len() as u64).div_ceil(keys as u64) as usize;
        let mean = sample.len().div_ceil(level.values());
        let most = seen(level, sample).into_iter().max().unwrap_or(0);
        if even || most <= share(plan.aim).max(UNEVEN * mean) {
            let may = vec![vary & level.below(); level.values()];
            return Self { digit: level, map: Vec::new(), may, float: None, around: None };
        }
        let aim = share(plan.aim);
        let finest = Digit::of(vary, FINE[FINE.len() - 1].min(vary.count_ones()));
        let digits = |pick: &dyn Fn(u64) -> usize| {
            let mut digits: Vec<u32> = sample.iter().map(|&key| pick(key) as u32).collect();
            digits.sort_unstable();
            digits
        };
        let keys = sample;
        let mut sample = digits(&|key| finest.pick(key));
        // The bits of the finest digit left out, and the keys in values too full all the same.
        let mut coarser = FINE.iter().map(|&bits| finest.bits - bits.min(finest.bits));
        let stuck = |out: u32| -> usize {
            let same = sample.chunk_by(|a, b| a >> out == b >> out);
            same.map(|keys| keys.len()).filter(|&seen| seen > aim).sum()
        };
        // Those left with the most bits are many times one key: no digit cuts them.
        let least = stuck(0) + sample.len() / 16;
        let out = coarser.find(|&out| stuck(out) <= least).unwrap_or(0);
        sample.iter_mut().for_each(|value| *value >>= out);
        let digit = Digit::of(vary, finest.bits - out);
        let limit = (1 << plan.most).min(MOST);
        let nodes = uneven(digit.values(), &sample, aim, limit);
        // Keys of buckets too large all the same: most of them under the finest digit, when the
        // keys are of every magnitude. A digit of their magnitude, if an eighth of the keys is
        // spared a cut by it.
        let crowd = |nodes: &[Node]| -> usize {
            nodes.iter().map(|node| node.seen).filter(|&seen| seen > UNEVEN * aim).sum()
        };
        let crowded = crowd(&nodes);
        if 8 * crowded > keys.len() {
            let float = Float::of(vary);
            let nodes = uneven(VALUES, &digits(&|key| float.pick(key)), aim, limit);
            if 8 * crowd(&nodes) + keys.len() < 8 * crowded {
                let may = nodes.iter().map(|node| vary & float.may(node.from, node.values));
                let (may, map) = (may.collect(), map(VALUES, &nodes));
                return Self { digit, map, may, float: Some(float), around: None };
            }
        }
        let left = |node: &Node| digit.key_bits(node.values as u64 - 1) | digit.below();
        let may = nodes.iter().map(|node| vary & left(node)).collect();
        Self { digit, map: map(digit.values(), &nodes), may, float: None, around: None }
    }
}

/// The bucket of each of the `values` digits.
fn map(values: usize, nodes: &[Node]) -> Vec<u8> {
    let mut map = vec![0; values];
    for (bucket, node) in nodes.iter().enumerate() {
        debug_assert!(bucket < MOST);
        map[node.from..node.from + node.values].fill(bucket as u8);
    }
    map
}

/// The widest buckets of `aim` keys of the sample at most (its digits, sorted, under `values`, a
/// power of two), `limit` (`MOST` at most) in all, in order: the fullest is cut in two again and
/// again.
fn uneven(values: usize, sample: &[u32], aim: usize, limit: usize) -> Vec<Node> {
    let under = |value: usize| sample.partition_point(|&other| (other as usize) < value);
    let sum = |from: usize, values: usize| under(from + values) - under(from);
    let mut open = BinaryHeap::from(vec![Node { seen: sum(0, values), values, from: 0 }]);
    // One value each: nothing to cut.
    let mut done = Vec::new();
    while open.len() + done.len() < limit {
        match open.pop() {
            Some(node) if node.seen <= aim => {
                open.push(node);
                break;
            },
            Some(node) if node.values == 1 => done.push(node),
            Some(node) => {
                let half = node.values / 2;
                for from in [node.from, node.from + half] {
                    open.push(Node { seen: sum(from, half), values: half, from });
                }
            },
            None => break,
        }
    }
    done.extend(open);
    done.sort_unstable_by_key(|node| node.from);
    done
}

/// The value that more than half of the sample has, if there is one (the vote of its keys, two
/// different ones cancelled out).
pub(super) fn common(sample: &[u64]) -> Option<u64> {
    let (mut value, mut votes) = (0, 0usize);
    for &key in sample {
        match (votes, key == value) {
            (0, _) => (value, votes) = (key, 1),
            (_, true) => votes += 1,
            (_, false) => votes -= 1,
        }
    }
    let same = sample.iter().filter(|&&key| key == value).count();
    (2 * same > sample.len()).then_some(value)
}

/// How many keys of the sample each value of the digit has.
fn seen(digit: Digit, sample: &[u64]) -> Vec<usize> {
    let mut seen = vec![0; digit.values()];
    sample.iter().for_each(|&key| seen[digit.pick(key)] += 1);
    seen
}

#[cfg(test)]
mod tests {
    use super::*;

    const PLAN: Plan =
        Plan { block: 4096, finish: 1 << 20, aim: 40_000, most: 8, widest: 12, few: false };

    /// The cut of ten million keys told by `sample`; its buckets are in the order of the keys, and
    /// the keys of one differ in no other bit than those it tells.
    fn cut(sample: &[u64]) -> Cut {
        let vary = sample.iter().fold(0, |vary, k| vary | (k ^ sample[0]));
        let cut = Cut::new(&PLAN, 10_000_000, vary, sample, false);
        assert!(cut.may.len() <= 256);
        let bucket = |key| match (cut.around, cut.map.is_empty()) {
            (None, false) if cut.float.is_some() => {
                usize::from(cut.map[cut.float.unwrap().pick(key)])
            },
            (Some(value), _) => usize::from(key >= value) + usize::from(key > value),
            (None, true) => cut.digit.pick(key),
            (None, false) => usize::from(cut.map[cut.digit.pick(key)]),
        };
        let mut keys = sample.to_vec();
        keys.sort_unstable();
        for pair in keys.windows(2) {
            let (a, b) = (bucket(pair[0]), bucket(pair[1]));
            assert!(a < b || a == b && (pair[0] ^ pair[1]) & !cut.may[a] == 0);
            assert!(b < cut.may.len());
        }
        cut
    }

    #[test]
    fn pantagruel_cut() {
        let random = |i: u64| i.wrapping_add(1).wrapping_mul(0x9E37_79B9_7F4A_7C15);
        let all = |make: &dyn Fn(u64) -> u64| (0..4096).map(make).collect::<Vec<_>>();
        // Even: buckets of one width.
        let even = cut(&all(&random));
        assert!(even.map.is_empty() && even.may == vec![u64::MAX >> 8; 256]);
        // Few keys, half of them in each of two buckets: larger than the aim, they are cut.
        let signs = all(&|i| random(i) >> 63 << 63 | random(i) >> 5);
        let vary = signs.iter().fold(0, |vary, key| vary | (key ^ signs[0]));
        assert!(Cut::new(&PLAN, 200_000, vary, &signs, false).may.len() > 8);
        // Floats: half of the keys on one exponent.
        let floats = cut(&all(&|i| ((random(i) >> 11) as f64).to_bits()));
        assert!(!floats.map.is_empty() && floats.may.len() == 256);
        // A far key: nearly every key under one value of the digit, but of several magnitudes.
        let mut far = all(&|i| random(i) >> 40);
        far[7] = u64::MAX;
        let cut_far = cut(&far);
        assert!(cut_far.float.is_some() && cut_far.may.len() > 64);
        // A far key that differs by one bit: the others are cut all the same.
        far[7] = 1 << 60;
        assert_eq!(cut(&far).may.len(), 256);
        // Two bits apart in the key.
        cut(&all(&|i| (random(i) >> 63) << 40 | u64::from(i % 100 == 0) << 3));
        assert!(cut(&[1, 0]).map.is_empty());
        // Every magnitude: a digit of it, no bucket much fuller than the others.
        let spread = all(&|i| random(i) >> 2 >> (random(i * 31 + 7) % 62));
        let magnitudes = cut(&spread);
        assert!(magnitudes.float.is_some() && magnitudes.may.len() > 64);
        // A value that most keys have.
        let same = cut(&all(&|i| if i % 5 < 3 { 77 << 30 } else { random(i) }));
        assert_eq!((same.around, same.may.len(), same.may[1]), (Some(77 << 30), 3, 0));
        // Asked for buckets of one width: fewer bits in each, whatever the sample.
        for sample in [&all(&|i| if i % 5 < 3 { 77 << 30 } else { random(i) }), &spread] {
            let even = Cut::new(&PLAN, 10_000_000, u64::MAX, sample, true);
            assert!(even.around.is_none() && even.map.is_empty());
            assert_eq!(even.may, vec![u64::MAX >> 8; 256]);
        }
        assert_eq!(common(&[1, 2, 1, 2]), None);
    }
}
