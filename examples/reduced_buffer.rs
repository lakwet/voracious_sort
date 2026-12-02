//! The reduced buffer (idea of Axelle Piot): an out-of-place LSD radix sort
//! whose intermediate arrays store each key without the digit of the pass
//! that wrote it. That digit is implied by the bucket the key lies in; the
//! next pass reads its source bucket by bucket and puts it back. When the
//! remaining bits fit a narrower type, the intermediate arrays shrink.
//!
//! Standalone measuring program for the paper (not the library's decision
//! chain): the same LSD sort with a full-width buffer and with a reduced one,
//! cold (a fresh buffer per sort, as an isolated call) and warm (one buffer
//! reused), on uniform keys.
//!
//! Usage:
//!   KIND=char|u16|u32|u32n|u64n MODE=cold|warm SIZES=16384,65536,...
//!   REPS=15 TOTAL=32000000 [LB=11]
//!   cargo run --release --example reduced_buffer
//!
//! FRESH=1 (cold runs): new pages for every big allocation (common/fresh_pages.rs).
//! ALIAS=0: the buffer where the allocator puts it (default: placed half a page
//! plus a cache line from the keys modulo 4 KiB, against 4 KiB aliasing).
//! Page faults per sort: getrusage (Linux, macOS), GetProcessMemoryInfo (Windows).
//! KIND: char = 21-bit code points, 2 passes (LB + 21 - LB bits), u16 buffer;
//! u16 = 16-bit keys, 2 x 8 bits, u8 buffer; u32 = full range, 2 x 16 bits,
//! u16 buffer; u32n = 24-bit range, 2 x 12 bits, u16 buffer; u64n = 40-bit
//! range, 4 x 10 bits, u32 buffers; u32p / u64p = full range, 8-bit digits,
//! intermediates packed on 3 / 7 bytes. Output: one line per size, ns per key
//! (median of REPS) full / reduced and their ratio; on Linux also the minor
//! page faults per sort.

use std::time::Instant;

// FRESH=1: new pages from the system for every allocation of 128 KiB or more
// (an isolated sort in a fresh program), whatever the allocator's history.
#[path = "common/fresh_pages.rs"] mod fresh_pages;
#[global_allocator]
static ALLOC: fresh_pages::Fresh = fresh_pages::Fresh;

/// An unsigned machine word.
trait Word: Copy + Default + Ord + std::fmt::Debug {
    fn to64(self) -> u64;
    fn from64(v: u64) -> Self;
}

macro_rules! word {
    ($t:ty) => {
        impl Word for $t {
            #[inline(always)]
            fn to64(self) -> u64 { self as u64 }
            #[inline(always)]
            fn from64(v: u64) -> Self { v as $t }
        }
    };
}
word!(u8);
word!(u16);
word!(u32);
word!(u64);

/// `N` bytes, unaligned, little endian: a key stored on exactly the bytes its
/// remaining bits need (idea of Axelle Piot: with 8-bit digits, a pass on a
/// 32-bit key leaves 24 bits, 3 bytes; on a 64-bit key 56 bits, 7 bytes).
/// Small histograms (256 counters) and still a narrower intermediate array.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
#[repr(C)]
struct Packed<const N: usize>([u8; N]);

impl<const N: usize> Default for Packed<N> {
    fn default() -> Self { Packed([0; N]) }
}

impl<const N: usize> Word for Packed<N> {
    #[inline(always)]
    fn to64(self) -> u64 {
        let mut b = [0u8; 8];
        b[..N].copy_from_slice(&self.0);
        u64::from_le_bytes(b)
    }
    #[inline(always)]
    fn from64(v: u64) -> Self {
        let b = v.to_le_bytes();
        let mut o = [0u8; N];
        o.copy_from_slice(&b[..N]);
        Packed(o)
    }
}

