//! Generators shared by u8, i8, u16 and i16, and extra generators for char,
//! added to each type's own list. With 8 or 16 bits most of the large arrays
//! are full of duplicates, so these cover what the type's own lists miss:
//! very low cardinality, sorted and nearly sorted data with duplicates,
//! real data shapes (audio samples, sensor values, aligned values, sparse
//! data) and the worst cases of the detectors (late outlier, random tail).
//! The char generators follow real text: ASCII, accented Latin, Cyrillic,
//! CJK, emoji and a mix of them.

use rand::RngExt;
use rand_distr::{Distribution, Normal};
use rayon::prelude::*;

macro_rules! narrow_extra {
    ($t:ty, $name:ident) => {
        pub mod $name {
            use super::*;

            const BITS: u32 = <$t>::BITS;
            // Middle of the domain: 0 for signed types, 2^(bits-1) otherwise.
            const MID: $t = <$t>::MIN / 2 + <$t>::MAX / 2 + 1;

            fn random_vec(size: usize) -> Vec<$t> {
                (0..size).into_par_iter().map(|_| crate::generators::rng().random::<$t>()).collect()
            }

            // Very low cardinality: 4 random values
            pub fn few4(size: usize) -> Vec<$t> {
                let mut rng = crate::generators::rng();
                let values: Vec<$t> = (0..4).map(|_| rng.random::<$t>()).collect();
                (0..size).map(|_| values[rng.random_range(0..4)]).collect()
            }

            // Tiny range: 16 consecutive values starting at a random one
            pub fn range16(size: usize) -> Vec<$t> {
                let base = crate::generators::rng().random_range(<$t>::MIN..=<$t>::MAX - 16);
                (0..size)
                    .into_par_iter()
                    .map(|_| base + crate::generators::rng().random_range(0..16) as $t)
                    .collect()
            }

            // Random values already sorted (duplicates included)
            pub fn sorted(size: usize) -> Vec<$t> {
                let mut array = random_vec(size);
                array.sort_unstable();
                array
            }

            // Random values sorted in descending order
            pub fn sorted_desc(size: usize) -> Vec<$t> {
                let mut array = sorted(size);
                array.reverse();
                array
            }

            // Sorted, then 1 % of the positions swapped at random
            pub fn near_sorted(size: usize) -> Vec<$t> {
                let mut array = sorted(size);
                let mut rng = crate::generators::rng();
                for _ in 0..size / 100 {
                    let (i, j) = (rng.random_range(0..size), rng.random_range(0..size));
                    array.swap(i, j);
                }
                array
            }

            // Detector worst case: sorted for 90 %, random tail
            pub fn sorted_random_tail(size: usize) -> Vec<$t> {
                let mut array = random_vec(size);
                array[..size * 9 / 10].sort_unstable();
                array
            }

            // Concatenation of 8 independently sorted random sources
            pub fn runs8(size: usize) -> Vec<$t> {
                let mut array = random_vec(size);
                for r in 0..8 {
                    array[r * size / 8..(r + 1) * size / 8].sort_unstable();
                }
                array
            }

            // Pipe organ: ascending half, then descending half
            pub fn pipe_organ(size: usize) -> Vec<$t> {
                let mut array = random_vec(size);
                let half = size / 2;
                array[..half].sort_unstable();
                array[half..].sort_unstable_by(|a, b| b.cmp(a));
                array
            }

            // Detector worst case: tiny range, one outlier late (at 95 %)
            pub fn late_outlier(size: usize) -> Vec<$t> {
                let mut array = range16(size);
                if size > 0 {
                    array[size * 95 / 100] = <$t>::MAX;
                }
                array
            }

            // Sparse data: 90 % zeros, 10 % random values
            pub fn sparse(size: usize) -> Vec<$t> {
                (0..size)
                    .into_par_iter()
                    .map(|_| {
                        let mut rng = crate::generators::rng();
                        if rng.random_range(0..10) == 0 {
                            rng.random::<$t>()
                        } else {
                            0
                        }
                    })
                    .collect()
            }

            // Bimodal: half at the bottom of the domain, half at the top
            pub fn bimodal(size: usize) -> Vec<$t> {
                (0..size)
                    .into_par_iter()
                    .map(|i| {
                        let v = crate::generators::rng().random_range(0..16) as $t;
                        if i % 2 == 0 {
                            <$t>::MIN + v
                        } else {
                            <$t>::MAX - v
                        }
                    })
                    .collect()
            }

            // Audio samples / pixels: normal around the middle of the
            // domain, standard deviation 1/32 of the domain, clamped.
            pub fn gaussian(size: usize) -> Vec<$t> {
                let sd = (1u64 << (BITS - 5)) as f64;
                let normal = Normal::new(MID as f64, sd).unwrap();
                (0..size)
                    .into_par_iter()
                    .map(|_| {
                        normal
                            .sample(&mut crate::generators::rng())
                            .clamp(<$t>::MIN as f64, <$t>::MAX as f64) as $t
                    })
                    .collect()
            }

            // Sensor values: 3/4 of the bits used (12 bits for 16-bit keys)
            pub fn sensor(size: usize) -> Vec<$t> {
                let top = 1u32 << (BITS * 3 / 4);
                (0..size)
                    .into_par_iter()
                    .map(|_| crate::generators::rng().random_range(0..top) as $t)
                    .collect()
            }

            // Aligned values: the low half of the bits is zero
            pub fn aligned(size: usize) -> Vec<$t> {
                let mask = !(((1u32 << (BITS / 2)) - 1) as $t);
                (0..size)
                    .into_par_iter()
                    .map(|_| crate::generators::rng().random::<$t>() & mask)
                    .collect()
            }

            // 60 % of the keys among 4 values, the rest random
            pub fn heavy4(size: usize) -> Vec<$t> {
                let mut rng = crate::generators::rng();
                let values: Vec<$t> = (0..4).map(|_| rng.random::<$t>()).collect();
                (0..size)
                    .map(|_| {
                        if rng.random_range(0..10) < 6 {
                            values[rng.random_range(0..4)]
                        } else {
                            rng.random::<$t>()
                        }
                    })
                    .collect()
            }

            // Tight clusters: 16 random centres, each key within 8 of its centre
            pub fn clusters(size: usize) -> Vec<$t> {
                let mut rng = crate::generators::rng();
                let centres: Vec<$t> = (0..16).map(|_| rng.random::<$t>()).collect();
                (0..size)
                    .map(|_| {
                        centres[rng.random_range(0..16)].wrapping_add(rng.random_range(0..8) as $t)
                    })
                    .collect()
            }

            // Two random values (flags, masks, one bit stored in a byte)
            pub fn binary(size: usize) -> Vec<$t> {
                let mut rng = crate::generators::rng();
                let values: [$t; 2] = [rng.random::<$t>(), rng.random::<$t>()];
                (0..size).map(|_| values[rng.random_range(0..2)]).collect()
            }

            // Bytes of English text: letters, spaces and punctuation at
            // their frequencies in running text (about 30 values, skewed)
            pub fn text_bytes(size: usize) -> Vec<$t> {
                const TEXT: &[u8] = concat!(
                    "It was the best of times, it was the worst of times, it         ",
                    "            was the age of wisdom, it was the age of foolishness",
                    ", it was the epoch                     of belief, it was the epo",
                    "ch of incredulity. The quick brown fox jumps                    ",
                    " over the lazy dog; sorting bytes is counting them, and nothing ",
                    "more.",
                )
                .as_bytes();
                let mut rng = crate::generators::rng();
                (0..size).map(|_| TEXT[rng.random_range(0..TEXT.len())] as $t).collect()
            }

            // Plateaus: runs of one value (1 to 64 keys long), a random
            // value per run (image rows, run-length data)
            pub fn plateaus(size: usize) -> Vec<$t> {
                let mut rng = crate::generators::rng();
                let mut array = Vec::with_capacity(size);
                while array.len() < size {
                    let run = rng.random_range(1..=64).min(size - array.len());
                    let v = rng.random::<$t>();
                    array.extend(std::iter::repeat_n(v, run));
                }
                array
            }

            // 8-bit audio: 40 % near silence (within 2 of the middle), the
            // rest Laplacian around the middle (scale 16), clamped
            pub fn audio(size: usize) -> Vec<$t> {
                let mut rng = crate::generators::rng();
                let (lo, hi, mid) = (<$t>::MIN as i32, <$t>::MAX as i32, MID as i32);
                (0..size)
                    .map(|_| {
                        let d = if rng.random_range(0..10) < 4 {
                            rng.random_range(-2..=2)
                        } else {
                            let u: f64 = rng.random::<f64>() - 0.5;
                            (-16.0 * u.signum() * (1.0 - 2.0 * u.abs()).ln()) as i32
                        };
                        (mid + d).clamp(lo, hi) as $t
                    })
                    .collect()
            }

            pub fn generators() -> Vec<(&'static dyn Fn(usize) -> Vec<$t>, &'static str)> {
                vec![
                    (&binary, "-- Binary     :"),
                    (&text_bytes, "-- Text bytes :"),
                    (&plateaus, "-- Plateaus   :"),
                    (&audio, "-- Audio 8    :"),
                    (&few4, "-- Few 4      :"),
                    (&heavy4, "-- Heavy 4    :"),
                    (&clusters, "-- Clusters   :"),
                    (&range16, "-- Range 16   :"),
                    (&sorted, "-- Sorted     :"),
                    (&sorted_desc, "-- Sorted desc:"),
                    (&near_sorted, "-- Near sorted:"),
                    (&sorted_random_tail, "-- Sort rnd tl:"),
                    (&runs8, "-- Runs 8     :"),
                    (&pipe_organ, "-- Pipe organ :"),
                    (&late_outlier, "-- Late outl. :"),
                    (&sparse, "-- Sparse 90% :"),
                    (&bimodal, "-- Bimodal    :"),
                    (&gaussian, "-- Gaussian   :"),
                    (&sensor, "-- Sensor 3/4 :"),
                    (&aligned, "-- Aligned    :"),
                ]
            }
        }
    };
}

