//! Raster sources: orthophotos, colour-infrared, elevation and land-cover grids over WMS, XYZ and
//! ArcGIS tiles and image services, STAC COGs and TIFF strips, and models run on another raster.

pub mod classes;
pub mod ecw;
pub mod flown;
pub mod image;
mod listing;
pub mod model;
pub mod stac;
pub mod strip_tiff;
pub mod terrarium;
pub mod tiles;
pub mod window;
pub mod wms;
pub mod xyz;
