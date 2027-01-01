//! u128: the whole decision chain of this type (the body shared with the other
//! 128-bit type: `chain128.rs`). Narrowing, few values
//! and the 128-bit engines: `sorts::devour::wide128`.
//!
//! 1. up to `SMALL` keys: `sort_unstable`;
//! 2. already sorted, reversed or constant arrays (one scan);
//! 3. keys narrowed to 64 or 32 bits when they fit;
//! 4. the radix path (`path`): few values, heavy hitters, then the DLSD on
//!    128-bit keys, the rollercoaster above the cache.

/// The key type of the shared body.
type Key = u128;

include!("chain128.rs");