narrow_extra!(u8, extra_u8);
narrow_extra!(i8, extra_i8);
narrow_extra!(u16, extra_u16);
narrow_extra!(i16, extra_i16);

pub mod extra_char {
    use super::*;

    fn chr(c: u32) -> char { std::char::from_u32(c).unwrap() }

    // Letters weighted roughly like English text, with spaces and punctuation
    const TEXT: &str = concat!(
        "eeeeeeeeeeeettttttttttaaaaaaaaoooooooiiiiiiinnnnnnnsssssshhhhhhrrrrrrdddddll",
        "llcccuuummwwffggyyppbbvkjxqzETAOINSHRDL0123456789                  ,,,..'-",
    );

    fn text_from(alphabet: &[char], size: usize) -> Vec<char> {
        (0..size)
            .into_par_iter()
            .map(|_| alphabet[crate::generators::rng().random_range(0..alphabet.len())])
            .collect()
    }

    // English-like ASCII text
    pub fn ascii_text(size: usize) -> Vec<char> {
        let alphabet: Vec<char> = TEXT.chars().collect();
        text_from(&alphabet, size)
    }

    // French-like text: ASCII text with about 4 % of accented letters
    pub fn latin_text(size: usize) -> Vec<char> {
        let mut alphabet: Vec<char> = TEXT.chars().collect();
        alphabet.extend("éééèàçêùôî".chars());
        text_from(&alphabet, size)
    }

