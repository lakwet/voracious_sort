use rand::seq::SliceRandom;
use rand::RngExt;
use rand_distr::{Distribution, Normal};
use rayon::prelude::*;

// Uniform
pub fn helper_random_array_uniform_u8(size: usize) -> Vec<u8> {
    (0..size).into_par_iter().map(|_| crate::generators::rng().random::<u8>()).collect::<Vec<u8>>()
}

// Ascending sawtooth
pub fn helper_random_array_asc_sawtooth_u8(size: usize) -> Vec<u8> {
    (0..size).into_par_iter().map(|i| i as u8).collect::<Vec<u8>>()
}

// Ascending sawtooth
pub fn helper_random_array_desc_sawtooth_u8(size: usize) -> Vec<u8> {
    (0..size).into_par_iter().map(|i| (size - 1 - i) as u8).collect::<Vec<u8>>()
}

// All equals
pub fn helper_random_array_allequals_u8(size: usize) -> Vec<u8> {
    vec![crate::generators::rng().random(); size]
}

// Zipf: frequencies in 1 / rank over min(size, domain) random values
pub fn helper_random_array_zipf_u8(size: usize) -> Vec<u8> {
    super::zipf(size, 1 << 8, || crate::generators::rng().random::<u8>())
}

// Fake Zipf: n / 2 copies of a random value, then n / 4, ... (about
// log2(n) distinct values, geometric frequencies)
pub fn helper_random_array_fakezipf_u8(size: usize) -> Vec<u8> {
    let mut array: Vec<u8> = Vec::with_capacity(size);
    let mut rng = crate::generators::rng();
    let mut quantity = size / 2;
    let mut i = 0;
    let mut value: u8 = 0;
    while quantity > 2 {
        value = rng.random();

        for _ in 0..quantity {
            array.push(value);
            i += 1;
        }

        quantity /= 2;
    }
    while i < size {
        array.push(value);
        i += 1;
    }

    array.as_mut_slice().shuffle(&mut rng);

    array
}

// |N(0, 32)| (as the other unsigned types: the absolute value), sd 2^5 so
// that the law fits 8 bits (sd 2^10 put about 90 % of the keys on 0 and 255).
pub fn helper_random_array_normale_5_u8(size: usize) -> Vec<u8> {
    let normal = Normal::new(0.0, 32.0).unwrap();
    (0..size)
        .into_par_iter()
        .map(|_| f64::abs(normal.sample(&mut crate::generators::rng())) as u8)
        .collect::<Vec<u8>>()
}

pub fn generators_u8() -> Vec<(&'static dyn Fn(usize) -> Vec<u8>, &'static str)> {
    vec![
        (&helper_random_array_uniform_u8, "-- Unif       :"),
        (&helper_random_array_asc_sawtooth_u8, "-- Asc Saw    :"),
        (&helper_random_array_desc_sawtooth_u8, "-- Desc Saw   :"),
        (&helper_random_array_allequals_u8, "-- Equal      :"),
        (&helper_random_array_zipf_u8, "-- Zipf       :"),
        (&helper_random_array_fakezipf_u8, "-- FakeZipf   :"),
        (&helper_random_array_normale_5_u8, "-- Normale 5  :"),
    ]
}

#[cfg(target_pointer_width = "8")]
pub fn generators_usize() -> Vec<(&'static dyn Fn(usize) -> Vec<usize>, &'static str)> {
    generators_u8()
        .into_iter()
        .map(|(gen, title)| {
            let new_gen = move |size: usize| -> Vec<usize> {
                unsafe {
                    let arr = gen(size);
                    std::mem::transmute::<Vec<u8>, Vec<usize>>(arr)
                }
            };

            (Box::leak(Box::new(new_gen)) as &'static dyn Fn(usize) -> Vec<usize>, title)
        })
        .collect()
}
