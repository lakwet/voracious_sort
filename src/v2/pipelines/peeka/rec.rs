//! The recursion of the peeka sort, copied from the 1.x one (`peeka_sort_rec`, `local_sorting`):
//! blocks sorted locally by the top digit in parallel, the regions graph built from their
//! histograms, each country (largest first) swapped with the others, then each country of more
//! than `TASK_MIN` keys sorted by the next digit in a task of its own; the small ones and the
//! leaves (`FALLBACK` keys and fewer) by the v2 single-thread sort.

use super::local::{histogram, mask_shift, prefix_sums, ska_swap};
use super::regions::{swap_countries, RegionsGraph};
use super::{Key, Params, FALLBACK};
use crate::v2::pipelines::devour::devour_sort;
use std::sync::mpsc::channel;

/// Countries from this size recurse in a task of their own (1.x: 3000).
const TASK_MIN: usize = 3000;

/// The blocks of `block_size` keys of `arr` sorted locally by the digit of `p`, in parallel;
/// their histograms in block order.
fn local_sorting<U: Key>(arr: &mut [U], p: &Params, block_size: usize) -> Vec<Vec<usize>> {
    let (mask, shift) = mask_shift::<U>(p);
    let range = p.radix_range;
    let mut receivers = Vec::new();
    rayon::scope(|s| {
        for block in arr.chunks_mut(block_size) {
            let (sender, receiver) = channel();
            receivers.push(receiver);
            s.spawn(move |_| {
                let h = histogram(block, range, mask, shift);
                let (_, mut heads, tails) = prefix_sums(&h);
                ska_swap(block, &mut heads, &tails, mask, shift);
                sender.send(h).unwrap();
            });
        }
    });
    receivers.iter().map(|r| r.recv().unwrap()).collect()
}

/// `arr` sorted from the digit of `p` on (its keys share the digits above).
pub(super) fn peeka_rec<U: Key>(
    arr: &mut [U],
    p: Params,
    previous_block_count: usize,
    init_size: usize,
) {
    // 1.x's block count and size: below 5e9 keys the block size given by the type (in
    // `previous_block_count`), beyond the share of the parent's blocks.
    let share = (previous_block_count as u64 * arr.len() as u64 / init_size as u64) as usize;
    let mut block_count = share.max(1);
    let mut block_size =
        if arr.len() / block_count < FALLBACK { FALLBACK } else { arr.len() / block_count };
    if (init_size as u64) < 5_000_000_000 {
        block_size = previous_block_count;
        block_count = previous_block_count;
    }
    if arr.len() <= FALLBACK {
        devour_sort(arr);
        return;
    }
    let histograms = if arr.len() <= block_size {
        let (mask, shift) = mask_shift::<U>(&p);
        let h = histogram(arr, p.radix_range, mask, shift);
        let (_, mut heads, tails) = prefix_sums(&h);
        ska_swap(arr, &mut heads, &tails, mask, shift);
        vec![h]
    } else {
        local_sorting(arr, &p, block_size)
    };
    let mut graph = RegionsGraph::new(p.radix_range);
    let global = graph.build(&histograms);
    let (sums, _, _) = prefix_sums(&global);
    // The countries, smallest first (the largest one is the first broker).
    let mut countries = Vec::with_capacity(p.radix_range);
    let mut rest = arr;
    for id in 0..p.radix_range {
        let (country, tail) = rest.split_at_mut(sums[id + 1] - sums[id]);
        countries.push((id, country, sums[id]));
        rest = tail;
    }
    countries.sort_unstable_by_key(|(_, c, _)| c.len());
    let mut country_map = vec![0; p.radix_range];
    for (i, &(id, _, _)) in countries.iter().enumerate() {
        country_map[id] = i;
    }
    rayon::scope(|s| {
        let mut smalls = Vec::new();
        for _ in 0..p.radix_range {
            let (id, broker, offset) = countries.pop().expect("peeka: a country per digit");
            let swaps = graph.two_cycle(id);
            swap_countries(swaps, broker, &mut countries, &country_map, offset);
            let swaps = graph.two_path(id);
            swap_countries(swaps, broker, &mut countries, &country_map, offset);
            if p.level < p.max_level - 1 {
                if broker.len() > TASK_MIN {
                    s.spawn(move |_| {
                        peeka_rec(broker, p.new_level(p.level + 1), block_count, init_size);
                    });
                } else {
                    smalls.push(broker);
                }
            }
        }
        for small in smalls {
            devour_sort(small);
        }
    });
}
