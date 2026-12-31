//! Tests of the steps of the repair, called one by one: the misplaced keys set aside, put back
//! when it gives up, the parts written at their final places.

use super::super::crew::with;
use super::*;

/// A part at `at` that keeps `kept`, the keys of `aside` set aside.
fn part(at: Range<usize>, kept: Range<usize>, aside: &[u32]) -> Part<u32> {
    assert_eq!(aside.len(), at.len() - kept.len());
    Part { at, kept, aside: aside.to_vec() }
}

/// `put_back`: the keys set aside around the kept ones, before them, after them, both or
/// neither; the places of the other parts left alone.
#[test]
fn gargantua_put_back() {
    let keys: Vec<u32> = (0..20).collect();
    for (kept, aside) in [
        (7..12, vec![90, 91, 92, 93, 94]),
        (5..10, vec![90, 91, 92, 93, 94]),
        (10..15, vec![90, 91, 92, 93, 94]),
        (5..15, vec![]),
        (8..8, (90..100).collect()),
    ] {
        let mut got = keys.clone();
        part(5..15, kept.clone(), &aside).put_back(&mut got);
        let mut want = keys.clone();
        let places = (5..kept.start).chain(kept.end..15);
        places.zip(&aside).for_each(|(i, &a)| want[i] = a);
        assert_eq!(got, want, "kept {:?}", kept);
    }
}

/// `set_all_aside`: the parts in order over the whole array, whatever their size against the
/// array's; those of a sorted stretch kept whole; in the others a sorted front, and as many
/// keys aside as places left; no key lost.
#[test]
fn gargantua_set_all_aside() {
    let n = 5000usize;
    // One key in 100 out of place in the second half.
    let far = |i: usize| i > n / 2 && i % 100 == 50;
    let keys: Vec<u32> = (0..n).map(|i| if far(i) { 1 } else { i as u32 }).collect();
    let stretches = [(0..n / 2, true), (n / 2..n, false)];
    for size in [1, 700, n / 2, n - 1, n, n + 1] {
        for t in [1, 3] {
            let mut got = keys.clone();
            let parts = with(t, |crew| set_all_aside(&mut got, &stretches, size, crew));
            let parts = parts.expect("nearly sorted");
            assert_eq!(parts.iter().map(|p| p.at.len()).sum::<usize>(), n);
            assert!(parts.windows(2).all(|w| w[0].at.end == w[1].at.start));
            for p in &parts {
                assert!(p.at.len() <= size && p.at.len() == p.kept.len() + p.aside.len());
                assert!(p.at.start <= p.kept.start && p.kept.end <= p.at.end);
                assert!(got[p.kept.clone()].is_sorted());
                assert!(p.at.start >= n / 2 || p.aside.is_empty());
            }
            parts.iter().for_each(|p| p.put_back(&mut got));
            let (mut got, mut want) = (got, keys.clone());
            got.sort_unstable();
            want.sort_unstable();
            assert!(got == want, "parts of {}, {} threads", size, t);
        }
    }
}

/// `set_all_aside` gives up on one part with too many keys out of place, the last one too, and
/// leaves a permutation of the keys.
#[test]
fn gargantua_set_all_aside_gives_up() {
    let n = 6000usize;
    for rough in [0..1000, 5000..6000] {
        let messy = |i: usize| rough.contains(&i) && i % 20 == 7;
        let keys: Vec<u32> = (0..n).map(|i| if messy(i) { 0 } else { i as u32 }).collect();
        for t in [1, 3] {
            let mut got = keys.clone();
            let parts = with(t, |crew| set_all_aside(&mut got, &[(0..n, false)], 1000, crew));
            assert!(parts.is_none());
            let mut want = keys.clone();
            got.sort_unstable();
            want.sort_unstable();
            assert!(got == want, "rough {:?}, {} threads", rough, t);
        }
    }
}

/// `write_places`: keys set aside that go before every kept key, between two parts, inside
/// one, after all; places that move by more than a part, either way; a part that kept nothing;
/// nothing aside.
#[test]
fn gargantua_write_places() {
    let kept: Vec<u32> = (0..30).map(|i| 100 + 10 * i).collect();
    // Three parts of 10 kept keys each, the keys of `aside` in the places of `holes` more.
    let check = |holes: [usize; 3], aside: &[u32]| {
        let (mut keys, mut parts, mut left) = (Vec::new(), Vec::new(), aside);
        for (kept, hole) in kept.chunks(10).zip(holes) {
            let (mine, others) = left.split_at(hole);
            let start = keys.len();
            keys.extend_from_slice(kept);
            keys.extend(vec![u32::MAX; hole]);
            parts.push((start..keys.len(), start..start + 10, mine));
            left = others;
        }
        assert!(left.is_empty());
        let mut want: Vec<u32> = kept.iter().chain(aside).copied().collect();
        want.sort_unstable();
        for t in [1, 3] {
            let parts = parts.iter().map(|(at, kept, a)| part(at.clone(), kept.clone(), a));
            let mut got = keys.clone();
            with(t, |crew| write_places(&mut got, parts.collect(), crew));
            assert_eq!(got, want, "holes {:?}, {} threads", holes, t);
        }
    };
    check([0, 0, 0], &[]);
    check([0, 0, 25], &(0..25).collect::<Vec<_>>());
    check([25, 0, 0], &(1000..1025).collect::<Vec<_>>());
    check([3, 0, 4], &[1000, 5, 195, 200, 299, 301, 95]);
    check([1, 1, 1], &[250, 150, 350]);
    check([0, 12, 0], &[205; 12]);
    // A part whose keys are all set aside.
    let mut keys = vec![1, 3, 5, u32::MAX, u32::MAX, 7, 9];
    let parts = vec![part(0..3, 0..3, &[]), part(3..5, 4..4, &[8, 2]), part(5..7, 5..7, &[])];
    with(2, |crew| write_places(&mut keys, parts, crew));
    assert_eq!(keys, [1, 2, 3, 5, 7, 8, 9]);
}

