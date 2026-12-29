# Trier

Copiez, collez, adaptez : chaque exemple est complet et compile tel quel.
Sous chacun : ce qu'il fait, et s'il est déjà optimisé.

| Je veux trier | Je copie | Optimisé ? |
|---|---|---|
| [des nombres](#des-nombres) | `v.voracious().sort()` | **oui** |
| [des nombres, sur plusieurs threads](#des-nombres-sur-plusieurs-threads) | `v.voracious_mt().sort()` | **oui** (32 et 64 bits) |
| [des structures, clés égales dans leur ordre](#des-structures-clés-égales-dans-leur-ordre) | `v.voracious().stable().sort_by_key(cle)` | en partie |
| [des structures, clés égales dans n'importe quel ordre](#des-structures-clés-égales-dans-nimporte-quel-ordre) | `v.voracious().sort_by_key(cle)` | en partie |
| [des structures, sur plusieurs threads](#des-structures-sur-plusieurs-threads) | `v.voracious_mt().sort_by_key(cle)` | pas encore |
| [des paires et des tableaux](#des-paires-et-des-tableaux) | `paires.voracious_mt().sort()` | en partie |
| [sans mémoire en plus](#sans-mémoire-en-plus) | `v.voracious().in_place().sort()` | pas encore |

- **oui** : travaillé et mesuré, c'est ce pour quoi la bibliothèque est faite ;
- **en partie** : un tri radix à nous, pas encore autant travaillé que les
  nombres ;
- **pas encore** : le résultat est juste, la vitesse reste à faire.

Les exemples avec `voracious_mt` demandent la feature
[`voracious_multithread`](05-features.md#voracious_multithread).

## Des nombres

```rust
use voracious_radix_sort::Voracious;

let mut v = vec![30u64, 10, 20];
v.voracious().sort();
assert_eq!(v, [10, 20, 30]);
```

**Ce que ça fait.** Trie du plus petit au plus grand, sur le thread appelant.
Tous les types d'entiers, `f32`, `f64`, `char` et `bool`. Marche sur un `Vec`,
une slice ou un tableau.

**Optimisé : oui**, pour les entiers de 8 à 64 bits, `f32`, `f64` et `char`.
`u128` et `i128` passent par un tri radix pas encore autant travaillé.

## Des flottants

```rust
use voracious_radix_sort::Voracious;

let mut v = vec![2.5f64, f64::NAN, -1.0, 0.0, -0.0];
v.voracious().sort();
// -1.0, -0.0, 0.0, 2.5, NaN
assert!(v[0] == -1.0 && v[4].is_nan());
```

**Ce que ça fait.** Rien à déballer, rien à filtrer : NaN est accepté et va à
la fin (au début si son signe est négatif), `-0.0` avant `0.0`. C'est l'ordre
de [`f64::total_cmp`](04-guarantees.md#ordre-des-flottants).

**Optimisé : oui.**

## Des nombres, sur plusieurs threads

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

**Optimisé : oui** pour les clés de 32 et 64 bits ; en partie pour les autres.
*En développement* : la vitesse et les réglages par défaut peuvent changer
d'une version à l'autre, pas les résultats.

## Choisir le nombre de threads

```rust
use voracious_radix_sort::Voracious;

let mut v: Vec<u64> = (0..3_000_000).rev().collect();
v.voracious_mt().threads(4).sort();
assert!(v.is_sorted());
```

**Ce que ça fait.** Utilise au plus 4 threads, et au plus ceux du pool rayon où
il est appelé. Sans `threads`, ou avec
`threads(0)` : un par cœur physique. Plus de threads que de cœurs va rarement
plus vite.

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

**Optimisé : oui**, comme sans.

## Plusieurs threads, moins de mémoire

```rust
use voracious_radix_sort::Voracious;

let mut v: Vec<u64> = (0..3_000_000).rev().collect();
v.voracious_mt().low_memory(true).sort();
assert!(v.is_sorted());
```

**Ce que ça fait.** Prend environ 8 Mio par thread à côté de la slice, quelle
que soit sa taille. Sans cette option, la mémoire grandit avec la slice (5 à
10 % d'une grande), et le tri est plus rapide sur les très grandes slices de
clés aléatoires. Les chiffres : [Mémoire du tri
multithread](04-guarantees.md#mémoire-du-tri-multithread).

**Optimisé : oui**, pour la mémoire d'abord.

## Des structures, clés égales dans leur ordre

```rust
use voracious_radix_sort::Voracious;

#[derive(Clone, Copy, Debug, PartialEq)]
struct Commande { client: u32, montant: i64 }

let mut commandes = vec![
    Commande { client: 2, montant: 30 },
    Commande { client: 1, montant: 30 },
    Commande { client: 3, montant: -5 },
];
commandes.voracious().stable().sort_by_key(|c| c.montant);
// Le client 2 était avant le client 1, et il le reste.
let clients: Vec<u32> = commandes.iter().map(|c| c.client).collect();
assert_eq!(clients, [3, 2, 1]);
```

**Ce que ça fait.** Trie par un champ, ou par tout ce qui se calcule à partir
de l'élément. Deux commandes du même montant restent dans leur ordre d'arrivée.
La clé : l'un des types [des nombres](#des-nombres), ou [un type à
vous](03-keys.md#sortkey).

**Optimisé : en partie.**

## Des structures, clés égales dans n'importe quel ordre

```rust
use voracious_radix_sort::Voracious;

#[derive(Clone, Copy)]
struct Commande { client: u32, montant: i64 }

let mut commandes = vec![Commande { client: 1, montant: 30 }, Commande { client: 2, montant: -5 }];
commandes.voracious().sort_by_key(|c| c.montant);
assert_eq!(commandes[0].client, 2);
```

**Ce que ça fait.** Comme au-dessus, sans `stable()` : deux commandes du même
montant peuvent sortir dans n'importe quel ordre. À prendre quand ça n'a pas
d'importance : c'est parfois plus rapide.

**Optimisé : en partie.**

## Des structures, sur plusieurs threads

```rust
use voracious_radix_sort::Voracious;

let mut lignes: Vec<(u32, u64)> = (0..300_000u64).map(|i| ((i % 100) as u32, i)).collect();
lignes.voracious_mt().sort_by_key(|ligne| ligne.0);
assert!(lignes.is_sorted_by_key(|ligne| ligne.0));
```

**Ce que ça fait.** Trie par une clé sur plusieurs threads ; les clés égales
gardent leur ordre. `threads`, `with_pool` et `low_memory` marchent ici aussi.
À côté de la slice : 8 ou 16 octets par élément et la place d'une copie de la
slice ; avec `low_memory(true)`, 8 octets de plus par élément à la place de
cette copie.

**Optimisé : pas encore.** Le résultat est juste, la vitesse reste à faire.

## Des paires et des tableaux

```rust
use voracious_radix_sort::Voracious;

let mut paires = vec![[2u64, 1], [1, 9], [1, 3]];
paires.voracious_mt().sort();
assert_eq!(paires, [[1, 3], [1, 9], [2, 1]]);
```

**Ce que ça fait.** Trie des tableaux de longueur fixe de `u8`, `u16`, `u32`,
`u64` ou `usize` : par le premier nombre, puis par le deuxième quand les
premiers sont égaux, et ainsi de suite. Les tableaux de plus de 64 octets sont
triés sur le thread appelant.

**Optimisé : en partie.**

## Sans mémoire en plus

```rust
use voracious_radix_sort::Voracious;

let mut v = vec![9u32, 4, 7];
v.voracious().in_place().sort();
assert_eq!(v, [4, 7, 9]);
```

**Ce que ça fait.** Trie là où sont les données, sans tampon ; les autres tris
peuvent en prendre un aussi grand que la slice. `in_place().sort_by_key(cle)`
marche aussi, clés égales dans n'importe quel ordre : `stable()` n'a pas
d'effet avec `in_place()`.

**Optimisé : pas encore.** C'est pour l'instant le tri instable de la
bibliothèque standard, plus lent que `voracious().sort()` sur la plupart des
données. À prendre seulement si vous manquez de mémoire.

## Du plus grand au plus petit

```rust
use voracious_radix_sort::Voracious;

// Des nombres : trier, puis retourner.
let mut v = vec![30u64, 10, 20];
v.voracious().sort();
v.reverse();
assert_eq!(v, [30, 20, 10]);

// Des structures : `!` retourne l'ordre d'une clé entière.
let mut scores = vec![("Ada", 12u32), ("Bob", 40), ("Cleo", 25)];
scores.voracious().stable().sort_by_key(|s| !s.1);
assert_eq!(scores[0].0, "Bob");
```

**Ce que ça fait.** Il n'y a pas d'option pour ça : `reverse()` ne coûte
presque rien à côté du tri, et `!cle` ne coûte rien.

**Optimisé : oui** pour les nombres, en partie pour les structures.

## Par deux champs

```rust
use voracious_radix_sort::Voracious;

#[derive(Clone, Copy)]
struct Commande { client: u32, id: u32 }

let mut commandes = vec![
    Commande { client: 2, id: 1 },
    Commande { client: 1, id: 8 },
    Commande { client: 1, id: 3 },
];
// Le premier champ dans les bits de poids fort, le deuxième en dessous.
commandes.voracious().sort_by_key(|c| (c.client as u64) << 32 | c.id as u64);
let ids: Vec<u32> = commandes.iter().map(|c| c.id).collect();
assert_eq!(ids, [3, 8, 1]);
```

**Ce que ça fait.** Trie par client, puis par id : un seul tri, sur une clé
faite des deux champs. Champs signés, flottants, plus de champs : [Clés et
types](03-keys.md#plusieurs-champs).

**Optimisé : en partie**, et bien plus rapide que deux tris.

## Quelles options vont ensemble

| | `sort()` | `sort_by_key(cle)` |
|---|---|---|
| `voracious()` | oui | oui |
| `voracious().stable()` | oui, sans effet : des nombres égaux sont identiques | oui, les clés égales gardent leur ordre |
| `voracious().in_place()` | oui | oui |
| `voracious().in_place()` et `stable()` | inutile | **non** : les clés égales ne gardent pas leur ordre |
| `voracious_mt()` avec `threads`, `with_pool`, `low_memory`, au choix | oui | oui, toujours stable |

L'ordre des options n'a pas d'importance. Rien n'est trié avant `sort()` ou
`sort_by_key(cle)` : le compilateur vous prévient si vous l'oubliez.

## Règles pour la clé

La fonction de clé (un champ, une conversion, un calcul) est appelée plusieurs
fois par élément : gardez-la légère, rendez toujours la même clé pour le même
élément, et ne paniquez pas. Si vous sortez de ces règles, l'ordre n'est plus
garanti, mais la sûreté de la mémoire l'est toujours : une panique laisse la
slice avec tous ses éléments, dans un ordre quelconque, ou arrête le processus
si elle tombe pendant un déplacement d'éléments ; des clés qui changent
donnent un ordre non défini, une panique, ou un processus qui s'arrête avec un
message. Jamais de comportement indéfini.

Les clés étalées sur plus de 100 bits environ (`u128` aléatoires : UUID,
empreintes) vont au tri par clé de la bibliothèque standard : [clés très
larges](03-keys.md#clés-très-larges).

## L'ordre, sans déplacer les clés

```rust
use voracious_radix_sort::voracious_argsort;

let cles: [[u8; 16]; 3] = [[9; 16], [1; 16], [5; 16]];
assert_eq!(voracious_argsort(cles.as_flattened()), [1, 2, 0]);
```

**Ce que ça fait.** Rend les indices (`u32`) qui mettent dans l'ordre des clés
de 16 octets (colonnes d'UUID), à la suite dans la slice d'octets, comparées
comme des octets ; les clés ne bougent pas. Au plus `u32::MAX` clés. Les clés
égales peuvent sortir dans n'importe quel ordre. Feature
[`argsort`](05-features.md#argsort).

**Expérimental** : cette fonction va changer (tous les types de clés, des
options, un ordre stable).

## Venir de la 1.x ou de la 2.x

Les méthodes du trait `RadixSort` sont retirées dans la 3.0. Importez
`Voracious` à la place, puis :

| Avant | Maintenant |
|---|---|
| `v.voracious_sort()` | `v.voracious().sort()` |
| `v.voracious_stable_sort()` | `v.voracious().sort()` |
| `v.voracious_sort_by_key(cle)` | `v.voracious().stable().sort_by_key(cle)` |
| `v.voracious_sort_unstable_by_key(cle)` | `v.voracious().sort_by_key(cle)` |
| `v.voracious_mt_sort(threads)` | `v.voracious_mt().threads(threads).low_memory(true).sort()` |

L'ancien tri multithread ne prenait aucun tampon qui grandit avec la slice,
d'où `low_memory(true)` ; sans lui, le nouveau est plus rapide sur les très
grandes slices.
