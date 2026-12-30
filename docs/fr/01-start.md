# Démarrer

*voracious_radix_sort 3.0, en développement.* Un tri à la pointe de l'état de l'art pour Rust : entiers, flottants,
`char`, `bool`, et structures par clé. La référence de chaque élément est
aussi sur [docs.rs](https://docs.rs/voracious_radix_sort/). Sa vitesse, case
par case face aux autres tris : le [bench viewer](https://voracioussort.fr/viewer.html) ; comment il
est construit, mesuré et testé : les [publications](https://voracioussort.fr/publications.html).

## Installation

```toml
[dependencies]
voracious_radix_sort = "3.0"
```

Aucune dépendance par défaut. Les features `multithread` et
`argsort` sont décrites dans [Features Cargo](05-features.md).

## Premier tri

```rust
use voracious_radix_sort::Voracious;

// Des nombres : entiers, flottants, char, bool.
let mut v = vec![5u32, 3, 12, 0, 40];
v.voracious().sort();
assert_eq!(v, vec![0, 3, 5, 12, 40]);

// Des structures : triées par une clé, de façon stable (les clés égales
// gardent leur ordre).
#[derive(Clone, Copy)]
struct Event { time: i64, id: u32 }
let mut events = vec![Event { time: 7, id: 1 }, Event { time: -2, id: 2 }];
events.voracious().stable().sort_by_key(|e| e.time);
assert_eq!(events[0].id, 2);
```

`Voracious` est implémenté pour les slices : il marche sur `&mut [T]`,
`Vec<T>` et les tableaux.

## Quel tri utiliser

| Je veux trier | Je copie | Optimisé ? |
|---|---|---|
| [des nombres](02-single-thread.md#nombres) | `v.voracious().sort()` | oui |
| [des tableaux, `[u64; 2]`...](02-single-thread.md#tableaux) | `v.voracious().sort()` | en partie |
| [des structures, par une clé](02-single-thread.md#structures) | `v.voracious().sort_by_key(cle)` | en partie |
| [des structures, clés égales dans leur ordre](02-single-thread.md#stable) | `v.voracious().stable().sort_by_key(cle)` | en partie |
| [sans mémoire en plus](02-single-thread.md#in-place) | `v.voracious().in_place().sort()` | pas encore |
| [des nombres, sur plusieurs threads](03-multithread.md#nombres) | `v.voracious_mt().sort()` | oui (32 et 64 bits) |
| [des tableaux, sur plusieurs threads](03-multithread.md#tableaux) | `v.voracious_mt().sort()` | en partie |
| [des structures, sur plusieurs threads](03-multithread.md#structures) | `v.voracious_mt().sort_by_key(cle)` | pas encore |
| [l'ordre seulement (les indices)](04-argsort.md) | `v.voracious_arg().sort()` | expérimental |

**Optimisé** dit à quel point un tri a été travaillé : **oui**, mesuré face aux meilleurs
autres tris ; **en partie**, un tri radix à nous, pas encore autant travaillé ; **pas encore**,
le résultat est juste, la vitesse reste à faire.

## Venir de la version 1

Il faut Rust 1.89 au moins.

**Nombres.** Changez l'import et les appels :

| Avant | Maintenant |
|---|---|
| `use voracious_radix_sort::RadixSort;` | `use voracious_radix_sort::Voracious;` |
| `v.voracious_sort()` | `v.voracious().sort()` |
| `v.voracious_stable_sort()` | `v.voracious().sort()` |
| `v.voracious_mt_sort(threads)` | `v.voracious_mt().threads(threads).low_memory(true).sort()` |

`low_memory(true)` est le plus proche de l'ancien tri multithread, qui ne prenait presque pas de
mémoire à côté de la slice (moins de 1 % d'une grande ici) ; sans lui, le nouveau est souvent plus
rapide.
`threads(n)` prend au plus les threads du [pool rayon](03-multithread.md#dans-mon-pool-rayon)
où il est appelé.

**Structures.** Enlevez `Radixable`, et `PartialOrd` / `PartialEq` si seul le tri s'en servait.
Donnez la clé là où vous triez :

```rust,ignore
// Version 1
impl Radixable<f32> for Item {
    type Key = f32;
    fn key(&self) -> f32 { self.value }
}
items.voracious_sort();
```

```rust
// Version 3
use voracious_radix_sort::Voracious;

#[derive(Clone, Copy)]
struct Item { value: f32, id: usize }

let mut items = vec![Item { value: 5.7, id: 29 }, Item { value: 2.7, id: 23 }];
items.voracious().sort_by_key(|item| item.value);
assert_eq!(items[0].id, 23);
```

Si vous appeliez `voracious_stable_sort()` sur des structures, ajoutez `stable()` :
`items.voracious().stable().sort_by_key(|item| item.value)`.

**Flottants.** `-0.0` vient maintenant toujours avant `0.0`.

**Retirés.** Les tris appelés un par un (`american_flag_sort`, `lsd_radixsort`, `ska_sort`,
`peeka_sort`...) : `voracious()` choisit pour vous.

## Venir de la version 2

Il faut Rust 1.89 au moins. Changez l'import et les appels ; les résultats sont les mêmes :

| Avant | Maintenant |
|---|---|
| `use voracious_radix_sort::RadixSort;` | `use voracious_radix_sort::Voracious;` |
| `v.voracious_sort()` | `v.voracious().sort()` |
| `v.voracious_stable_sort()` | `v.voracious().sort()` |
| `v.voracious_mt_sort(threads)` | `v.voracious_mt().threads(threads).low_memory(true).sort()` |
| `v.voracious_sort_by_key(cle)` | `v.voracious().stable().sort_by_key(cle)` |
| `v.voracious_sort_unstable_by_key(cle)` | `v.voracious().sort_by_key(cle)` |
| `devour_sort(&mut v)`, `ravenous_sort(&mut v)` | `v.voracious().sort()` |
| `famished_sort_by_key(&mut v, cle)` | `v.voracious().stable().sort_by_key(cle)` |
| `famished_sort_unstable_by_key(&mut v, cle)` | `v.voracious().sort_by_key(cle)` |
| `voracious_argsort(octets)` | `v.voracious_arg().sort()`, sur une slice de `[u8; 16]` |

`low_memory(true)` est le plus proche de l'ancien tri multithread, qui ne prenait presque pas de
mémoire à côté de la slice (moins de 1 % d'une grande ici) ; sans lui, le nouveau est souvent plus
rapide.
`threads(n)` prend au plus les threads du [pool rayon](03-multithread.md#dans-mon-pool-rayon)
où il est appelé.

`SortKey` ne change pas.
