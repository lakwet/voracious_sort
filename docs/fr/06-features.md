# Features Cargo

Aucune feature n'est active par défaut, et la crate n'a aucune dépendance
sans elles.

## `voracious_multithread`

```toml
voracious_radix_sort = { version = "2.1", features = ["voracious_multithread"] }
```

Ajoute [`voracious_mt_sort`](02-sorts.md#voracious_mt_sort). Dépend de
rayon.

## `argsort`

```toml
voracious_radix_sort = { version = "2.1", features = ["argsort"] }
```

Ajoute [`voracious_argsort`](05-argsort.md#voracious_argsort),
expérimental : pas encore dans l'API stable.
