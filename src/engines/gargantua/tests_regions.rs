//! The regions graph (`regions`), on small histograms worked out by hand.

use super::regions::{swap_countries, RegionInfo, RegionsGraph, Swap};
use crate::testing::Rng;

#[test]
fn test_regions_graph() {
    let h1 = vec![3, 5, 4, 4];
    let h2 = vec![2, 1, 6, 8];
    let h3 = vec![2, 9, 0, 3];
    let histograms = vec![h1, h2, h3];

    //               11 1111 11 1 122 222 2222233 3 33 333334444 444
    //  012 3456 7 8901 2345 67 8 901 234 5678901 2 34 567890123 456
    // |                    |                      |                | blocks
    //  000 1111 1 2222 3333 00 1 222 222 3333333 3 00 111111111 333
    // |   |    | |    |    |  | |   |   |       | |  |         |   | regions
    // |        |                    |           |                  | countries

    let mut g = RegionsGraph::new(4);
    g.build(&histograms);

    let mut check = RegionsGraph::new(4);
    check.add(0, 1, (4, 3));
    check.add(1, 2, (4, 8));
    check.add(1, 3, (4, 12));
    check.add(1, 0, (2, 16));
    check.add(1, 2, (3, 19));
    check.add(2, 3, (7, 25));
    check.add(3, 0, (2, 33));
    check.add(3, 1, (9, 35));
    // RegionsGraph { countries: [
    //     ([(1, 16, 2), (3, 33, 2)], [(1, 3, 4)]),
    //     ([(0, 3, 4), (3, 35, 9)], [(2, 8, 4), (3, 12, 4), (0, 16, 2), (2, 19,
    // 3)]),     ([(1, 8, 4), (1, 19, 3)], [(3, 25, 7)]),
    //     ([(1, 12, 4), (2, 25, 7)], [(0, 33, 2), (1, 35, 9)])
    // ] }

    assert_eq!(g, check);
}

#[test]
fn test_regions_graph_bis() {
    let h1 = vec![0, 1, 0, 2];
    let h2 = vec![0, 2, 1, 0];
    let h3 = vec![0, 1, 0, 0];
    let histograms = vec![h1, h2, h3];

    let mut g = RegionsGraph::new(4);
    g.build(&histograms);

    let mut check = RegionsGraph::new(4);
    check.add(1, 3, (2, 1));
    check.add(2, 1, (1, 4));
    check.add(3, 2, (1, 5));
    check.add(3, 1, (1, 6));
    // RegionsGraph { countries: [
    //     ([], []),
    //     ([(2, 4, 1), (3, 6, 1)], [(3, 1, 2)]),
    //     ([(3, 5, 1)], [(1, 4, 1)]),
    //     ([(1, 1, 2)], [(2, 5, 1), (1, 6, 1)])
    // ] }

    assert_eq!(g, check);
}

#[test]
fn test_regions_graph_two_cycle_1() {
    // let arr = vec![1, 3, 3, 1, 1, 2, 1];
    let h1 = vec![0, 1, 0, 2];
    let h2 = vec![0, 2, 1, 0];
    let h3 = vec![0, 1, 0, 0];
    let histograms = vec![h1, h2, h3];

    let mut g = RegionsGraph::new(4);
    g.build(&histograms);
    // RegionsGraph { countries: [
    //     ([], []),
    //     ([(2, 4, 1), (3, 6, 1)], [(3, 1, 2)]),
    //     ([(3, 5, 1)], [(1, 4, 1)]),
    //     ([(1, 1, 2)], [(2, 5, 1), (1, 6, 1)])
    // ] }

    let swaps = g.two_cycle(1);
    assert_eq!(swaps, vec![(1, (3, 1), (3, 6))]);

    let mut check = RegionsGraph::new(4);
    check.add(1, 3, (1, 2));
    check.add(2, 1, (1, 4));
    check.add(3, 2, (1, 5));
    // RegionsGraph { countries: [
    //     [[], []],
    //     [[(2, 4, 1)], [(3, 2, 1)]],
    //     [[(3, 5, 1)], [(1, 4, 1)]],
    //     [[(1, 2, 1)], [(2, 5, 1)]],
    // ] }
    assert_eq!(g, check);
}

