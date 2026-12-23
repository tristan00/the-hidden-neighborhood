pub mod pass;
pub mod raster;

use crate::{def, Ctx};
use anyhow::Result;
use map::gx;
use map::schema::{Map, Pt};
use raster::{cells_in, cells_near, cells_on, Frame};
use serde::Deserialize;
use std::collections::BTreeMap;

#[derive(Deserialize, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct ClassDef {
    pub cost: f64,
    #[serde(default)]
    pub drive: bool,
}

#[derive(Deserialize, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct PropSolid {
    pub radius: f64,
    pub height: f64,
}

#[derive(Deserialize, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct GridDef {
    pub cell: f64,
    pub surface: BTreeMap<String, String>,
    pub ground: String,
    pub carriageway: String,
    pub water: String,
    pub deck: String,
    pub classes: BTreeMap<String, ClassDef>,
    pub open_buildings: Vec<String>,
    pub props: BTreeMap<String, PropSolid>,
    pub form_gap: BTreeMap<String, f64>,
    pub ground_steps: Vec<String>,
    pub gate_gap: f64,
    pub drive_streets: Vec<String>,
    pub drive_surfaces: Vec<String>,
    pub street_surfaces: Vec<String>,
    pub drive_buildings: Vec<String>,
    pub rail_clear: f64,
    pub passage_half: f64,
    pub canopy: f64,
}

pub fn gd() -> Result<GridDef> {
    def("grid")
}

pub const GATE: u8 = 1;
pub const VEHICLE_GATE: u8 = 2;

#[derive(Clone)]
pub struct Grid {
    pub f: Frame,
    pub floor: Vec<f32>,
    pub top: Vec<f32>,
    pub cover: Vec<f32>,
    pub water: Vec<f32>,
    pub class: Vec<u8>,
    pub classes: Vec<String>,
    pub cost: Vec<f64>,
    pub lot: Vec<u32>,
    pub bld: Vec<u32>,
    pub bar: Vec<u32>,
    pub gate: Vec<u8>,
    pub road: Vec<bool>,
    pub drive: Vec<bool>,
    pub rail: Vec<bool>,
    pub passage: Vec<bool>,
    pub def: GridDef,
}

