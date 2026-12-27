//! The detectors of the records sorts (`famished`, by key): few keys
//! (`few`), heavy keys (`heavy`), the key sample they share (`sample`),
//! the order of the keys (`shape`). The chains are in
//! `pipelines::famished::records`.

pub(crate) mod few;
pub(crate) mod heavy;
mod sample;
mod shape;

pub(crate) use sample::{sample_distinct, spread, Sample};
pub(crate) use shape::{locally_sorted, nearly_sorted};

#[cfg(test)] mod tests;
