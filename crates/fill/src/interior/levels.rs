//! fill/interior/levels: the levels inside each building, bottom to top: a basement (where stated,
//! or by the share of the place's buildings of its class that state one) or a crawlspace (under a
//! ground floor raised over the ground), the storeys between the ground floor and the eave, storeys
//! in the roof where stated, else an attic where the roof rises enough. Each level's floor is where
//! the building's volume reaches it (its mapped parts, else its outline), inside the outer walls.
//! Values: defs/fill/interior/levels.toml.

use crate::Ctx;
use anyhow::Result;
use geo::MultiPolygon;
use map::gx;
use map::layers::{Interior, Level};
use map::schema::Building;
use serde::Deserialize;
use std::collections::BTreeMap;

pub const NAME: &str = "interior/levels";

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Def {
    pub no_interior: Vec<String>,
    pub wall: BTreeMap<String, f64>,
    pub slab: f64,
    pub min_clear: f64,
    pub basement_clear: f64,
    pub crawl_min: f64,
    pub attic_min: f64,
    pub min_width: f64,
    pub miter_min_angle: f64,
    pub basement_min_samples: usize,
    /// cited shares of houses with a basement, by the countries their sources cover
    pub basement_default: Vec<crate::common::Cited>,
    /// the classes the default speaks for
    pub basement_default_for: Vec<String>,
}

impl Def {
    pub fn load() -> Result<Def> {
        map::defs::load("fill/interior/levels")
    }

    /// the outer wall's thickness for a wall material
    pub fn wall_of(&self, material: &str) -> f64 {
        self.wall.get(material).or(self.wall.get("default")).copied().unwrap_or_default()
    }
}

/// a piece of a building's volume: its outline and heights over the ground
struct Volume {
    poly: MultiPolygon,
    base: f64,
    eave: f64,
    ridge: f64,
}

fn volumes(b: &Building) -> Vec<Volume> {
    if b.parts.is_empty() {
        return vec![Volume { poly: gx::poly_of(&b.rings), base: b.base, eave: b.eave, ridge: b.ridge.max(b.eave) }];
    }
    b.parts.iter().map(|p| Volume { poly: gx::poly_of(&p.rings), base: p.base, eave: p.eave, ridge: p.ridge.max(p.eave) }).collect()
}

/// the storeys a building's walls hold, and each one's height floor to floor
pub fn storeys(walls: f64, stated: f64, d: &Def) -> (usize, f64) {
    let n = stated.round().max(1.0) as usize;
    let fit = ((walls / (d.min_clear + d.slab)).floor() as usize).max(1);
    let n = n.min(fit);
    (n, walls / n as f64)
}

/// the share of a class's buildings with a basement, measured in the place where enough state it
fn basement_shares(c: &mut Ctx, d: &Def) -> BTreeMap<String, f64> {
    let mut n: BTreeMap<String, (usize, usize)> = BTreeMap::new();
    for b in &c.map.buildings {
        if let Some(u) = b.levels_underground {
            let e = n.entry(b.class.clone()).or_default();
            e.0 += 1;
            e.1 += (u >= 1.0) as usize;
        }
    }
    let mut out = BTreeMap::new();
    for (class, (stating, with)) in n {
        if stating >= d.basement_min_samples {
            let s = with as f64 / stating as f64;
            c.ledger.param(&format!("interior.basement_share.{class}"), serde_json::json!(s), true, stating);
            out.insert(class, s);
        }
    }
    out
}

/// the floor of a level: the volumes reaching from `lo` to `hi` (heights over the ground), inside
/// the outer walls, without slivers
fn floor(vs: &[Volume], lo: f64, hi: f64, top: impl Fn(&Volume) -> f64, wall: f64, d: &Def) -> MultiPolygon {
    let reach: Vec<MultiPolygon> = vs.iter().filter(|v| v.base <= lo && top(v) >= hi).map(|v| v.poly.clone()).collect();
    let all = gx::union_all(&reach);
    if all.0.is_empty() {
        return all;
    }
    let inner = offset(&all, -wall, d);
    // opened (shrunk and grown back) so parts narrower than a room drop out, clipped back to
    // `inner` so mitred corners never shoot past the outer walls
    let opened = offset(&offset(&inner, -d.min_width / 2.0, d), d.min_width / 2.0, d);
    let clean_opened = gx::clean(gx::inter(&opened, &inner));
    // if opening by full habitable room width severs a narrow corridor/waist connecting two wings
    // of a single building (or erases the whole floor), use a corridor-width opening instead
    if clean_opened.0.len() > inner.0.len() || (clean_opened.0.is_empty() && !inner.0.is_empty()) {
        let half_corr = (d.min_width * 0.25).max(wall);
        let soft = offset(&offset(&inner, -half_corr, d), half_corr, d);
        let clean_soft = gx::clean(gx::inter(&soft, &inner));
        if !clean_soft.0.is_empty() && clean_soft.0.len() <= clean_opened.0.len() {
            return clean_soft;
        }
    }
    clean_opened
}

/// a floor grown (shrunk when negative) by `by`, its corners kept sharp (mitred) down to the
/// definitions' least corner angle, sharper ones cut off
fn offset(m: &MultiPolygon, by: f64, d: &Def) -> MultiPolygon {
    use geo::algorithm::buffer::{BufferStyle, LineJoin};
    use geo::Buffer;
    if m.0.is_empty() {
        return m.clone();
    }
    gx::clean(m.buffer_with_style(BufferStyle::new(by).line_join(LineJoin::Miter(d.miter_min_angle))))
}

