# Trier

Depuis la 2.2, un tri se règle par des options puis se lance : `voracious()`
sur le thread appelant, `voracious_mt()` sur plusieurs threads. Ce sont les
deux méthodes du trait `Voracious`, implémenté pour les slices
(`use voracious_radix_sort::Voracious;`). Un tri modifie la slice et ne rend
rien, sauf l'argsort, qui rend les indices des clés dans l'ordre.

Les méthodes de la 2.0 (`voracious_sort` et les suivantes, trait `RadixSort`)
marchent toujours et sont **dépréciées depuis la 2.2** : chacune indique plus
bas l'appel qui la remplace. Elles seront retirées à la prochaine version
majeure.

## `voracious`

```rust
fn voracious(&mut self) -> Sort<'_, T>   // Voracious

impl Sort<'_, T> {
    fn stable(self) -> Self                 // clés égales dans leur ordre
    fn in_place(self) -> InPlaceSort<'_, T> // sans tampon (en développement)
    fn sort(self)                           // T: Sortable
    fn sort_by_key<K: SortKey, F: Fn(&T) -> K>(self, key: F)
}

impl InPlaceSort<'_, T> {
    fn sort(self)                           // T: Sortable
    fn sort_by_key<K: SortKey, F: Fn(&T) -> K>(self, key: F)
}
```

*Depuis la 2.2.* Le tri sur le thread appelant, réglé par des options puis
lancé par `sort()` ou `sort_by_key(key)`.

