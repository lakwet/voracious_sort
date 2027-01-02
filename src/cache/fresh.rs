//! Whether a large buffer is made of pages that the system has yet to give: each costs a fault, and
//! all of them more than the sort that fills the buffer. An isolated sort always gets such pages; a
//! program that sorts again and again gets those of the sort before, when its allocator keeps them.

use std::mem::MaybeUninit;

/// The pages written to know, spread over the buffer: an allocator may join pages that served to
/// others that did not.
const PAGES: usize = 4;

/// The nanoseconds a value, in halves, over which pages are dear: 1.5, what a sort with little
/// memory takes more than one with such a buffer whose pages served already (64-bit random keys,
/// 30 000 to 100 000: 1.3 to 1.9 more on a Ryzen 9 3950X and a Snapdragon X). New pages of 4 KiB
/// cost 3.5 there, 2 here; larger ones, fewer of them, less for each value.
const DEAR: u128 = 3;

/// Whether the pages of `buffer`, given room for `n` values, cost more than `DEAR`: `PAGES` of them
/// written, and timed. A wrong answer, when the system stops the thread meanwhile, costs time,
/// never the order.
#[inline(never)]
pub(crate) fn dear_pages<T: Copy>(buffer: &mut Vec<MaybeUninit<T>>, n: usize) -> bool {
    #[cfg(test)]
    if let Some(forced) = FORCED.with(|forced| forced.get()) {
        return forced;
    }
    let page = super::page_bytes() / size_of::<T>();
    // The systems whose clock is sure: on others, asking for the time may panic.
    let clock = cfg!(any(unix, windows)) && !cfg!(target_family = "wasm");
    if !clock || n < 2 * PAGES * page {
        // No time to read, or too few pages to tell.
        return false;
    }
    buffer.clear();
    buffer.reserve(n);
    let room = buffer.spare_capacity_mut();
    let start = std::time::Instant::now();
    for i in 0..PAGES {
        let place = std::hint::black_box(&mut room[(2 * i + 1) * n / (2 * PAGES)]);
        // SAFETY: a place of the room; a value that nothing reads.
        unsafe { std::ptr::write_bytes(place, 0, 1) };
        std::hint::black_box(place);
    }
    2 * start.elapsed().as_nanos() > DEAR * (PAGES * page) as u128
}

#[cfg(test)]
thread_local! {
    /// The answer, for the tests: both ways are then taken on any machine.
    pub(crate) static FORCED: std::cell::Cell<Option<bool>> = const { std::cell::Cell::new(None) };
}

#[cfg(test)] mod tests;
