//! Development tools: the decision trace (feature `v2_trace`) and the
//! switch of the rule under test, both read by the trace and sentinel tests.

#[macro_use]
pub(crate) mod trace;
#[macro_use]
pub(crate) mod ab;
/// Dev only (feature `ab`): the A/B entry points of bench-vora's examples.
#[cfg(feature = "ab")]
pub(crate) mod ab_api;
