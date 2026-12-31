//! Tests of what a part's first runs say of it, and of the runs that go on from one part to the
//! next.

use super::*;

/// `count` runs over `keys` keys, those of the first `down` keys going down.
fn runs(count: usize, keys: usize, down: usize) -> Vec<Run> {
    let mut out: Vec<Run> = (0..count - 1).map(|i| (i..i + 1, Way::Up)).collect();
    out.push((count - 1..keys, Way::Up));
    if down > 0 {
        out = vec![(0..down, Way::Down), (down..keys, Way::Up)];
    }
    out
}

/// `way_of_many`: nearly in order up to the runs that `near::budget` allows, in disorder with
/// one more; down when more than half of the keys go down.
#[test]
fn gargantua_way_of_many() {
    for keys in [100usize, 3200, 100_000] {
        let most = near::budget(keys);
        assert_eq!(way_of_many(&runs(most, keys, 0)), Way::NearlyUp);
        assert_eq!(way_of_many(&runs(most + 1, keys, 0)), Way::Disorder);
        assert_eq!(way_of_many(&runs(2, keys, keys / 2)), Way::NearlyUp);
        assert_eq!(way_of_many(&runs(2, keys, keys / 2 + 1)), Way::NearlyDown);
    }
}

/// `across_parts`: the runs of successive parts joined when they go the same way and the keys
/// at the limit too, equal ones both ways; nothing is asked of keys in disorder or nearly in
/// order; the runs still cover the array.
#[test]
fn gargantua_across_parts() {
    use Way::*;
    let joined = |keys: &[u32], ways: [Way; 3]| {
        let parts = vec![0..4, 4..8, 8..12].into_iter().zip(ways).collect();
        across_parts(keys, parts)
    };
    let up: Vec<u32> = (0..12).collect();
    let down: Vec<u32> = (0..12).rev().collect();
    let saw: Vec<u32> = (0..12).map(|i| i % 4).collect();
    assert_eq!(joined(&up, [Up; 3]), [(0..12, Up)]);
    assert_eq!(joined(&down, [Down; 3]), [(0..12, Down)]);
    assert_eq!(joined(&saw, [Up; 3]), [(0..4, Up), (4..8, Up), (8..12, Up)]);
    assert_eq!([joined(&[7; 12], [Up; 3]), joined(&[7; 12], [Down; 3])].concat(), [
        (0..12, Up),
        (0..12, Down)
    ]);
    assert_eq!(joined(&up, [Up, Down, Down]), [(0..4, Up), (4..8, Down), (8..12, Down)]);
    for way in [NearlyUp, NearlyDown, Disorder] {
        assert_eq!(joined(&saw, [way; 3]), [(0..12, way)]);
        assert_eq!(joined(&up, [Up, way, way]), [(0..4, Up), (4..12, way)]);
    }
    assert!(across_parts::<u32>(&[], Vec::new()).is_empty());
}
