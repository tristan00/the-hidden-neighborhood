//! Trees: one generator driven by a habit table (defs/render/trees.toml [habit]). The map's crown
//! form picks the habit (its genus first where the table names one: fan palms, agaves, saguaros);
//! every size is the tree's own: its height, crown diameter and crown base. A crown habit draws a
//! trunk tapering from its root flare to the crown base (to the top for a habit with a leader),
//! main limbs out to the envelope, conifer whorls where the habit has them, and foliage as tufts
//! of leaf cards spread over the crown envelope (its outline, lumped), inner tufts shaded; a palm
//! habit a trunk to the top and a rosette of fronds; a rosette habit (agave) leaves from the
//! ground; a column habit (saguaro) a stem with arms. The season (the render date's, `Season`):
//! a deciduous tree keeps the share of its cards it gives and shows its twigs; in autumn the share
//! it gives of a deciduous tree's tufts takes its genus's autumn colour, in spring that of a
//! flowering genus's tufts its blossom colour, patchily across the crown. Each stands on the
//! ground at its trunk.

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
    /// a column's top rounds off over this share of its height
    pub dome: f64,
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
    /// leaf colour by genus, else by the map's leaf type; `unstated` where it states neither
    pub leaf: BTreeMap<String, Rgb>,
    /// autumn colour by genus (a deciduous genus not listed browns: `default`)
    pub autumn: BTreeMap<String, Rgb>,
    /// blossom colour of flowering genera
    pub blossom: BTreeMap<String, Rgb>,
    /// bark colour by genus; `default` for the rest
    pub bark: BTreeMap<String, Rgb>,
    /// genus -> habit, where a genus has a habit of its own
    pub genus: BTreeMap<String, String>,
    /// the leaf's shape by genus, else by the map's leaf type: the foliage key's second part
    /// ("foliage/lobed"), each painted by the material table's leaf painter; a tree neither names
    /// is drawn with plain "foliage"
    pub leaf_shape: BTreeMap<String, String>,
    /// the habit for a form the map does not state, or the table lacks
    pub unstated: String,
    /// levels of detail: the share of tufts the mid level keeps (its cards larger by the inverse
    /// square root, the leaf area kept), and the far level's sides
    pub lod_mid_tufts: f64,
    pub lod_far_sides: usize,
    pub habit: BTreeMap<String, Habit>,
}

/// how much of a tree is drawn: everything, the mid level (main limbs, the crown's heart and fewer,
/// larger cards) or the far level (the trunk and the crown's envelope)
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, PartialOrd, Ord)]
pub enum Detail {
    Near,
    Mid,
    Far,
}

