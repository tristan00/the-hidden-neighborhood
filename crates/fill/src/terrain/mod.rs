mod grade;
mod retain;
#[cfg(test)]
mod tests;

use crate::Ctx;
use anyhow::Result;
use map::gx::{self, P};
use map::schema::{Map, Terrain};
use serde::Deserialize;

pub use retain::masonry_wall_material;
use grade::grade_and_retain;
use retain::{filter_dem_spikes, retaining_wall_cuts};

pub const NAME: &str = "terrain";

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Def {
    pub max_grade: f64,
    pub junction_grade: f64,
    pub max_ground_slope: f64,
    pub node_snap: f64,
    pub blend_dist: f64,
    pub grade_iters: usize,
    pub blend_iters: usize,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct Stage3Bounds {
    dem_step_max_m: f64,
    retaining_wall_reach_m: f64,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct VerifyBounds {
    stage3: Stage3Bounds,
}

fn continuity_bounds() -> (f64, f64) {
    if let Ok(v) = map::defs::load::<VerifyBounds>("verify") {
        let step = if v.stage3.dem_step_max_m > 0.0 { v.stage3.dem_step_max_m } else { 1.5 };
        let reach = if v.stage3.retaining_wall_reach_m > 0.0 { v.stage3.retaining_wall_reach_m } else { 3.5 };
        return (step, reach);
    }
    (1.5, 3.5)
}

fn effective_step_limit(d: &Def, cell: f64) -> f64 {
    let (dem_step_max_m, _) = continuity_bounds();
    (d.max_ground_slope * cell).min(dem_step_max_m * 0.96)
}

impl Def {
    pub fn load() -> Result<Def> {
        map::defs::load("fill/terrain")
    }
}

pub fn run(c: &mut Ctx) -> Result<()> {
    if let Some(tr) = c.map.terrain.as_mut() {
        tr.sanitize();
    }
    let Some(cell) = c.map.terrain.as_ref().map(|t| t.cell) else {
        return Ok(());
    };
    let pixel_m = c.ledger.params.get("terrain.pixel_m").and_then(|p| p.value.as_f64()).unwrap_or(cell);
    let fine = pixel_m <= cell;
    let mut d = Def::load()?;
    if fine {
        d.blend_dist = d.blend_dist.min(10.0);
    }
    let rail_grade = d.max_grade.min(0.08);
    let decks = rail_profiles(c.map, rail_grade);
    let obs_cuts = retaining_wall_cuts(c.map);
    let step_lim = effective_step_limit(&d, cell);
    let despiked = filter_dem_spikes(c.map, step_lim, &[], &obs_cuts);
    if despiked > 0 {
        c.ledger.infer("terrain: steep DEM embankment spikes filtered (fill/terrain)", despiked);
    }
    let (graded, synth_walls, fixed_mats, terraced) = grade_and_retain(true, c.map, &d);
    if synth_walls > 0 {
        c.ledger.infer("terrain: cut-bank retaining walls synthesized on steep DEM transitions (fill/terrain)", synth_walls);
        crate::signals::record_provenance(c.ledger, "terrain", "steep_retaining_walls", crate::signals::Tier::SiteObservedDist, synth_walls);
    }
    if fixed_mats > 0 {
        crate::signals::record_provenance(c.ledger, "terrain", "retaining_wall_material", crate::signals::Tier::FabricPrior, fixed_mats);
    }
    if terraced > 0 {
        c.ledger.infer("terrain: DEM terraced behind retaining walls (fill/terrain)", terraced);
        crate::signals::record_provenance(c.ledger, "terrain", "retaining_wall_terrace", crate::signals::Tier::SiteObservedDist, terraced);
    }
    if let Some(tr) = &c.map.terrain {
        for (i, mut elevations) in decks {
            let br = &mut c.map.bridges[i];
            for (z, &p) in elevations.iter_mut().zip(&br.line) {
                *z = z.max(tr.at(p));
            }
            limit_rail_grade(&mut elevations, &br.line, rail_grade);
            for ((offset, p), z) in br.deck.iter_mut().zip(&br.line).zip(elevations) {
                *offset = (z - tr.at(*p)).max(0.0);
            }
        }
    }
    if graded > 0 {
        c.ledger.infer("terrain: DEM nodes graded for roads, rails and building pads (fill/terrain)", graded);
        crate::signals::record_provenance(c.ledger, "terrain", "dem_grading", crate::signals::Tier::SiteObservedDist, graded);
    }
    Ok(())
}

fn rail_profiles(map: &Map, grade: f64) -> Vec<(usize, Vec<f64>)> {
    let Some(tr) = &map.terrain else { return vec![] };
    let mut profiles = Vec::new();
    for (i, br) in map.bridges.iter().enumerate() {
        if br.kind != "rail" || br.deck_from != "lidar" || br.line.len() != br.deck.len() || br.line.len() < 2 {
            continue;
        }
        let raw: Vec<f64> = br.line.iter().zip(&br.deck).map(|(&p, h)| tr.at(p) + h).collect();
        let mut distance = vec![0.0; raw.len()];
        for (j, pair) in br.line.windows(2).enumerate() {
            distance[j + 1] = distance[j] + (pair[0][0] - pair[1][0]).hypot(pair[0][1] - pair[1][1]);
        }
        let mut profile = Vec::with_capacity(raw.len());
        for j in 0..raw.len() {
            let window = j.saturating_sub(8)..(j + 9).min(raw.len());
            let mut slopes = vec![];
            for a in window.clone() {
                for b in a + 1..window.end {
                    let span = distance[b] - distance[a];
                    if span > 0.01 {
                        slopes.push((raw[b] - raw[a]) / span);
                    }
                }
            }
            let slope = map::median(&mut slopes).unwrap_or(0.0).clamp(-grade, grade);
            let mut estimates: Vec<f64> = window.map(|i| raw[i] + slope * (distance[j] - distance[i])).collect();
            profile.push(map::median(&mut estimates).unwrap_or(raw[j]));
        }
        profiles.push((i, profile));
    }
    profiles
}

fn limit_rail_grade(z: &mut [f64], line: &[[f64; 2]], grade: f64) {
    let limit = |a: usize, b: usize| grade * (line[a][0] - line[b][0]).hypot(line[a][1] - line[b][1]);
    for j in 1..z.len() {
        z[j] = z[j].max(z[j - 1] - limit(j, j - 1));
    }
    for j in (1..z.len()).rev() {
        z[j - 1] = z[j - 1].max(z[j] - limit(j, j - 1));
    }
}


fn along(l: &[P], step: f64) -> Vec<P> {
    let len = gx::length(l);
    if len <= 0.0 {
        return l.first().copied().into_iter().collect();
    }
    let n = (len / step).ceil().max(1.0) as usize;
    (0..=n).map(|i| gx::along(l, len * i as f64 / n as f64).0).collect()
}

fn building_mean_z(tr: &Terrain, rings: &[Vec<[f64; 2]>]) -> Option<f64> {
    let (mut sum, mut count) = (0.0, 0usize);
    for r in rings {
        let pts: Vec<P> = r.iter().map(|q| P { x: q[0], y: q[1] }).collect();
        for p in along(&pts, tr.cell) {
            sum += tr.at([p.x, p.y]);
            count += 1;
        }
    }
    (count > 0).then(|| sum / count as f64)
}

pub fn grade_map(map: &mut Map, d: &Def) -> usize {
    grade_and_retain(false, map, d).0
}