    // Cyrillic letters (U+0410..U+044F) and spaces
    pub fn cyrillic_text(size: usize) -> Vec<char> {
        let mut alphabet: Vec<char> = (0x410..0x450).map(chr).collect();
        alphabet.extend(std::iter::repeat_n(' ', 10));
        text_from(&alphabet, size)
    }

    // CJK text: 3000 ideographs of U+4E00..U+9FFF, Zipf-like frequencies
    pub fn cjk_text(size: usize) -> Vec<char> {
        let mut rng = crate::generators::rng();
        let common: Vec<char> = (0..3000).map(|_| chr(rng.random_range(0x4E00..0xA000))).collect();
        (0..size)
            .into_par_iter()
            .map(|_| {
                let u: f64 = crate::generators::rng().random();
                common[(3000f64.powf(u) as usize - 1).min(2999)]
            })
            .collect()
    }

    // Emoji (U+1F300..U+1FAFF)
    pub fn emoji(size: usize) -> Vec<char> {
        (0..size)
            .into_par_iter()
            .map(|_| chr(crate::generators::rng().random_range(0x1F300..0x1FB00)))
            .collect()
    }

    // Web page: 85 % ASCII text, 10 % accented Latin, 3 % CJK, 2 % emoji
    pub fn mixed_web(size: usize) -> Vec<char> {
        let ascii: Vec<char> = TEXT.chars().collect();
        let accents: Vec<char> =
            (0xC0..0x180).filter(|&c| c != 0xD7 && c != 0xF7).map(chr).collect();
        (0..size)
            .into_par_iter()
            .map(|_| {
                let mut rng = crate::generators::rng();
                match rng.random_range(0..100) {
                    0..=84 => ascii[rng.random_range(0..ascii.len())],
                    85..=94 => accents[rng.random_range(0..accents.len())],
                    95..=97 => chr(rng.random_range(0x4E00..0xA000)),
                    _ => chr(rng.random_range(0x1F300..0x1FB00)),
                }
            })
            .collect()
    }

