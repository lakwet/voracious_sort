//! The engines of the u16 / i16 chain (`narrow16!` in `devour/narrow16`), as
//! macros invoked in the chain's module (`narrow16_engines!`): the domain
//! count (`domain`), the 16-bit LSD (`lsd16`), the small counting sorts
//! (`counts`), the merges of two runs and of pipe organs (`merges`).

#[macro_use]
mod counts;
#[macro_use]
mod domain;
#[macro_use]
mod lsd16;
#[macro_use]
mod merges;

/// The engines of the 16-bit chain, invoked once in its module.
macro_rules! narrow16_engines {
    () => {
        narrow16_domain!();
        narrow16_lsd16!();
        narrow16_counts!();
        narrow16_merges!();
    };
}