#[test]
fn test_regions_graph_two_cycle_2() {
    // let mut arr = vec![1, 3, 3, 1, 1, 2, 1];
    let h1 = vec![0, 1, 0, 2];
    let h2 = vec![0, 2, 1, 0];
    let h3 = vec![0, 1, 0, 0];
    let histograms = vec![h1, h2, h3];

    let mut g = RegionsGraph::new(4);
    g.build(&histograms);
    // RegionsGraph { countries: [
    //     ([], []),
    //     ([(2, 4, 1), (3, 6, 1)], [(3, 1, 2)]),
    //     ([(3, 5, 1)], [(1, 4, 1)]),
    //     ([(1, 1, 2)], [(2, 5, 1), (1, 6, 1)])
    // ] }

    let swaps = g.two_cycle(3);
    assert_eq!(swaps, vec![(1, (1, 6), (1, 1))]);

    let mut check = RegionsGraph::new(4);
    check.add(1, 3, (1, 2));
    check.add(2, 1, (1, 4));
    check.add(3, 2, (1, 5));
    // RegionsGraph { countries: [
    //     ([], []),
    //     ([(2, 4, 1)], [(3, 2, 1)]),
    //     ([(3, 5, 1)], [(1, 4, 1)]),
    //     ([(1, 2, 1)], [(2, 5, 1)])
    // ] }
    assert_eq!(g, check);
}

#[test]
fn test_regions_graph_two_cycle_3() {
    // let mut arr = vec![1, 1, 3, 1, 1, 2, 1];
    let h1 = vec![0, 2, 0, 1];
    let h2 = vec![0, 2, 1, 0];
    let h3 = vec![0, 1, 0, 0];
    let histograms = vec![h1, h2, h3];

    let mut g = RegionsGraph::new(4);
    g.build(&histograms);
    // RegionsGraph { countries: [
    //     ([], []),
    //     ([(3, 6, 1)], [(3, 2, 1)]),
    //     ([], []),
    //     ([(1, 2, 1)], [(1, 6, 1)])
    // ] }

    let swaps = g.two_cycle(1);
    assert_eq!(swaps, vec![(1, (3, 2), (3, 6))]);

    let check = RegionsGraph::new(4);
    // RegionsGraph { countries: [
    //     ([], []),
    //     ([], []),
    //     ([], []),
    //     ([], []),
    // ] }
    assert_eq!(g, check);
}

#[test]
fn test_regions_graph_two_path_1() {
    // let mut arr = vec![1, 3, 3, 1, 1, 2, 1];
    let h1 = vec![0, 1, 0, 2];
    let h2 = vec![0, 2, 1, 0];
    let h3 = vec![0, 1, 0, 0];
    let histograms = vec![h1, h2, h3];

    let mut g = RegionsGraph::new(4);
    g.build(&histograms);
    // RegionsGraph { countries: [
    //     ([], []),
    //     ([(2, 4, 1), (3, 6, 1)], [(3, 1, 2)]),
    //     ([(3, 5, 1)], [(1, 4, 1)]),
    //     ([(1, 1, 2)], [(2, 5, 1), (1, 6, 1)])
    // ] }

    let swaps = g.two_path(2);
    assert_eq!(swaps, vec![(1, (1, 4), (3, 5))]);

    let mut check = RegionsGraph::new(4);
    check.add(1, 3, (2, 1));
    check.add(3, 1, (1, 6));
    check.add(3, 1, (1, 5));
    // RegionsGraph { countries: [
    // [[], []],
    // [[(3, 6, 1), (3, 5, 1)], [(3, 1, 2)]],
    // [[], []],
    // [[(1, 1, 2)], [(1, 6, 1), (1, 5, 1)]]
    // ] }
    assert_eq!(g, check);
}

#[test]
fn test_regions_graph_two_path_2() {
    // let mut arr = vec![1, 3, 3, 1, 1, 2, 1];
    let h1 = vec![0, 1, 0, 2];
    let h2 = vec![0, 2, 1, 0];
    let h3 = vec![0, 1, 0, 0];
    let histograms = vec![h1, h2, h3];

    let mut g = RegionsGraph::new(4);
    g.build(&histograms);
    // RegionsGraph { countries: [
    //     ([], []),
    //     ([(2, 4, 1), (3, 6, 1)], [(3, 1, 2)]),
    //     ([(3, 5, 1)], [(1, 4, 1)]),
    //     ([(1, 1, 2)], [(2, 5, 1), (1, 6, 1)])
    // ] }

    let swaps = g.two_path(1);
    assert_eq!(swaps, vec![(1, (3, 1), (2, 4)), (1, (3, 2), (3, 6))]);

    let mut check = RegionsGraph::new(4);
    check.add(2, 3, (1, 4));
    check.add(3, 2, (1, 5));
    // RegionsGraph { countries: [
    //     ([], []),
    //     ([], []),
    //     ([(3, 5, 1)], [(3, 4, 1)]),
    //     ([(2, 4, 1)], [(2, 5, 1)])
    // ] }
    assert_eq!(g, check);
}

