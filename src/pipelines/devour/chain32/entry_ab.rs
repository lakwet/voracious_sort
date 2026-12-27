// Part of the `chain32` macro body (`mod.rs`), included there under the feature `ab`: the
// dev steps of the chain (one test alone on an array, for the cost inventory).
// Not a module of its own: it sees the module header of the macro and the other parts.

/// Dev only (feature `ab`): one test of the chain alone on `arr`
/// (the cost inventory of the detectors: each timed on inputs
/// where it does not fire); a test that fires may sort `arr`. Called for
/// u32 / i32 only (the other instances of the chain leave it unused).
#[cfg(feature = "ab")]
#[allow(dead_code)]
pub(crate) fn ab_step(step: &str, arr: &mut [Key]) {
    use std::hint::black_box;
    match step {
        "eqxor" => {
            black_box(all_equal_xor(bits_of(arr)));
        },
        "presorted" => {
            black_box(presorted(arr).is_ok());
        },
        "order" => {
            black_box(order_steps(arr).is_some());
        },
        "scan" => {
            black_box(short_scan(bits_of(arr)));
        },
        "probe8" => {
            black_box(probe8(arr));
        },
        "pairs" => {
            black_box(probe_pairs(arr).ascending);
        },
        "spread" => {
            black_box(spread(arr));
        },
        "few4" => {
            let sample = spread(arr);
            black_box(few4(arr, &sample));
        },
        "range" => {
            let sample = spread(arr);
            black_box(detectors::range(arr, &sample));
        },
        "few" => {
            let sample = spread(arr);
            black_box(distinct16(&sample) <= 6 && detectors::few(arr, &sample));
        },
        // `few` as the light chain calls it from 512 keys (no distinct16
        // gate).
        "fewalways" => {
            let sample = spread(arr);
            black_box(detectors::few(arr, &sample));
        },
        "dominant16" => {
            let sample = spread(arr);
            black_box(dominant16(&sample[..16]));
        },
        // The light chain's last test (from `DENSE_MIN` keys): the sample
        // sorted, then `dense`.
        "dense" => {
            let mut sorted = spread(arr);
            sorted.sort_unstable();
            black_box(detectors::dense(arr, &sorted));
        },
        // The engine's trend gate (`sort_chunk`, from 4096 keys): two
        // samples of 64 pairs.
        "trend" => {
            let bits = bits_of(arr);
            black_box(globally_ordered(bits) && !locally_ordered(bits));
        },
        // The 16-key span of the light chain (`narrow16`).
        "narrow16" => {
            black_box(narrow16(arr));
        },
        // The spread sample's statistics, printed (choosing the
        // network / DLSD switch from data): distinct values, distinct
        // high halves, distinct top bytes, span bits, sorted-sample
        // gaps above the mean span.
        "sstat" => {
            let s = spread(arr);
            // SAFETY: the 32-bit key types are plain 32-bit integers.
            let raw = unsafe {
                std::slice::from_raw_parts(s.as_ptr().cast::<u32>(), s.len())
            };
            let mut e: Vec<u32> = raw.iter().map(|&b| codec(b)).collect();
            e.sort_unstable();
            let distinct = |f: &dyn Fn(u32) -> u32| {
                let mut v: Vec<u32> = e.iter().map(|&x| f(x)).collect();
                v.dedup();
                v.len()
            };
            let span = e[e.len() - 1] - e[0];
            let mean = span / (e.len() as u32 - 1).max(1);
            let big_gaps = e.windows(2).filter(|w| w[1] - w[0] > 4 * mean.max(1)).count();
            eprintln!(
                "SSTAT {} distinct {} hi16 {} top8 {} spanbits {} biggaps {}",
                arr.len(),
                distinct(&|x| x),
                distinct(&|x| x >> 16),
                distinct(&|x| x >> 24),
                32 - span.leading_zeros(),
                big_gaps
            );
            black_box(&e);
        },
        // The two small-array engines alone (they sort): the
        // direct SIMD networks, and `short32` (its switches as
        // the profile sets).
        "direct" => direct(arr),
        "short32" => short32(arr),
        "lightall" => {
            // The light chain's tests without the sort at the end.
            let sample = spread(arr);
            black_box(probe_pairs(arr).ascending);
            black_box(few4(arr, &sample));
            black_box(detectors::range(arr, &sample));
            black_box(dominant16(&sample[..16]));
            black_box(detectors::few(arr, &sample));
        },
        _ => {},
    }
}