/// Two passes over keys of `B1 + B2` effective bits (after `min`): the low
/// digit of `B1` bits, then the high digit of `B2` bits. `REDUCE`: the buffer
/// holds only the high digit (`x >> B1`, an `S`), the low one being the bucket
/// index; pass 2 reads the buffer bucket by bucket and the stored value is the
/// high digit itself. Else `S` is `K` and the buffer holds whole keys.
/// `TUNED`: both histograms on 4 lanes of counters and every pass by 4 keys
/// at once (read ahead), the same for the full and the reduced buffer.
fn lsd2<K: Word, S: Word, const B1: u32, const B2: u32, const REDUCE: bool, const TUNED: bool>(
    keys: &mut [K],
    buf: &mut [S],
    min: u64,
) {
    let n = keys.len();
    let (m1, m2) = ((1u64 << B1) - 1, (1u64 << B2) - 1);
    let lanes = if TUNED { 4 } else { 1 };
    let (w1, w2) = (1usize << B1, 1usize << B2);
    let mut h1 = vec![0u32; w1 * lanes];
    let mut h2 = vec![0u32; w2 * lanes];
    if TUNED {
        let (quads, tail) = keys.as_chunks::<4>();
        for q in quads {
            for (l, &k) in q.iter().enumerate() {
                let x = k.to64() - min;
                // SAFETY: masked digits, lane l of 4.
                unsafe {
                    *h1.get_unchecked_mut(l * w1 + (x & m1) as usize) += 1;
                    *h2.get_unchecked_mut(l * w2 + ((x >> B1) & m2) as usize) += 1;
                }
            }
        }
        for &x in tail {
            let x = x.to64() - min;
            h1[(x & m1) as usize] += 1;
            h2[((x >> B1) & m2) as usize] += 1;
        }
        for l in 1..4 {
            for d in 0..w1 {
                h1[d] += h1[l * w1 + d];
            }
            for d in 0..w2 {
                h2[d] += h2[l * w2 + d];
            }
        }
        h1.truncate(w1);
        h2.truncate(w2);
    } else {
        for &x in keys.iter() {
            let x = x.to64() - min;
            // SAFETY: masked digits.
            unsafe {
                *h1.get_unchecked_mut((x & m1) as usize) += 1;
                *h2.get_unchecked_mut(((x >> B1) & m2) as usize) += 1;
            }
        }
    }
    let starts = |h: &[u32]| {
        let mut o = Vec::with_capacity(h.len() + 1);
        let mut s = 0usize;
        o.push(0);
        for &c in h {
            s += c as usize;
            o.push(s);
        }
        o
    };
    let o1 = starts(&h1);
    let mut at1: Vec<usize> = o1[..1 << B1].to_vec();
    let mut at2: Vec<usize> = starts(&h2)[..1 << B2].to_vec();
    // SAFETY (both passes): indices are bucket offsets of n keys.
    let mut scatter1 = |x: K| {
        let x = x.to64() - min;
        let d = (x & m1) as usize;
        let v = if REDUCE { x >> B1 } else { x };
        unsafe {
            let i = at1.get_unchecked_mut(d);
            *buf.get_unchecked_mut(*i) = S::from64(v);
            *i += 1;
        }
    };
    if TUNED {
        let (quads, tail) = keys.as_chunks::<4>();
        for q in quads {
            let q = *q;
            scatter1(q[0]);
            scatter1(q[1]);
            scatter1(q[2]);
            scatter1(q[3]);
        }
        for &x in tail {
            scatter1(x);
        }
    } else {
        for &x in keys.iter() {
            scatter1(x);
        }
    }
    if REDUCE {
        for j in 0..1usize << B1 {
            let low = j as u64 + min;
            let mut put = |h: u64| unsafe {
                let a = at2.get_unchecked_mut(h as usize);
                *keys.get_unchecked_mut(*a) = K::from64((h << B1) + low);
                *a += 1;
            };
            let (mut i, end) = (o1[j], o1[j + 1]);
            if TUNED {
                while i + 4 <= end {
                    let h = unsafe {
                        [
                            buf.get_unchecked(i).to64(),
                            buf.get_unchecked(i + 1).to64(),
                            buf.get_unchecked(i + 2).to64(),
                            buf.get_unchecked(i + 3).to64(),
                        ]
                    };
                    put(h[0]);
                    put(h[1]);
                    put(h[2]);
                    put(h[3]);
                    i += 4;
                }
            }
            while i < end {
                put(unsafe { buf.get_unchecked(i) }.to64());
                i += 1;
            }
        }
    } else if TUNED {
        let mut put = |x: u64| unsafe {
            let a = at2.get_unchecked_mut((x >> B1) as usize);
            *keys.get_unchecked_mut(*a) = K::from64(x + min);
            *a += 1;
        };
        let (quads, tail) = buf[..n].as_chunks::<4>();
        for q in quads {
            let q = *q;
            put(q[0].to64());
            put(q[1].to64());
            put(q[2].to64());
            put(q[3].to64());
        }
        for &x in tail {
            put(x.to64());
        }
    } else {
        for &x in buf[..n].iter() {
            let x = x.to64();
            unsafe {
                let a = at2.get_unchecked_mut((x >> B1) as usize);
                *keys.get_unchecked_mut(*a) = K::from64(x + min);
                *a += 1;
            }
        }
    }
}

