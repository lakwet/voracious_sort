# Cargo features

No feature is on by default, and the crate has no dependency without them.

## `voracious_multithread`

```toml
voracious_radix_sort = { version = "3.0", features = ["voracious_multithread"] }
```

Adds [`voracious_mt`](02-sorts.md#numbers-on-several-threads). Depends on rayon.

## `argsort`

```toml
voracious_radix_sort = { version = "3.0", features = ["argsort"] }
```

Adds [`voracious_argsort`](02-sorts.md#the-order-without-moving-the-keys), experimental:
not part of the stable API yet.
