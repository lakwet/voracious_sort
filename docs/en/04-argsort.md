# Argsort

The order of the keys, without moving them: the indices to read them in.

## Keys of 16 bytes

```rust
use voracious_radix_sort::voracious_argsort;

let keys: [[u8; 16]; 3] = [[9; 16], [1; 16], [5; 16]];
assert_eq!(voracious_argsort(keys.as_flattened()), [1, 2, 0]);
```

**What it does.** Returns the indices (`u32`) that put keys of 16 bytes in
order (UUID columns), one after the other in the slice of bytes, compared as
bytes; the keys do not move. At most `u32::MAX` keys. Equal keys may come out
in any order. Feature [`argsort`](05-features.md#which-one-to-use).

**Experimental**: this function will change (every key type, options, a
stable order).
