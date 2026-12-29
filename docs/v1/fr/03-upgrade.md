# Passer à la version 2

*De la 1.2.2 à la 2.x.* Le tri sur un seul thread a été réécrit et l'interface est plus petite. Trier des nombres ne
change pas ; trier des structs ne demande plus de trait.

## Nombres

Rien à changer : `voracious_sort()`, `voracious_stable_sort()` et `voracious_mt_sort(threads)`
sont toujours là.

## Structs

`Radixable` et `RadixKey` ont disparu, et avec eux les `PartialOrd` et `PartialEq` qui ne servaient
qu'au tri. La clé se donne au moment de trier :

```rust
// 1.x
impl Radixable<u64> for Event { type Key = u64; fn key(&self) -> u64 { self.time } }
events.voracious_sort();

// 2.x
events.voracious_sort_by_key(|e| e.time);
```

`voracious_sort_by_key` est stable.

## Tris à l'unité

Les tris qu'on pouvait appeler un par un (`american_flag_sort`, `lsd_radixsort`, `dlsd_radixsort`,
`ska_sort`, `rollercoaster_sort`, `peeka_sort` et les autres) ne sont plus publics.
`voracious_sort` choisit parmi les siens.

## Flottants

L'ordre est celui de `f64::total_cmp`, au bit près : `-0.0` vient avant `0.0`, et les NaN sont aux
deux bouts selon leur signe.

## Version minimale de Rust

1.88 pour la version 2.
