//! Woods: mapped woods and forests, and land the canopy shows wooded by the FAO forest definition
//! (trees at least a height, covering at least a share of land at least an area and a width wide),
//! counted only on open land: off lots that hold a building, off streets, off footprints (land under
//! urban use is not forest, FAO FRA 2020). A mapped wood smaller than the forest area (a tree group on
//! a square) is no wood here: its trees are the tree concept's, its ground the imagery's. The crowns inside are the tree concept's; a wood adds its
//! body (canopy height, cover, leaf), its forest-floor surface and its understory: lidar returns at
//! understory height under the canopy, where the cloud is dense enough under the crowns to tell an
//! empty understory from pulses that never got there.

use map::gx::{self, P};
use map::land::Wood;
use map::schema::Shrub;
use observe::world::World;
use anyhow::Result;
use geo::{Area, Contains};
use serde::Deserialize;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Def {
    /// mapped woods
    kinds: Vec<String>,
    canopy: String,
    /// FAO forest: trees at least this tall (m) ...
    min_height: f64,
    /// ... covering at least this share ...
    min_cover: f64,
    /// ... of land at least this area (m2) ...
    min_area: f64,
    /// ... and this wide (m): the side of the blocks the cover is counted in
    block: f64,
    /// the lidar raster and its bands of returns at understory height and of all returns
    lidar: String,
    mid_band: String,
    density_band: String,
    /// returns per cell under the canopy needed to see the understory
    understory_min_returns: f64,
    /// height (m) of the understory band's top (the lidar manifest's `mid`)
    understory_top: f64,
    /// understory bodies smaller than this (m2) are specks
    understory_min_area: f64,
    /// a wood is needleleaved or broadleaved when this share of its trees are; else mixed
    leaf_share: f64,
    surface: String,
    /// the use its surfaces carry
    area_use: String,
}

