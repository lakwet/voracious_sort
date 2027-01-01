//! Dev only: one sort run many times on copies of small
//! random u64 arrays, for `perf stat` / `perf record`. Args: sort (v2, dlsd,
//! dlsds, blz), n, total keys. Same arrays for every sort (fixed seed).
//! cargo build --release --example small_prof --features "bench ab"

/// Arrays sorted in turn (fresh data in each round).
const ARRAYS: usize = 64;

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let sort = args.get(1).map_or("v2", |s| s.as_str()).to_string();
    let n: usize = args.get(2).map_or(1000, |s| s.parse().unwrap());
    let total: usize = args.get(3).map_or(400_000_000, |s| s.parse().unwrap());
    let mut s = 0x9E37_79B9_7F4A_7C15u64;
    let mut next = || {
        s ^= s << 13;
        s ^= s >> 7;
        s ^= s << 17;
        s
    };
    let arrays: Vec<Vec<u64>> = (0..ARRAYS).map(|_| (0..n).map(|_| next()).collect()).collect();
    let mut work = vec![0u64; n];
    let t = std::time::Instant::now();
    let rounds = total / n;
    for r in 0..rounds {
        work.copy_from_slice(&arrays[r % ARRAYS]);
        match sort.as_str() {
            "v2" => voracious_radix_sort::Voracious::voracious(&mut work[..]).sort(),
            "blz" => blazing_radix::radix_sort(&mut work),
            e => voracious_radix_sort::ab_u64_engine(e, &mut work),
        }
        std::hint::black_box(&work);
    }
    let elapsed = t.elapsed().as_nanos() as f64;
    // The last array sorted, against the standard sort (outside the time).
    if rounds > 0 {
        let mut want = arrays[(rounds - 1) % ARRAYS].clone();
        want.sort_unstable();
        assert!(work == want, "{} n {}: wrong result", sort, n);
    }
    println!("{sort} n {n}: {:.3} ns/key (copy included)", elapsed / (rounds * n) as f64);
}
