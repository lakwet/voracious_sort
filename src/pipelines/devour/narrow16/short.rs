// Part of the `narrow16!` macro body (`mod.rs`), included there: Short arrays and the light chain:
// the short sort, the light chain and its LSD, the choices per architecture.
// Not a module of its own: it sees the header of the macro (imports, `K`,
// `F`, `enc16`) and the other parts.

/// Short arrays (`MERGE_MAX` to `SHORT_SORT_MAX` keys): the chain's
/// questions, those that mostly fail made cheap or dropped. One order
/// scan (`run_win`); below `TINY_MAX`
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
    if first == arr[n - 1]
        && first == arr[n / 2]
        && arr.iter().fold(0, |d, &v| d | (v ^ first)) == 0
    {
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
    if short_tail16(arr, p) {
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
    if short_tail16(arr, known.ascending_prefix) {
        return;
    }
    if light_detectors(arr) {
        return;
    }
    path(arr, known, &|_: &mut [u16], _: usize| false, &|c: &mut [u16]| light_lsd(c));
}

/// A sorted prefix of `p` keys with a short tail (`merge::short_tail`: one
/// key out of place, Front / Middle): the tail inserted
/// (`merge::insert_tail`) before the detectors and the engine, which read
/// every key. False (keys unchanged) otherwise.
fn short_tail16(arr: &mut [u16], p: usize) -> bool {
    if !merge::short_tail(arr.len(), p) {
        return false;
    }
    trace!("short_tail");
    merge::insert_tail(keys_of(arr), p);
    true
}

/// The engine of the short sort and the light chain: the networks for the two
/// blocks that they merge at most, then on ARM the chunk LSD (16-bit counters
/// from 600 keys), on x86 the short LSD.
#[inline(always)]
fn light_lsd(arr: &mut [u16]) {
    if crate::engines::tiny::blocks16(arr, enc16, enc16) {
        trace!("tiny");
    } else if cfg!(target_arch = "aarch64") {
        sort_chunk(arr, &mut Vec::new())
    } else {
        trace!("lsd");
        crate::engines::lsd::short16::lsd_short::<F>(arr)
    }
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
/// whole path (cheap probes on a few keys, each giving up at once).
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

/// The high pass of the LSD one key at a time: x86 (Zen 2
/// 1-2 %, Haswell 2-6 % faster); ARM keeps the branch-free positions
/// (Surface: 1-3 % faster).
#[inline(always)]
fn seq_high_pass() -> bool { cfg!(not(target_arch = "aarch64")) }
