# Premiers pas

*voracious_radix_sort 1.2.2, la dernière version 1.* Elle marche toujours, mais ne reçoit plus
de nouveauté : un nouveau projet devrait prendre la dernière version. Pour faire évoluer un
projet existant, voir [Venir de la version 1](https://voracioussort.fr/docs.html?lang=fr&page=01-start&version=dev#venir-de-la-version-1), qui passe directement à la version 3. La référence de chaque élément
est sur [docs.rs](https://docs.rs/voracious_radix_sort/1.2.2/).

## Installation

```toml
[dependencies]
voracious_radix_sort = "1.2.2"
```

Avec le tri sur plusieurs threads (il ajoute `rayon`) :

```toml
[dependencies]
voracious_radix_sort = { version = "1.2.2", features = ["voracious_multithread"] }
```

Prenez la 1.2.2, pas une 1.x plus ancienne : les 1.2.1 et 1.2.2 corrigent des plantages sur certains
tableaux de `f64` et sur les flottants qui contiennent des NaN.

## Exemple rapide

```rust
use voracious_radix_sort::RadixSort;

let mut v = vec![2, 45, 8, 7, 9, 65, 8, 74, 1];
v.voracious_sort();
assert_eq!(v, vec![1, 2, 7, 8, 8, 9, 45, 65, 74]);
```

`RadixSort` marche sur les slices et sur `Vec`, dans l'ordre croissant ; appelez `reverse()`
ensuite pour l'autre ordre.

## `voracious_sort`

```rust
fn voracious_sort(&mut self)
```

Trie sur un seul thread. Les éléments de clés égales peuvent changer de place entre eux. Peut utiliser
un tampon aussi grand que le tableau.

## `voracious_stable_sort`

```rust
fn voracious_stable_sort(&mut self)
```

Trie sur un seul thread ; les éléments de clés égales gardent leur ordre. Peut utiliser un tampon
aussi grand que le tableau.

## `voracious_mt_sort`

```rust
fn voracious_mt_sort(&mut self, thread_n: usize)
```

Trie sur `thread_n` threads (feature `voracious_multithread`). N'est pas stable. Fait pour les grands
tableaux : sous un million d'éléments environ, un seul thread fait souvent aussi bien.

```rust
let mut v: Vec<u64> = (0..10_000_000u64).rev().collect();
v.voracious_mt_sort(4);
```

## Types

`bool`, `char`, de `u8` à `u128`, `usize`, de `i8` à `i128`, `isize`, `f32`, `f64`, et les
[structs par une clé](02-structs.md). Pas les `String`, ni les tuples, ni les tableaux.

Flottants : les NaN sont mis de côté, les négatifs au début et les positifs à la fin ; les autres
valeurs sont triées entre eux.
