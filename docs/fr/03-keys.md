# Clés et types

## Types pris en charge

| Famille | Types |
|---|---|
| entiers | `u8`, `u16`, `u32`, `u64`, `u128`, `usize`, `i8`, `i16`, `i32`, `i64`, `i128`, `isize` |
| flottants | `f32`, `f64` |
| autres | `char`, `bool` |
| clés des tris par clé | tous les types ci-dessus, ou les vôtres qui implémentent `SortKey` |

`usize` / `isize` sont triés comme l'entier de leur largeur (`u64` / `i64`
sur les cibles 64 bits, `u32` / `i32` sur les cibles 32 bits), à la même
vitesse.

## `SortKey`

```text
pub trait SortKey: Copy {
    fn encode(self) -> u128;
}
```

*Depuis la 2.0.* Une clé à vous pour les tris par clé : encodez-la en un
`u128` non signé dont l'ordre est l'ordre voulu.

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

Règles de l'encodage :
- le champ principal dans les bits de poids fort, les suivants en dessous ;
- un champ signé : inverser son bit de signe (`x as u32 ^ 0x8000_0000`) ;
- un champ décroissant : l'inverser (`!x` sur ses bits) ;
- un flottant : ses bits dans l'ordre total (tous les bits inversés s'il est
  négatif, le bit de signe mis sinon).

## Plusieurs champs

Soit une clé qui les combine (`SortKey` ci-dessus), soit des tris stables
successifs, du dernier champ au premier :

```rust
use voracious_radix_sort::Voracious;

#[derive(Clone, Copy)]
struct Order { customer: u32, id: u64 }
let mut orders = vec![
    Order { customer: 2, id: 1 },
    Order { customer: 1, id: 8 },
    Order { customer: 1, id: 3 },
];
orders.voracious().stable().sort_by_key(|o| o.id);       // le dernier critère d'abord
orders.voracious().stable().sort_by_key(|o| o.customer); // puis le principal (stable)
assert_eq!((orders[0].id, orders[1].id, orders[2].id), (3, 8, 1));
```

## Clés très larges

Les tris par clé rangent chaque clé (moins la plus petite) avec sa position
dans 128 bits. Quand l'étendue des clés demande plus de 128 − log2(n) bits
(typiquement des `u128` / `i128` aléatoires : UUID, empreintes), la slice
est triée par le `sort_by_key` de la bibliothèque standard, à sa vitesse.
Les slices de `u128` / `i128` elles-mêmes (`voracious().sort()`) ne sont pas
concernées.
