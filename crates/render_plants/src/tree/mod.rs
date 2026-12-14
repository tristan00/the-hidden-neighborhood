//! Trees: one generator driven by a habit table (defs/render/trees.toml [habit]). The map's crown
//! form picks the habit (its genus first where the table names one: fan palms, agaves, saguaros);
//! every size is the tree's own: its height, crown diameter and crown base. A crown habit draws a
//! trunk tapering from its root flare to the crown base (to the top for a habit with a leader),
//! main limbs out to the envelope, conifer whorls where the habit has them, and foliage as tufts
//! of leaf cards spread over the crown envelope (its outline, lumped), inner tufts shaded; a palm
//! habit a trunk to the top and a rosette of fronds; a rosette habit (agave) leaves from the
//! ground; a column habit (saguaro) a stem with arms. Leaf-off: a deciduous tree keeps the share
//! of its cards the season gives, and shows its twigs. Each stands on the ground at its trunk.

mod crown;
mod rosette;

use anyhow::{ensure, Result};
use map::schema::{Map, Tree};
use render_kit::{Builder, Paint, Rgb};
use serde::Deserialize;
use std::collections::BTreeMap;

#[derive(Deserialize, Clone, Default)]
#[serde(deny_unknown_fields, default)]
pub struct Habit {
    /// crown (an envelope of leaf cards), palm, rosette or column
    pub kind: String,
    /// the crown's outline: [height up the crown 0..1, radius as a share of half the crown]
    pub outline: Vec<[f64; 2]>,
    /// the envelope's radius varies by this share round and up the crown (its lumps), with this many
    /// lumps round it
    pub lumps: f64,
    pub lump_count: f64,
    /// the trunk continues to the top (a leader); else it forks at the crown base
    pub leader: bool,
    /// main limbs from the fork, reaching this share of the envelope's radius at this share up
    pub limbs: usize,
    pub limb_reach: f64,
    pub limb_rise: f64,
    /// a limb's radius as a share of the trunk's
    pub limb_share: f64,
    /// conifer whorls: branches in rings this far apart (m), this many a ring, drooping by this share
    /// of their length
    pub whorl: f64,
    pub whorl_branches: usize,
    pub droop: f64,
    /// leaf tufts per square metre of envelope, at least and at most so many a tree
    pub tufts: f64,
    pub tufts_min: f64,
    pub tufts_max: f64,
    /// leaf cards a tuft, each this long (m) and this wide a share of its length
    pub cards: usize,
    pub card: f64,
    pub card_width: f64,
    /// cards hang (a weeping habit): long side down
    pub hang: bool,
    /// tufts lie between this share of the envelope's radius and the envelope
    pub depth: f64,
    /// the innermost tufts are shaded to this share of the leaf colour
    pub shade: f64,
    /// palms and rosettes: fronds or leaves, their midrib ([out share, height in radii, width
    /// share]) and width as a share of their length
    pub fronds: usize,
    pub blade: Vec<[f64; 3]>,
    pub width: f64,
    /// a fan at each frond's tip: corners and its radius as a share of the crown radius
    pub fan: f64,
    /// dead fronds hanging under the crown (a skirt): down this share of the height, out this share
    /// of the crown radius at the top
    pub skirt: [f64; 2],
    /// columns: arms (count), from this share up, rising to this share
    pub arms: usize,
    pub arm_from: f64,
    pub arm_to: f64,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Def {
    pub trunk_sides: usize,
    pub limb_sides: usize,
    pub crown_sides: usize,
    /// the trunk's radius where the map states no diameter: a marker, not a measurement
    pub trunk_unstated: f64,
    /// the root flare: the foot is this much wider than the trunk, up to this share of its height
    pub flare: [f64; 2],
    /// the trunk's radius at its top as a share of its foot's
    pub taper: f64,
    /// a twig's radius (m), drawn to each tuft when a deciduous tree is out of leaf
    pub twig: f64,
    /// the divergence angle between successive tufts (radians) and the R2 sequence's steps
    pub golden_angle: f64,
    pub r2: [f64; 2],
    /// leaf colour by the map's leaf type; `unstated` where it states none
    pub leaf: BTreeMap<String, Rgb>,
    /// bark colour by genus; `default` for the rest
    pub bark: BTreeMap<String, Rgb>,
    /// genus -> habit, where a genus has a habit of its own
    pub genus: BTreeMap<String, String>,
    /// the habit for a form the map does not state, or the table lacks
    pub unstated: String,
    pub habit: BTreeMap<String, Habit>,
}

impl Def {
    pub fn load() -> Result<Def> {
        let d: Def = map::defs::load("render/trees")?;
        ensure!(d.habit.contains_key(&d.unstated) && d.leaf.contains_key(UNSTATED) && d.bark.contains_key("default"), "defs/render/trees.toml: needs [habit.{}], leaf.{UNSTATED} and bark.default", d.unstated);
        for (name, h) in &d.habit {
            ensure!(["crown", "palm", "rosette", "column"].contains(&h.kind.as_str()), "defs/render/trees.toml: [habit.{name}] kind {}", h.kind);
            ensure!(h.kind != "crown" || (h.outline.len() >= 2 && h.outline.windows(2).all(|w| w[1][0] > w[0][0])), "defs/render/trees.toml: [habit.{name}] outline needs points of rising t");
            ensure!(h.kind != "palm" && h.kind != "rosette" || h.blade.len() >= 2, "defs/render/trees.toml: [habit.{name}] blade needs two points or more");
        }
        for h in d.genus.values() {
            ensure!(d.habit.contains_key(h), "defs/render/trees.toml: genus names habit {h}, which has no row");
        }
        Ok(d)
    }

    /// the habit a tree is drawn by
    pub fn habit(&self, t: &Tree) -> &Habit {
        self.genus.get(&t.genus).or(Some(&t.form)).and_then(|h| self.habit.get(h)).unwrap_or(&self.habit[&self.unstated])
    }
}

const UNSTATED: &str = "unstated";

/// how much of a tree's leaves it carries: 1 in leaf; a deciduous tree keeps `leaf` of them
pub fn leaf_share(t: &Tree, leaf: f64) -> f64 {
    if t.leaf_cycle == "deciduous" {
        leaf.clamp(0.0, 1.0)
    } else {
        1.0
    }
}

pub fn draw(b: &mut Builder, map: &Map, leaf: f64) -> Result<()> {
    let d = Def::load()?;
    for t in &map.trees {
        if t.height <= 0.0 {
            continue;
        }
        b.stand(b.ground().map(|g| g.at(t.p)));
        let h = d.habit(t);
        let bark = Paint::new("bark", *d.bark.get(&t.genus).unwrap_or(&d.bark["default"]));
        let leaves = *d.leaf.get(&t.leaf).unwrap_or(&d.leaf[UNSTATED]);
        let r = if t.trunk > 0.0 { t.trunk / 2.0 } else { d.trunk_unstated };
        match h.kind.as_str() {
            "palm" => rosette::palm(b, t, h, &d, r, &bark, leaves),
            "rosette" => rosette::agave(b, t, h, &d, leaves),
            "column" => rosette::column(b, t, h, &d, r, leaves),
            _ => crown::tree(b, t, h, &d, r, &bark, leaves, leaf_share(t, leaf)),
        }
    }
    b.stand(None);
    Ok(())
}
