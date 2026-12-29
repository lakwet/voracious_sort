# Sorting

Since 3.0 a sort is set up by options then started: `voracious()` on the
calling thread, `voracious_mt()` on several threads. They are the two
methods of the trait `Voracious`, implemented for slices
(`use voracious_radix_sort::Voracious;`). A sort changes the slice and
returns nothing, except the argsort, which returns the indices of the keys in
order.

They replace the methods of 1.x and 2.x (trait `RadixSort`), removed in 3.0:

| before 3.0 | now |
|---|---|
| `v.voracious_sort()`, `v.voracious_stable_sort()` | `v.voracious().sort()` |
| `v.voracious_sort_by_key(key)` | `v.voracious().stable().sort_by_key(key)` |
| `v.voracious_sort_unstable_by_key(key)` | `v.voracious().sort_by_key(key)` |
| `v.voracious_mt_sort(threads)` | `v.voracious_mt().threads(threads).low_memory(true).sort()` |

The old multithread sort took no buffer that grows with the slice, hence
`low_memory(true)`; without it the new one is faster on very large slices.
`threads(n)` takes at most the threads of the rayon pool it is called in.

## `voracious`

```rust
fn voracious(&mut self) -> Sort<'_, T>   // Voracious

impl Sort<'_, T> {
    fn stable(self) -> Self                 // equal keys in their order
    fn in_place(self) -> InPlaceSort<'_, T> // no buffer (in development)
    fn sort(self)                           // T: Sortable
    fn sort_by_key<K: SortKey, F: Fn(&T) -> K>(self, key: F)
}

impl InPlaceSort<'_, T> {
    fn sort(self)                           // T: Sortable
    fn sort_by_key<K: SortKey, F: Fn(&T) -> K>(self, key: F)
}
```

*Since 3.0.* The sort on the calling thread, set up by options then started
by `sort()` or `sort_by_key(key)`.

