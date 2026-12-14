//! What every source adapter shares: manifests, the network and its cache, the country and place
//! name of a point, the catalogue search, templates, reprojection and the runner scripts' Python.
//! The adapters themselves are in `sources` (vector and records), `sources_raster` (images and
//! grids) and `sources_points` (lidar point clouds); `sources` runs them all.

pub mod cache;
pub mod catalogue;
pub mod countries;
pub mod geocode;
pub mod lexicon;
pub mod manifest;
pub mod net;
pub mod python;
pub mod reproject;
pub mod template;
pub mod tile_index;
pub mod zip;

use map::claims::Claim;
use map::raster::Raster;

/// what a source delivered: claims or a raster, whether it all came from the cache, and a note for
/// the ledger (e.g. discovery candidates that could not be reached)
pub enum Got {
    Claims(Vec<Claim>, bool, String),
    Raster(Raster, bool, String),
    /// the source has nothing for this place, and says so (not a failure)
    Nothing(String),
}
