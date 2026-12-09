//! `u128` arrays (see `src/lib.rs`).

#![no_main]

libfuzzer_sys::fuzz_target!(|data: &[u8]| voracious_fuzz::check::<u128>(data));
