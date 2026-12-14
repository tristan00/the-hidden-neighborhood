//! The barrier concept's definition (`defs/concepts/barrier.toml`), one struct per detector.

use serde::Deserialize;
use std::collections::BTreeMap;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Kind {
    pub height: f64,
}

/// hedges along lot lines seen in the canopy height
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Hedge {
    pub canopy: String,
    pub band: String,
    pub vegetation_class: String,
    pub height: [f64; 2],
    /// a lot-line point has a hedge when such vegetation is this close
    pub reach: f64,
    /// no vegetation of tree height within this distance (a crown's tapering edge is not a hedge)
    pub clear: f64,
    pub sample: f64,
    pub min_len: f64,
}

/// hedges from narrow strips of hedge-high vegetation anywhere (not only on lot lines)
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Strip {
    /// (raster, band) of the surface height, the first that exists
    pub canopy: Vec<(String, String)>,
    pub classes: Vec<String>,
    pub height: [f64; 2],
    pub max_width: f64,
    pub min_len: f64,
    pub elongation: f64,
    pub fill: f64,
}

/// barrier marks drawn by a yard model on the imagery (LOT52)
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Marks {
    pub raster: String,
    /// barrier kind -> the model's band
    pub classes: Vec<(String, String)>,
    pub threshold: f64,
    pub join_gap: f64,
    pub join_cos: f64,
    pub simplify: f64,
    pub min_len: f64,
    pub height_raster: String,
    pub height_band: String,
    pub q_height: f64,
}

/// each barrier's own lidar, measured across its line at samples along it
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Measure {
    /// a line the lidar sees the ground through and at most this thick (m) is no hedge
    pub open_thickness: f64,
    pub raster: String,
    pub height_band: String,
    pub ground_band: String,
    pub mid_band: String,
    pub veg_band: String,
    pub profile: Vec<String>,
    pub profile_edges: Vec<f64>,
    pub sample: f64,
    pub reach: f64,
    pub stand: f64,
    pub top: f64,
    pub min_seen: f64,
    pub side: f64,
    pub veg_min: f64,
    pub open_min: f64,
    pub solid_max: f64,
    pub plinth_gap: f64,
    pub plinth_max: f64,
    pub upper: [f64; 2],
    pub max_thickness: f64,
}

