//! Dev only: the radix grid. For keys of b varying bits (uniform in
//! 0..2^b) and each array size, every balanced split of the b bits into
//! digits of 5 to 12 bits (`ab_lsd_plan`, digits lowest first), against the
//! library's LSD and stack DLSD: which split is the fastest per (b, n).
//!
//! cargo run --release --example ab_radix --features "bench ab"
//! Env: BITS="12,16,19,20,24,28,32"; DOM_SIZES="1000,5000,20000,100000,200000,1000000";
//! TOTAL (keys per measure, default 8M); REPS (default 5, median);
//! FRESH=1 (new pages for every allocation of 128 KiB or more);
//! CHECK=1 (every plan against `sort_unstable` first); CSV=path.

#[path = "common/fresh_pages.rs"] mod fresh_pages;
#[global_allocator]
static ALLOC: fresh_pages::Fresh = fresh_pages::Fresh;

use std::hint::black_box;
use std::io::Write;
use std::time::Instant;

fn env_list(name: &str, default: &str) -> Vec<usize> {
    std::env::var(name).unwrap_or(default.into()).split(',').map(|x| x.parse().unwrap()).collect()
}

/// Balanced splits of `b` bits (widths 5 to 12, widest minus narrowest at
/// most 2), with the fewest digits possible and one or two more.
fn plans(b: u32) -> Vec<Vec<u32>> {
    let mut out = Vec::new();
    let kmin = b.div_ceil(12).max(1);
    for k in kmin..=(kmin + 2) {
        if k as usize > 6 {
            break;
        }
        // Non-increasing widths summing to b.
        fn rec(left: u32, k: u32, max: u32, cur: &mut Vec<u32>, out: &mut Vec<Vec<u32>>) {
            if k == 0 {
                if left == 0 {
                    out.push(cur.clone());
                }
                return;
            }
            for w in (1..=max.min(left)).rev() {
                cur.push(w);
                rec(left - w, k - 1, w, cur, out);
                cur.pop();
            }
        }
        let mut all = Vec::new();
        rec(b, k, 12, &mut Vec::new(), &mut all);
        for p in all {
            let (hi, lo) = (p[0], *p.last().unwrap());
            if lo >= 5.min(b) && hi - lo <= 2 {
                out.push(p);
            }
        }
    }
    out
}

fn digits_of(plan: &[u32]) -> Vec<(u32, u32)> {
    let mut s = 0;
    plan.iter()
        .map(|&w| {
            let d = (s, w);
            s += w;
            d
        })
        .collect()
}

#[derive(Clone)]
enum Sort {
    Plan(Vec<(u32, u32)>, String),
    Lsd,
    Dlsd,
}

impl Sort {
    fn name(&self) -> String {
        match self {
            Sort::Plan(_, n) => n.clone(),
            Sort::Lsd => "lsd".into(),
            Sort::Dlsd => "dlsd".into(),
        }
    }
    fn run(&self, w: &mut [u32]) {
        match self {
            Sort::Plan(d, _) => voracious_radix_sort::ab_lsd_plan(w, d),
            Sort::Lsd => voracious_radix_sort::ab_u32_lsd(w),
            Sort::Dlsd => voracious_radix_sort::ab_u32_engine("dlsds", w),
        }
    }
}

fn main() {
    fresh_pages::init();
    let bits = env_list("BITS", "12,16,19,20,24,28,32");
    let sizes = env_list("DOM_SIZES", "1000,5000,20000,100000,200000,1000000");
    let total: usize = std::env::var("TOTAL").ok().map_or(8_000_000, |v| v.parse().unwrap());
    let reps: usize = std::env::var("REPS").ok().map_or(5, |v| v.parse().unwrap());
    let check = std::env::var("CHECK").is_ok();
    let mut csv = std::env::var("CSV").ok().map(|p| std::fs::File::create(p).unwrap());
    if let Some(f) = csv.as_mut() {
        writeln!(f, "bits,size,sort,ns_per_key").unwrap();
    }
    let mut seed = 0x9E37_79B9_7F4A_7C15u64;
    let mut rng = move || {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        seed
    };
    for &b in &bits {
        let mut sorts: Vec<Sort> = plans(b as u32)
            .into_iter()
            .map(|p| {
                let name = p.iter().map(|w| w.to_string()).collect::<Vec<_>>().join("+");
                Sort::Plan(digits_of(&p), name)
            })
            .collect();
        sorts.push(Sort::Lsd);
        sorts.push(Sort::Dlsd);
        let mask = if b >= 32 { u32::MAX } else { (1u32 << b) - 1 };
        for &n in &sizes {
            let m = (total / n).max(1);
            let data: Vec<Vec<u32>> =
                (0..m).map(|_| (0..n).map(|_| rng() as u32 & mask).collect()).collect();
            if check {
                let mut want = data[0].clone();
                want.sort_unstable();
                for s in &sorts {
                    let mut w = data[0].clone();
                    s.run(&mut w);
                    assert!(w == want, "{} bits {} n {}", s.name(), b, n);
                }
            }
            let mut times = vec![Vec::new(); sorts.len() + 1];
            for rep in 0..reps {
                // Rotated order per round, the copy alone last.
                for j in 0..=sorts.len() {
                    let v = (j + rep) % (sorts.len() + 1);
                    // Each sort timed on its own, its fresh copy outside the
                    // timer (no copy subtracted, as the official bench since
                    // 2.1.7); the last column times the copy alone.
                    let mut ns = 0u128;
                    for a in &data {
                        if v < sorts.len() {
                            let mut w = a.clone();
                            let w = black_box(&mut w[..]);
                            let t = Instant::now();
                            sorts[v].run(w);
                            ns += t.elapsed().as_nanos();
                            black_box(&w);
                        } else {
                            let t = Instant::now();
                            let w = a.clone();
                            ns += t.elapsed().as_nanos();
                            black_box(&w);
                        }
                    }
                    times[v].push(ns as f64 / (m * n) as f64);
                }
            }
            let med = |v: &mut Vec<f64>| {
                v.sort_by(|a, b| a.partial_cmp(b).unwrap());
                v[v.len() / 2]
            };
            for (v, s) in sorts.iter().enumerate() {
                let ns = med(&mut times[v]);
                println!("{:>3} {:>8} {:>12} {:8.3}", b, n, s.name(), ns);
                if let Some(f) = csv.as_mut() {
                    writeln!(f, "{},{},{},{:.4}", b, n, s.name(), ns).unwrap();
                }
            }
        }
    }
}
