# Features Cargo

Aucune feature n'est active par défaut : `voracious()` trie tous les types sur un thread, sans
aucune dépendance. Ne prenez que celles dont vous vous servez, la crate compile plus vite sans.

## Laquelle choisir

| J'utilise | Feature |
|---|---|
| `voracious()` seulement | aucune |
| `voracious_mt()` sur des `u32`, `i64`, `f64`, `char`, `[u64; 2]`... | `multithread` |
| `voracious_mt()` sur des `u8`, `i16`, `bool`... aussi | `multithread_small` |
| `voracious_mt()` sur des `u128` ou `i128` aussi | `multithread_128` |
| `voracious_mt().sort_by_key(cle)`, quelle que soit la clé | `multithread` |
| `voracious_arg().sort()` | `argsort` |

```toml
[dependencies]
voracious_radix_sort = { version = "3.0", features = ["multithread"] }
```

S'il en manque une, le compilateur vous dit laquelle.

## La liste

| Feature | Ce qu'elle ajoute | Temps de compilation |
|---|---|---|
| *(aucune)* | tous les types, sur un thread | 1 |
| `multithread` | `voracious_mt()` pour les entiers de 32 et 64 bits (`usize` aussi), `char`, `f32`, `f64`, les tableaux de longueur fixe, et les tris par clé ; dépend de rayon | × 2 |
| `multithread_small` | `multithread`, et `bool`, `u8`, `i8`, `u16`, `i16` | × 3 |
| `multithread_128` | `multithread`, et `u128`, `i128` | × 2,5 |
| `multithread_all` | tout ce qui précède | × 3,3 |
| `argsort` | [`voracious_arg().sort()`](04-argsort.md), expérimental | pas mesuré |

`voracious_multithread`, le nom des versions 1 et 2, marche encore : c'est `multithread`. Ajoutez
`multithread_small` ou `multithread_128` si vous triiez ces types.
