//! Fuzzy testing (`make test-fuzzy`, ignored by `cargo test`): random arrays
//! built by mixing random choices (type, size, value range, duplicates,
//! sorted runs, reversed parts, special values), sorted by the public API
//! and compared with the standard library sort, for `FUZZ_SECONDS`
//! seconds (default 60). Each case has its own seed: a failure prints it,
//! `FUZZ_SEED=<seed>` replays that case alone.

use voracious_radix_sort::Voracious;

// Tests only, never the benchmarks.
#[path = "../src/adversarial/mod.rs"] mod adversarial;

/// splitmix64: one seed gives the whole case.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    fn below(&mut self, n: u64) -> u64 { self.next() % n.max(1) }
}

/// Raw 64-bit values of one random shape.
fn raw(r: &mut Rng) -> Vec<u64> {
    // Sizes: mostly small (where the thresholds are), a quarter next to a
    // power of two or a size limit of the code, sometimes large.
    let n = match r.below(12) {
        0..=4 => r.below(1200),
        5..=7 => near_a_limit(r),
        8..=10 => r.below(20_000),
        _ => r.below(2_000_000),
    } as usize;
    let bits = 1 + r.below(64) as u32;
    let mask = if bits == 64 { u64::MAX } else { (1u64 << bits) - 1 };
    let limit = if r.below(2) == 0 { 16 } else { 1 << 20 };
    let distinct = 1 + r.below(limit);
    let pool: Vec<u64> = (0..distinct.min(n as u64 + 1)).map(|_| r.next() & mask).collect();
    let from_pool = r.below(3) == 0;
    let mut v: Vec<u64> = (0..n)
        .map(
            |_| if from_pool { pool[r.below(pool.len() as u64) as usize] } else { r.next() & mask },
        )
        .collect();
    // Sorted runs, reversed parts, a few swaps, a constant block.
    for _ in 0..r.below(4) {
        if n < 2 {
            break;
        }
        let a = r.below(n as u64) as usize;
        let b = a + r.below((n - a) as u64) as usize;
        match r.below(4) {
            0 => v[a..b].sort_unstable(),
            1 => {
                v[a..b].sort_unstable();
                v[a..b].reverse()
            },
            2 => {
                for _ in 0..r.below(8) {
                    let i = r.below(n as u64) as usize;
                    let j = r.below(n as u64) as usize;
                    v.swap(i, j);
                }
            },
            _ => {
                let x = v[a];
                v[a..b].iter_mut().for_each(|y| *y = x);
            },
        }
    }
    // Far keys (one case in four): a narrow range with 1 to 3 keys half the
    // domain or more away from it, at the start, the end or inside. They
    // wrap the distances that bound the keys (the short arrays of 2.1.9 and
    // 2.1.10 lost such a key), and random keys almost never make one.
    // The width is that of one key type (8 to 64 bits): the far keys stay
    // far once the keys are cast to it.
    if n > 0 && r.below(4) == 0 {
        let width = 8u32 << r.below(4);
        let wmask = if width == 64 { u64::MAX } else { (1u64 << width) - 1 };
        let base = r.next() & wmask;
        // The range stays within an eighth of the domain: the far keys,
        // half the domain above its base, stay outside it.
        let span_bits = r.below((width - 3).min(21) as u64);
        let span = 1 + r.below(1 << span_bits);
        v.iter_mut().for_each(|x| *x = base.wrapping_add(r.below(span)) & wmask);
        for _ in 0..1 + r.below(3) {
            let at = match r.below(4) {
                0 => 0,
                1 => n - 1,
                2 => n / 2,
                _ => r.below(n as u64) as usize,
            };
            let far = base.wrapping_add((1 << (width - 1)) + r.below(span));
            v[at] = if r.below(4) == 0 { wmask } else { far & wmask };
        }
    }
    // One case in eight: a shape of the adversarial generators
    // (`src/adversarial`) at this size, 64-bit raw keys.
    if n > 0 && r.below(8) == 0 {
        let width = [8u32, 16, 32, 64][r.below(4) as usize];
        let all = adversarial::cases(n, width, r.next());
        let pick = r.below(all.len() as u64) as usize;
        return all[pick].1.iter().map(|&x| x as u64).collect();
    }
    v
}

