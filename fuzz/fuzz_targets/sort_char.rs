//! `char` arrays (see `src/lib.rs`).

#![no_main]

libfuzzer_sys::fuzz_target!(|data: &[u8]| voracious_fuzz::check::<char>(data));
