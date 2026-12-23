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
    pub from: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Finish {
    pub solid_brick_before: i32,
    pub solid_bond: String,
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

#[derive(Deserialize, Default)]
#[serde(deny_unknown_fields)]
pub struct When {
    pub class: Option<String>,
    #[serde(rename = "type")]
    pub kind: Option<String>,
    pub era: Option<String>,
    pub material: Option<String>,
    pub storeys: Option<[f64; 2]>,
    pub roof: Option<String>,
}

impl When {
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
    #[serde(default)]
    pub palette: Vec<Rgb>,
    pub colour: Rgb,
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
    pub front_only: Vec<String>,
    pub sill: f64,
    pub head: f64,
    pub window: f64,
    pub pane: f64,
    pub frame: String,
    pub fascia: f64,
    pub fascia_gap: f64,
    pub fascia_depth: f64,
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
    pub when: When,
    #[serde(default)]
    pub default_share: f64,
    #[serde(default)]
    pub shop_only: bool,
    #[serde(default)]
    pub max_per_building: usize,
    #[serde(default)]
    pub z_offset: f64,
    #[serde(default)]
    pub attr: Option<String>,
    #[serde(default)]
    pub opens: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Separation {
    #[serde(default)]
    pub when: When,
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

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Ornament {
    pub kind: String,
    #[serde(default)]
    pub when: When,
    pub anchor: String,
    #[serde(default)]
    pub spacing: f64,
    pub size: [f64; 3],
    #[serde(default)]
    pub party: bool,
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

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Rooms {
    pub probe: f64,
    pub blank: Vec<String>,
    pub small: BTreeMap<String, Sash>,
    #[serde(default)]
    pub raised_sill: BTreeMap<String, f64>,
    #[serde(default)]
    pub ajar_share: f64,
    #[serde(default)]
    pub open_share: f64,
    #[serde(default)]
    pub broken_share: f64,
    #[serde(default)]
    pub roof_vent_share: f64,
    #[serde(default)]
    pub soffit_vent_share: f64,
    #[serde(default)]
    pub open_door_share: f64,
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

pub const ANCHORS: &[&str] = &["upper_windows", "ground_windows", "windows", "doors", "front_doors", "street_run", "ground_street_run"];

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

    pub fn era(&self, year: Option<i32>) -> &str {
        let Some(y) = year else { return "unknown" };
        self.era.iter().find(|e| e.from.is_none_or(|a| y >= a) && e.to.is_none_or(|b| y <= b)).map_or("unknown", |e| e.name.as_str())
    }

    pub fn window(&self, b: &Building, material: &str, storeys: f64) -> &Window {
        let era = self.era(b.year);
        self.window
            .iter()
            .find(|w| w.when.matches(b, era, material, &b.roof, storeys))
            .unwrap_or_else(|| self.window.last().expect("checked when loaded"))
    }

    pub fn wall(&self, material: &str) -> &Wall {
        self.wall.get(material).unwrap_or(&self.wall["unknown"])
    }

    pub fn opening_share(&self, b: &Building, dist: f64) -> (f64, f64) {
        let row = self.separation.iter().find(|r| r.when.matches(b, self.era(b.year), &b.wall_material, &b.roof, b.levels)).expect("checked when loaded");
        let reach = row.steps.last().map_or(0.0, |s| s[0]);
        (row.steps.iter().find(|s| dist < s[0]).map_or(1.0, |s| s[1]), reach)
    }

    pub fn door(&self, kind: &str) -> &Door {
        self.door.get(kind).unwrap_or(&self.door["default"])
    }
}

pub fn hex(c: Rgb) -> String {
    format!("#{:02x}{:02x}{:02x}", c[0], c[1], c[2])
}