impl Def {
    pub fn load() -> Result<Def> {
        let d: Def = map::defs::load("render/trees")?;
        ensure!(d.habit.contains_key(&d.unstated) && d.leaf.contains_key(UNSTATED) && d.bark.contains_key("default") && d.autumn.contains_key("default"), "defs/render/trees.toml: needs [habit.{}], leaf.{UNSTATED}, bark.default and autumn.default", d.unstated);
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

    /// the material key a tree's leaves are drawn with: its genus's leaf shape, else its leaf type's,
    /// falling back to broadleaved oval cut-outs so unstated trees never render as opaque card quads
    pub fn foliage(&self, t: &Tree) -> String {
        match self.leaf_shape.get(&t.genus).or(self.leaf_shape.get(&t.leaf)).or(self.leaf_shape.get("broadleaved")) {
            Some(s) => format!("foliage/{s}"),
            None => "foliage".into(),
        }
    }
}

const UNSTATED: &str = "unstated";

/// the season the trees are drawn in (shares 0..1 of a tree's tufts): leaves a deciduous tree
/// carries, of those turned to its autumn colour, of a flowering tree's in blossom
#[derive(Clone, Copy, Debug)]
pub struct Season {
    pub leaf: f64,
    pub turn: f64,
    pub bloom: f64,
}

impl Season {
    /// full summer leaf, nothing turned or in flower
    pub const SUMMER: Season = Season { leaf: 1.0, turn: 0.0, bloom: 0.0 };
}

/// a tree's foliage in the season: its leaf share and the colour of a tuft by its place q (0..1)
pub struct Foliage {
    pub share: f64,
    pub leaf: Rgb,
    /// tufts with q under the share take this colour
    pub turned: Option<(f64, Rgb)>,
}

impl Foliage {
    pub fn of(t: &Tree, d: &Def, s: Season) -> Foliage {
        let base_leaf = *d.leaf.get(&t.genus).or(d.leaf.get(&t.leaf)).unwrap_or(&d.leaf[UNSTATED]);
        // subtle deterministic per-tree foliage tone/hue variation (mixes position and dimensions so
        // both placed trees and origin-instanced flora models vary naturally across a stand)
        let (sx, sy) = (t.p[0] + t.height * 3.7, t.p[1] + t.crown * 5.3);
        let h0 = ((sx * 12.9898 + sy * 78.233).sin() * 43758.5453).fract().abs();
        let h1 = ((sx * 39.3468 + sy * 11.1353).sin() * 24634.6345).fract().abs();
        let leaf = [
            (base_leaf[0] as f64 * (1.0 + 0.14 * (h0 - 0.5) + 0.10 * (h1 - 0.5))).clamp(0.0, 255.0).round() as u8,
            (base_leaf[1] as f64 * (1.0 + 0.12 * (h1 - 0.5))).clamp(0.0, 255.0).round() as u8,
            (base_leaf[2] as f64 * (1.0 - 0.08 * (h0 - 0.5) + 0.10 * (h1 - 0.5))).clamp(0.0, 255.0).round() as u8,
        ];
        // temperate broadleaves with unstated leaf_cycle still respond to climate-driven autumn/winter
        let evergreen_genus = matches!(t.genus.as_str(), "Olea" | "Cupressus" | "Taxus" | "Pinus" | "Picea" | "Abies" | "Cedrus" | "Ilex");
        let deciduous = t.leaf_cycle == "deciduous" || (t.leaf_cycle.is_empty() && t.leaf == "broadleaved" && !evergreen_genus);
        let turned = if let (true, Some(c)) = (s.bloom > 0.0, d.blossom.get(&t.genus)) {
            Some((s.bloom.clamp(0.0, 1.0), *c))
        } else if deciduous && s.turn > 0.0 {
            let autumn = if let Some(&c) = d.autumn.get(&t.genus) {
                c
            } else {
                // varied temperate autumn canopy palette (ochre, golden, amber, russet) when genus is unstated
                let palette = [d.autumn["default"], [195, 145, 48], [178, 92, 38], [206, 168, 56], [156, 82, 42]];
                palette[(h0 * palette.len() as f64) as usize % palette.len()]
            };
            Some((s.turn.clamp(0.0, 1.0), autumn))
        } else {
            None
        };
        Foliage { share: if deciduous { s.leaf.clamp(0.0, 1.0) } else { 1.0 }, leaf, turned }
    }
    pub fn colour(&self, q: f64) -> Rgb {
        match self.turned {
            Some((share, c)) if q < share => c,
            _ => self.leaf,
        }
    }
}

pub fn draw(b: &mut Builder, map: &Map, season: Season) -> Result<()> {
    use rayon::prelude::*;
    let d = Def::load()?;
    let ground = b.ground().cloned();
    let batches: Vec<Vec<render_kit::Piece>> = map
        .trees
        .par_chunks(32)
        .map(|slice| {
            let mut lb = Builder::new(ground.clone());
            for t in slice {
                if t.height <= 0.0 {
                    continue;
                }
                lb.stand(ground.as_ref().map(|g| g.at(t.p)));
                one(&mut lb, t, &d, season, Detail::Near);
            }
            lb.stand(None);
            lb.finish()
        })
        .collect();
    for pieces in batches {
        for p in pieces {
            b.add(p);
        }
    }
    Ok(())
}

/// one tree at a level of detail, standing where the builder stands it. Palms, rosettes and
/// columns are few and cheap: they are drawn whole at every level
pub fn one(b: &mut Builder, t: &Tree, d: &Def, season: Season, detail: Detail) {
    let h = d.habit(t);
    let bark = Paint::new("bark", *d.bark.get(&t.genus).unwrap_or(&d.bark["default"]));
    let f = Foliage::of(t, d, season);
    let leaves = f.leaf;
    let r = if t.trunk > 0.0 { t.trunk / 2.0 } else { d.trunk_unstated };
    match h.kind.as_str() {
        "palm" => rosette::palm(b, t, h, d, r, &bark, leaves),
        "rosette" => rosette::agave(b, t, h, d, leaves),
        "column" => rosette::column(b, t, h, d, r, leaves),
        _ => match detail {
            Detail::Far => crown::far(b, t, h, d, r, &bark, &f),
            _ => crown::tree(b, t, h, d, r, &bark, &f, detail),
        },
    }
}
