# Démarrer

*voracious_radix_sort 2.1.9.* Un tri rapide pour Rust : entiers, flottants,
`char`, `bool`, et structures par clé. La référence de chaque élément est
aussi sur [docs.rs](https://docs.rs/voracious_radix_sort/).

## Installation

```toml
[dependencies]
voracious_radix_sort = "2.1"
```

Aucune dépendance par défaut. Les features `voracious_multithread` et
`argsort` sont décrites dans [Features Cargo](06-features.md).

## Premier tri

```rust
use voracious_radix_sort::RadixSort;

// Des nombres : entiers, flottants, char, bool.
let mut v = vec![5u32, 3, 12, 0, 40];
v.voracious_sort();
assert_eq!(v, vec![0, 3, 5, 12, 40]);

// Des structures : triées par une clé, de façon stable (les clés égales
// gardent leur ordre).
#[derive(Clone, Copy)]
struct Event { time: i64, id: u32 }
let mut events = vec![Event { time: 7, id: 1 }, Event { time: -2, id: 2 }];
events.voracious_sort_by_key(|e| e.time);
assert_eq!(events[0].id, 2);
```

`RadixSort` est implémenté pour les slices : il marche sur `&mut [T]`,
`Vec<T>` et les tableaux.

## Quelle fonction pour quoi

| Je veux trier | J'appelle |
|---|---|
| des nombres, des `char` ou des `bool` | [`voracious_sort`](02-sorts.md#voracious_sort) |
| la même chose, dans une fonction générique sur les entiers | [`devour_sort`](02-sorts.md#devour_sort) |
| la même chose, flottants seulement | [`ravenous_sort`](02-sorts.md#ravenous_sort) |
| des structures par une clé, clés égales dans leur ordre | [`voracious_sort_by_key`](02-sorts.md#voracious_sort_by_key) |
| des structures par une clé, clés égales dans n'importe quel ordre | [`voracious_sort_unstable_by_key`](02-sorts.md#voracious_sort_unstable_by_key) |
| sur plusieurs threads | [`voracious_mt_sort`](02-sorts.md#voracious_mt_sort) |
| l'ordre des clés (les indices), sans toucher aux clés | [`voracious_argsort`](05-argsort.md#voracious_argsort) |
| par un type de clé à moi | [`SortKey`](03-keys.md#sortkey) |
