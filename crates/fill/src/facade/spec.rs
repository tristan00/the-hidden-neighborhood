//! The facade table (defs/fill/facade.toml): window rows keyed on what is observed of a building,
//! how openings sit in each wall material, frames, doors, shop fronts, steps, gutters, dormers and
//! the kinds filled at a measured share. Checked when loaded.

use anyhow::{bail, ensure, Result};
use map::schema::Building;
use serde::Deserialize;
use std::collections::BTreeMap;

pub type Rgb = [u8; 3];

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Neighbour {
    pub party: f64,
    pub door_clearance: f64,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Storey {
    pub least: f64,
    pub head_room: f64,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Floor {
    /// the definition file whose [class] table holds each class's plinth
    pub from: String,
    /// a filled floor raised more than this (m) over its class's plinth stands on piers, not a
    /// solid plinth wall (BLD72)
    pub piers_over: f64,
}

/// a wall's finish where no source states it (VIS-108, facade.toml [finish])
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Finish {
    /// brick walls built before this year are solid, laid in this bond
    pub solid_brick_before: i32,
    pub solid_bond: String,
    /// stone walls of at least this many storeys are dressed (ashlar, the stone material's own
    /// texture); lower ones of rubble
    pub ashlar_levels: f64,
    pub rubble: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Roof {
    pub overhang: f64,
    pub gable_forms: Vec<String>,
    pub no_eaves: Vec<String>,
    pub courtyard_width: f64,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Era {
    pub name: String,
    #[serde(default)]
    pub from: Option<i32>,
    #[serde(default)]
    pub to: Option<i32>,
}

/// what a window row is matched on: each a "|"-separated list (storeys a range)
#[derive(Deserialize, Default)]
#[serde(deny_unknown_fields)]
pub struct When {
    pub class: Option<String>,
    #[serde(rename = "type")]
    pub kind: Option<String>,
    pub era: Option<String>,
    pub material: Option<String>,
    pub storeys: Option<[f64; 2]>,
    /// roof forms (ornament rows)
    pub roof: Option<String>,
}

impl When {
    /// every key given matches the building (with its era, wall material and storeys laid)
    pub fn matches(&self, b: &Building, era: &str, material: &str, roof: &str, storeys: f64) -> bool {
        let is = |list: &Option<String>, v: &str| list.as_ref().is_none_or(|l| l.split('|').any(|x| x == v));
        is(&self.class, &b.class) && is(&self.kind, &b.kind) && is(&self.era, era) && is(&self.material, material) && is(&self.roof, roof) && self.storeys.is_none_or(|[a, z]| storeys >= a && storeys <= z)
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Window {
    #[serde(default)]
    pub when: When,
    pub bay: f64,
    pub width: f64,
    pub height: f64,
    pub sill: f64,
    pub panes: [u32; 2],
    pub frame: String,
    #[serde(default)]
    pub strip: bool,
    #[serde(default)]
    pub full: bool,
    /// open bays, not glazed (a parking deck's)
    #[serde(default)]
    pub open: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Wall {
    pub reveal: f64,
    pub head: String,
    pub sill: String,
    pub trim: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Door {
    pub leaf: String,
    pub panels: [u32; 2],
    pub colour: Rgb,
    /// its sill over the ground outside (m); absent: at the ground floor
    #[serde(default)]
    pub sill: Option<f64>,
}

#[derive(Deserialize, Clone)]
#[serde(deny_unknown_fields)]
pub struct AddedDoor {
    pub width: f64,
    pub height: f64,
    pub kind: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Shopfront {
    pub doors: Vec<String>,
    /// classes whose ground storey has windows only on runs holding a door
    pub front_only: Vec<String>,
    pub sill: f64,
    pub head: f64,
    pub window: f64,
    pub pane: f64,
    pub frame: String,
    pub fascia: f64,
    pub fascia_gap: f64,
    pub fascia_depth: f64,
    /// a stated brand colour is drawn this share of the way to its grey (a painted board, not a
    /// logo); with none stated a board takes a colour of `sign_palette`, picked by the name
    pub sign_mute: f64,
    pub sign_palette: Vec<[u8; 3]>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Steps {
    pub riser: f64,
    pub tread: f64,
    pub landing: f64,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Gutter {
    pub size: f64,
    pub pipe: f64,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Dormer {
    pub cheek: f64,
    pub cap: f64,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Share {
    pub kind: String,
    pub anchor: String,
    pub size: [f64; 3],
    #[serde(default)]
    pub attr: Option<String>,
    /// the window at the anchor becomes a door with this leaf (a balcony's French door)
    #[serde(default)]
    pub opens: Option<String>,
}

/// the share of a wall's area that may be openings by its fire separation distance
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Separation {
    #[serde(default)]
    pub when: When,
    /// [under this distance (m), share]; at or past the last, no limit
    pub steps: Vec<[f64; 2]>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Exits {
    pub classes: Vec<String>,
    pub eras: Vec<String>,
    pub single_units: f64,
    pub single_storeys: f64,
    pub apart: f64,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BackDoor {
    pub classes: Vec<String>,
    pub kind: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Industrial {
    pub classes: Vec<String>,
    pub door: AddedDoor,
    pub dock_area: f64,
    pub dock_spacing: f64,
    pub bollard: [f64; 2],
    pub bollard_colour: Rgb,
    pub bumper: [f64; 3],
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Vestibule {
    pub classes: Vec<String>,
    pub area: f64,
    pub depth: f64,
}

/// detail on the walls and eaves by what is observed of a building
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Ornament {
    pub kind: String,
    #[serde(default)]
    pub when: When,
    /// eave (points along eave runs every `spacing`), top (each edge at the eave or roof edge),
    /// floors (each edge at each upper floor line), ground (each edge over the ground storey),
    /// corners (each run's first corner), frame_bays (points every `spacing` on each run)
    pub anchor: String,
    #[serde(default)]
    pub spacing: f64,
    /// [width (0: the edge's length), depth out, height (0: the anchor's span)]
    pub size: [f64; 3],
    /// on runs against a neighbour too (a parapet stands on a party wall)
    #[serde(default)]
    pub party: bool,
    /// over the wall's top, inside its line (a parapet), not under it
    #[serde(default)]
    pub above: bool,
}

pub const ORNAMENT_ANCHORS: &[&str] = &["eave", "top", "floors", "ground", "corners", "frame_bays"];

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Sash {
    pub width: f64,
    pub height: f64,
}

/// windows by the rooms behind them
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Rooms {
    pub probe: f64,
    pub blank: Vec<String>,
    pub small: BTreeMap<String, Sash>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Spec {
    pub pier: f64,
    pub run_turn: f64,
    pub neighbour: Neighbour,
    pub storey: Storey,
    pub floor: Floor,
    pub roof: Roof,
    pub era: Vec<Era>,
    pub window: Vec<Window>,
    pub wall: BTreeMap<String, Wall>,
    pub frame: BTreeMap<String, Rgb>,
    pub door: BTreeMap<String, Door>,
    pub added_door: BTreeMap<String, AddedDoor>,
    pub shopfront: Shopfront,
    pub finish: Finish,
    pub steps: Steps,
    pub gutter: Gutter,
    pub dormer: Dormer,
    pub share: Vec<Share>,
    pub separation: Vec<Separation>,
    pub exits: Exits,
    pub back_door: BackDoor,
    pub industrial: Industrial,
    pub vestibule: Vestibule,
    pub ornament: Vec<Ornament>,
    pub rooms: Rooms,
}

pub const ANCHORS: &[&str] = &["upper_windows", "windows", "doors", "street_run"];

impl Spec {
    pub fn load() -> Result<Spec> {
        let s: Spec = map::defs::load("fill/facade")?;
        let f = "defs/fill/facade.toml";
        ensure!(s.window.last().is_some_and(|w| w.when.class.is_none() && w.when.kind.is_none() && w.when.era.is_none() && w.when.material.is_none() && w.when.storeys.is_none()), "{f}: the last [[window]] row matches every building (no `when`)");
        for w in &s.window {
            ensure!(w.bay > 0.0 && w.width > 0.0 && w.height > 0.0 && w.panes[0] >= 1 && w.panes[1] >= 1, "{f}: a [[window]] row has a size or pane count of zero");
            ensure!(s.frame.contains_key(&w.frame), "{f}: frame {} is not in [frame]", w.frame);
            if let Some(e) = &w.when.era {
                for name in e.split('|') {
                    ensure!(name == "unknown" || s.era.iter().any(|x| x.name == name), "{f}: era {name} is not an [[era]]");
                }
            }
        }
        ensure!(s.wall.contains_key("unknown"), "{f}: [wall] needs an unknown row (no source states the wall)");
        ensure!(s.door.contains_key("default") && s.added_door.contains_key("default"), "{f}: [door] and [added_door] need a default row");
        ensure!(s.frame.contains_key(&s.shopfront.frame), "{f}: the shop front's frame is not in [frame]");
        for o in &s.ornament {
            ensure!(ORNAMENT_ANCHORS.contains(&o.anchor.as_str()), "{f}: [[ornament]] {} anchor {} is not one of {ORNAMENT_ANCHORS:?}", o.kind, o.anchor);
            ensure!(!matches!(o.anchor.as_str(), "eave" | "frame_bays") || o.spacing > 0.0, "{f}: [[ornament]] {} needs a spacing", o.kind);
        }
        ensure!(s.separation.last().is_some_and(|x| x.when.class.is_none()), "{f}: the last [[separation]] row matches every building");
        for sh in &s.share {
            if !ANCHORS.contains(&sh.anchor.as_str()) {
                bail!("{f}: [[share]] {} anchor {} is not one of {ANCHORS:?}", sh.kind, sh.anchor);
            }
        }
        Ok(s)
    }

    /// the era of a year (or "unknown")
    pub fn era(&self, year: Option<i32>) -> &str {
        let Some(y) = year else { return "unknown" };
        self.era.iter().find(|e| e.from.is_none_or(|a| y >= a) && e.to.is_none_or(|b| y <= b)).map_or("unknown", |e| e.name.as_str())
    }

    /// the window row for a building (with the storeys laid)
    pub fn window(&self, b: &Building, material: &str, storeys: f64) -> &Window {
        let era = self.era(b.year);
        self.window
            .iter()
            .find(|w| w.when.matches(b, era, material, &b.roof, storeys))
            .unwrap_or_else(|| self.window.last().expect("checked when loaded"))
    }

    /// how openings sit in a wall material (the unknown row for a material not listed)
    pub fn wall(&self, material: &str) -> &Wall {
        self.wall.get(material).unwrap_or(&self.wall["unknown"])
    }

    /// the share of a wall that may be openings at a fire separation distance (1: no limit), and
    /// the distance past which there is no limit
    pub fn opening_share(&self, b: &Building, dist: f64) -> (f64, f64) {
        let row = self.separation.iter().find(|r| r.when.matches(b, self.era(b.year), &b.wall_material, &b.roof, b.levels)).expect("checked when loaded");
        let reach = row.steps.last().map_or(0.0, |s| s[0]);
        (row.steps.iter().find(|s| dist < s[0]).map_or(1.0, |s| s[1]), reach)
    }

    pub fn door(&self, kind: &str) -> &Door {
        self.door.get(kind).unwrap_or(&self.door["default"])
    }
}

/// a colour as the map writes it in an attribute
pub fn hex(c: Rgb) -> String {
    format!("#{:02x}{:02x}{:02x}", c[0], c[1], c[2])
}