impl Grid {
    pub fn build(map: &Map) -> Result<Grid> {
        let d = gd()?;
        let half = map.meta.half_size;
        let n = (2.0 * half / d.cell).ceil() as usize;
        let f = Frame { x0: -half, y0: -half, cell: d.cell, nx: n, ny: n };
        let classes: Vec<String> = d.classes.keys().cloned().collect();
        let ci = |name: &str| -> Result<u8> {
            classes.iter().position(|c| c == name).map(|i| i as u8).ok_or_else(|| anyhow::anyhow!("defs/game/grid.toml: class {name} is not in [classes]"))
        };
        let cost = classes.iter().map(|c| d.classes[c].cost).collect();
        let len = f.len();
        let mut g = Grid {
            f,
            floor: vec![0.0; len],
            top: vec![0.0; len],
            cover: vec![0.0; len],
            water: vec![0.0; len],
            class: vec![ci(&d.ground)?; len],
            classes: classes.clone(),
            cost,
            lot: vec![0; len],
            bld: vec![0; len],
            bar: vec![0; len],
            gate: vec![0; len],
            road: vec![false; len],
            drive: vec![false; len],
            passage: vec![false; len],
            rail: vec![false; len],
            def: d.clone(),
        };
        if let Some(t) = &map.terrain {
            use rayon::prelude::*;
            let (x0, y0, cell, nx) = (f.x0, f.y0, f.cell, f.nx);
            g.floor.par_chunks_mut(nx).enumerate().for_each(|(j, row)| {
                let y = y0 + (j as f64 + 0.5) * cell;
                for (i, dst) in row.iter_mut().enumerate() {
                    *dst = t.at([x0 + (i as f64 + 0.5) * cell, y]) as f32;
                }
            });
        }
        for (i, l) in map.lots.iter().enumerate() {
            cells_in(&f, &l.rings, |k| g.lot[k] = i as u32 + 1);
        }
        let mut lifts = vec![0.0f32; len];
        for s in &map.surfaces {
            let Some(cl) = d.surface.get(&s.kind) else { continue };
            let c = ci(cl)?;
            let drive = d.drive_surfaces.contains(&s.kind);
            let is_water = *cl == d.water;
            let lift = if is_water { 0.0 } else { map::ground::physical_lift(&s.kind, s.lift) as f32 };
            cells_in(&f, &s.rings, |k| {
                g.class[k] = c;
                lifts[k] = lifts[k].max(lift);
                if drive {
                    g.drive[k] = true;
                }
                if is_water {
                    g.water[k] = f32::INFINITY;
                }
            });
        }
        for (z, lift) in g.floor.iter_mut().zip(lifts) {
            *z += lift;
        }
        let cw = ci(&d.carriageway)?;
        let street_strips: Vec<(Option<Vec<Vec<Pt>>>, Option<Vec<Vec<Pt>>>, bool)> = {
            use rayon::prelude::*;
            map.streets
                .par_iter()
                .map(|s| {
                    let has_cw = s.half[0] + s.half[1] > 0.0;
                    let has_line = s.line.len() > 1;
                    if !has_cw && !has_line {
                        return (None, None, false);
                    }
                    let line: Vec<gx::P> = s.line.iter().map(|p| gx::P { x: p[0], y: p[1] }).collect();
                    let cw_rings = has_cw.then(|| gx::rings_of(&gx::strip(&line, s.half[0], s.half[1])));
                    let (pl, pr) = (s.half[0].max(d.passage_half), s.half[1].max(d.passage_half));
                    let pass_rings = if !has_line || (has_cw && pl == s.half[0] && pr == s.half[1]) {
                        None
                    } else {
                        Some(gx::rings_of(&gx::strip(&line, pl, pr)))
                    };
                    (cw_rings, pass_rings, d.drive_streets.contains(&s.class))
                })
                .collect()
        };
        for (cw_rings, _, drive) in &street_strips {
            let Some(rings) = cw_rings else { continue };
            cells_in(&f, rings, |k| {
                g.class[k] = cw;
                g.road[k] = true;
                g.drive[k] = *drive;
            });
        }
        for s in map.surfaces.iter().filter(|s| s.lot.is_none() && d.street_surfaces.contains(&s.kind)) {
            let mut cells = vec![];
            cells_in(&f, &s.rings, |k| cells.push(k));
            if cells.iter().any(|k| g.road[*k] && g.drive[*k]) {
                for k in cells {
                    g.class[k] = cw;
                    g.road[k] = true;
                    g.drive[k] = true;
                }
            }
        }
        let deck = ci(&d.deck)?;
        for b in &map.bridges {
            cells_in(&f, &b.rings, |k| g.class[k] = deck);
        }
        for r in &map.rails {
            if r.in_street {
                continue;
            }
            let reach = r.gauge * 0.5 + d.rail_clear;
            for w in r.line.windows(2) {
                let len = gx::dist(gx::P { x: w[0][0], y: w[0][1] }, gx::P { x: w[1][0], y: w[1][1] });
                let steps = (len / f.cell).ceil().max(1.0) as usize;
                for t in 0..=steps {
                    let u = t as f64 / steps as f64;
                    let p = [w[0][0] + u * (w[1][0] - w[0][0]), w[0][1] + u * (w[1][1] - w[0][1])];
                    cells_near(&f, p, reach, |k| g.rail[k] = true);
                }
            }
        }
        for sh in &map.shrubs {
            cells_in(&f, &sh.rings, |k| g.cover[k] = g.cover[k].max(sh.height as f32));
        }
        for (i, b) in map.buildings.iter().enumerate() {
            let open = d.open_buildings.contains(&b.kind);
            let drive = d.drive_buildings.contains(&b.kind);
            cells_in(&f, &b.rings, |k| {
                g.bld[k] = i as u32 + 1;
                if open {
                    return;
                }
                g.top[k] = g.top[k].max(b.eave as f32);
                if drive {
                    g.drive[k] = true;
                }
            });
        }
        for (s, (cw_rings, pass_rings, _)) in map.streets.iter().zip(&street_strips) {
            if s.line.len() <= 1 {
                continue;
            }
            let Some(rings) = pass_rings.as_ref().or(cw_rings.as_ref()) else { continue };
            cells_in(&f, rings, |k| {
                if g.bld[k] != 0 && g.top[k] > 0.0 {
                    g.top[k] = 0.0;
                    g.passage[k] = true;
                }
            });
        }
        for (i, b) in map.barriers.iter().enumerate() {
            if d.ground_steps.contains(&b.kind) {
                continue;
            }
            let mut along: Vec<(usize, f64)> = vec![];
            cells_on(&f, &b.line, |k, s| along.push((k, s)));
            for (k, s) in along {
                if g.bld[k] != 0 && g.top[k] > 0.0 {
                    continue;
                }
                g.bar[k] = i as u32 + 1;
                for gt in &b.gates {
                    if s >= gt.from - f.cell * 0.5 && s <= gt.to + f.cell * 0.5 {
                        g.gate[k] = if gt.vehicle { VEHICLE_GATE } else { GATE };
                        if gt.vehicle {
                            g.drive[k] = true;
                        }
                    }
                }
            }
        }
        for t in &map.trees {
            if t.trunk <= 0.0 {
                continue;
            }
            cells_near(&f, t.p, t.trunk * 0.5, |k| g.top[k] = g.top[k].max(t.height as f32));
        }
        for p in &map.props {
            let Some(ps) = d.props.get(&p.kind) else { continue };
            let h = if p.height > 0.0 { p.height } else { ps.height };
            let attr_w = p.attrs.get("w").and_then(|v| v.parse::<f64>().ok()).unwrap_or(0.0);
            let attr_d = p.attrs.get("d").and_then(|v| v.parse::<f64>().ok()).unwrap_or(0.0);
            let r = if attr_w > 0.0 || attr_d > 0.0 { ps.radius.max(0.5 * attr_w.hypot(attr_d)) } else { ps.radius };
            cells_near(&f, p.p, r, |k| g.top[k] = g.top[k].max(h as f32));
        }
        Ok(g)
    }

