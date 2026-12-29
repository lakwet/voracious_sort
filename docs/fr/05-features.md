# Features Cargo

Aucune feature n'est active par défaut, et la crate n'a aucune dépendance
sans elles.

## `voracious_multithread`

```toml
voracious_radix_sort = { version = "3.0", features = ["voracious_multithread"] }
```

Ajoute [`voracious_mt`](02-sorts.md#des-nombres-sur-plusieurs-threads). Dépend de rayon.

## `argsort`

```toml
voracious_radix_sort = { version = "3.0", features = ["argsort"] }
```

Ajoute [`voracious_argsort`](02-sorts.md#lordre-sans-déplacer-les-clés),
expérimental : pas encore dans l'API stable.
