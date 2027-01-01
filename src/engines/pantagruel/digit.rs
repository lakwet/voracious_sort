//! A digit: bits taken in a key, those that never vary left out.

/// The runs of bits a digit is made of, at most. Past them, the lower bits are left to the
/// repair.
const RUNS: usize = 3;

/// The highest of the bits that vary, side by side: up to `RUNS` runs of them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Digit {
    /// Of each run: how far it goes down, and the bits it holds there.
    runs: [(u32, u64); RUNS],
    /// The lowest bit taken.
    pub(super) shift: u32,
    pub(super) bits: u32,
}

/// `len` ones (1 to 64) from the bit 0 up.
fn ones(len: u32) -> u64 { u64::MAX >> (u64::BITS - len) }

/// The highest run of ones in `bits` (not 0): its lowest bit, its length.
fn highest_run(bits: u64) -> (u32, u32) {
    let zeros = bits.leading_zeros();
    let len = (bits << zeros).leading_ones();
    (u64::BITS - zeros - len, len)
}

impl Digit {
    /// The `most` highest bits of `vary` (some), or fewer: those of its highest runs.
    pub(super) fn of(vary: u64, most: u32) -> Self {
        let mut found = [(0, 0); RUNS];
        let (mut rest, mut bits) = (vary, 0);
        for run in &mut found {
            if rest == 0 || bits == most {
                break;
            }
            let (low, len) = highest_run(rest);
            rest &= !(ones(len) << low);
            // The upper end of the run, if it holds more than what is wanted.
            let taken = len.min(most - bits);
            *run = (low + len - taken, taken);
            bits += taken;
        }
        let mut digit = Self { runs: [(0, 0); RUNS], shift: 0, bits };
        let mut below = bits;
        for (run, &(low, len)) in digit.runs.iter_mut().zip(&found).filter(|(_, f)| f.1 > 0) {
            below -= len;
            // `below` bits of the digit are lower in the key too: `low` is not under it.
            *run = (low - below, ones(len) << below);
            digit.shift = low;
        }
        digit
    }

    /// Whether the bits taken are side by side in the key.
    pub(super) fn is_one_run(&self) -> bool { self.runs[1].1 == 0 }

    /// The digit of a key's bits.
    #[inline(always)]
    pub(super) fn pick(&self, key: u64) -> usize {
        let [a, b, c] = self.runs;
        ((key >> a.0 & a.1) | (key >> b.0 & b.1) | (key >> c.0 & c.1)) as usize
    }

    /// As `pick`, when the bits are side by side.
    #[inline(always)]
    pub(super) fn pick_one_run(&self, key: u64) -> usize {
        (key >> self.shift) as usize & (self.values() - 1)
    }

    /// The bits under the lowest one taken: of keys of one value, only these may vary (the
    /// digit takes the highest that do).
    pub(super) fn below(&self) -> u64 { (1 << self.shift) - 1 }

    /// The bits of the key behind these bits of the digit.
    pub(super) fn key_bits(&self, bits: u64) -> u64 {
        self.runs.iter().fold(0, |all, &(down, run)| all | (bits & run) << down)
    }

    /// How many values it has.
    pub(super) fn values(&self) -> usize { 1 << self.bits }
}
