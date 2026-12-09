//! What is read on the keys before choosing how to sort them: already
//! sorted, reversed or constant (`presorted`), nearly sorted and its repair
//! (`near_sorted`), the 128-bit copy of `presorted` (`presorted128`).

pub(crate) mod near_sorted;
pub(crate) mod presorted;
pub(crate) mod presorted128;
