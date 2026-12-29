//! The detectors of the multithread sort: what they see of the keys chooses how the
//! threads sort them. All of them work on the whole array with the crew of the engine
//! (`engines::gargantua`); the order they are tried in is the pipeline's
//! (`pipelines::gargantua`).
//!
//! - `runs`: keys in order, in reverse, all equal, or in a few sorted runs;
//! - `near`: a few keys out of place among sorted ones;
//! - `plateaus`: the same key many times in a row;
//! - `dense`: few possible values (a narrow span), counted;
//! - `few`: a few values that hold most of the keys;
//! - `apart`: the most frequent value of each bucket, counted instead of moved;
//! - `top`: the digit the first pass splits on (the keys' span, a sample);
//! - `evened`: buckets of about as many keys each in its place, for wide keys.

// The engine's pieces these detectors work with, under the names their files know.
use crate::engines::gargantua::{crew, digits, gather, line_head, scatter, share, slots, squeeze};

pub(crate) mod apart;
pub(crate) mod dense;
pub(crate) mod evened;
pub(crate) mod few;
pub(crate) mod near;
pub(crate) mod plateaus;
pub(crate) mod runs;
pub(crate) mod top;
