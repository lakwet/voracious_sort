# Moving to version 2

*From 1.2.2 to 2.x.* The single-thread sort was written again and the interface is smaller. Sorting numbers
does not change; sorting structs no longer needs a trait.

## Numbers

Nothing to change: `voracious_sort()`, `voracious_stable_sort()` and
`voracious_mt_sort(threads)` are still there.

## Structs

`Radixable` and `RadixKey` are gone, and so are the `PartialOrd` and `PartialEq` that only
served the sort. The key is given where the sort is called:

```rust
// 1.x
impl Radixable<u64> for Event { type Key = u64; fn key(&self) -> u64 { self.time } }
events.voracious_sort();

// 2.x
events.voracious_sort_by_key(|e| e.time);
```

`voracious_sort_by_key` is stable.

## Single sorts

The sorts that could be called one by one (`american_flag_sort`, `lsd_radixsort`,
`dlsd_radixsort`, `ska_sort`, `rollercoaster_sort`, `peeka_sort` and the others) are no longer
public. `voracious_sort` chooses among its own.

## Floats

The order is the one of `f64::total_cmp`, down to the bits: `-0.0` comes before `0.0`, and NaN
are at both ends by their sign.

## Minimum Rust version

1.88 for version 2.