    pub fn class_name(&self, k: usize) -> &str {
        &self.classes[self.class[k] as usize]
    }

    pub fn counts(&self) -> BTreeMap<String, usize> {
        let mut by_class = vec![0usize; self.classes.len()];
        let (mut building, mut barrier, mut gate, mut drive, mut rail, mut passage, mut solid, mut cover) = (0usize, 0, 0, 0, 0, 0, 0, 0);
        for k in 0..self.f.len() {
            by_class[self.class[k] as usize] += 1;
            building += usize::from(self.bld[k] != 0);
            barrier += usize::from(self.bar[k] != 0);
            gate += usize::from(self.gate[k] != 0);
            drive += usize::from(self.drive[k]);
            rail += usize::from(self.rail[k]);
            passage += usize::from(self.passage[k]);
            solid += usize::from(self.top[k] > 0.0);
            cover += usize::from(self.cover[k] > 0.0);
        }
        let mut c: BTreeMap<String, usize> = BTreeMap::new();
        for (name, n) in self.classes.iter().zip(by_class) {
            if n > 0 {
                c.insert(format!("class:{name}"), n);
            }
        }
        for (name, n) in [("building", building), ("barrier", barrier), ("gate", gate), ("drive", drive), ("rail", rail), ("passage", passage), ("solid", solid), ("cover", cover)] {
            if n > 0 {
                c.insert(name.to_string(), n);
            }
        }
        c
    }

    pub fn floor_at(&self, p: Pt) -> f64 {
        self.f.at(p).map(|k| self.floor[k] as f64).unwrap_or(0.0)
    }
}

pub fn run(c: &mut Ctx) -> Result<()> {
    let g = Grid::build(c.map)?;
    c.layer.grid = map::game::GridInfo { cell: g.f.cell, x0: g.f.x0, y0: g.f.y0, nx: g.f.nx, ny: g.f.ny, counts: g.counts() };
    let unknown_water = g.water.iter().filter(|w| w.is_infinite()).count();
    if unknown_water > 0 {
        c.note("grid", "water depth", format!("no source states the depth of the {unknown_water} cells of mapped water: they count as too deep to wade"));
    }
    let no_trunk = c.map.trees.iter().filter(|t| t.trunk <= 0.0).count();
    if no_trunk > 0 {
        c.note("grid", "tree trunks", format!("{no_trunk} trees have no measured or stated trunk: they stand in the grid only as their crowns (climb links), not as solids"));
    }
    c.grid = Some(g);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn overlapping_pavements_use_highest_surface_only() {
        map::defs::init(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap().parent().unwrap());
        let mut map = Map::default();
        map.meta.half_size = 4.0;
        for (kind,lift) in [("walk",0.15), ("paving_stones",0.13), ("driveway",0.23)] {
            map.surfaces.push(map::schema::Surface {
                kind: kind.into(), lift,
                rings: vec![vec![[0.0,0.0],[3.0,0.0],[3.0,3.0],[0.0,3.0],[0.0,0.0]]],
                ..Default::default()
            });
        }
        let grid = Grid::build(&map).unwrap();
        assert!((grid.floor_at([1.0,1.0])-0.15).abs() < 1e-6);
    }
}
