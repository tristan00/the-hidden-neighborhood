//! The ground as pieces (`ground`): the terrain, surfaces in their materials and layers, water at its
//! level, kerbs, markings, rails and bridge decks. Values in defs/render/<module>.toml; the colours
//! the plan and the 3D view share in defs/render/palette.toml.

mod ground;

pub use ground::{pieces, pieces_in, MATERIALS};

#[cfg(test)]
mod tests;
