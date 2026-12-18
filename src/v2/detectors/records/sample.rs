//! The key sample shared by the records' detectors, read once per array.

/// Distinct keys among 512 spread over the array: 500 or more when the
/// array likely holds far more than 4096 distinct keys (about 481 expected
/// for 4096 random keys, at most the number of keys when fewer).
pub(crate) fn sample_distinct<T, E: Fn(&T) -> u128>(arr: &[T], enc: &E, sample: &Sample) -> usize {
    if let Some(d) = sample.distinct.get() {
        return d;
    }
    let mut keys = sample.first(arr, enc, 512);
    keys.sort_unstable();
    keys.dedup();
    sample.distinct.set(Some(keys.len()));
    keys.len()
}

/// Encoded keys at the positions frac(i x golden ratio) x n, read as the
/// tries of the chain ask for them, once per array: `few_keys` reads the
/// first up to 256 (stopping early), `heavy_keys` the first 256,
/// `sample_distinct` 512. Valid while nothing moved: the tries give up
/// before moving anything.
pub(crate) struct Sample {
    keys: std::cell::RefCell<Vec<u128>>,
    distinct: std::cell::Cell<Option<usize>>,
}

impl Sample {
    pub(crate) fn new() -> Self {
        Sample { keys: std::cell::RefCell::new(Vec::new()), distinct: std::cell::Cell::new(None) }
    }

    /// Key `i` of the sample.
    #[inline]
    pub(crate) fn at<T, E: Fn(&T) -> u128>(&self, arr: &[T], enc: &E, i: usize) -> u128 {
        let mut keys = self.keys.borrow_mut();
        let n = arr.len() as u64;
        while keys.len() <= i {
            let j = keys.len() as u64;
            // In u128: the product overflows u64 from 2^32 records.
            let pos = (((j.wrapping_mul(0x9E37_79B9_7F4A_7C15) >> 32) as u128 * n as u128) >> 32)
                as usize;
            keys.push(enc(&arr[pos]));
        }
        keys[i]
    }

    /// A copy of the first `k` keys.
    pub(crate) fn first<T, E: Fn(&T) -> u128>(&self, arr: &[T], enc: &E, k: usize) -> Vec<u128> {
        if k > 0 {
            self.at(arr, enc, k - 1);
        }
        self.keys.borrow()[..k].to_vec()
    }
}

/// Position `i * n / k` (`i <= k`) computed without overflow (the product
/// overflows a 32-bit usize from 68 million records at `i = 63`).
#[inline]
pub(crate) fn spread(i: usize, k: usize, n: usize) -> usize {
    (i as u128 * n as u128 / k as u128) as usize
}
