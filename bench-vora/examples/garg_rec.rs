//! Records sorted by a key on several threads (dev): gargantua's sort by key with a room
//! as large as the records (`room`) and with none (`dealt`: the records dealt by the digits
//! of their places; `along`: moved along the cycles of their permutation), next to the
//! standard stable sort (`std`) and rayon's (`rayon`). Uniform u64 keys in records of BYTES bytes. Env: SIZES (1000000,10000000),
//! BYTES (16,64,256), THREADS (8), REPS (5), VARIANT (gargantua's letters).

use rayon::slice::ParallelSliceMut;
use std::time::Instant;
use voracious_radix_sort as v;

fn env(k: &str, d: &str) -> String { std::env::var(k).unwrap_or(d.into()) }

fn numbers(k: &str, d: &str) -> Vec<usize> {
    env(k, d).split(',').map(|x| x.trim().parse().unwrap()).collect()
}

fn rng(s: &mut u64) -> u64 {
    *s = s.wrapping_add(0x9E37_79B9_7F4A_7C15);
    let mut z = *s;
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ (z >> 31)
}

/// A record of 8 `W` bytes: its key first, its first place after it.
#[derive(Clone, Copy, PartialEq)]
struct Record<const W: usize>([u64; W]);

type Sort<const W: usize> = Box<dyn Fn(&mut [Record<W>])>;

fn sorts<const W: usize>(t: usize) -> Vec<(&'static str, Sort<W>)> {
    let variant = env("VARIANT", "a24slmgbonewA");
    let (room, place, along) = (variant.clone(), variant.clone(), variant);
    let pool = rayon::ThreadPoolBuilder::new().num_threads(t).build().unwrap();
    vec![
        ("room", Box::new(move |a| {
            assert!(v::ab_gargantua_mt_by_key(&room, a, |r: &Record<W>| r.0[0], t))
        })),
        ("dealt", Box::new(move |a| {
            assert!(v::ab_gargantua_mt_by_key_in_place(&place, a, |r: &Record<W>| r.0[0], t, false))
        })),
        ("along", Box::new(move |a| {
            assert!(v::ab_gargantua_mt_by_key_in_place(&along, a, |r: &Record<W>| r.0[0], t, true))
        })),
        ("std", Box::new(|a| a.sort_by_key(|r| r.0[0]))),
        ("rayon", Box::new(move |a| pool.install(|| a.par_sort_by_key(|r| r.0[0])))),
    ]
}

fn run<const W: usize>(n: usize, t: usize, reps: usize) {
    let mut s = n as u64 + W as u64;
    // A few repeated keys: the order of equal keys is checked too.
    let input: Vec<Record<W>> = (0..n).map(|i| {
        let mut words = [i as u64; W];
        words[0] = rng(&mut s) % (4 * n as u64).max(1);
        Record(words)
    }).collect();
    let mut want = input.clone();
    want.sort_by_key(|r| r.0[0]);
    print!("rec{} {n} t{t} Unif", 8 * W);
    for (name, sort) in sorts::<W>(t) {
        let mut ns: Vec<f64> = (0..reps).map(|_| {
            let mut a = input.clone();
            let at = Instant::now();
            sort(&mut a);
            let ns = at.elapsed().as_nanos() as f64 / n as f64;
            assert!(a == want, "wrong: {}", name);
            ns
        }).collect();
        ns.sort_by(f64::total_cmp);
        print!(" {name}={:.2}", ns[ns.len() / 2]);
    }
    println!();
}

fn main() {
    let reps = numbers("REPS", "5")[0];
    for n in numbers("SIZES", "1000000,10000000") {
        for bytes in numbers("BYTES", "16,64,256") {
            for t in numbers("THREADS", "8") {
                match bytes {
                    16 => run::<2>(n, t, reps),
                    32 => run::<4>(n, t, reps),
                    64 => run::<8>(n, t, reps),
                    128 => run::<16>(n, t, reps),
                    256 => run::<32>(n, t, reps),
                    other => panic!("no record of {} bytes", other),
                }
            }
        }
    }
}