- **`sort()`** trie la slice dans l'ordre croissant. `T` : `bool`, `char`,
  `u8`, `u16`, `u32`, `u64`, `u128`, `usize`, `i8`, `i16`, `i32`, `i64`,
  `i128`, `isize`, `f32`, `f64`. Les flottants sont rangés dans l'[ordre de
  `total_cmp`](04-guarantees.md#ordre-des-flottants). Stable de fait : les
  éléments égaux sont identiques.
- **`sort_by_key(key)`** trie n'importe quels éléments par une clé : l'un
  des types de `sort()`, ou un type qui implémente
  [`SortKey`](03-keys.md#sortkey). Avec **`stable()`**, les éléments de même
  clé gardent leur ordre d'entrée ; sans, ils peuvent sortir dans n'importe
  quel ordre (plus rapide sur certaines entrées). La fonction de clé suit
  les règles décrites à [`voracious_sort_by_key`](#voracious_sort_by_key).
- **`in_place()`** trie sans tampon, avec une mémoire constante à côté de la
  slice. *En développement* : c'est pour l'instant le tri instable de la
  bibliothèque standard, plus lent que le défaut sur la plupart des entrées.
  Il ne se combine pas avec `stable()` : un tri par clé sans tampon peut
  changer l'ordre des éléments de même clé.

```rust
use voracious_radix_sort::Voracious;

let mut v = vec![3.5f64, -1.0, 2.0];
v.voracious().sort();
assert_eq!(v, vec![-1.0, 2.0, 3.5]);

#[derive(Clone, Copy, Debug, PartialEq)]
struct Order { customer: u32, amount: i64 }
let mut orders = vec![
    Order { customer: 2, amount: 30 },
    Order { customer: 1, amount: 30 },
    Order { customer: 3, amount: -5 },
];
orders.voracious().stable().sort_by_key(|o| o.amount);
// le montant -5 d'abord ; les deux commandes de 30 dans leur ordre d'entrée.
assert_eq!(orders.iter().map(|o| o.customer).collect::<Vec<_>>(), vec![3, 2, 1]);

let mut w = vec![9u32, 4, 7];
w.voracious().in_place().sort();   // sans tampon
assert_eq!(w, vec![4, 7, 9]);
```

## `voracious_sort`

```rust
fn voracious_sort(&mut self)   // RadixSort, sur [T] où T: Sortable
```

*Depuis la 1.0, dépréciée depuis la 2.2 : appelez `voracious().sort()`.*
Trie la slice dans l'ordre croissant. `T` : `bool`, `char`,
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

*Depuis la 1.0, dépréciée depuis la 2.2 : appelez `voracious().sort()`.*
Le même tri que `voracious_sort` (gardé de la 1.x) : pour
ces types, tout tri est stable.

## `voracious_sort_by_key`

```rust
fn voracious_sort_by_key<K: SortKey, F: Fn(&T) -> K>(&mut self, key: F)   // RadixSort
```

*Depuis la 2.0, dépréciée depuis la 2.2 : appelez
`voracious().stable().sort_by_key(key)`.* Trie n'importe quels éléments par une clé, **de façon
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

*Depuis la 2.0, dépréciée depuis la 2.2 : appelez
`voracious().sort_by_key(key)`.* Comme `voracious_sort_by_key`, mais les éléments de même
clé peuvent sortir dans n'importe quel ordre ; plus rapide sur certaines
entrées.

## `voracious_mt_sort`

```rust
fn voracious_mt_sort(&mut self, thread_n: usize)   // RadixSort, feature voracious_multithread
```

*Depuis la 1.0, dépréciée depuis la 2.2 : appelez
`voracious_mt().threads(thread_n).low_memory(true).sort()` (le même tri) ; elle
reste jusqu'à la prochaine version majeure.* Trie la slice sur `thread_n` threads (`0` : un par cœur
physique) ; les mêmes types que `voracious_sort`. Depuis la 2.2, c'est
[`voracious_mt`](#voracious_mt) avec `threads(thread_n)` et
`low_memory(true)` : le tri multithread de la 1.x qu'il remplace
travaillait sur place, cette entrée garde donc une mémoire qui ne grandit
pas avec la slice. Pour le tri le plus rapide, les tableaux de mots ou
votre propre pool rayon, appelez `voracious_mt`. Feature
[`voracious_multithread`](05-features.md#voracious_multithread).

```rust
use voracious_radix_sort::RadixSort;

let mut v: Vec<u64> = (0..1_000_000u64).rev().collect();
#[allow(deprecated)]
v.voracious_mt_sort(8);
assert!(v.windows(2).all(|w| w[0] <= w[1]));
```

## `voracious_mt`

```rust
fn voracious_mt(&mut self) -> MtSort<'_, T>   // Voracious, feature voracious_multithread

impl MtSort<'_, T> {
    fn threads(self, threads: usize) -> Self      // 0 : un par cœur physique (défaut)
    fn with_pool(self, pool: &rayon::ThreadPool) -> Self
    fn low_memory(self, low_memory: bool) -> Self // false : le plus rapide (défaut)
    fn stable(self) -> Self                       // les deux tris le sont déjà
    fn sort(self)                                 // T: MtSortable
    fn sort_by_key<K: SortKey, F: Fn(&T) -> K + Sync>(self, key: F)   // T: Send + Sync
}
```

*Depuis la 2.2, en développement : sa vitesse et ses réglages par défaut
peuvent changer d'une version à l'autre, pas ses résultats.* Le tri radix
multithread, réglé par des options puis lancé par `sort()` ou
`sort_by_key(key)`. Types de `sort()` : `bool`,
`char`, tous les entiers, `f32` / `f64` (dans l'ordre de `total_cmp`), et
les tableaux de longueur fixe de mots `u8`, `u16`, `u32`, `u64` ou `usize`
(`[u64; 2]`, `[u8; 16]`...), dans l'ordre des tableaux : le premier mot
d'abord.

- **Threads.** Il tourne sur le thread appelant et sur des threads du pool
  rayon où il est appelé (le pool global hors de tout pool), un par cœur
  physique, moins pour les tableaux de quelques Mio ; il ne crée jamais de
  thread. `threads(n)` fixe leur nombre, `with_pool(&pool)` un autre pool,
  dont il prend alors les threads (au plus ceux qu'il a). Les éléments de
  plus de 64 octets sont triés sur le thread appelant (pour eux, triez par
  clé). Les
  tableaux de moins de 65 536 clés de 32 ou 64 bits (262 144 de 32 bits sur
  les processeurs Intel à deux sortes de cœurs) et ceux de moins de 1 Mio d'autres
  clés le sont aussi.
- **Mémoire.** `low_memory(false)`, le défaut, est le tri le plus rapide :
  ses tampons grandissent avec la slice. `low_memory(true)` les plafonne :
  la mémoire à côté de la slice ne dépend plus de sa longueur. Lequel
  choisir, avec le calcul et des exemples mesurés :
  [Mémoire du tri multithread](04-guarantees.md#mémoire-du-tri-multithread).
  Aucun des deux modes n'est un tri sur place : la mémoire grandit avec le
  nombre de threads.
- **Par clé.** `sort_by_key(key)` trie n'importe quels éléments par une clé,
  **de façon stable**. *En développement* : toujours juste, pas encore aussi
  rapide qu'il le sera. À côté de la slice : 8 ou 16 octets par élément, et
  par défaut une place aussi grande que la slice pour déplacer les éléments ;
  avec `low_memory(true)`, 8 octets de plus par élément à la place. Les
  slices de moins d'environ 1 Mio et les [clés très
  larges](03-keys.md#clés-très-larges) sont triées sur le thread appelant.
  La fonction de clé est appelée depuis plusieurs threads.

```rust
use voracious_radix_sort::Voracious;

let mix = |i: u64| i.wrapping_mul(0x9E37_79B9_7F4A_7C15);
let mut keys: Vec<u64> = (0..3_000_000).map(mix).collect();
keys.voracious_mt().sort();                              // le plus rapide, un thread par cœur
assert!(keys.is_sorted());

let mut pairs: Vec<[u64; 2]> = keys.iter().map(|&k| [k >> 60, mix(k)]).collect();
pairs.voracious_mt().threads(4).low_memory(true).sort(); // 4 threads, mémoire plafonnée
assert!(pairs.is_sorted());

let pool = rayon::ThreadPoolBuilder::new().num_threads(2).build().unwrap();
keys.reverse();
keys.voracious_mt().with_pool(&pool).sort();             // dans un pool à vous
assert!(keys.is_sorted());

let mut rows: Vec<(u32, u64)> = keys.iter().map(|&k| ((k % 100) as u32, k)).collect();
rows.voracious_mt().sort_by_key(|row| row.0);            // par clé, stable
assert!(rows.is_sorted_by_key(|row| row.0));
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