    // Numbers in a CSV file: digits, separators, sign and decimal point
    pub fn digits(size: usize) -> Vec<char> {
        let alphabet: Vec<char> = "01234567890123456789,,,.-\n".chars().collect();
        text_from(&alphabet, size)
    }

    // Sorted ASCII text
    pub fn sorted_text(size: usize) -> Vec<char> {
        let mut array = ascii_text(size);
        array.sort_unstable();
        array
    }

    // Detector worst case: ASCII text, one emoji late (at 95 %)
    pub fn ascii_late_emoji(size: usize) -> Vec<char> {
        let mut array = ascii_text(size);
        if size > 0 {
            array[size * 95 / 100] = '\u{1F600}';
        }
        array
    }

    // Basic Multilingual Plane, uniform (surrogates excluded)
    pub fn bmp(size: usize) -> Vec<char> {
        (0..size)
            .into_par_iter()
            .map(|_| {
                let c = crate::generators::rng().random_range(0..0xF800u32);
                chr(if c < 0xD800 { c } else { c + 0x800 })
            })
            .collect()
    }

    // ASCII text sorted in descending order
    pub fn sorted_text_desc(size: usize) -> Vec<char> {
        let mut array = sorted_text(size);
        array.reverse();
        array
    }

    // Sorted text with 1 % of the characters swapped at random
    pub fn near_sorted_text(size: usize) -> Vec<char> {
        let mut array = sorted_text(size);
        let mut rng = crate::generators::rng();
        for _ in 0..size / 100 {
            let (i, j) = (rng.random_range(0..size), rng.random_range(0..size));
            array.swap(i, j);
        }
        array
    }

    // 8 sorted chunks of text (merged sorted word lists)
    pub fn text_runs8(size: usize) -> Vec<char> {
        let mut array = ascii_text(size);
        for r in 0..8 {
            array[r * size / 8..(r + 1) * size / 8].sort_unstable();
        }
        array
    }

    // Padded columns: 90 % spaces, the rest text
    pub fn padded(size: usize) -> Vec<char> {
        let alphabet: Vec<char> = TEXT.chars().collect();
        (0..size)
            .into_par_iter()
            .map(|_| {
                let mut rng = crate::generators::rng();
                if rng.random_range(0..10) == 0 {
                    alphabet[rng.random_range(0..alphabet.len())]
                } else {
                    ' '
                }
            })
            .collect()
    }

    // DNA sequence: 4 letters
    pub fn dna(size: usize) -> Vec<char> {
        let alphabet: Vec<char> = "ACGT".chars().collect();
        text_from(&alphabet, size)
    }

    // Yes / no answers: 2 letters, 70 % of Y
    pub fn yes_no(size: usize) -> Vec<char> {
        let alphabet: Vec<char> = "YYYYYYYNNN".chars().collect();
        text_from(&alphabet, size)
    }

    // Hexadecimal digests: 16 characters
    pub fn hex(size: usize) -> Vec<char> {
        let alphabet: Vec<char> = "0123456789abcdef".chars().collect();
        text_from(&alphabet, size)
    }

    // Any code point, uniform (surrogates excluded)
    pub fn all_planes(size: usize) -> Vec<char> {
        (0..size)
            .into_par_iter()
            .map(|_| {
                let c = crate::generators::rng().random_range(0..0x10F800u32);
                chr(if c < 0xD800 { c } else { c + 0x800 })
            })
            .collect()
    }

    // Any code point, sorted
    fn wide_sorted(size: usize) -> Vec<char> {
        let mut array = all_planes(size);
        array.sort_unstable();
        array
    }

    // Any code point, 8 sorted chunks (sorted runs over the whole range)
    pub fn wide_runs8(size: usize) -> Vec<char> {
        let mut array = all_planes(size);
        for r in 0..8 {
            array[r * size / 8..(r + 1) * size / 8].sort_unstable();
        }
        array
    }

    // Any code point, short sorted runs of random length (2 to 64)
    pub fn wide_random_runs(size: usize) -> Vec<char> {
        let mut array = all_planes(size);
        let mut rng = crate::generators::rng();
        let mut i = 0;
        while i < size {
            let end = (i + rng.random_range(2..65)).min(size);
            array[i..end].sort_unstable();
            i = end;
        }
        array
    }