/// `swap_regions` on one region that comes in and one that goes out, of `country` 0: how long the
/// swap, what is left of each, and in the graph for the two other countries (or the only one).
fn swapped(to: usize, i_size: usize, o_size: usize) -> (Swap, [Vec<RegionInfo>; 2], RegionsGraph) {
    let mut graph = RegionsGraph::new(3);
    // From country 1 at 100, and to country `to` at 10.
    graph.add(1, 0, (i_size, 100));
    graph.add(0, to, (o_size, 10));
    let (mut incoming, mut outgoing) = (vec![(1, 100, i_size)], vec![(to, 10, o_size)]);
    let swap = graph.swap_regions(0, &mut incoming, &mut outgoing, 0, 0);
    (swap, [incoming, outgoing], graph)
}

/// `swap_regions`: as many keys as the shorter region; what is left of the longer one keeps its
/// end; with three countries, the keys sent to the other one's place have a new way to go.
#[test]
fn regions_swap_regions() {
    for (i_size, o_size) in [(5, 5), (8, 5), (5, 8), (1, 1), (9, 1), (1, 9)] {
        let len = i_size.min(o_size);
        let rest = |country: usize, start: usize, size: usize| match size - len {
            0 => vec![],
            left => vec![(country, start + len, left)],
        };
        for to in [1, 2] {
            let (swap, left, graph) = swapped(to, i_size, o_size);
            assert_eq!(swap, (len, (to, 10), (1, 100)));
            assert_eq!(left, [rest(1, 100, i_size), rest(to, 10, o_size)]);
            // The other countries' lists; those of country 0 are the caller's to write.
            let mut want = RegionsGraph::new(3);
            if i_size > len {
                want.add(1, 0, (i_size - len, 100 + len));
            }
            if o_size > len {
                want.add(0, to, (o_size - len, 10 + len));
            }
            if to == 2 {
                want.add(1, 2, (len, 100));
            }
            let mut got = graph;
            got.set_country(0, want.country(0));
            assert_eq!(got, want, "to {}, {} in, {} out", to, i_size, o_size);
        }
    }
}

/// `swap_countries`: each swap at its places, counted from the start of each slice; no swap, one
/// that takes a whole country.
#[test]
fn regions_swap_countries() {
    let keys: Vec<u32> = (0..30).collect();
    let swaps: Vec<Swap> = vec![(3, (1, 12), (1, 0)), (10, (2, 10), (2, 20)), (1, (1, 19), (1, 9))];
    let mut want = keys.clone();
    for &(len, (_, a), (_, b)) in &swaps {
        (0..len).for_each(|i| want.swap(a + i, b + i));
    }
    let mut got = keys.clone();
    let (first, rest) = got.split_at_mut(10);
    let (broker, last) = rest.split_at_mut(10);
    // Country 2 listed before country 1.
    let mut countries = [(2, last, 20), (1, first, 0)];
    swap_countries(Vec::new(), broker, &mut countries, &[9, 1, 0], 10);
    swap_countries(swaps, broker, &mut countries, &[9, 1, 0], 10);
    assert_eq!(got, want);
}

/// The graph's swaps on random blocks, sorted each: every key home, whatever the order of the
/// countries; few and many countries, empty ones, blocks of one country.
#[test]
fn regions_bring_keys_home() {
    let mut rng = Rng(53);
    for (countries, blocks, size) in [(2, 2, 10), (4, 3, 50), (16, 7, 300), (256, 12, 1000)] {
        for shape in 0..3 {
            let mut digit = |block: usize| match shape {
                0 => rng.next() as usize % countries,
                1 => (rng.next() as usize % countries).pow(2) / countries,
                _ => (block * 5 + rng.next() as usize % 2) % countries,
            };
            let mut keys: Vec<usize> = Vec::new();
            let mut histograms = Vec::new();
            for block in 0..blocks {
                let mut part: Vec<usize> = (0..size).map(|_| digit(block)).collect();
                part.sort_unstable();
                let count = |c| part.iter().filter(|&&k| k == c).count();
                histograms.push((0..countries).map(count).collect::<Vec<_>>());
                keys.extend(part);
            }
            let mut want = keys.clone();
            want.sort_unstable();
            let mut graph = RegionsGraph::new(countries);
            graph.build(&histograms);
            for country in 0..countries {
                let mut swaps = graph.two_cycle(country);
                swaps.extend(graph.two_path(country));
                for (len, (_, a), (_, b)) in swaps {
                    (0..len).for_each(|i| keys.swap(a + i, b + i));
                }
            }
            assert!(keys == want, "{} countries, {} blocks, shape {}", countries, blocks, shape);
        }
    }
}