/// `P` passes of `B` bits (P even) over keys of `P * B` effective bits.
/// `REDUCE`: every intermediate array (`buf`, then `keys` viewed as `S`)
/// holds keys without the digit of the pass that wrote it; the next pass
/// reads its source bucket by bucket on that digit and puts it back. Else
/// `S` is `K` and the usual ping-pong between `keys` and `buf`.
fn lsdp<K: Word, S: Word, const B: u32, const P: usize, const REDUCE: bool>(
    keys: &mut [K],
    buf: &mut [S],
    min: u64,
) {
    let n = keys.len();
    let m = (1u64 << B) - 1;
    let nb = 1usize << B;
    let mut h = vec![0u32; nb * P];
    for &x in keys.iter() {
        let x = x.to64() - min;
        for k in 0..P {
            // SAFETY: masked digit.
            unsafe { *h.get_unchecked_mut(k * nb + ((x >> (k as u32 * B)) & m) as usize) += 1 };
        }
    }
    // Bucket starts per pass (nb + 1 each).
    let mut o = vec![0usize; (nb + 1) * P];
    for k in 0..P {
        let mut s = 0usize;
        for d in 0..nb {
            o[k * (nb + 1) + d] = s;
            s += h[k * nb + d] as usize;
        }
        o[k * (nb + 1) + nb] = s;
    }
    let kp = keys.as_mut_ptr();
    let base = kp as *mut S;
    let bp = buf.as_mut_ptr();
    for k in 0..P {
        let sh = k as u32 * B;
        let low = (1u64 << sh) - 1;
        let last = k == P - 1;
        let mut at: Vec<usize> = o[k * (nb + 1)..k * (nb + 1) + nb].to_vec();
        // SAFETY: indices are bucket offsets of n keys; `keys` is read as `K`
        // only at pass 0 and written as `K` only at the last pass.
        unsafe {
            let (src, dst): (*const S, *mut S) =
                if k % 2 == 1 { (bp as *const S, base) } else { (base as *const S, bp) };
            let mut put = |x: u64| {
                let d = ((x >> sh) & m) as usize;
                let i = *at.get_unchecked(d);
                *at.get_unchecked_mut(d) = i + 1;
                if last {
                    *(kp.add(i)) = K::from64(x + min);
                } else if REDUCE {
                    *dst.add(i) = S::from64(((x >> (sh + B)) << sh) | (x & low));
                } else {
                    *dst.add(i) = S::from64(x);
                }
            };
            if k == 0 {
                for i in 0..n {
                    put((*kp.add(i)).to64() - min);
                }
            } else if REDUCE {
                // The previous digit back from the bucket index.
                let psh = sh - B;
                let plow = (1u64 << psh) - 1;
                let po = &o[(k - 1) * (nb + 1)..k * (nb + 1)];
                for j in 0..nb {
                    let jj = (j as u64) << psh;
                    for i in po[j]..po[j + 1] {
                        let v = (*src.add(i)).to64();
                        put(((v >> psh) << sh) | jj | (v & plow));
                    }
                }
            } else {
                for i in 0..n {
                    put((*src.add(i)).to64());
                }
            }
        }
    }
}

/// xorshift64*.
struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        self.0.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }
}

/// Page faults of the process so far: minor faults (getrusage) on Linux and
/// macOS, all page faults (GetProcessMemoryInfo) on Windows.
fn minor_faults() -> u64 { os_faults::get() }

#[cfg(unix)]
mod os_faults {
    /// `struct rusage` of Linux and macOS (64-bit): two timevals, then longs.
    #[repr(C)]
    struct Rusage {
        utime: [i64; 2],
        stime: [i64; 2],
        maxrss: i64,
        ixrss: i64,
        idrss: i64,
        isrss: i64,
        minflt: i64,
        majflt: i64,
        rest: [i64; 8],
    }
    unsafe extern "C" {
        fn getrusage(who: i32, usage: *mut Rusage) -> i32;
    }
    pub fn get() -> u64 {
        let mut r = std::mem::MaybeUninit::<Rusage>::zeroed();
        // SAFETY: RUSAGE_SELF (0) fills the struct.
        if unsafe { getrusage(0, r.as_mut_ptr()) } != 0 {
            return 0;
        }
        unsafe { r.assume_init() }.minflt as u64
    }
}