- **`sort()`** sorts the slice in ascending order. `T`: `bool`, `char`,
  `u8`, `u16`, `u32`, `u64`, `u128`, `usize`, `i8`, `i16`, `i32`, `i64`,
  `i128`, `isize`, `f32`, `f64`. Floats are put in [`total_cmp`
  order](04-guarantees.md#order-of-floats). Stable in effect: equal elements
  are identical.
- **`sort_by_key(key)`** sorts any elements by a key: one of the types of
  `sort()`, or a type implementing [`SortKey`](03-keys.md#sortkey). With
  **`stable()`**, elements with equal keys keep their input order; without,
  they may come out in any order (faster on some inputs). See [very
  wide keys](03-keys.md#very-wide-keys) for the one case it falls back on the
  standard sort.
- **`in_place()`** sorts with no buffer, with a constant memory beside the
  slice. *In development*: for now the standard library's unstable sort,
  slower than the default on most inputs. It does not combine with
  `stable()`: a sort by key with no buffer may change the order of elements
  with equal keys.

**The key function** (a field, a cast, a computation) is called several times
per element: it should return the same key for the same element every time and
not panic. Whatever it does, the sort stays sound: if it panics, the panic
propagates and the slice still holds all its elements, in some order, unless
elements were being moved at that moment, in which case the process aborts; if
it returns different keys for the same element, the order is unspecified, or
the sort panics (the slice still holds its elements), or the process aborts
with a message. Never undefined behaviour.

```rust
use voracious_radix_sort::Voracious;

let mut v = vec![3.5f64, -1.0, 2.0];
v.voracious().sort();
assert_eq!(v, vec![-1.0, 2.0, 3.5]);

#[derive(Clone, Copy, Debug, PartialEq)]
struct Order { customer: u32, amount: i64 }
let mut orders = vec![
    Order { customer: 2, amount: 30 },
    Order { customer: 1, amount: 30 },
    Order { customer: 3, amount: -5 },
];
orders.voracious().stable().sort_by_key(|o| o.amount);
// amount -5 first; the two orders of 30 in their input order.
assert_eq!(orders.iter().map(|o| o.customer).collect::<Vec<_>>(), vec![3, 2, 1]);

let mut w = vec![9u32, 4, 7];
w.voracious().in_place().sort();   // no buffer
assert_eq!(w, vec![4, 7, 9]);
```

## `voracious_mt`

```rust
fn voracious_mt(&mut self) -> MtSort<'_, T>   // Voracious, feature voracious_multithread

impl MtSort<'_, T> {
    fn threads(self, threads: usize) -> Self      // 0: one per physical core (default)
    fn with_pool(self, pool: &rayon::ThreadPool) -> Self
    fn low_memory(self, low_memory: bool) -> Self // false: the fastest (default)
    fn stable(self) -> Self                       // both sorts already are
    fn sort(self)                                 // T: MtSortable
    fn sort_by_key<K: SortKey, F: Fn(&T) -> K + Sync>(self, key: F)   // T: Send + Sync
}
```

*Since 3.0, in development: its speed and its defaults may change from one
release to the next, not its results.* The multithread radix sort, set up
by options then started by `sort()` or `sort_by_key(key)`. Types of
`sort()`: `bool`, `char`, every integer
type, `f32` / `f64` (in `total_cmp` order), and the arrays of a fixed
length of `u8`, `u16`, `u32`, `u64` or `usize` words (`[u64; 2]`,
`[u8; 16]`...), in the arrays' own order: the first word first.

- **Threads.** It runs on the calling thread and on threads of the rayon
  pool it is called in (the global one outside of any pool), one per
  physical core, fewer for arrays of a few MiB; it never starts a thread.
  `threads(n)` names their number, `with_pool(&pool)` another pool, whose
  threads it then takes (no more than it has). Elements of more than 64
  bytes are sorted on the calling thread (sort those by a key). So are
  arrays of fewer than 65 536 keys of 32 or 64 bits (262 144 of 32 bits on
  Intel processors with cores of two kinds) and those under 1 MiB of other keys.
- **Memory.** `low_memory(false)`, the default, is the fastest sort: its
  buffers grow with the slice. `low_memory(true)` caps them: the memory
  beside the slice no longer depends on its length. Which to choose, with
  the calculation and measured examples:
  [Memory of the multithread sort](04-guarantees.md#memory-of-the-multithread-sort).
  Neither mode is a sort in place: the memory grows with the number of
  threads.
- **By key.** `sort_by_key(key)` sorts any elements by a key, **stably**.
  *In development*: always right, not yet as fast as it will be. Beside the
  slice: 8 or 16 bytes per element, and by default a room as large as the
  slice to move the elements through; with `low_memory(true)`, 8 more bytes
  per element instead. Slices under about 1 MiB and [very wide
  keys](03-keys.md#very-wide-keys) are sorted on the calling thread. The key
  function is called from several threads.

```rust
use voracious_radix_sort::Voracious;

let mix = |i: u64| i.wrapping_mul(0x9E37_79B9_7F4A_7C15);
let mut keys: Vec<u64> = (0..3_000_000).map(mix).collect();
keys.voracious_mt().sort();                              // fastest, one thread per core
assert!(keys.is_sorted());

let mut pairs: Vec<[u64; 2]> = keys.iter().map(|&k| [k >> 60, mix(k)]).collect();
pairs.voracious_mt().threads(4).low_memory(true).sort(); // 4 threads, capped memory
assert!(pairs.is_sorted());

let pool = rayon::ThreadPoolBuilder::new().num_threads(2).build().unwrap();
keys.reverse();
keys.voracious_mt().with_pool(&pool).sort();             // in a pool of yours
assert!(keys.is_sorted());

let mut rows: Vec<(u32, u64)> = keys.iter().map(|&k| ((k % 100) as u32, k)).collect();
rows.voracious_mt().sort_by_key(|row| row.0);            // by key, stable
assert!(rows.is_sorted_by_key(|row| row.0));
```

## `voracious_argsort`

```rust
pub fn voracious_argsort(bytes: &[u8]) -> Vec<u32>   // feature argsort
```

*Since 2.1.6, experimental.* The indices of 16-byte keys (GUID / UUID
columns, Arrow's `FixedSizeBinary(16)`), the keys one after the other in
`bytes`, compared as bytes (`memcmp`). Equal keys may come out in any order.

The indices that put the keys in order, the keys untouched: what a dataframe
or a database needs to reorder other columns the same way. Feature
[`argsort`](05-features.md#argsort); its API is changing (see below).

**Arguments.** `bytes`: the keys, a multiple of 16 bytes, at most `u32::MAX`
keys.

**Returns.** The indices (`u32`) of the keys in ascending order.

```rust
use voracious_radix_sort::voracious_argsort;

let keys: [[u8; 16]; 3] = [[9; 16], [1; 16], [5; 16]];
assert_eq!(voracious_argsort(keys.as_flattened()), vec![1, 2, 0]);
```

**What comes next.** The next version of the argsort brings every primitive key type, keys of any
byte width (several columns at once, encoded as one key per row), a second
input (the indices to sort), options (descending, nulls, NaN placement, a
limit), indices as `u32` or `u64` by the size of the array, and a stable
order guaranteed.