pub fn run(c: &mut Ctx) -> Result<()> {
    let d = Def::load()?;
    let classes = map::defs::raw("concepts/building")?;
    let plinth = |class: &str| -> f64 {
        let t = classes.get("class");
        let k = t.and_then(|t| t.get(class)).or_else(|| t.and_then(|t| t.get("other")));
        k.and_then(|k| k.get("plinth")).and_then(|v| v.as_float()).unwrap_or_default()
    };
    use rayon::prelude::*;
    let shares = basement_shares(c, &d);
    let default_share = crate::common::measured_or(c, "fill/interior/levels basement share", None, 0, d.basement_min_samples, &d.basement_default).unwrap_or(0.0);
    let results: Vec<(Option<Interior>, usize, usize, usize, usize, usize)> = c
        .map
        .buildings
        .par_iter()
        .enumerate()
        .map(|(bi, b)| {
            if d.no_interior.contains(&b.kind) {
                return (None, 0, 0, 0, 0, 0);
            }
            let vs = volumes(b);
            let wall = d.wall_of(&b.wall_material);
            let ground = b.floor.unwrap_or_else(|| plinth(&b.class));
            // walls lower than the building's storeys over the ground floor: upper storeys reach
            // into the pitched roof (knee-wall / storey-and-a-half), as far as the ridge lets them
            let want = b.levels.round().max(1.0);
            let eave = b.eave.max((b.base + ground + want * (d.min_clear + d.slab)).min(b.ridge));
            let (n, h) = storeys(eave - b.base - ground, b.levels, &d);
            if h <= d.slab {
                return (None, 0, 0, 0, 0, 1);
            }
            let (mut basements, mut crawls, mut attics, mut roof_storeys) = (0, 0, 0, 0);
            let mut levels: Vec<Level> = vec![];
            let level = |kind: &str, z: f64, height: f64, outline: &MultiPolygon| Level { kind: kind.into(), z, height, outline: gx::rings_of(outline), filled_by: NAME.into(), ..Default::default() };
            let whole = floor(&vs, f64::INFINITY, f64::NEG_INFINITY, |v| v.eave, wall, &d);
            // below the ground floor
            let underground = b.levels_underground.map(|u| u.round() as usize).unwrap_or_else(|| {
                let share = shares.get(&b.class).copied().unwrap_or(if d.basement_default_for.contains(&b.class) { default_share } else { 0.0 });
                (crate::interior::draw(b, "basement") < share) as usize
            });
            if underground > 0 {
                for k in (1..=underground).rev() {
                    levels.push(level("basement", ground - k as f64 * (d.basement_clear + d.slab), d.basement_clear, &whole));
                }
                basements += 1;
            } else if ground >= d.crawl_min {
                levels.push(level("crawlspace", 0.0, ground - d.slab, &whole));
                crawls += 1;
            }
            // storeys: where the volume reaches at least half a storey over the floor
            for i in 0..n {
                let z = ground + i as f64 * h;
                let f = floor(&vs, b.base + z, b.base + z + h / 2.0, |v| v.eave.max(eave.min(v.ridge)), wall, &d);
                if !f.0.is_empty() {
                    levels.push(level("storey", z, h - d.slab, &f));
                }
            }
            // in the roof: stated roof storeys, else an attic where the roof rises enough
            let top = ground + n as f64 * h;
            let rise = b.ridge - eave;
            let rl = b.roof_levels.map(|r| r.round() as usize).unwrap_or(0);
            if rl > 0 && rise > 0.0 {
                let rh = rise / rl as f64;
                for i in 0..rl {
                    let z = top + i as f64 * rh;
                    let f = floor(&vs, b.base + z, b.base + z + d.attic_min, |v| v.ridge, wall, &d);
                    if !f.0.is_empty() && rh - d.slab >= d.attic_min {
                        levels.push(level("storey", z, rh - d.slab, &f));
                        roof_storeys += 1;
                    }
                }
            } else if rise - d.slab >= d.attic_min {
                let f = floor(&vs, b.base + top, b.base + top + d.attic_min, |v| v.ridge, wall, &d);
                if !f.0.is_empty() {
                    levels.push(level("attic", top, rise - d.slab, &f));
                    attics += 1;
                }
            }
            if !levels.iter().any(|l| l.kind == "storey") {
                return (None, basements, crawls, attics, roof_storeys, 1);
            }
            (Some(Interior { building: bi, levels, filled_by: NAME.into() }), basements, crawls, attics, roof_storeys, 0)
        })
        .collect();
    let mut out = Vec::with_capacity(results.len());
    let (mut basements, mut crawls, mut attics, mut roof_storeys, mut none) = (0, 0, 0, 0, 0);
    for (it, b, cr, a, rs, no) in results {
        basements += b;
        crawls += cr;
        attics += a;
        roof_storeys += rs;
        none += no;
        if let Some(it) = it {
            out.push(it);
        }
    }
    c.ledger.infer("interiors: buildings given levels (fill/interior/levels)", out.len());
    c.ledger.infer("interiors: basements", basements);
    c.ledger.infer("interiors: crawlspaces under a raised ground floor", crawls);
    c.ledger.infer("interiors: attics", attics);
    c.ledger.infer("interiors: storeys in the roof (stated)", roof_storeys);
    if none > 0 {
        c.ledger.gap("interiors: buildings whose floor is too narrow for a storey inside the outer walls", format!("{none}"));
    }
    c.map.interiors = out;
    Ok(())
}
