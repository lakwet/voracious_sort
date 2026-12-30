# Cargo features

No feature is on by default: `voracious()` sorts every type on one thread, with no dependency.
Take a feature only for what you use, the crate compiles faster without it.

## Which one to use

| I use | Feature |
|---|---|
| `voracious()` only | none |
| `voracious_mt()` on `u32`, `i64`, `f64`, `char`, `[u64; 2]`... | `multithread` |
| `voracious_mt()` on `u8`, `i16`, `bool`... too | `multithread_small` |
| `voracious_mt()` on `u128` or `i128` too | `multithread_128` |
| `voracious_mt().sort_by_key(key)`, whatever the key | `multithread` |
| `voracious_arg().sort()` | `argsort` |

```toml
[dependencies]
voracious_radix_sort = { version = "3.0", features = ["multithread"] }
```

If one is missing, the compiler says which.

## The list

| Feature | What it adds | Time to compile |
|---|---|---|
| *(none)* | every type on one thread | 1 |
| `multithread` | `voracious_mt()` for the integers of 32 and 64 bits (`usize` too), `char`, `f32`, `f64`, the arrays of a fixed length, and the sorts by key; depends on rayon | × 2 |
| `multithread_small` | `multithread`, and `bool`, `u8`, `i8`, `u16`, `i16` | × 3 |
| `multithread_128` | `multithread`, and `u128`, `i128` | × 2.5 |
| `multithread_all` | all of the above | × 3.3 |
| `argsort` | [`voracious_arg().sort()`](04-argsort.md), experimental | not measured |

`voracious_multithread`, the name of versions 1 and 2, still works: it is `multithread`. Add
`multithread_small` or `multithread_128` if you sorted those types.
