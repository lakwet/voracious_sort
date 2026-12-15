# Trier

Les tris sont des méthodes du trait `RadixSort`, implémenté pour les slices
(`use voracious_radix_sort::RadixSort;`). Chaque tri travaille sur place et
ne rend rien, sauf l'argsort, qui rend les indices des clés dans l'ordre.

## `voracious_sort`

```rust
fn voracious_sort(&mut self)   // RadixSort, sur [T] où T: Sortable
```

*Depuis la 1.0.* Trie la slice dans l'ordre croissant. `T` : `bool`, `char`,
`u8`, `u16`, `u32`, `u64`, `u128`, `usize`, `i8`, `i16`, `i32`, `i64`,
`i128`, `isize`, `f32`, `f64`. Les flottants sont rangés dans l'[ordre de
`total_cmp`](04-guarantees.md#ordre-des-flottants). Stable de fait : les
éléments égaux sont identiques.

```rust
use voracious_radix_sort::RadixSort;

let mut v = vec![3.5f64, -1.0, 2.0];
v.voracious_sort();
assert_eq!(v, vec![-1.0, 2.0, 3.5]);

// Flottants : NaN et signe de zéro dans l'ordre de total_cmp, bits gardés.
let mut w = vec![1.5f32, f32::NAN, -0.0, 0.0, -2.0];
w.voracious_sort();
// -2.0, -0.0, 0.0, 1.5, NaN
assert!(w[4].is_nan() && w[1].is_sign_negative());
```

## `voracious_stable_sort`

```rust
fn voracious_stable_sort(&mut self)   // RadixSort
```

*Depuis la 1.0.* Le même tri que `voracious_sort` (gardé de la 1.x) : pour
ces types, tout tri est stable.

## `voracious_sort_by_key`

```rust
fn voracious_sort_by_key<K: SortKey, F: Fn(&T) -> K>(&mut self, key: F)   // RadixSort
```

*Depuis la 2.0.* Trie n'importe quels éléments par une clé, **de façon
stable** : les éléments de même clé gardent leur ordre d'entrée. La clé :
l'un des types de `voracious_sort`, ou un type qui implémente
[`SortKey`](03-keys.md#sortkey).

**Arguments.** `key` : calcule la clé d'un élément (un champ, une
conversion, un calcul).

**La fonction de clé.** Elle est appelée plusieurs fois par élément : elle
doit rendre la même clé pour le même élément à chaque fois et ne pas
paniquer. *Depuis la 2.1.10*, quoi qu'elle fasse, le tri reste sûr : si
elle panique, la panique se propage et la slice contient toujours tous ses
éléments, dans un ordre quelconque, sauf si des éléments étaient en cours
de déplacement à ce moment-là, auquel cas le processus s'arrête (abort) ;
si elle rend des clés différentes pour le même élément, l'ordre n'est pas
défini, ou le tri panique (la slice contient toujours ses éléments), ou le
processus s'arrête avec un message. Jamais de comportement
indéfini.

```rust
use voracious_radix_sort::RadixSort;

#[derive(Clone, Copy, Debug, PartialEq)]
struct Order { customer: u32, amount: i64 }
let mut orders = vec![
    Order { customer: 2, amount: 30 },
    Order { customer: 1, amount: 30 },
    Order { customer: 3, amount: -5 },
];
orders.voracious_sort_by_key(|o| o.amount);
// le montant -5 d'abord ; les deux commandes de 30 dans leur ordre d'entrée.
assert_eq!(orders.iter().map(|o| o.customer).collect::<Vec<_>>(), vec![3, 2, 1]);
```

Voir [clés très larges](03-keys.md#clés-très-larges) pour le seul cas où il
passe la main au tri de la bibliothèque standard.

## `voracious_sort_unstable_by_key`

```rust
fn voracious_sort_unstable_by_key<K: SortKey, F: Fn(&T) -> K>(&mut self, key: F)   // RadixSort
```

*Depuis la 2.0.* Comme `voracious_sort_by_key`, mais les éléments de même
clé peuvent sortir dans n'importe quel ordre ; plus rapide sur certaines
entrées.

## `voracious_mt_sort`

```rust
fn voracious_mt_sort(&mut self, thread_n: usize)   // RadixSort, feature voracious_multithread
```

*Depuis la 1.0.* Trie la slice sur `thread_n` threads (`0` : le
défaut de rayon) ; les mêmes types que `voracious_sort`. Sous une taille qui
dépend du type, et pour `bool`, il trie sur un seul thread ; certaines étapes
tournent sur le pool global de rayon, quel que soit `thread_n`. Feature
[`voracious_multithread`](05-features.md#voracious_multithread). En 2.1.11,
c'est encore le tri multithread de la 1.x (peeka sort) : le travail de la
2.x n'y est pas encore, sa refonte est prévue.

```rust
use voracious_radix_sort::RadixSort;

let mut v: Vec<u64> = (0..1_000_000u64).rev().collect();
v.voracious_mt_sort(8);
assert!(v.windows(2).all(|w| w[0] <= w[1]));
```

## `voracious_argsort`

```rust
pub fn voracious_argsort(bytes: &[u8]) -> Vec<u32>   // feature argsort
```

*Depuis la 2.1.6, expérimental.* Les indices de clés de 16 octets (colonnes
GUID / UUID, le `FixedSizeBinary(16)` d'Arrow), les clés à la suite dans
`bytes`, comparées comme des octets (`memcmp`). Les clés égales peuvent
sortir dans n'importe quel ordre.

Les indices qui mettent les clés dans l'ordre, sans toucher aux clés : ce
dont un dataframe ou une base de données a besoin pour réordonner d'autres
colonnes de la même façon. Feature [`argsort`](05-features.md#argsort) ; son
API va changer (voir plus bas).

**Arguments.** `bytes` : les clés, un multiple de 16 octets, au plus
`u32::MAX` clés.

**Résultat.** Les indices (`u32`) des clés dans l'ordre croissant.

```rust
use voracious_radix_sort::voracious_argsort;

let keys: [[u8; 16]; 3] = [[9; 16], [1; 16], [5; 16]];
assert_eq!(voracious_argsort(keys.as_flattened()), vec![1, 2, 0]);
```

**Ce qui arrive.** La prochaine version de l'argsort apporte tous les types de clés primitifs,
des clés d'octets de toute largeur (plusieurs colonnes d'un coup, encodées en
une clé par ligne), un second argument (les indices à trier), des options
(ordre décroissant, valeurs nulles, place des NaN, limite), des indices
`u32` ou `u64` selon la taille du tableau, et un ordre stable garanti.