    // Any code point, sorted with 1 % of the keys swapped at random
    pub fn wide_near_sorted(size: usize) -> Vec<char> {
        let mut array = wide_sorted(size);
        let mut rng = crate::generators::rng();
        for _ in 0..size / 100 {
            let (i, j) = (rng.random_range(0..size), rng.random_range(0..size));
            array.swap(i, j);
        }
        array
    }

    // Any code point, a sorted head of 90 % then a random tail
    pub fn wide_sorted_tail(size: usize) -> Vec<char> {
        let mut array = all_planes(size);
        array[..size * 9 / 10].sort_unstable();
        array
    }

    // Any code point, sorted then shuffled within blocks of 32 keys (a global
    // trend under local noise, as timestamps with jitter)
    pub fn wide_jitter(size: usize) -> Vec<char> {
        use rand::seq::SliceRandom;
        let mut array = wide_sorted(size);
        let mut rng = crate::generators::rng();
        for block in array.chunks_mut(32) {
            block.shuffle(&mut rng);
        }
        array
    }

    // Any code point, ascending then descending (pipe organ)
    pub fn wide_pipe_organ(size: usize) -> Vec<char> {
        let mut array = wide_sorted(size);
        array[size / 2..].reverse();
        array
    }

    // One code point, uniform (surrogates excluded)
    fn any_code_point(rng: &mut crate::generators::GenRng) -> char {
        let c = rng.random_range(0..0x10F800u32);
        chr(if c < 0xD800 { c } else { c + 0x800 })
    }

    // 4 heavy characters (20 % each), the rest any code point
    pub fn wide_heavy4(size: usize) -> Vec<char> {
        let heavy = ['e', ' ', '\u{4E00}', '\u{1F600}'];
        (0..size)
            .into_par_iter()
            .map(|_| {
                let mut rng = crate::generators::rng();
                match rng.random_range(0..5) {
                    4 => any_code_point(&mut rng),
                    k => heavy[k],
                }
            })
            .collect()
    }

    // One dominant character (90 %), the rest any code point (sparse)
    pub fn wide_sparse(size: usize) -> Vec<char> {
        (0..size)
            .into_par_iter()
            .map(|_| {
                let mut rng = crate::generators::rng();
                if rng.random_range(0..10) == 0 {
                    any_code_point(&mut rng)
                } else {
                    ' '
                }
            })
            .collect()
    }

    // Plateaus: text whose characters come in runs of 16 to 256 equal ones
    pub fn plateaus_text(size: usize) -> Vec<char> {
        let alphabet: Vec<char> = TEXT.chars().collect();
        let mut rng = crate::generators::rng();
        let mut array = Vec::with_capacity(size);
        while array.len() < size {
            let c = alphabet[rng.random_range(0..alphabet.len())];
            let len = rng.random_range(16..257).min(size - array.len());
            array.extend(std::iter::repeat_n(c, len));
        }
        array
    }

    pub fn generators() -> Vec<(&'static dyn Fn(usize) -> Vec<char>, &'static str)> {
        vec![
            (&sorted_text_desc, "-- Sorted desc:"),
            (&near_sorted_text, "-- Near sorted:"),
            (&text_runs8, "-- Runs 8     :"),
            (&padded, "-- Padded 90% :"),
            (&all_planes, "-- All planes :"),
            (&ascii_text, "-- ASCII text :"),
            (&latin_text, "-- Latin text :"),
            (&cyrillic_text, "-- Cyrillic   :"),
            (&cjk_text, "-- CJK text   :"),
            (&emoji, "-- Emoji      :"),
            (&mixed_web, "-- Mixed web  :"),
            (&digits, "-- Digits CSV :"),
            (&sorted_text, "-- Sorted text:"),
            (&ascii_late_emoji, "-- Late emoji :"),
            (&bmp, "-- BMP        :"),
            (&dna, "-- DNA ACGT   :"),
            (&yes_no, "-- Yes / No   :"),
            (&hex, "-- Hex digest :"),
            (&wide_runs8, "-- Wide runs 8:"),
            (&wide_random_runs, "-- Wide rnd runs:"),
            (&wide_near_sorted, "-- Wide near sorted:"),
            (&wide_sorted_tail, "-- Wide sorted tail:"),
            (&wide_pipe_organ, "-- Wide pipe organ:"),
            (&wide_jitter, "-- Wide jitter:"),
            (&wide_heavy4, "-- Wide heavy 4:"),
            (&wide_sparse, "-- Wide sparse:"),
            (&plateaus_text, "-- Plateaus   :"),
        ]
    }
}