pub fn run(w: &mut World) -> Result<()> {
    let d: Def = w.def("woods")?;
    let blds = gx::union_all(&w.bld.iter().map(|b| b.poly.clone()).collect::<Vec<_>>());
    let built = gx::union_all(&w.lots.iter().filter(|l| l.house.is_some() || !l.rec.buildings.is_empty()).map(|l| l.poly.clone()).collect::<Vec<_>>());
    let closed = gx::union_all(&[blds.clone(), built, w.net.outer.clone(), w.net.carriage.clone()]);
    let mut bodies: Vec<(geo::MultiPolygon, String, String)> = vec![];
    for k in &d.kinds {
        for c in w.facts.get(k) {
            if let Some(a) = c.area() {
                let a = gx::inter(a, &w.bounds);
                // the forest area counts the whole mapped wood, also beyond the square
                if !a.0.is_empty() && c.area().map_or(0.0, |x| x.unsigned_area()) >= d.min_area {
                    bodies.push((a, c.source.clone(), c.s("leaf_type").unwrap_or("").to_string()));
                }
            }
        }
    }
    let mapped = bodies.len();
    let canopy = w.raster(&d.canopy).cloned();
    if let Some(r) = &canopy {
        let hb = r.band("height").unwrap_or(0);
        // blocks over the square: open land, and the share of it under trees
        let n = (2.0 * w.half / d.block).ceil() as usize;
        let step = r.pixel_m();
        let per = (d.block / step).ceil() as usize;
        let mut wooded = vec![false; n * n];
        // closed land rasterised once on the canopy's cells
        let nc = (2.0 * w.half / step).ceil() as usize;
        let mut closed_m = map::grid::Mask::empty(nc, nc, -w.half, -w.half, step);
        closed_m.fill(&closed, true);
        let is_closed = |p: P| {
            let (i, j) = ((p.x + w.half) / step, (p.y + w.half) / step);
            i >= 0.0 && j >= 0.0 && (i as usize) < nc && (j as usize) < nc && closed_m.v[j as usize * nc + i as usize]
        };
        for j in 0..n {
            for i in 0..n {
                let (x0, y0) = (-w.half + i as f64 * d.block, -w.half + j as f64 * d.block);
                let (mut open, mut tree) = (0, 0);
                for b in 0..per {
                    for a in 0..per {
                        let p = P { x: x0 + (a as f64 + 0.5) * step, y: y0 + (b as f64 + 0.5) * step };
                        if is_closed(p) {
                            continue;
                        }
                        open += 1;
                        tree += usize::from(r.at(hb, p).is_some_and(|h| h as f64 >= d.min_height));
                    }
                }
                // a block is wooded when it is mostly open land and its open land is covered enough
                wooded[j * n + i] = 2 * open >= per * per && tree as f64 >= d.min_cover * open as f64;
            }
        }
        let mask = map::grid::Mask { nx: n, ny: n, x0: -w.half, y0: -w.half, cell: d.block, v: wooded };
        for part in mask.parts() {
            let m = map::grid::Mask::from_cells(&mask, &part).polys(0.0);
            let open = gx::minus(&gx::inter(&m, &w.bounds), &closed);
            if open.unsigned_area() >= d.min_area && !bodies.iter().any(|b| gx::inter(&b.0, &open).unsigned_area() > 0.5 * open.unsigned_area()) {
                bodies.push((open, "canopy".into(), String::new()));
            }
        }
    }
    let mut woods = vec![];
    let mut understory = vec![];
    for (body, source, stated_leaf) in bodies {
        let body = gx::clean(gx::minus(&gx::minus(&body, &blds), &w.mapped));
        if body.0.is_empty() {
            continue;
        }
        let (mut hs, mut cells, mut under, mut seen, mut dens) = (vec![], 0usize, 0usize, 0usize, vec![]);
        let lidar = w.raster(&d.lidar);
        let bands = lidar.and_then(|l| Some((l, l.band(&d.mid_band)?, l.band(&d.density_band)?)));
        let mut under_cells: Vec<P> = vec![];
        if let Some(r) = &canopy {
            let hb = r.band("height").unwrap_or(0);
            let step = r.pixel_m();
            let bb = geo::BoundingRect::bounding_rect(&body).unwrap();
            let (nx, ny) = (((bb.max().x - bb.min().x) / step).ceil() as usize, ((bb.max().y - bb.min().y) / step).ceil() as usize);
            let mut inside = map::grid::Mask::empty(nx, ny, bb.min().x, bb.min().y, step);
            inside.fill(&body, true);
            for j in 0..ny {
                for i in 0..nx {
                    let p = P { x: bb.min().x + (i as f64 + 0.5) * step, y: bb.min().y + (j as f64 + 0.5) * step };
                    if !inside.v[j * nx + i] {
                        continue;
                    }
                    cells += 1;
                    let Some(h) = r.at(hb, p).map(|h| h as f64) else { continue };
                    if h < d.min_height {
                        continue;
                    }
                    hs.push(h);
                    if let Some((l, mb, db)) = bands {
                        dens.push(l.at(db, p).unwrap_or(0.0) as f64);
                        if l.at(mb, p).is_some_and(|v| v > 0.0) {
                            under += 1;
                            under_cells.push(p);
                        }
                        seen += 1;
                    }
                }
            }
        }
        let cover = hs.len() as f64 / cells.max(1) as f64;
        let height = super::median(&mut hs).unwrap_or(0.0);
        let dense = super::median(&mut dens).is_some_and(|x| x >= d.understory_min_returns);
        // leaf: stated, else what its trees are
        let inside: Vec<&map::schema::Tree> = w.map.trees.iter().filter(|t| body.contains(&geo::Point(P { x: t.p[0], y: t.p[1] }))).collect();
        let needle = inside.iter().filter(|t| t.leaf == "needleleaved").count() as f64;
        let broad = inside.iter().filter(|t| t.leaf == "broadleaved").count() as f64;
        let leaf = if !stated_leaf.is_empty() {
            stated_leaf
        } else if needle + broad == 0.0 {
            String::new()
        } else if needle >= d.leaf_share * (needle + broad) {
            "needleleaved".into()
        } else if broad >= d.leaf_share * (needle + broad) {
            "broadleaved".into()
        } else {
            "mixed".into()
        };
        let share = if dense && seen > 0 { under as f64 / seen as f64 } else { 0.0 };
        if dense && !under_cells.is_empty() {
            let step = canopy.as_ref().map(|r| r.pixel_m()).unwrap_or(d.block);
            let bb = geo::BoundingRect::bounding_rect(&body).unwrap();
            let (nx, ny) = (((bb.max().x - bb.min().x) / step).ceil() as usize + 1, ((bb.max().y - bb.min().y) / step).ceil() as usize + 1);
            let mut m = map::grid::Mask::empty(nx, ny, bb.min().x, bb.min().y, step);
            for p in &under_cells {
                let (i, j) = (((p.x - bb.min().x) / step) as usize, ((p.y - bb.min().y) / step) as usize);
                m.v[j.min(ny - 1) * nx + i.min(nx - 1)] = true;
            }
            for poly in gx::clean(gx::inter(&m.polys(step / 2.0), &body)).0.into_iter().filter(|p| geo::Area::unsigned_area(p) >= d.understory_min_area) {
                understory.push(Shrub { rings: gx::rings_of(&gx::mp(poly)), height: d.understory_top, source: d.lidar.clone(), inferred: true, filled_by: String::new() });
            }
        }
        crate::cover::surface_of_use(w, &d.surface.clone(), &body, None, source == "canopy", &source, &d.area_use);
        w.mapped = gx::union_all(&[w.mapped.clone(), body.clone()]);
        woods.push(Wood { rings: gx::rings_of(&body), canopy_height: height, cover, understory: share, understory_seen: dense, leaf, source });
    }
    w.ledger.observe("woods mapped", mapped);
    w.ledger.observe("woods seen in the canopy (FAO forest on open land)", woods.len() - mapped.min(woods.len()));
    w.ledger.observe("understory bodies seen in the lidar under wood canopy", understory.len());
    if woods.iter().any(|x| !x.understory_seen) {
        w.ledger.gap("wood understory", format!("fewer than {} returns per cell under the canopy in some woods: the understory there is not seen", d.understory_min_returns));
    }
    w.map.shrubs.extend(understory);
    w.map.woods = woods;
    Ok(())
}
