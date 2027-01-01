//! The regions graph, for the arrays sorted in place by regions (`light`), kept from the 1.x
//! multithread sort. Idea: Regions sort (Obeya, Kahssay, Fan, Shun, SPAA, 2019).
//! After each block's local sort, the regions of the
//! keys that are not in their country (the digit's final range) are linked origin -> destination,
//! then each country (largest first) swaps its 2-cycles and 2-paths with the others.

pub(crate) type RegionInfo = (usize, usize, usize);
type Country = [Vec<RegionInfo>; 2];

/// One swap: its length, the broker's region (country, start) and the other one (country, start).
pub(crate) type Swap = (usize, (usize, usize), (usize, usize));

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct RegionsGraph {
    countries: Vec<Country>,
}

/// The sum of the blocks' histograms.
pub(crate) fn aggregate_histograms(histograms: &[Vec<usize>]) -> Vec<usize> {
    let mut global = vec![0; histograms[0].len()];
    for h in histograms {
        for (i, v) in h.iter().enumerate() {
            global[i] += v;
        }
    }
    global
}

impl RegionsGraph {
    pub(crate) fn new(size: usize) -> RegionsGraph {
        RegionsGraph { countries: (0..size).map(|_| [Vec::new(), Vec::new()]).collect() }
    }

    pub(super) fn add(
        &mut self,
        origin: usize,
        destination: usize,
        (weight, start): (usize, usize),
    ) {
        if weight > 0 {
            self.countries[origin][1].push((destination, start, weight));
            self.countries[destination][0].push((origin, start, weight));
        }
    }

    /// The regions that come in `country` and those that go out of it.
    #[cfg(test)]
    pub(super) fn country(&self, country: usize) -> Country { self.countries[country].clone() }

    /// Replaces them.
    #[cfg(test)]
    pub(super) fn set_country(&mut self, country: usize, regions: Country) {
        self.countries[country] = regions;
    }

    /// The graph of the blocks' histograms (blocks in order); the global histogram.
    pub(crate) fn build(&mut self, histograms: &[Vec<usize>]) -> Vec<usize> {
        let global = aggregate_histograms(histograms);
        let mut position = 0;
        let mut country = 0;
        let mut country_bound = global[country];
        for histo in histograms {
            for (radix, &region_size) in histo.iter().enumerate() {
                if radix != country {
                    if position + region_size >= country_bound {
                        self.add(country, radix, (country_bound - position, position));
                    } else {
                        self.add(country, radix, (region_size, position));
                    }
                }
                while position + region_size >= country_bound {
                    let start_bound = country_bound;
                    country += 1;
                    if country >= global.len() {
                        break;
                    }
                    country_bound += global[country];
                    if radix != country {
                        let weight = if position + region_size >= country_bound {
                            country_bound - start_bound
                        } else {
                            position + region_size - start_bound
                        };
                        self.add(country, radix, (weight, start_bound));
                    }
                }
                position += region_size;
            }
        }
        global
    }

    #[inline]
    fn push_link(&mut self, ori: usize, dest: usize, start: usize, l: usize) {
        self.countries[ori][1].push((dest, start, l));
        self.countries[dest][0].push((ori, start, l));
    }

    pub(super) fn swap_regions(
        &mut self,
        country: usize,
        incoming: &mut Vec<RegionInfo>,
        outgoing: &mut Vec<RegionInfo>,
        incoming_index: usize,
        outgoing_index: usize,
    ) -> Swap {
        let (origin, i_start, i_size) = incoming.remove(incoming_index);
        let (destination, o_start, o_size) = outgoing.remove(outgoing_index);
        let p1 = self.countries[origin][1]
            .iter()
            .position(|&elt| elt.1 == i_start)
            .expect("gargantua: regions graph, incoming region not found");
        let p2 = self.countries[destination][0]
            .iter()
            .position(|&elt| elt.1 == o_start)
            .expect("gargantua: regions graph, outgoing region not found");
        let len = if i_size == o_size {
            self.countries[origin][1].remove(p1);
            self.countries[destination][0].remove(p2);
            if origin != destination {
                self.push_link(origin, destination, i_start, o_size);
            }
            i_size
        } else if i_size > o_size {
            let (new_start, new_size) = (i_start + o_size, i_size - o_size);
            self.countries[destination][0].remove(p2);
            self.countries[origin][1][p1] = (country, new_start, new_size);
            if origin != destination {
                self.push_link(origin, destination, i_start, o_size);
            }
            incoming.insert(incoming_index, (origin, new_start, new_size));
            o_size
        } else {
            let (new_start, new_size) = (o_start + i_size, o_size - i_size);
            self.countries[origin][1].remove(p1);
            self.countries[destination][0][p2] = (country, new_start, new_size);
            if origin != destination {
                self.push_link(origin, destination, i_start, i_size);
            }
            outgoing.insert(outgoing_index, (destination, new_start, new_size));
            i_size
        };
        (len, (destination, o_start), (origin, i_start))
    }

    /// The swaps of `country` with the countries it both sends to and receives from.
    pub(crate) fn two_cycle(&mut self, country: usize) -> Vec<Swap> {
        if self.countries[country][0].is_empty() && self.countries[country][1].is_empty() {
            return Vec::new();
        }
        let (mut i, mut j) = (0, 0);
        let mut incoming = self.countries[country][0].clone();
        let mut outgoing = self.countries[country][1].clone();
        incoming.sort_by_key(|(c, _, _)| *c);
        outgoing.sort_by_key(|(c, _, _)| *c);
        let mut swaps = Vec::new();
        loop {
            if incoming[i].0 == outgoing[j].0 {
                swaps.push(self.swap_regions(country, &mut incoming, &mut outgoing, i, j));
            } else if incoming[i].0 < outgoing[j].0 {
                i += 1;
            } else {
                j += 1;
            }
            if i >= incoming.len() || j >= outgoing.len() {
                break;
            }
        }
        self.countries[country][0] = incoming;
        self.countries[country][1] = outgoing;
        swaps
    }

    /// The remaining swaps of `country`, along paths through the others.
    pub(crate) fn two_path(&mut self, country: usize) -> Vec<Swap> {
        if self.countries[country][0].is_empty() && self.countries[country][1].is_empty() {
            return Vec::new();
        }
        let mut incoming = self.countries[country][0].clone();
        let mut outgoing = self.countries[country][1].clone();
        let mut swaps = Vec::new();
        while !incoming.is_empty() || !outgoing.is_empty() {
            swaps.push(self.swap_regions(country, &mut incoming, &mut outgoing, 0, 0));
        }
        self.countries[country][0] = incoming;
        self.countries[country][1] = outgoing;
        swaps
    }
}

/// The broker's swaps applied: each region of the broker exchanged with one of another country
/// (`countries`: (id, slice, global offset), found by `country_map`).
pub(crate) fn swap_countries<T: Copy>(
    swaps: Vec<Swap>,
    broker: &mut [T],
    countries: &mut [(usize, &mut [T], usize)],
    country_map: &[usize],
    bro_offset: usize,
) {
    for (len, (_, swap_index_bro), (inc_id, swap_index_dest)) in swaps {
        let (_, dest, dest_offset) = &mut countries[country_map[inc_id]];
        let a = &mut broker[swap_index_bro - bro_offset..][..len];
        let b = &mut dest[swap_index_dest - *dest_offset..][..len];
        a.swap_with_slice(b);
    }
}
