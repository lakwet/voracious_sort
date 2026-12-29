# Keys and types

## Supported types

| Family | Types |
|---|---|
| integers | `u8`, `u16`, `u32`, `u64`, `u128`, `usize`, `i8`, `i16`, `i32`, `i64`, `i128`, `isize` |
| floats | `f32`, `f64` |
| others | `char`, `bool` |
| keys of the sorts by key | every type above, or yours implementing `SortKey` |

`usize` / `isize` are sorted as the integer of their width (`u64` / `i64` on
64-bit targets, `u32` / `i32` on 32-bit ones), with the same speed.

## `SortKey`

```text
pub trait SortKey: Copy {
    fn encode(self) -> u128;
}
```

*Since 2.0.* A key of your own for the sorts by key: encode it into an
unsigned `u128` whose order is the order you want.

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

Rules of the encoding:
- the main field in the high bits, the next ones below;
- a signed field: flip its sign bit (`x as u32 ^ 0x8000_0000`);
- a descending field: invert it (`!x` on its bits);
- a float: its bits in the total order (every bit flipped when negative, the
  sign bit set otherwise).

## Several fields

Either one key combining them (`SortKey` above), or successive stable sorts
from the last field to the first:

```rust
use voracious_radix_sort::Voracious;

#[derive(Clone, Copy)]
struct Order { customer: u32, id: u64 }
let mut orders = vec![
    Order { customer: 2, id: 1 },
    Order { customer: 1, id: 8 },
    Order { customer: 1, id: 3 },
];
orders.voracious().stable().sort_by_key(|o| o.id);       // last criterion first
orders.voracious().stable().sort_by_key(|o| o.customer); // then the main one (stable)
assert_eq!((orders[0].id, orders[1].id, orders[2].id), (3, 8, 1));
```

## Very wide keys

The sorts by key pack each key (minus the smallest) with its position into
128 bits. When the range of the keys needs more than 128 − log2(n) bits
(typically random `u128` / `i128`: UUIDs, hashes), the slice is sorted by the
standard library's `sort_by_key` instead, at its speed. Slices of `u128` /
`i128` themselves (`voracious().sort()`) are not affected.
