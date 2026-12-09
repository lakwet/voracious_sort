// Part of the `narrow16!` macro body (`mod.rs`), included there: Short arrays and the light chain: the short sort, the light chain and its LSD, the counting lanes of the probes.
// Not a module of its own: it sees the header of the macro (imports, `K`,
// `F`, `enc16`) and the other parts.

/// Short arrays (`MERGE_MAX` to `SHORT_SORT_MAX` keys): the chain's
/// questions, those that mostly fail made cheap or dropped (ideas:
/// blazing-radix `prepare`). One order scan (`run_win`); below `TINY_MAX`
/// probes on 18 keys, beyond them the sample's detectors; then the LSD,
/// through the path only after a sorted head of half the array (Pipe
/// organ): no near-sorted repair, no Verge. Against blazing-radix from 300
/// to 5500 keys: 33 cells lost of 279 where the chain lost 93 (Zen 2),
/// 62 where it lost 79 (Surface).
fn short_sort(arr: &mut [u16]) {
    let n = arr.len();
    // All keys equal: one OR of differences, read only when the first, the
    // middle and the last key agree (Zen 2: Equal 2.2 times faster than the
    // order scan at 5000 keys).
    let first = arr[0];
    if first == arr[n - 1] && first == arr[n / 2] && arr.iter().fold(0, |d, &v| d | (v ^ first)) == 0 {
        trace!("presorted");
        return;
    }
    // One scan: the ascending head (all of it: sorted, or all equal), else
    // descending all through when the first key is above the last (equal
    // keys may open a descending array).
    let p = run_win::<false>(arr);
    if p == n {
        trace!("presorted");
        return;
    }
    if ord(arr[0]) > ord(arr[n - 1]) && desc_reversed(arr) {
        trace!("presorted");
        return;
    }
    let done = if n >= TINY_MAX {
        light_detectors(arr)
    } else if cfg!(target_arch = "aarch64") {
        short_probe(arr)
    } else {
        cheap_probe(arr)
    };
    if done {
        return;
    }
    if tail_first(n, p) {
        let known = Unsorted { ascending_prefix: p, probes: None };
        path(arr, known, &|_: &mut [u16], _: usize| false, &|c: &mut [u16]| light_lsd(c));
    } else {
        light_lsd(arr);
    }
}

/// From `SHORT_SORT_MAX` to `LIGHT_MAX` keys: the short sort's detectors
/// and engine, with the chain's order checks (all keys equal; on x86 the
/// shared scan, faster there on long sorted runs) and its whole path
/// (near-sorted repair, runs, Verge).
fn light_chain(arr: &mut [u16]) {
    let n = arr.len();
    let (first, last) = (arr[0], arr[n - 1]);
    if first == last && first == arr[n / 2] && arr.iter().fold(0, |d, &v| d | (v ^ first)) == 0 {
        trace!("presorted");
        return;
    }
    let mut known = if cfg!(target_arch = "aarch64") {
        let p = run_win::<false>(arr);
        if p == n {
            trace!("presorted");
            return;
        }
        if ord(first) > ord(last) && desc_reversed(arr) {
            trace!("presorted");
            return;
        }
        Unsorted { ascending_prefix: p, probes: None }
    } else {
        match presorted(keys_of(arr)) {
            Ok(()) => {
                trace!("presorted");
                return;
            },
            Err(known) => known,
        }
    };
    if known.ascending_prefix == 0 {
        known.ascending_prefix = scan16::<false>(arr);
    }
    if light_detectors(arr) {
        return;
    }
    path(arr, known, &|_: &mut [u16], _: usize| false, &|c: &mut [u16]| light_lsd(c));
}

/// The engine of the short sort and the light chain: on ARM the chunk LSD
/// (16-bit counters from 600 keys), on x86 the short LSD.
#[inline(always)]
fn light_lsd(arr: &mut [u16]) {
    if cfg!(target_arch = "aarch64") {
        sort_chunk(arr, &mut Vec::new())
    } else {
        trace!("lsd");
        crate::v2::engines::lsd::short16::lsd_short::<F>(arr)
    }
}

/// From this size the counts of the probes on four tables (keys in turn: a
/// repeated value does not wait on its own counter); below, one.
const LANES_MIN: usize = 1024;

/// Up to 4 counting tables, one per lane (keys in turn). Built for recent
/// Intel CPUs (`target-cpu=native` on a Core Ultra: `meteorlake`), the
/// compiler loaded the 4 counters of a block by one vector gather, slow
/// there: Bimodal, Range 16, Aligned, Small up to 2x slower than the generic
/// build. There each counter is read by a volatile load, which it cannot
/// gather; the lanes stay separate arrays, so their updates still overlap.
struct Lanes<const L: usize> {
    t: [[u32; 256]; L],
}

