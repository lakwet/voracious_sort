//! Few distinct integer values, counted in a hash table.

macro_rules! int_few {
    ($t:ty, $uint:ty, $encode:expr, $decode:expr) => {
        /// Few distinct values (at most `FEW_MAX`): the sample rule of the
        /// family first (`few_sample`); else one pass counts every
        /// value in an open-addressing hash table (4 lanes of counters),
        /// giving up beyond `FEW_MAX` values with nothing written; the
        /// distinct values are sorted and the array rewritten (same scheme
        /// as the float `few`).
        pub(crate) fn few(values: &mut [$t], sample: &[$t; SAMPLE]) -> bool {
            let n = values.len();
            if n < FEW_MIN || n > u32::MAX as usize {
                return false;
            }
            let hash = |v: $t| {
                ((v as $uint as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15) >> (64 - FEW_TABLE_BITS))
                    as usize
            };
            // Its first keys are the shared spread sample (same positions).
            let key = |i: usize| if i < SAMPLE { sample[i] } else { values[spread_at(i, n)] };
            let Some((distinct, _)) = few_sample(n, key, hash) else {
                return false;
            };
            // Many values in the sample: a table 4 times larger, so that
            // the probe chains stay short (the time follows the
            // collisions). Below `FEW_BIG_MIN` keys, zeroing it costs more
            // than it saves.
            if distinct > FEW_TABLE / 8 && n >= FEW_BIG_MIN {
                few_count::<{ crate::v2::detectors::special::FEW_TABLE_BIG }>(values)
            } else {
                few_count::<FEW_TABLE>(values)
            }
        }

        /// The counting pass of `few` in a table of `TABLE` slots.
        // Its own function, never inlined: the hot loop of the count keeps
        // its code whoever calls it.
        #[inline(never)]
        pub(crate) fn few_count<const TABLE: usize>(values: &mut [$t]) -> bool {
            let n = values.len();
            let bits = TABLE.trailing_zeros();
            let mask = TABLE - 1;
            let hash = |v: $t| {
                ((v as $uint as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15) >> (64 - bits)) as usize
            };
            let mut keys = [0 as $t; TABLE];
            let mut used = [false; TABLE];
            let mut counts = [[0u32; TABLE]; 4];
            let mut distinct = 0;
            let mut probes = crate::v2::detectors::special::few_probe_budget(n, TABLE);
            let mut find = |v: $t, distinct: &mut usize| -> Option<usize> {
                let mut h = hash(v);
                while used[h] && keys[h] != v {
                    // Colliding hashes: give up past the budget.
                    if probes == 0 {
                        return None;
                    }
                    probes -= 1;
                    h = (h + 1) & mask;
                }
                if !used[h] {
                    if *distinct == FEW_MAX {
                        return None;
                    }
                    used[h] = true;
                    keys[h] = v;
                    *distinct += 1;
                }
                Some(h)
            };
            let mut quads = values.chunks_exact(4);
            for q in &mut quads {
                for lane in 0..4 {
                    match find(q[lane], &mut distinct) {
                        Some(h) => counts[lane][h] += 1,
                        None => return false,
                    }
                }
            }
            for &v in quads.remainder() {
                match find(v, &mut distinct) {
                    Some(h) => counts[0][h] += 1,
                    None => return false,
                }
            }
            let mut found: Vec<($t, usize)> = (0..=mask)
                .filter(|&h| used[h])
                .map(|h| {
                    (
                        keys[h],
                        counts[0][h] as usize
                            + counts[1][h] as usize
                            + counts[2][h] as usize
                            + counts[3][h] as usize,
                    )
                })
                .collect();
            found.sort_unstable_by_key(|&(v, _)| v);
            let mut start = 0;
            for (v, c) in found {
                values[start..start + c].fill(v);
                start += c;
            }
            debug_assert_eq!(start, n);
            true
        }
    };
}