#[cfg(windows)]
mod os_faults {
    #[repr(C)]
    struct Counters {
        cb: u32,
        page_fault_count: u32,
        rest: [usize; 8],
    }
    unsafe extern "system" {
        fn GetCurrentProcess() -> isize;
        fn K32GetProcessMemoryInfo(p: isize, c: *mut Counters, cb: u32) -> i32;
    }
    pub fn get() -> u64 {
        let mut c = Counters {
            cb: std::mem::size_of::<Counters>() as u32,
            page_fault_count: 0,
            rest: [0; 8],
        };
        // SAFETY: the current process handle and a sized struct.
        if unsafe { K32GetProcessMemoryInfo(GetCurrentProcess(), &mut c, c.cb) } == 0 {
            return 0;
        }
        c.page_fault_count as u64
    }
}

#[cfg(not(any(unix, windows)))]
mod os_faults {
    pub fn get() -> u64 { 0 }
}

/// The buffer placed against `keys` (ALIAS unset or 1): its start at half a
/// page plus one cache line from the start of `keys` modulo 4 KiB, so that
/// the two arrays never share their offsets within a page (fresh pages all
/// start at offset 0: the worst case of 4 KiB aliasing). ALIAS=0: where the
/// allocator puts it. `v` has `n + PAD` slots.
const PAD: usize = 4096;

fn placed<S>(v: &mut [S], n: usize, keys: *const u8) -> &mut [S] {
    if !alias_managed() {
        return &mut v[..n];
    }
    let size = std::mem::size_of::<S>();
    let want = (keys as usize + 2048 + 64) % 4096;
    let have = v.as_ptr() as usize % 4096;
    let skip = ((want + 4096 - have) % 4096) / size;
    &mut v[skip..skip + n]
}

fn alias_managed() -> bool {
    use std::sync::OnceLock;
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var("ALIAS").map(|v| v != "0").unwrap_or(true))
}

/// PIN=<logical cpu>: the thread pinned to that cpu (Windows: a P-core on the
/// Core Ultra is cpu 0; Linux: use taskset instead; macOS cannot pin).
fn pin() {
    let Ok(cpu) = std::env::var("PIN") else { return };
    let cpu: u32 = cpu.parse().expect("PIN: a cpu index");
    #[cfg(windows)]
    {
        unsafe extern "system" {
            fn GetCurrentThread() -> isize;
            fn SetThreadAffinityMask(t: isize, mask: usize) -> usize;
        }
        // SAFETY: the current thread's pseudo handle.
        let old = unsafe { SetThreadAffinityMask(GetCurrentThread(), 1usize << cpu) };
        assert!(old != 0, "PIN: SetThreadAffinityMask failed");
    }
    #[cfg(not(windows))]
    let _ = cpu;
}

fn env(name: &str, default: &str) -> String { std::env::var(name).unwrap_or(default.into()) }

/// Times `sort` on fresh copies of `input`: ns per key (median of `reps`)
/// and minor page faults per sort.
fn measure<K: Word>(
    input: &[K],
    reps: usize,
    total: usize,
    sort: &mut dyn FnMut(&mut [K]),
) -> (f64, f64) {
    let n = input.len();
    let iters = (total / n).max(1);
    let mut times = Vec::new();
    let mut faults = 0u64;
    let mut work: Vec<Vec<K>> = (0..iters).map(|_| input.to_vec()).collect();
    for _ in 0..reps {
        for w in work.iter_mut() {
            w.copy_from_slice(input);
        }
        let f0 = minor_faults();
        let t = Instant::now();
        for w in work.iter_mut() {
            sort(w);
        }
        let ns = t.elapsed().as_nanos() as f64;
        faults += minor_faults() - f0;
        times.push(ns / (iters * n) as f64);
    }
    times.sort_by(|a, b| a.partial_cmp(b).unwrap());
    (times[reps / 2], faults as f64 / (reps * iters) as f64)
}

/// A buffer of `n` slots left uninitialised: zeroing it would touch the new
/// pages whose first-touch cost is being measured.
fn fresh<S>(n: usize) -> Vec<std::mem::MaybeUninit<S>> {
    let mut v = Vec::with_capacity(n);
    // SAFETY: MaybeUninit slots need no initialisation; nothing is written.
    unsafe { v.set_len(n) };
    v
}

