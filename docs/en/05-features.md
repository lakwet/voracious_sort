# Cargo features

No feature is on by default, and the crate has no dependency without them.

## `voracious_multithread`

```toml
voracious_radix_sort = { version = "3.0", features = ["voracious_multithread"] }
```

Adds [`voracious_mt()`](03-multithread.md). Depends on rayon.

## `argsort`

```toml
voracious_radix_sort = { version = "3.0", features = ["argsort"] }
```

Adds [`voracious_argsort`](04-argsort.md), experimental:
not part of the stable API yet.