impl<const L: usize> Lanes<L> {
    #[inline(always)]
    fn new() -> Self { Lanes { t: [[0; 256]; L] } }

    /// One more key of digit `d` (below 256) in lane `j` (below `L`).
    #[inline(always)]
    fn add(&mut self, j: usize, d: usize) {
        let c = &mut self.t[j][d & 255];
        // Built for recent Intel CPUs (AVX-VNNI: Alder Lake, Meteor Lake;
        // AVX-512: their server parts), whose tuning makes the compiler
        // gather the counters: the counter read by a volatile load, which
        // it cannot gather. Elsewhere the plain increment (the volatile
        // load costs Aligned 30-40 % on the Ryzen, generic build).
        #[cfg(any(target_feature = "avxvnni", target_feature = "avx512f"))]
        {
            // SAFETY: `c` is a valid, aligned, exclusive reference.
            let v = unsafe { std::ptr::read_volatile(c) };
            *c = v + 1;
        }
        #[cfg(not(any(target_feature = "avxvnni", target_feature = "avx512f")))]
        {
            *c += 1;
        }
    }

    /// The lanes summed.
    #[inline(always)]
    fn sum(&self) -> [u32; 256] {
        // One pass over the counters, the lanes added at each (as before).
        let mut c = [0u32; 256];
        for d in 0..256 {
            let mut v = 0;
            for j in 0..L {
                v += self.t[j][d];
            }
            c[d] = v;
        }
        c
    }
}

/// The counts of `digit` over `a`, on `L` tables (keys in turn).
#[inline(always)]
fn count_lanes<const L: usize>(a: &[u16], digit: impl Fn(u16) -> usize) -> [u32; 256] {
    let mut cs = Lanes::<L>::new();
    let (blocks, rest) = a.as_chunks::<L>();
    for q in blocks {
        for j in 0..L {
            cs.add(j, digit(q[j]) & 255);
        }
    }
    for &x in rest {
        cs.add(0, digit(x) & 255);
    }
    cs.sum()
}

fn one_byte_in<const S: u32, const L: usize>(a: &mut [u16]) -> bool {
    let first = a[0];
    let other = !(255u16 << S);
    let mut cs = Lanes::<L>::new();
    let mut bad = [0u16; L];
    let (blocks, rest) = a.as_chunks::<L>();
    for q in blocks {
        for j in 0..L {
            bad[j] |= (q[j] ^ first) & other;
            cs.add(j, ((ord(q[j]) >> S) & 255) as usize);
        }
    }
    for &x in rest {
        bad[0] |= (x ^ first) & other;
        cs.add(0, ((ord(x) >> S) & 255) as usize);
    }
    if bad.iter().fold(0, |m, &b| m | b) != 0 {
        return false;
    }
    let c = cs.sum();
    crate::v2::engines::lsd::short16::put_byte::<F, S>(a, &c);
    true
}

/// Up to `LSD_STACK` keys the chain keeps the near-sorted repair,
/// `few_compare` and `range` (and `few` from `SHORT_FEW_MIN` keys), then
/// the LSD: no other detector, no Verge (on 30 distributions, 200 keys:
/// 11-13 % faster on average than the whole chain, 1000: 3 %, 2000: 1-2 %;
/// plain random keys 20-30 % at 200).
/// From this size the short chain tries `few` (FakeZipf, Late outl. twice
/// as fast at 1500-2000 keys, Few 16 20-37 %); below, its failures and its
/// table cost more (Heavy 4 1.7 times slower, Sparse 1.3-1.6).
const SHORT_FEW_MIN: usize = 1024;

/// Below this size, the short preparation (`tiny`) in front of the
/// whole path. Idea: blazing-radix `prepare` (cheap probes on a few keys,
/// each giving up at once).
const TINY_MAX: usize = 1100;

/// Per architecture, where the CPUs disagree (the code each one runs best,
/// chosen at compile time). The order scan by blocks of 16: ARM (Surface:
/// 3-4 % faster below 1000 keys); x86 keeps the shared scan (Zen 2: the
/// blocks 3-5 % slower).
#[inline(always)]
fn blocks16_scan() -> bool { cfg!(target_arch = "aarch64") }

/// 16-bit counters in the chunk LSD below 65 536 keys: ARM (Surface 2-7 %
/// faster on random keys at 1100-10k); x86 32-bit (Zen 2: 16-bit 25-30 %
/// slower).
#[inline(always)]
fn narrow_counters() -> bool { cfg!(target_arch = "aarch64") }

/// The high pass of the LSD one key at a time (blazing-style): x86 (Zen 2
/// 1-2 %, Haswell 2-6 % faster); ARM keeps the branch-free positions
/// (Surface: 1-3 % faster).
#[inline(always)]
fn seq_high_pass() -> bool { cfg!(not(target_arch = "aarch64")) }
