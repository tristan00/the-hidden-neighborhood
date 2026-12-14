//! Building the observed map: sources -> claims -> facts and evidence -> concepts in pipeline order.
//! The concepts live in the area crates (observe_buildings, observe_streets, observe_lots,
//! observe_land); the caller passes the dispatcher over them (crates/concepts).

pub mod build;
pub mod cover;
pub mod est;
pub mod features;
pub mod fuse;
pub mod marks;
pub mod register;
pub mod register_vector;
pub mod survival;
pub mod trace;
pub mod world;
