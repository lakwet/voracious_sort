//! i8: the whole decision chain of this type (the body shared with the other
//! 8-bit type: `chain8.rs`).
//!
//! 1. at most `NETWORK_MAX` keys: a sorting network; up to `MERGE_MAX`:
//!    blocks and a merge;
//! 2. up to 2^32 keys: the order check that writes nothing unless the
//!    array is reversed; a sorted prefix with a short tail: the tail
//!    inserted (`merge::insert_tail`); then the byte counting sort
//!    (`engines::bytes`);
//! 3. beyond: the radix path (`path`), with the detectors (`detect`) and the engine
//!    of each chunk (`sort_chunk`).

use crate::v2::engines::lsd::wi8 as lsd8;
use crate::v2::pipelines::devour::keys::flip8 as codec8;

/// The key type of the shared body.
type Key = i8;
/// The byte count's flip of the top bit (the order of the key's bytes).
const FLIP8: u8 = 0x80;

include!("chain8.rs");
