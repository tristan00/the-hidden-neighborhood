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
    pub kind: String,
    pub outline: Vec<[f64; 2]>,
    pub lumps: f64,
    pub lump_count: f64,
    pub leader: bool,
    pub limbs: usize,
    pub limb_reach: f64,
    pub limb_rise: f64,
    pub limb_share: f64,
    pub whorl: f64,
    pub whorl_branches: usize,
    pub droop: f64,
    pub tufts: f64,
    pub tufts_min: f64,
    pub tufts_max: f64,
    pub cards: usize,
    pub card: f64,
    pub card_width: f64,
    pub hang: bool,
    pub depth: f64,
    pub shade: f64,
    pub fronds: usize,
    pub blade: Vec<[f64; 3]>,
    pub width: f64,
    pub fan: f64,
    pub skirt: [f64; 2],
    pub arms: usize,
    pub arm_from: f64,
    pub arm_to: f64,
    pub dome: f64,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Def {
    pub trunk_sides: usize,
    pub limb_sides: usize,
    pub crown_sides: usize,
    pub trunk_unstated: f64,
    pub flare: [f64; 2],
    pub taper: f64,
    pub twig: f64,
    pub golden_angle: f64,
    pub r2: [f64; 2],
    pub leaf: BTreeMap<String, Rgb>,
    pub autumn: BTreeMap<String, Rgb>,
    pub blossom: BTreeMap<String, Rgb>,
    pub bark: BTreeMap<String, Rgb>,
    pub genus: BTreeMap<String, String>,
    pub leaf_shape: BTreeMap<String, String>,
    pub unstated: String,
    pub lod_mid_tufts: f64,
    pub lod_far_sides: usize,
    pub habit: BTreeMap<String, Habit>,
}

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

    pub fn habit(&self, t: &Tree) -> &Habit {
        self.genus.get(&t.genus).or(Some(&t.form)).and_then(|h| self.habit.get(h)).unwrap_or(&self.habit[&self.unstated])
    }

    pub fn foliage(&self, t: &Tree) -> String {
        match self.leaf_shape.get(&t.genus).or(self.leaf_shape.get(&t.leaf)).or(self.leaf_shape.get("broadleaved")) {
            Some(s) => format!("foliage/{s}"),
            None => "foliage".into(),
        }
    }
}

const UNSTATED: &str = "unstated";

#[derive(Clone, Copy, Debug)]
pub struct Season {
    pub leaf: f64,
    pub turn: f64,
    pub bloom: f64,
}

impl Season {
    pub const SUMMER: Season = Season { leaf: 1.0, turn: 0.0, bloom: 0.0 };
}

pub struct Foliage {
    pub share: f64,
    pub leaf: Rgb,
    pub turned: Option<(f64, Rgb)>,
}

impl Foliage {
    pub fn of(t: &Tree, d: &Def, s: Season) -> Foliage {
        let base_leaf = *d.leaf.get(&t.genus).or(d.leaf.get(&t.leaf)).unwrap_or(&d.leaf[UNSTATED]);
        let (sx, sy) = (t.p[0] + t.height * 3.7, t.p[1] + t.crown * 5.3);
        let h0 = ((sx * 12.9898 + sy * 78.233).sin() * 43758.5453).fract().abs();
        let h1 = ((sx * 39.3468 + sy * 11.1353).sin() * 24634.6345).fract().abs();
        let leaf = [
            (base_leaf[0] as f64 * (1.0 + 0.14 * (h0 - 0.5) + 0.10 * (h1 - 0.5))).clamp(0.0, 255.0).round() as u8,
            (base_leaf[1] as f64 * (1.0 + 0.12 * (h1 - 0.5))).clamp(0.0, 255.0).round() as u8,
            (base_leaf[2] as f64 * (1.0 - 0.08 * (h0 - 0.5) + 0.10 * (h1 - 0.5))).clamp(0.0, 255.0).round() as u8,
        ];
        let evergreen_genus = matches!(t.genus.as_str(), "Olea" | "Cupressus" | "Taxus" | "Pinus" | "Picea" | "Abies" | "Cedrus" | "Ilex");
        let deciduous = t.leaf_cycle == "deciduous" || (t.leaf_cycle.is_empty() && t.leaf == "broadleaved" && !evergreen_genus);
        let turned = if let (true, Some(c)) = (s.bloom > 0.0, d.blossom.get(&t.genus)) {
            Some((s.bloom.clamp(0.0, 1.0), *c))
        } else if deciduous && s.turn > 0.0 {
            let autumn = if let Some(&c) = d.autumn.get(&t.genus) {
                c
            } else {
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
