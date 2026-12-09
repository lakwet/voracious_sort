//! `f32` arrays (see `src/lib.rs`).

#![no_main]

libfuzzer_sys::fuzz_target!(|data: &[u8]| voracious_fuzz::check::<f32>(data));