/// A size next to a limit of the code: a power of two, or one of the sizes
/// where the short arrays change path, plus or minus 0 to 2.
fn near_a_limit(r: &mut Rng) -> u64 {
    const LIMITS: [u64; 6] = [96, 400, 512, 600, 1000, 8192];
    let at = if r.below(2) == 0 { 1 << r.below(17) } else { LIMITS[r.below(6) as usize] };
    (at + r.below(5)).saturating_sub(2)
}

/// In one case out of three, 1 to 8 keys at random places replaced by edge
/// values of the type (minimum, maximum and their neighbours, zeros,
/// infinities, NaN): the random keys reach them almost never, and they are
/// where a range or a counter overflows.
fn edges<T: Copy>(r: &mut Rng, a: &mut [T], values: &[T]) {
    if a.is_empty() || r.below(3) != 0 {
        return;
    }
    for _ in 0..1 + r.below(8) {
        let i = r.below(a.len() as u64) as usize;
        a[i] = values[r.below(values.len() as u64) as usize];
    }
}

#[allow(unused_assignments)] // the type counter of `ints!`
fn check_case(seed: u64) {
    let mut r = Rng(seed);
    let v = raw(&mut r);
    let fail = |ty: &str| {
        format!("type {} n={} seed={} (FUZZ_SEED={} to replay)", ty, v.len(), seed, seed)
    };
    // Small arrays (cheap): every integer type on the same keys.
    let all = v.len() <= 4096;
    macro_rules! ints {
        ($($t:ty),*) => {{
            let k = r.below(12);
            let mut i = 0;
            $(
                if all || k == i {
                    let mut a: Vec<$t> = v.iter().map(|&x| x as $t).collect();
                    edges(&mut r, &mut a, &[
                        <$t>::MIN, <$t>::MIN + 1, 0, 1, <$t>::MAX - 1, <$t>::MAX,
                    ]);
                    let mut e = a.clone();
                    e.sort_unstable();
                    a.voracious().sort();
                    assert!(a == e, "{}", fail(stringify!($t)));
                }
                i += 1;
            )*
            let _ = i;
        }};
    }
    match r.below(8) {
        0 | 1 => ints!(u8, u16, u32, u64, u128, usize, i8, i16, i32, i64, i128, isize),
        2 => {
            // f64 from raw bits: every class (NaNs, infinities, subnormals, -0.0).
            let mut a: Vec<f64> = v.iter().map(|&x| f64::from_bits(x)).collect();
            edges(&mut r, &mut a, &[
                f64::INFINITY,
                f64::NEG_INFINITY,
                0.0,
                -0.0,
                f64::NAN,
                -f64::NAN,
                f64::MIN_POSITIVE,
                -f64::MIN_POSITIVE,
                f64::MAX,
                f64::MIN,
            ]);
            let mut e = a.clone();
            e.sort_unstable_by(|x, y| x.total_cmp(y));
            a.voracious().sort();
            assert!(
                a.iter().map(|x| x.to_bits()).eq(e.iter().map(|x| x.to_bits())),
                "{}",
                fail("f64")
            );
        },
        3 => {
            let mut a: Vec<f32> = v.iter().map(|&x| f32::from_bits(x as u32)).collect();
            edges(&mut r, &mut a, &[
                f32::INFINITY,
                f32::NEG_INFINITY,
                0.0,
                -0.0,
                f32::NAN,
                -f32::NAN,
                f32::MIN_POSITIVE,
                -f32::MIN_POSITIVE,
                f32::MAX,
                f32::MIN,
            ]);
            let mut e = a.clone();
            e.sort_unstable_by(|x, y| x.total_cmp(y));
            a.voracious().sort();
            assert!(
                a.iter().map(|x| x.to_bits()).eq(e.iter().map(|x| x.to_bits())),
                "{}",
                fail("f32")
            );
        },
        5 => {
            // char (surrogates are not chars: mapped to 'a') and bool.
            let mut a: Vec<char> =
                v.iter().map(|&x| char::from_u32((x % 0x11_0000) as u32).unwrap_or('a')).collect();
            edges(&mut r, &mut a, &['\0', 'a', '\u{D7FF}', '\u{E000}', '\u{10FFFF}']);
            let mut e = a.clone();
            e.sort_unstable();
            a.voracious().sort();
            assert!(a == e, "{}", fail("char"));
            let mut b: Vec<bool> = v.iter().map(|&x| x & 1 == 1).collect();
            let mut e = b.clone();
            e.sort_unstable();
            b.voracious().sort();
            assert!(b == e, "{}", fail("bool"));
        },
        6 => {
            // 128-bit keys of full width (two raw words), both signs.
            let mut a: Vec<i128> =
                v.iter().map(|&x| ((x as i128) << 64) ^ (r.next() as i128)).collect();
            edges(&mut r, &mut a, &[i128::MIN, i128::MIN + 1, -1, 0, 1, i128::MAX]);
            let mut u: Vec<u128> = a.iter().map(|&x| x as u128).collect();
            let mut e = a.clone();
            e.sort_unstable();
            a.voracious().sort();
            assert!(a == e, "{}", fail("i128 wide"));
            let mut e = u.clone();
            e.sort_unstable();
            u.voracious().sort();
            assert!(u == e, "{}", fail("u128 wide"));
        },
        7 => {
            // Small records (8 bytes) with a signed key, and records keyed by a
            // full-width i128, stable.
            let mut a: Vec<(i32, u16)> =
                v.iter().enumerate().map(|(i, &x)| (x as i32, i as u16)).collect();
            let mut e = a.clone();
            e.sort_by_key(|x| x.0);
            a.voracious().stable().sort_by_key(|x| x.0);
            assert!(a == e, "{}", fail("records (i32, u16) stable"));
            let mut w: Vec<(i128, u32)> = v
                .iter()
                .enumerate()
                .map(|(i, &x)| (((x as i128) << 64) ^ (x.rotate_left(17) as i128), i as u32))
                .collect();
            let mut e = w.clone();
            e.sort_by_key(|x| x.0);
            w.voracious().stable().sort_by_key(|x| x.0);
            assert!(w == e, "{}", fail("records (i128, u32) stable"));
        },
        _ => {
            // Records: (key, original index), stable and unstable.
            let mut keys = v.clone();
            edges(&mut r, &mut keys, &[0, 1, u64::MAX - 1, u64::MAX]);
            let mut a: Vec<(u64, u32)> =
                keys.iter().enumerate().map(|(i, &x)| (x, i as u32)).collect();
            let mut e = a.clone();
            e.sort_by_key(|x| x.0);
            let mut u = a.clone();
            a.voracious().stable().sort_by_key(|x| x.0);
            assert!(a == e, "{}", fail("records stable"));
            u.voracious().sort_by_key(|x| x.0);
            u.sort_by_key(|x| (x.0, x.1));
            e.sort_by_key(|x| (x.0, x.1));
            assert!(u == e, "{}", fail("records unstable"));
        },
    }
}

#[test]
#[ignore]
fn fuzzy() {
    if let Some(seed) = std::env::var("FUZZ_SEED").ok().and_then(|s| s.parse().ok()) {
        check_case(seed);
        return;
    }
    let seconds: u64 =
        std::env::var("FUZZ_SECONDS").ok().and_then(|s| s.parse().ok()).unwrap_or(60);
    let start = std::time::Instant::now();
    let mut seeds =
        Rng(std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()
            as u64);
    let mut cases = 0u64;
    while start.elapsed().as_secs() < seconds {
        check_case(seeds.next());
        cases += 1;
    }
    println!("fuzzy: {} cases in {} s, no failure", cases, seconds);
}