/// the surface-height profile across a barrier (LOT49): ridge over the ground either side, width at
/// half its height, green at its top
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Profile {
    pub raster: String,
    pub band: String,
    pub step: f64,
    pub across: f64,
    pub core: f64,
    pub side_cells: usize,
    pub ridge: [f64; 2],
    pub narrow: f64,
    pub hedge_width: f64,
    pub min_share: f64,
    pub green: Vec<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Imagery {
    pub classes: Vec<String>,
    pub hedge_min: f64,
    /// the aerial cover's height layer and the least height (m) of foliage that stands
    pub height_layer: String,
    pub min_height: f64,
}

/// the line detector on lidar returns at fence height (`hough.rs`)
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Lines {
    pub raster: String,
    pub mid_band: String,
    pub height_band: String,
    pub veg_band: String,
    pub multi_band: String,
    pub density_band: String,
    pub veg_min: f64,
    pub roof_height: f64,
    pub height: [f64; 2],
    pub tile: f64,
    pub stride: f64,
    pub angles: usize,
    pub rho: f64,
    pub max_lines: usize,
    pub per_m_of_density: f64,
    pub per_m: [f64; 2],
    pub min_votes: f64,
    pub votes_per_m: f64,
    pub inlier: f64,
    pub refit: f64,
    pub gap: [f64; 2],
    pub gap_per_m: f64,
    pub min_run: f64,
    pub core: f64,
    pub flank: [f64; 2],
    pub outer: [f64; 2],
    pub wide: f64,
    pub bin: [f64; 2],
    pub fine_density: f64,
    pub window: f64,
    pub thin: f64,
    pub alone: [f64; 2],
    pub continuity: [f64; 2],
    pub top_sd: [f64; 2],
    pub canopy: f64,
    pub low_top: [f64; 2],
    pub canopy_share: f64,
    pub dense: Dense,
    pub hedge: LineHedge,
    pub merge: Merge,
    pub eave: Eave,
    pub min_len: f64,
    pub building_gap: f64,
    pub q_height: f64,
}

/// a second fence test for dense surveys: long, open sky, continuous
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Dense {
    pub density: f64,
    pub min_len: f64,
    pub canopy: f64,
    pub thin: f64,
    pub continuity: f64,
    pub top_sd: f64,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LineHedge {
    pub veg: f64,
    pub axis_deg: f64,
    pub width: [f64; 2],
    pub wide_votes: f64,
    pub flank: f64,
    pub outer: f64,
    pub continuity: f64,
    pub low_top: f64,
    pub canopy: f64,
    pub classed_veg: f64,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Merge {
    pub angle_deg: f64,
    pub off_fence: f64,
    pub off_hedge: f64,
    pub reach: f64,
    pub dup_fence: f64,
    pub dup_hedge: f64,
    pub dup_angle_deg: f64,
    pub dup_share: f64,
    pub hedge_off: f64,
    pub hedge_angle_deg: f64,
}

/// a tall line along a building wall is its eave or its wall, not a fence (LOT48)
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Eave {
    pub height: f64,
    pub cos: f64,
    pub off: f64,
    pub min_edge: f64,
    pub share: f64,
}

/// fences along lot lines, seen in the lidar: returns at fence height along a lot line more often
/// than in the yards beside it
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LotLidar {
    pub raster: String,
    pub mid_band: String,
    pub veg_band: String,
    pub veg_min: f64,
    pub height_band: String,
    pub height: [f64; 2],
    pub reach: f64,
    pub probe: f64,
    pub sample: f64,
    pub z: f64,
    pub min_len: f64,
    pub building_gap: f64,
    pub min_hits: f64,
}

/// retaining walls where the lidar's ground steps (LOT56)
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Steps {
    pub raster: String,
    pub dtm_band: String,
    pub ground_band: String,
    pub density_band: String,
    pub min_density: f64,
    pub building_gap: f64,
    pub grad: [f64; 2],
    pub drop: [f64; 2],
    pub near: f64,
    pub far: f64,
    pub flat: f64,
    pub dir_cos: f64,
    pub min_cells: usize,
    pub min_len: f64,
    pub max_rms: f64,
}

/// barriers drawn as polygons (walls, hedges): their centreline (LOT61)
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Areas {
    pub cells_across: f64,
    pub min_cell: f64,
    pub max_cells: f64,
    pub simplify: f64,
    pub min_len: f64,
}

/// fusion across tiers (LOT41): a lower tier's line along a higher tier's is the same barrier
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Fusion {
    pub tiers: Vec<String>,
    pub sample: f64,
    pub cos: f64,
    pub tol_same: f64,
    pub tol_lower: f64,
    pub tol_donate: f64,
    pub donor_share: f64,
    pub least: f64,
    pub least_short: f64,
    pub short: f64,
    pub cell: f64,
}

/// a lidar barrier this low, standing beside a carriageway and parallel to it, is a guard rail
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GuardRail {
    pub height: [f64; 2],
    pub reach: f64,
    pub cos: f64,
    pub share: f64,
    pub kind: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Def {
    pub lines: Lines,
    pub lot_lidar: LotLidar,
    pub own_lidar: Measure,
    pub profile: Profile,
    pub imagery: Imagery,
    pub steps: Steps,
    pub areas: Areas,
    pub strip: Strip,
    pub marks: Marks,
    pub fusion: Fusion,
    pub guard_rail: GuardRail,
    pub kind: BTreeMap<String, Kind>,
    pub on_road: String,
    pub clip_min: f64,
    pub types: String,
    pub untyped: String,
    pub unknown: String,
    pub lot_probe: f64,
    pub hedge: Hedge,
    pub height_valid: [f64; 2],
    pub form_words: Vec<(String, Vec<String>)>,
    pub form_attrs: Vec<String>,
    pub material_words: Vec<(String, Vec<String>)>,
    pub material_attrs: Vec<String>,
    pub form_material: BTreeMap<String, String>,
    pub kind_form: BTreeMap<String, String>,
    pub form_kind: BTreeMap<String, String>,
    pub wall_kinds: String,
    pub open_forms: String,
    pub plinth_height: f64,
    /// source attributes kept on the barrier as they are stated (species, genus, ...)
    pub keep_attrs: Vec<String>,
    /// the kind a retaining wall seen in the ground's steps gets
    pub retaining_kind: String,
    /// cell of the masks the detectors test points against (m)
    pub mask_cell: f64,
}