/// The places of a sorted array of `n` keys whose `kept` parts follow each other, `aside` the
/// keys to put between them, written with `most` keys saved at once: right, and never more
/// saved than that (one place alone apart).
fn check_waves(n: usize, size: usize, out: impl Fn(usize) -> Option<u32>, most: usize, what: &str) {
    // Sorted but for the keys `out` gives.
    let keys: Vec<u32> = (0..n).map(|i| out(i).unwrap_or(10 * i as u32 + 5)).collect();
    let mut want = keys.clone();
    want.sort_unstable();
    for t in [1, 4] {
        let mut got = keys.clone();
        let repaired = with(t, |crew| {
            let parts = set_all_aside(&mut got, &[(0..n, false)], size, crew);
            let Some(mut parts) = parts else { return false };
            assert!(in_line(&got, &mut parts, n), "{}", what);
            write_places_by(&mut got, parts, most, crew);
            true
        });
        assert!(repaired, "{}: too many keys out of place", what);
        assert!(got == want, "{} by {}, {} saved at most, {} threads", what, size, most, t);
    }
}

/// `write_places_by`: one key in 40 that belongs at the start, at the end, at both, in the
/// middle, far on each side by turns: every order of the places, few or many keys saved.
#[test]
fn gargantua_write_places_in_waves() {
    let n = 20_000usize;
    let end = 10 * n as u32 + 100;
    let middle = 5 * n as u32;
    let every = |i: usize| i % 40 == 7;
    for size in [90, 500, 3000] {
        for most in [0, 1, 200, 5000, n] {
            let check = |out: &dyn Fn(usize) -> u32, what: &str| {
                check_waves(n, size, |i| every(i).then(|| out(i)), most, what)
            };
            check(&|_| 0, "at the start");
            check(&|_| end, "at the end");
            check(&|i| if i % 80 == 7 { 0 } else { end }, "at both");
            check(&|_| middle, "in the middle");
            check(&|i| if i < n / 2 { end } else { 0 }, "across");
            check(&|i| if i < n / 2 { 0 } else { end }, "apart");
            check(&|i| (i as u32).wrapping_mul(0x9E37_79B9) % end, "anywhere");
        }
    }
}

/// `waves`: every place once, `most` keys saved at once at most but for a place alone, and in
/// an order where none covers what a later one keeps.
#[test]
fn gargantua_waves() {
    let place = |kept: Range<usize>, at: Range<usize>| Place {
        kept,
        at,
        comes: &[] as &[u32],
        before: Vec::new(),
        after: Vec::new(),
    };
    // Kept parts of 100 keys, moved to the right, then to the left, then grown on the spot.
    let right = (0..6).map(|i| place(100 * i..100 * i + 100, 130 * i + 250..130 * i + 380));
    let mut places: Vec<_> = right.collect();
    let far = 2000;
    places.extend((0..6).map(|i| {
        let (from, to) = (far + 300 + 110 * i, 1030 + 160 * i);
        place(from..from + 100, to..to + 160)
    }));
    places.extend((0..3).map(|i| {
        let from = 4000 + 200 * i;
        place(from + 50..from + 150, from..from + 200)
    }));
    for most in [0, 100, 250, 1000, 10_000] {
        let waves = waves(&places, most);
        let mut seen: Vec<usize> = waves.iter().cloned().flatten().collect();
        for (w, wave) in waves.iter().enumerate() {
            let saved: usize = places[wave.clone()].iter().map(Place::outside).sum();
            assert!(saved <= most || wave.len() == 1, "{:?} saves {}", wave, saved);
            let (start, end) = (places[wave.start].at.start, places[wave.end - 1].at.end);
            for later in waves[w + 1..].iter().cloned().flatten() {
                let kept = &places[later].kept;
                assert!(kept.end <= start || kept.start >= end, "{:?} covers {}", wave, later);
            }
        }
        seen.sort_unstable();
        assert!(seen.into_iter().eq(0..places.len()), "{} saved at most", most);
    }
}
