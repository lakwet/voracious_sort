# Utiliser voracious_radix_sort

*Mise à jour : 12 décembre 2026. voracious_radix_sort 2.1.9.*

Un guide de l'API : quelle fonction appeler, ce qu'elle garantit, et comment
trier vos propres types. La référence complète de chaque élément est sur
[docs.rs](https://docs.rs/voracious_radix_sort/) ; les résultats des
benchmarks sont dans le [bench viewer](https://voracioussort.fr/).

---

## 1. En deux minutes

```toml
[dependencies]
voracious_radix_sort = "2.1"
```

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

---

## 2. Quelle fonction pour quoi

| Je veux trier | J'appelle | Remarques |
|---|---|---|
| une slice de nombres, de `char` ou de `bool` | `v.voracious_sort()` | l'entrée générale |
| la même chose, dans une fonction générique sur les entiers seulement | `devour_sort(&mut v)` | `bool`, `char`, `u8`..`u128`, `usize`, `i8`..`i128`, `isize` |
| la même chose, flottants seulement | `ravenous_sort(&mut v)` | `f32`, `f64` |
| des structures par une clé, en gardant l'ordre des clés égales | `v.voracious_sort_by_key(\|x\| clé)` ou `famished_sort_by_key(&mut v, \|x\| clé)` | stable |
| des structures par une clé, ordre des clés égales libre | `v.voracious_sort_unstable_by_key(\|x\| clé)` ou `famished_sort_unstable_by_key` | plus rapide sur certaines entrées |
| sur plusieurs threads | `v.voracious_mt_sort(threads)` | feature `voracious_multithread` (voir 7) |
| l'ordre (les indices) des clés, sans toucher aux clés | `voracious_argsort` | feature `argsort`, expérimental (voir 6) |

`voracious_stable_sort()` est gardé de la 1.x : pour des nombres, c'est le
même tri que `voracious_sort()`.

La clé des tris par clé est l'un des types ci-dessus, ou un type à vous qui
implémente `SortKey` (section 5).

---

## 3. Ce qui est garanti

**Ordre des flottants.** Les flottants sont rangés dans l'ordre de
[`f64::total_cmp`](https://doc.rust-lang.org/std/primitive.f64.html#method.total_cmp) :
les NaN négatifs d'abord, puis les valeurs négatives, -0.0, +0.0, les
valeurs positives, les NaN positifs. Chaque valeur revient avec ses bits
intacts (charge utile des NaN, signe de zéro).

**Stable ou non.** Un tri est stable quand les éléments égaux gardent leur
ordre d'entrée.

| Tri | Stable |
|---|---|
| `voracious_sort`, `devour_sort`, `ravenous_sort`, `voracious_stable_sort`, `voracious_mt_sort` | oui : les éléments égaux sont identiques bit à bit, aucun ordre entre eux ne peut se voir |
| `voracious_sort_by_key`, `famished_sort_by_key` | **oui, garanti** |
| `voracious_sort_unstable_by_key`, `famished_sort_unstable_by_key` | **non** |
| `voracious_argsort` (expérimental) | pas encore garanti |

**Mémoire.** Certaines voies utilisent un tampon aussi grand que le tableau
(alloué et libéré à chaque appel) : prévoyez-le. Quelques voies utilisent la
pile : jusqu'à 256 Kio pour des tableaux `u16` / `i16` de 131 072 clés ou
plus, quelques dizaines de Kio pour des clés 32 bits sous 4096 clés ; les
piles par défaut du thread principal et des threads de Rust, rayon ou tokio
suffisent, un thread créé avec une pile plus petite peut ne pas suffire.

**Plateformes.** Du Rust pur ; les voies SIMD (NEON sur ARM, AVX2 / BMI2 sur
x86) sont choisies à l'exécution : une compilation générique tourne partout
et utilise ce que le processeur a. Testé sur x86-64 (Linux, Windows) et ARM64
(Windows, macOS). `usize` / `isize` sont triés comme l'entier de leur
largeur.

**Version minimale de Rust :** 1.88.

---

## 4. Trier des structures

```rust
use voracious_radix_sort::RadixSort;

#[derive(Clone, Copy, Debug)]
struct Order { customer: u32, amount_cents: i64, id: u64 }

let mut orders: Vec<Order> = load();
// Par montant, de façon stable : les commandes de même montant restent
// dans leur ordre d'entrée.
orders.voracious_sort_by_key(|o| o.amount_cents);
```

La clé est calculée sur chaque élément par votre closure : un champ, une
conversion ou un calcul (`|o| o.amount_cents / 100`).

**Trier sur plusieurs champs.** Soit une clé qui les combine (section 5),
soit des tris stables successifs, du dernier champ au premier :

```rust
orders.voracious_sort_by_key(|o| o.id);       // le dernier critère d'abord
orders.voracious_sort_by_key(|o| o.customer); // puis le principal : stable
```

> **⚠ Clés très larges.** Les tris par clé rangent chaque clé (moins la plus
> petite) avec sa position dans 128 bits. Quand l'étendue des clés demande
> plus de 128 − log2(n) bits (typiquement des `u128` / `i128` aléatoires :
> UUID, empreintes), la slice est triée par le `sort_by_key` de la
> bibliothèque standard, à sa vitesse. Les slices de `u128` / `i128`
> elles-mêmes (`voracious_sort`) ne sont pas concernées.

---

## 5. Vos propres clés : `SortKey`

Une clé doit seulement s'encoder en un entier non signé (`u128`) de même
ordre :

```rust
use voracious_radix_sort::{RadixSort, SortKey};

#[derive(Clone, Copy)]
struct Date { year: u16, month: u8, day: u8 }

impl SortKey for Date {
    fn encode(self) -> u128 {
        (self.year as u128) << 16 | (self.month as u128) << 8 | self.day as u128
    }
}

#[derive(Clone, Copy)]
struct Payment { date: Date, amount: u32 }
let mut payments: Vec<Payment> = load();
payments.voracious_sort_by_key(|p| p.date);
```

Règles de l'encodage : l'ordre non signé de `encode` doit être l'ordre
voulu. Champs signés : inverser le bit de signe (`(x as u32 ^ 0x8000_0000)`).
Champs décroissants : les inverser (`!x`). Flottants : les bits dans leur
ordre total. Plusieurs champs : le principal dans les bits de poids fort.

---

## 6. Argsort (expérimental)

```toml
voracious_radix_sort = { version = "2.1", features = ["argsort"] }
```

```rust
use voracious_radix_sort::voracious_argsort;

// Des clés de 16 octets (colonnes GUID / UUID), à la suite, comparées comme
// des octets.
let keys: [[u8; 16]; 3] = [[9; 16], [1; 16], [5; 16]];
assert_eq!(voracious_argsort(keys.as_flattened()), vec![1, 2, 0]);
```

Il rend les indices (`u32`) qui mettent les clés dans l'ordre, sans déplacer
les clés : ce dont un dataframe ou une base de données a besoin pour
réordonner d'autres colonnes de la même façon. En 2.1.9, il ne prend que des
clés de 16 octets et les clés égales peuvent sortir dans n'importe quel
ordre. Son API va changer : la prochaine version apporte tous les types de
clés primitifs, des clés d'octets de toute largeur, un second argument (les
indices à trier), des options (ordre décroissant, valeurs nulles, place des
NaN, limite) et un ordre stable garanti.

---

## 7. Multithread

```toml
voracious_radix_sort = { version = "2.1", features = ["voracious_multithread"] }
```

```rust
use voracious_radix_sort::RadixSort;
let mut v: Vec<u64> = load();
v.voracious_mt_sort(8); // 8 threads
```

En 2.1.9, c'est encore le tri multithread de la 1.x (peeka sort) : le
travail mono-thread de la 2.x n'y est pas encore. Sa refonte est prévue.

---

## 8. Les performances en bref

Face au meilleur autre tri de chaque cas (blazing-radix, les tris de la
bibliothèque standard, glidesort, radsort, turbosort), sur cinq machines (AMD
Zen 2, Intel Haswell et Core Ultra, Snapdragon X, Apple M2), la version 2.1.9
gagne la plupart des cas des entiers 32 bits et des `f32` dès 500 clés ; les
cas perdus sont surtout de petits tableaux (500 à 10 000 clés) et, sur x86,
les clés de 8 bits. Chaque résultat, cas par cas, est dans le
[bench viewer](https://voracioussort.fr/).
