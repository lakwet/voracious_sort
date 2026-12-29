# Structs

*Version 1.2.2.* Une struct est triée par une clé, un nombre, un `char` ou un `bool`, qu'elle donne par le
trait `Radixable`.

## Ce qu'il faut à la struct

- `Copy` et `Clone` ;
- `PartialOrd` et `PartialEq`, sur le même champ que la clé : les petits tableaux sont triés par
  comparaison ;
- `Radixable`, qui donne la clé ;
- `Send` et `Sync` pour le tri sur plusieurs threads (automatiques pour des champs simples).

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

Les trois méthodes de [Premiers pas](01-start.md) marchent alors sur les tableaux de cette struct.
`voracious_stable_sort` garde l'ordre des éléments dont les clés sont égales.
