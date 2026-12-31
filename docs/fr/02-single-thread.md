# Single thread

`voracious()` trie sur le thread qui l'appelle.

**Optimisé** dit à quel point un tri a été travaillé : **oui**, mesuré face aux meilleurs
autres tris ; **en partie**, un tri radix à nous, pas encore autant travaillé ; **pas encore**,
le résultat est juste, la vitesse reste à faire.

## Nombres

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

## Flottants

```rust
use voracious_radix_sort::Voracious;

let mut v = vec![2.5f64, f64::NAN, -1.0, 0.0, -0.0];
v.voracious().sort();
// -1.0, -0.0, 0.0, 2.5, NaN
assert!(v[0] == -1.0 && v[4].is_nan());
```

**Ce que ça fait.** Rien à déballer, rien à filtrer : NaN est accepté et va à
la fin (au début si son signe est négatif), `-0.0` avant `0.0`. C'est l'ordre
de [`f64::total_cmp`](06-guarantees.md#ordre-des-flottants).

**Optimisé : oui.**

## Tableaux

```rust
use voracious_radix_sort::Voracious;

let mut paires = vec![[2u64, 1], [1, 9], [1, 3]];
paires.voracious().sort();
assert_eq!(paires, [[1, 3], [1, 9], [2, 1]]);
```

**Ce que ça fait.** Trie des tableaux de longueur fixe de `u8`, `u16`, `u32`, `u64`, `usize`,
`i32`, `i64`, `isize`, `f32` ou `f64` : par le premier élément, puis par le deuxième quand les
premiers sont égaux, et ainsi de suite. Pratique pour deux colonnes, des empreintes, ou une valeur
avec son indice.

**Optimisé : en partie.** Les tableaux de 128 bits au plus (`[u32; 2]`, `[u64; 2]`,
`[u8; 16]`...) passent par nos tris, ceux de 32 ou 64 bits à partir de 24 tableaux, ceux de plus
de 64 bits à partir de 257 ; les plus longs et les slices plus petites, par celui de la
bibliothèque standard.

## Structures

```rust
use voracious_radix_sort::Voracious;

#[derive(Clone, Copy)]
struct Commande { client: u32, montant: i64 }

let mut commandes = vec![Commande { client: 1, montant: 30 }, Commande { client: 2, montant: -5 }];
commandes.voracious().sort_by_key(|c| c.montant);
assert_eq!(commandes[0].client, 2);
```

**Ce que ça fait.** Trie par un champ, ou par tout ce qui se calcule à partir de
l'élément. Deux commandes du même montant peuvent sortir dans n'importe quel ordre ; pour
garder celui d'arrivée, ajoutez [`stable()`](#stable). La clé : l'un des types
[des nombres](#nombres), ou [un type à vous](#mon-propre-type-de-clé).

**Optimisé : en partie.**

## Stable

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

**Ce que ça fait.** Avec `stable()`, deux commandes du même montant restent dans
leur ordre d'arrivée. Ça ne compte que pour `sort_by_key` : des nombres égaux sont identiques.

> **⚠ `stable()` et [`in_place()`](#in-place) ne vont pas ensemble :** le tri in place n'est pas
> stable, donc demander les deux ne compile pas.

**Optimisé : en partie.**

## In place

```rust
use voracious_radix_sort::Voracious;

let mut v = vec![9u32, 4, 7];
v.voracious().in_place().sort();
assert_eq!(v, [4, 7, 9]);
```

**Ce que ça fait.** Trie là où sont les données, sans tampon ; les autres tris
peuvent en prendre un aussi grand que la slice. `in_place().sort_by_key(cle)`
marche aussi, clés égales dans n'importe quel ordre.

> **⚠ `in_place()` et [`stable()`](#stable) ne vont pas ensemble :** le tri in place n'est pas
> stable, donc demander les deux ne compile pas.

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

## Plusieurs champs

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
faite des deux champs. Champs signés ou flottants : voir
les règles de [Mon propre type de clé](#mon-propre-type-de-clé).

**Optimisé : en partie**, et bien plus rapide que deux tris.

## Mon propre type de clé

```rust
use voracious_radix_sort::{SortKey, Voracious};

#[derive(Clone, Copy)]
struct Date { year: u16, month: u8, day: u8 }

impl SortKey for Date {
    fn encode(self) -> u128 {
        (self.year as u128) << 16 | (self.month as u128) << 8 | self.day as u128
    }
}

#[derive(Clone, Copy)]
struct Payment { date: Date, amount: u32 }
let mut payments = vec![
    Payment { date: Date { year: 2026, month: 12, day: 1 }, amount: 10 },
    Payment { date: Date { year: 2025, month: 3, day: 9 }, amount: 20 },
];
payments.voracious().stable().sort_by_key(|p| p.date);
assert_eq!(payments[0].amount, 20);
```

**Ce que ça fait.** Donne un ordre à un type à vous : `encode` le range dans un `u128` qui
grandit comme vous voulez que les éléments se suivent. Le type devient alors une clé comme les
autres, pour `voracious_mt()` aussi.

Règles de l'encodage :
- le champ principal dans les bits de poids fort, les suivants en dessous ;
- un champ signé : inverser son bit de signe (`x as u32 ^ 0x8000_0000`) ;
- un champ décroissant : l'inverser (`!x` sur ses bits) ;
- un flottant : ses bits dans l'ordre total (tous les bits inversés s'il est
  négatif, le bit de signe mis sinon).

**Optimisé : en partie.**
