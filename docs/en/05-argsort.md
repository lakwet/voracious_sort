# Argsort (experimental)

The indices that put the keys in order, the keys untouched: what a dataframe
or a database needs to reorder other columns the same way. Feature
[`argsort`](06-features.md#argsort); its API is changing (see below).

## `voracious_argsort`

```rust
pub fn voracious_argsort(bytes: &[u8]) -> Vec<u32>   // feature argsort
```

*Since 2.1.6, experimental.* The indices of 16-byte keys (GUID / UUID
columns, Arrow's `FixedSizeBinary(16)`), the keys one after the other in
`bytes`, compared as bytes (`memcmp`). Equal keys may come out in any order.

**Arguments.** `bytes`: the keys, a multiple of 16 bytes, at most `u32::MAX`
keys.

**Returns.** The indices (`u32`) of the keys in ascending order.

```rust
use voracious_radix_sort::voracious_argsort;

let keys: [[u8; 16]; 3] = [[9; 16], [1; 16], [5; 16]];
assert_eq!(voracious_argsort(keys.as_flattened()), vec![1, 2, 0]);
```

## What comes next

The next version of the argsort brings every primitive key type, keys of any
byte width (several columns at once, encoded as one key per row), a second
input (the indices to sort), options (descending, nulls, NaN placement, a
limit), indices as `u32` or `u64` by the size of the array, and a stable
order guaranteed.
