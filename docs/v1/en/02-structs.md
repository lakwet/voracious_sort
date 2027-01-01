# Structs

*Version 1.2.2.* A struct is sorted by one key, a number, a `char` or a `bool`, that it gives through
the trait `Radixable`.

## What a struct needs

- `Copy` and `Clone`;
- `PartialOrd` and `PartialEq`, on the same field as the key: small slices are sorted by
  comparing;
- `Radixable`, that gives the key;
- `Send` and `Sync` for the sort on several threads (automatic for plain fields).

## `Radixable`

```rust
use std::cmp::Ordering;
use voracious_radix_sort::{RadixSort, Radixable};

#[derive(Copy, Clone, Debug)]
struct Item { value: f32, id: usize }

impl PartialOrd for Item {
    fn partial_cmp(&self, other: &Item) -> Option<Ordering> {
        self.value.partial_cmp(&other.value)
    }
}
impl PartialEq for Item {
    fn eq(&self, other: &Self) -> bool { self.value == other.value }
}

impl Radixable<f32> for Item {
    type Key = f32;
    #[inline]
    fn key(&self) -> Self::Key { self.value }
}

let mut items = vec![Item { value: 5.7, id: 29 }, Item { value: 2.7, id: 23 }];
items.voracious_sort();
assert_eq!(items[0].id, 23);
```

The three methods of [Getting started](01-start.md) then work on slices of the struct.
`voracious_stable_sort` keeps the order of the elements whose keys are equal.
