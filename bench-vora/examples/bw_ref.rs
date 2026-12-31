//! Dev only: the machine's copy bandwidth, the roof of an LSD pass (each pass reads every key
//! once and writes it once). Copies `MB` MiB (default 400) between two buffers on each of
//! `THREADS` (default 1,2,4,8,16), each thread its contiguous part, with plain stores
//! (`copy_from_slice`) and with streaming stores (x86-64 `MOVNTDQ`, then `SFENCE`); prints GB/s
//! of read + write and the ns per u32 key of four such passes (a 32-bit LSD's floor). Median of
//! `REPS` (default 5), the destination touched once before (no page faults timed).

use std::time::Instant;

fn env(k: &str, d: &str) -> String { std::env::var(k).unwrap_or(d.into()) }

/// Copies `src` to `dst` (same length, a multiple of 64 bytes, `dst` 16-byte aligned) with
/// streaming stores where the target has them.
fn stream_copy(src: &[u8], dst: &mut [u8]) {
    #[cfg(target_arch = "x86_64")]
    {
        use std::arch::x86_64::*;
        assert!(src.len() == dst.len() && src.len() % 64 == 0 && dst.as_ptr() as usize % 16 == 0);
        // SAFETY: SSE2 is part of x86-64; every 16-byte access is within both slices (len a
        // multiple of 64); dst aligned on 16 as MOVNTDQ needs.
        unsafe {
            for i in (0..src.len()).step_by(64) {
                let s = src.as_ptr().add(i).cast::<__m128i>();
                let d = dst.as_mut_ptr().add(i).cast::<__m128i>();
                let (a, b, c, e) = (
                    _mm_loadu_si128(s),
                    _mm_loadu_si128(s.add(1)),
                    _mm_loadu_si128(s.add(2)),
                    _mm_loadu_si128(s.add(3)),
                );
                _mm_stream_si128(d, a);
                _mm_stream_si128(d.add(1), b);
                _mm_stream_si128(d.add(2), c);
                _mm_stream_si128(d.add(3), e);
            }
            _mm_sfence();
        }
    }
    #[cfg(not(target_arch = "x86_64"))]
    dst.copy_from_slice(src);
}

/// The time of one copy of `src` into `dst` on `t` threads (contiguous parts), in seconds.
fn timed(src: &[u8], dst: &mut [u8], t: usize, stream: bool) -> f64 {
    let part = (src.len() / t) & !63;
    let start = Instant::now();
    std::thread::scope(|s| {
        for (a, b) in src.chunks(part).zip(dst.chunks_mut(part)) {
            s.spawn(move || {
                if stream && a.len() % 64 == 0 {
                    stream_copy(a, b)
                } else {
                    b.copy_from_slice(a)
                }
            });
        }
    });
    start.elapsed().as_secs_f64()
}

fn main() {
    let mb: usize = env("MB", "400").parse().unwrap();
    let reps: usize = env("REPS", "5").parse().unwrap();
    let threads: Vec<usize> =
        env("THREADS", "1,2,4,8,16").split(',').map(|t| t.trim().parse().unwrap()).collect();
    let n = mb << 20;
    let src: Vec<u8> = (0..n).map(|i| (i * 7) as u8).collect();
    let mut dst = vec![0u8; n + 64];
    let off = (dst.as_ptr() as usize).wrapping_neg() & 63;
    let dst = &mut dst[off..off + n];
    for &t in &threads {
        for stream in [false, true] {
            let mut v: Vec<f64> = (0..reps).map(|_| timed(&src, dst, t, stream)).collect();
            assert!(dst == &src[..]);
            v.sort_by(f64::total_cmp);
            let sec = v[reps / 2];
            let gbs = 2.0 * n as f64 / sec / 1e9;
            let ns_key = 4.0 * sec / (n / 4) as f64 * 1e9;
            let kind = if stream { "stream" } else { "plain" };
            println!(
                "t{t:<3} {kind:>6} {gbs:7.1} GB/s (read+write)  4 passes of u32 = {ns_key:5.2} \
                 ns/key"
            );
        }
    }
}