/// The slots of `fresh` as `S` (written by the sort's first pass before any
/// read: every scatter pass writes each slot it later reads).
fn uninit_as_slice<S: Word>(v: &mut [std::mem::MaybeUninit<S>]) -> &mut [S] {
    // SAFETY: plain integers; each slot is written before being read (pass 0
    // writes the n slots the next pass reads; the padding is never read).
    unsafe { std::slice::from_raw_parts_mut(v.as_mut_ptr() as *mut S, v.len()) }
}

/// A sort under test: full (`false`) or reduced (`true`) buffer.
type Kernel<K, S> = fn(&mut [K], &mut [S], u64);

fn run<K: Word, S: Word>(
    gen: &dyn Fn(&mut Rng) -> K,
    full_k: Kernel<K, K>,
    red_k: Kernel<K, S>,
    cold: bool,
    sizes: &[usize],
    reps: usize,
    total: usize,
) {
    println!(
        "{:>10} {:>9} {:>9} {:>6} {:>11} {:>11}",
        "keys", "full", "reduced", "ratio", "faults_full", "faults_red"
    );
    for &n in sizes {
        let mut rng = Rng(0x9E37_79B9_7F4A_7C15 ^ n as u64);
        let input: Vec<K> = (0..n).map(|_| gen(&mut rng)).collect();
        let mut check = input.clone();
        check.sort_unstable();
        let min = check[0].to64();
        // Correctness first.
        let mut a = input.clone();
        let mut b = input.clone();
        full_k(&mut a, &mut vec![K::default(); n], min);
        red_k(&mut b, &mut vec![S::default(); n], min);
        assert!(a == check && b == check, "wrong order at {} keys", n);
        let mut wbuf_k = vec![K::default(); n + PAD];
        let mut wbuf_s = vec![S::default(); n + PAD];
        let mut full = |w: &mut [K]| {
            let m = w.iter().min().unwrap().to64();
            let kp = w.as_ptr() as *const u8;
            if cold {
                let mut buf = fresh::<K>(w.len() + PAD);
                full_k(w, placed(uninit_as_slice(&mut buf), w.len(), kp), m);
            } else {
                full_k(w, placed(&mut wbuf_k, w.len(), kp), m);
            }
        };
        let (tf, ff) = measure(&input, reps, total, &mut full);
        let mut reduced = |w: &mut [K]| {
            let m = w.iter().min().unwrap().to64();
            let kp = w.as_ptr() as *const u8;
            if cold {
                let mut buf = fresh::<S>(w.len() + PAD);
                red_k(w, placed(uninit_as_slice(&mut buf), w.len(), kp), m);
            } else {
                red_k(w, placed(&mut wbuf_s, w.len(), kp), m);
            }
        };
        let (tr, fr) = measure(&input, reps, total, &mut reduced);
        println!("{:>10} {:>9.3} {:>9.3} {:>6.2} {:>11.0} {:>11.0}", n, tf, tr, tr / tf, ff, fr);
    }
}

