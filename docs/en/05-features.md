# Cargo features

No feature is on by default, and the crate has no dependency without them.

## `voracious_multithread`

```toml
voracious_radix_sort = { version = "2.1", features = ["voracious_multithread"] }
```

Adds [`voracious_mt`](02-sorts.md#voracious_mt) and
[`voracious_mt_sort`](02-sorts.md#voracious_mt_sort). Depends on rayon.

## `argsort`

```toml
voracious_radix_sort = { version = "2.1", features = ["argsort"] }
```

Adds [`voracious_argsort`](02-sorts.md#voracious_argsort), experimental:
not part of the stable API yet.
