# Multithread

`voracious_mt()` trie sur plusieurs threads. Activez d'abord la feature
[`multithread`](05-features.md#laquelle-choisir). Ses options (`threads`,
`with_pool`, `low_memory`, `stable`) vont ensemble, dans n'importe quel ordre.

**Optimisé** dit à quel point un tri a été travaillé : **oui**, mesuré face aux meilleurs
autres tris ; **en partie**, un tri radix à nous, pas encore autant travaillé ; **pas encore**,
le résultat est juste, la vitesse reste à faire.

## Nombres

```rust
use voracious_radix_sort::Voracious;

let mut v: Vec<u64> = (0..3_000_000).rev().collect();
v.voracious_mt().sort();
assert!(v.is_sorted());
```

**Ce que ça fait.** Le même résultat que `voracious().sort()`, sur un thread
par cœur physique. Appelez-le à toutes les tailles : les slices courtes (moins
de 65 536 clés de 32 ou 64 bits) sont d'elles-mêmes triées sur le thread
appelant.

**Optimisé : oui** pour les clés de 32 et 64 bits ; en partie pour celles de 8, 16 et 128 bits, qui
demandent [leur propre feature](05-features.md#laquelle-choisir).
*En développement* : la vitesse et les réglages par défaut peuvent changer
d'une version à l'autre, pas les résultats.

## Structures

```rust
use voracious_radix_sort::Voracious;

let mut lignes: Vec<(u32, u64)> = (0..300_000u64).map(|i| ((i % 100) as u32, i)).collect();
lignes.voracious_mt().sort_by_key(|ligne| ligne.0);
assert!(lignes.is_sorted_by_key(|ligne| ligne.0));
```

**Ce que ça fait.** Trie par une clé sur plusieurs threads.

**Stable : seulement avec `stable()`.** Sans lui, les clés égales peuvent sortir dans n'importe
quel ordre. Pour garder le leur : `lignes.voracious_mt().stable().sort_by_key(|ligne| ligne.0)`.

`threads`, `with_pool` et `low_memory` marchent ici aussi.
À côté de la slice : 8 ou 16 octets par élément et la place d'une copie de la
slice ; avec `low_memory(true)`, 8 octets de plus par élément à la place de
cette copie.

**Optimisé : pas encore.** Le résultat est juste, la vitesse reste à faire.

## Tableaux

```rust
use voracious_radix_sort::Voracious;

let mut paires = vec![[2u64, 1], [1, 9], [1, 3]];
paires.voracious_mt().sort();
assert_eq!(paires, [[1, 3], [1, 9], [2, 1]]);
```

**Ce que ça fait.** Trie des tableaux de longueur fixe de `u8`, `u16`, `u32`,
`u64`, `usize`, `i32`, `i64`, `isize`, `f32` ou `f64` : par le premier élément, puis par le deuxième quand les
premiers sont égaux, et ainsi de suite. Les tableaux de plus de 64 octets sont
triés sur le thread appelant.

**Optimisé : en partie.** Jusqu'à un million de tableaux de plus de 8 ou 16
octets (cela dépend du processeur), et ceux qui commencent presque tous pareil,
sont triés en les comparant, sur tous les threads du pool, sauf si `threads(n)`
en demande moins ; les autres par leurs chiffres, comme les nombres.

## Nombre de threads

```rust
use voracious_radix_sort::Voracious;

let mut v: Vec<u64> = (0..3_000_000).rev().collect();
v.voracious_mt().threads(4).sort();
assert!(v.is_sorted());
```

**Ce que ça fait.** Utilise au plus 4 threads, et au plus ceux du pool rayon où
il est appelé. Sans `threads`, ou avec
`threads(0)` : un par cœur physique, ou tout le pool pour les
[tableaux](#tableaux) triés en les comparant. Plus de threads que de cœurs va
rarement plus vite.

**Optimisé : oui**, comme sans.

## Dans mon pool rayon

```rust
use voracious_radix_sort::Voracious;

let pool = rayon::ThreadPoolBuilder::new().num_threads(4).build().unwrap();
let mut v: Vec<u64> = (0..3_000_000).rev().collect();
v.voracious_mt().with_pool(&pool).sort();
assert!(v.is_sorted());
```

**Ce que ça fait.** Tourne sur les threads de votre pool. Sans `with_pool` :
sur ceux du pool où il est appelé, ou du pool global de rayon. Le tri ne crée
jamais de thread.

Si les threads du pool sont occupés, le thread appelant trie seul ; avant de
rendre la main, il attend que l'un d'eux se libère. N'appelez donc pas le tri
en tenant un verrou que tous les threads du pool attendent : il ne rendrait
jamais la main.

**Optimisé : oui**, comme sans.

## Moins de mémoire

```rust
use voracious_radix_sort::Voracious;

let mut v: Vec<u64> = (0..3_000_000).rev().collect();
v.voracious_mt().low_memory(true).sort();
assert!(v.is_sorted());
```

**Ce que ça fait.** Prend 8 à 20 Mio par thread à côté de la slice, et 0,6 % de
la slice, même avec un seul thread. Sans cette option, le tri prend davantage
(2 à 10 % d'une grande slice ; avec un seul thread, jusqu'à un tampon aussi grand que la
slice), et il est plus rapide sur les très grandes slices de
clés aléatoires. Les chiffres : [Mémoire du tri
multithread](06-guarantees.md#mémoire-du-tri-multithread).

**Optimisé : oui**, pour la mémoire d'abord.