fn main() {
    pin();
    let kind = env("KIND", "char");
    let cold = env("MODE", "cold") == "cold";
    // Powers of two and sizes off them (cache and 4 KiB aliasing: the full and
    // the reduced buffers have different strides).
    let sizes: Vec<usize> = env(
        "SIZES",
        "16384,20000,65536,100000,262144,1000000,1048576,3000000,4194304,10000000,16777216",
    )
    .split(',')
    .map(|s| s.trim().parse().unwrap())
    .collect();
    let reps: usize = env("REPS", "15").parse().unwrap();
    let total: usize = env("TOTAL", "32000000").parse().unwrap();
    println!(
        "# KIND={kind} MODE={} REPS={reps} ALIAS={} FRESH={}",
        if cold { "cold" } else { "warm" },
        if alias_managed() { "managed" } else { "raw" },
        env("FRESH", "0")
    );
    let (c, z, r) = (cold, &sizes[..], reps);
    // TUNED=1 (char): the unrolled kernels (kinds u16t, u32nt for the others).
    let tuned = env("TUNED", "0") == "1";
    match kind.as_str() {
        "char" => {
            // Code points: 21 bits, first digit LB (8 to 13 here).
            let gen = |g: &mut Rng| (g.next() % 0x11_0000) as u32;
            macro_rules! chr {
                ($lb:literal, $t:literal) => {
                    run::<u32, u16>(
                        &gen,
                        lsd2::<u32, u32, $lb, { 21 - $lb }, false, $t>,
                        lsd2::<u32, u16, $lb, { 21 - $lb }, true, $t>,
                        c,
                        z,
                        r,
                        total,
                    )
                };
            }
            match env("LB", "11").as_str() {
                "8" => {
                    if tuned {
                        chr!(8, true)
                    } else {
                        chr!(8, false)
                    }
                },
                "9" => {
                    if tuned {
                        chr!(9, true)
                    } else {
                        chr!(9, false)
                    }
                },
                "10" => {
                    if tuned {
                        chr!(10, true)
                    } else {
                        chr!(10, false)
                    }
                },
                "11" => {
                    if tuned {
                        chr!(11, true)
                    } else {
                        chr!(11, false)
                    }
                },
                "12" => {
                    if tuned {
                        chr!(12, true)
                    } else {
                        chr!(12, false)
                    }
                },
                "13" => {
                    if tuned {
                        chr!(13, true)
                    } else {
                        chr!(13, false)
                    }
                },
                _ => panic!("LB: 8 to 13"),
            }
        },
        "u16t" => run::<u16, u8>(
            &|g: &mut Rng| g.next() as u16,
            lsd2::<u16, u16, 8, 8, false, true>,
            lsd2::<u16, u8, 8, 8, true, true>,
            c,
            z,
            r,
            total,
        ),
        "u32nt" => run::<u32, u16>(
            &|g: &mut Rng| 1_000_000 + (g.next() % (1 << 24)) as u32,
            lsd2::<u32, u32, 12, 12, false, true>,
            lsd2::<u32, u16, 12, 12, true, true>,
            c,
            z,
            r,
            total,
        ),
        "u16" => run::<u16, u8>(
            &|g: &mut Rng| g.next() as u16,
            lsd2::<u16, u16, 8, 8, false, false>,
            lsd2::<u16, u8, 8, 8, true, false>,
            c,
            z,
            r,
            total,
        ),
        "u32" => run::<u32, u16>(
            &|g: &mut Rng| g.next() as u32,
            lsd2::<u32, u32, 16, 16, false, false>,
            lsd2::<u32, u16, 16, 16, true, false>,
            c,
            z,
            r,
            total,
        ),
        // Full range: the usual 4 x 8 LSD against the reduced 16 + 16.
        "u32b" => run::<u32, u16>(
            &|g: &mut Rng| g.next() as u32,
            lsdp::<u32, u32, 8, 4, false>,
            lsd2::<u32, u16, 16, 16, true, false>,
            c,
            z,
            r,
            total,
        ),
        // Full range, 4 x 8 with and without the reduced buffer (24 bits stored: no gain expected).
        // Full range, 4 x 8 with the intermediates packed on 3 bytes (the
        // byte of each pass given by the bucket: 24 bits stored).
        "u32p" => run::<u32, Packed<3>>(
            &|g: &mut Rng| g.next() as u32,
            lsdp::<u32, u32, 8, 4, false>,
            lsdp::<u32, Packed<3>, 8, 4, true>,
            c,
            z,
            r,
            total,
        ),
        // Full range 64-bit keys, 8 x 8 with the intermediates packed on 7 bytes.
        "u64p" => run::<u64, Packed<7>>(
            &|g: &mut Rng| g.next(),
            lsdp::<u64, u64, 8, 8, false>,
            lsdp::<u64, Packed<7>, 8, 8, true>,
            c,
            z,
            r,
            total,
        ),
        "u32_4x8" => run::<u32, u32>(
            &|g: &mut Rng| g.next() as u32,
            lsdp::<u32, u32, 8, 4, false>,
            lsdp::<u32, u32, 8, 4, true>,
            c,
            z,
            r,
            total,
        ),
        "u32n" => run::<u32, u16>(
            &|g: &mut Rng| 1_000_000 + (g.next() % (1 << 24)) as u32,
            lsd2::<u32, u32, 12, 12, false, false>,
            lsd2::<u32, u16, 12, 12, true, false>,
            c,
            z,
            r,
            total,
        ),
        "u64n" => run::<u64, u32>(
            &|g: &mut Rng| 7_000_000_000 + g.next() % (1u64 << 40),
            lsdp::<u64, u64, 10, 4, false>,
            lsdp::<u64, u32, 10, 4, true>,
            c,
            z,
            r,
            total,
        ),
        _ => panic!("KIND: char, u16, u16t, u32, u32b, u32p, u32_4x8, u32n, u32nt, u64n, u64p"),
    }
}
