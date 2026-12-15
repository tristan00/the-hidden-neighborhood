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

pub enum Got {
    Claims(Vec<Claim>, bool, String),
    Raster(Raster, bool, String),
    Nothing(String),
}
