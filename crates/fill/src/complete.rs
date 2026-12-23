mod entrance;

use crate::Ctx;
use anyhow::Result;
use geo::{Area, BoundingRect, Centroid, Contains, Distance, Euclidean, InteriorPoint, Intersects, MultiPolygon};
use map::claims::matches;
use map::defs;
use map::gx::{self, P};
use map::schema::{Building, Curb, Door, Lot, Shrub, Steps, Surface, Tree, Yard};
use serde::Deserialize;
use std::collections::BTreeMap;

#[derive(Deserialize)]
struct BldClass {
    plinth: f64,
    floor_height: f64,
    levels: TomlValOrEst<f64>,
    main: bool,
}

#[derive(Deserialize)]
struct BldDef {
    class: BTreeMap<String, BldClass>,
    levels_valid: [f64; 2],
    height_valid: [f64; 2],
}

#[derive(Deserialize)]
struct AttachDef {
    touch: TouchDef,
    extension_ratio: f64,
    house_class: String,
    min_row: usize,
    terrace_form: String,
    radius: f64,
    min_samples: usize,
}

#[derive(Deserialize)]
struct TouchDef {
    gap: f64,
}

#[derive(Deserialize)]
struct StoreysDef {
    min_storeys: f64,
    learn_min: usize,
    floor_valid: [f64; 2],
    era_starts: Vec<i32>,
    head: f64,
    head_share: f64,
}

#[derive(Deserialize)]
struct RoofDef {
    max_pitched_width: f64,
    pitch: RoofPitch,
    sloped: String,
    not_learnt: String,
    level_height: f64,
    min_rise: f64,
    learn_min: usize,
    learn_share: f64,
    default: RoofClassDef,
    class: BTreeMap<String, RoofClassEntry>,
}

#[derive(Deserialize)]
struct RoofPitch {
    valid: [f64; 2],
    default: f64,
}

struct RoofSample {
    centre: P,
    shape: String,
    slope: Option<f64>,
}

fn nearby_roofs<'a>(samples: &'a [RoofSample], centre: P, radius: f64, min: usize, share: f64) -> (Option<&'a str>, Option<f64>) {
    let mut counts = BTreeMap::new();
    let mut slopes = Vec::new();
    let mut total = 0;
    for s in samples {
        if gx::dist(centre, s.centre) <= radius {
            *counts.entry(s.shape.as_str()).or_insert(0usize) += 1;
            total += 1;
            slopes.extend(s.slope);
        }
    }
    let shape = counts.into_iter().find(|(_, n)| total >= min && *n * 2 > total && *n as f64 >= share * total as f64);
    (shape.map(|(shape, _)| shape), if slopes.len() >= min { map::median(&mut slopes) } else { None })
}

#[derive(Deserialize)]
struct RoofClassDef {
    shape: String,
}

#[derive(Deserialize)]
struct RoofClassEntry {
    shape: TomlValOrEst<String>,
}

#[derive(Deserialize)]
#[serde(untagged)]
enum TomlValOrEst<T> {
    Val(T),
    Est { default: T },
}

impl<T: Clone> TomlValOrEst<T> {
    fn default_val(&self) -> T {
        match self {
            TomlValOrEst::Val(v) => v.clone(),
            TomlValOrEst::Est { default } => default.clone(),
        }
    }
}

#[derive(Deserialize)]
struct DoorDim {
    width: f64,
    height: f64,
}

#[derive(Deserialize)]
struct DoorSizes {
    door: DoorDim,
    shop: DoorDim,
}

fn default_walk_snap() -> f64 {
    1.5
}

fn default_door_classes() -> String {
    "house|apartments|commercial|civic".into()
}

#[derive(Deserialize)]
struct DoorDef {
    clearance: f64,
    #[serde(default = "default_walk_snap")]
    walk_snap: f64,
    #[serde(default = "default_door_classes")]
    door_classes: String,
    size: DoorSizes,
}

#[derive(Deserialize)]
struct LotDef {
    house_class: String,
    dwelling_classes: String,
    accessory_class: String,
    public_use: String,
    derived: DerivedLotDef,
}

#[derive(Deserialize)]
struct DerivedLotDef {
    cell: f64,
    max_dist: f64,
    min_area: f64,
}

#[derive(Deserialize)]
struct GroundDef {
    min_area: f64,
}

#[derive(Deserialize)]
struct BarrierDef {
    untyped: String,
    unknown: String,
    plinth_height: f64,
    kind_form: BTreeMap<String, String>,
    form_kind: BTreeMap<String, String>,
    form_material: BTreeMap<String, String>,
    kind: BTreeMap<String, BarrierKindDef>,
    wall_kinds: String,
    lot_probe: f64,
}

#[derive(Deserialize)]
struct BarrierKindDef {
    height: TomlValOrEst<f64>,
}

#[derive(Deserialize)]
struct PathDef {
    width: BTreeMap<String, TomlValOrEst<f64>>,
    default_surface: String,
    steps: StepDef,
}

#[derive(Deserialize)]
struct StepDef {
    riser: f64,
    going: f64,
}

#[derive(Deserialize)]
struct TreeDef {
    crown_per_height: f64,
    default_height: TomlValOrEst<f64>,
    crown_base_share: f64,
    crown_base_min: f64,
    trunk_slack: f64,
    wall_clear: f64,
    min_crowns: usize,
    habit_min: usize,
    pit: TreePitDef,
    row: TreeRowDef,
}

#[derive(Deserialize)]
struct TreePitDef {
    on: String,
    size: [f64; 2],
}

#[derive(Deserialize)]
struct TreeRowDef {
    min_samples: usize,
}

pub fn run(c: &mut Ctx) -> Result<()> {
    meta_and_grids(c);
    lots_and_reclass(c)?;
    buildings(c)?;
    let roads = streets_and_paths(c)?;
    if c.map.surfaces.iter().any(|s| s.source == "aerial_cover") {
        let gd: GroundDef = defs::load("concepts/ground")?;
        let boxes = gx::PolyBoxes::of(&roads);
        c.map.surfaces.retain_mut(|s| {
            if s.source != "aerial_cover" {
                return true;
            }
            let patch = gx::poly_of(&s.rings);
            let near = boxes.near(&patch);
            if !near.0.is_empty() {
                s.rings = gx::rings_of(&gx::drop_small(gx::minus(&patch, &near), gd.min_area));
            }
            !s.rings.is_empty()
        });
    }
    barriers_drives_and_yards(c)?;
    trees_shrubs_water_ground(c, &roads)?;
    Ok(())
}

fn flood_grid(z: &mut [f32], nx: usize, ny: usize, filled: &[u32]) {
    if filled.is_empty() || nx == 0 || ny == 0 {
        return;
    }
    for &i in filled {
        if let Some(s) = z.get_mut(i as usize) {
            *s = f32::NAN;
        }
    }
    loop {
        let mut updates = vec![];
        for (k, &v) in z.iter().enumerate() {
            if !v.is_nan() {
                continue;
            }
            let (i, j) = ((k % nx) as i64, (k / nx) as i64);
            let mut sum = 0.0f32;
            let mut cnt = 0usize;
            for dj in -1..=1i64 {
                for di in -1..=1i64 {
                    let (a, b) = (i + di, j + dj);
                    if a >= 0 && b >= 0 && (a as usize) < nx && (b as usize) < ny {
                        let x = z[b as usize * nx + a as usize];
                        if x.is_finite() {
                            sum += x;
                            cnt += 1;
                        }
                    }
                }
            }
            if cnt > 0 {
                updates.push((k, sum / cnt as f32));
            }
        }
        if updates.is_empty() {
            break;
        }
        for (k, v) in updates {
            z[k] = v;
        }
    }
    for v in z.iter_mut() {
        if !v.is_finite() {
            *v = 0.0;
        }
    }
}

fn meta_and_grids(c: &mut Ctx) {
    if c.map.meta.curb_height < 0.0 {
        let era = c.map.meta.fabric.era_regime.as_deref();
        let has_fabric = era.is_some() || c.map.meta.fabric.climate_biome.is_some();
        c.map.meta.curb_height = match era {
            Some("pre_1940") => 0.13,
            Some("1980_plus") => 0.15,
            _ => 0.14,
        };
        crate::signals::record_provenance(
            c.ledger,
            "complete",
            "curb_height",
            if has_fabric { crate::signals::Tier::FabricPrior } else { crate::signals::Tier::GlobalDefault },
            1,
        );
        c.ledger.infer("default curb height assumed (fill/complete)", 1);
    }
    if c.map.meta.driving_side.is_empty() {
        let obs = c
            .area
            .and_then(|a| a.meta.driving_side.as_deref())
            .filter(|s| *s == "left" || *s == "right");
        c.map.meta.driving_side = obs.unwrap_or("right").into();
        crate::signals::record_provenance(
            c.ledger,
            "complete",
            "driving_side",
            if obs.is_some() { crate::signals::Tier::SiteObservedDist } else { crate::signals::Tier::GlobalDefault },
            1,
        );
        c.ledger.infer("driving side from meta.driving_side or global default (fill/complete)", 1);
    }
    if let Some(t) = c.map.terrain.as_mut() {
        if !t.filled.is_empty() {
            let n = t.filled.len();
            flood_grid(&mut t.z, t.nx, t.ny, &t.filled);
            c.ledger.infer("terrain nodes filled from neighbours (fill/complete)", n);
        }
    }
    if let Some(bk) = c.map.backdrop.as_mut() {
        if let Some(t) = bk.terrain.as_mut() {
            if !t.filled.is_empty() {
                let n = t.filled.len();
                flood_grid(&mut t.z, t.nx, t.ny, &t.filled);
                c.ledger.infer("backdrop terrain nodes filled from neighbours (fill/complete)", n);
            }
        }
        if let Some(h) = bk.horizon.as_mut() {
            if !h.filled.is_empty() {
                let n = h.filled.len();
                flood_grid(&mut h.z, h.bins, h.rings.len(), &h.filled);
                c.ledger.infer("horizon ring nodes filled from neighbours (fill/complete)", n);
            }
        }
    }
}

fn was_none(inf: &[String], key: &str) -> bool {
    let pat = format!("__none:{key}");
    inf.iter().any(|x| x == &pat)
}

fn poly_of_pts(rings: &map::gx::Rings) -> MultiPolygon {
    gx::poly_of(rings)
}

fn shift_line(pts: &[P], off: f64) -> Vec<P> {
    if pts.len() < 2 {
        return vec![];
    }
    (0..pts.len())
        .map(|i| {
            let dir = if i == 0 {
                gx::norm(gx::sub(pts[1], pts[0]))
            } else if i + 1 == pts.len() {
                gx::norm(gx::sub(pts[i], pts[i - 1]))
            } else {
                let d0 = gx::norm(gx::sub(pts[i], pts[i - 1]));
                let d1 = gx::norm(gx::sub(pts[i + 1], pts[i]));
                let s = gx::add(d0, d1);
                if gx::len(s) > 1e-6 { gx::norm(s) } else { d1 }
            };
            gx::add(pts[i], gx::mul(gx::perp(dir), off))
        })
        .collect()
}

fn lots_and_reclass(c: &mut Ctx) -> Result<()> {
    let bd: BldDef = defs::load("concepts/building")?;
    let ld: LotDef = defs::load("concepts/lot")?;
    let mut reclassed = 0usize;
    let mut site_cls = 0usize;
    let mut local_cls = 0usize;
    let mut default_cls = 0usize;
    let mut bld_polys: Vec<MultiPolygon> = c.map.buildings.iter().map(|b| poly_of_pts(&b.rings)).collect();
    let bld_areas: Vec<f64> = bld_polys.iter().map(|p| p.unsigned_area()).collect();
    let mut shed_areas: Vec<f64> = c
        .map
        .buildings
        .iter()
        .zip(&bld_areas)
        .filter(|(b, a)| matches(Some(&b.kind), "shed|hut") && **a >= 2.0 && **a <= 200.0)
        .map(|(_, a)| *a)
        .collect();
    let mut house_areas: Vec<f64> = c
        .map
        .buildings
        .iter()
        .zip(&bld_areas)
        .filter(|(b, a)| matches(Some(&b.kind), "house|detached") && **a >= 10.0 && **a <= 80.0)
        .map(|(_, a)| *a)
        .collect();
    let allotments_max = (shed_areas.len() >= 10).then(|| map::quantile(&mut shed_areas, 0.9)).flatten().unwrap_or(60.0);
    let res_outbuilding_max = (house_areas.len() >= 10).then(|| map::quantile(&mut house_areas, 0.1)).flatten().unwrap_or(40.0);
    if let Some(area) = c.area {
        let mut roads = gx::SegIndex::new();
        for (i, street) in c.map.streets.iter().enumerate() {
            if !street.bridge && !matches!(street.class.as_str(), "footway" | "path" | "cycleway") {
                roads.add_line(&street.line.iter().map(|p| P { x: p[0], y: p[1] }).collect::<Vec<_>>(), i);
            }
        }
        let zones: Vec<_> = area.landuse.iter().filter_map(|lu| {
            let poly = poly_of_pts(&lu.rings);
            Some((poly.bounding_rect()?, poly, lu))
        }).collect();
        let excluded: std::collections::BTreeSet<_> = c.map.lots.iter()
            .filter(|l| l.dwelling == Some(false))
            .flat_map(|l| l.buildings.iter().copied()).collect();
        for (i, b) in c.map.buildings.iter_mut().enumerate() {
            if !b.class.is_empty() || b.shop || !b.business.is_empty() {
                continue;
            }
            let Some(pt) = bld_polys[i].interior_point() else { continue };
            let zone = zones.iter().filter(|(bb, poly, _)| bb.intersects(&pt) && poly.contains(&pt))
                .map(|(_, _, lu)| lu)
                .max_by_key(|lu| (lu.priority, lu.use_ != "residential"));
            let footprint = bld_areas[i];
            if let Some(lu) = zone {
                match lu.use_.as_str() {
                    "allotments" if footprint < allotments_max => {
                        b.class = ld.accessory_class.clone();
                        if b.kind.is_empty() {
                            b.kind = "shed".into();
                            b.inferred.push("kind".into());
                            b.filled.push("kind".into());
                        }
                        b.inferred.push("class".into());
                        b.filled.push("class".into());
                        site_cls += 1;
                        reclassed += 1;
                    }
                    "residential" if !excluded.contains(&i) => {
                        b.class = if b.units.unwrap_or(0) > 1 || b.levels > 3.0 || footprint > 600.0 {
                            "apartments".into()
                        } else if footprint < res_outbuilding_max && b.levels <= 1.0 && b.units.is_none() {
                            ld.accessory_class.clone()
                        } else {
                            ld.house_class.clone()
                        };
                        b.inferred.push("class".into());
                        b.filled.push("class".into());
                        site_cls += 1;
                        reclassed += 1;
                    }
                    u if matches(Some(u), "commercial|retail") => {
                        b.class = "commercial".into();
                        b.inferred.push("class".into());
                        b.filled.push("class".into());
                        site_cls += 1;
                        reclassed += 1;
                    }
                    "industrial" => {
                        b.class = "industrial".into();
                        b.inferred.push("class".into());
                        b.filled.push("class".into());
                        site_cls += 1;
                        reclassed += 1;
                    }
                    _ => {}
                }
            } else if !excluded.contains(&i)
                && (16.0..=240.0).contains(&footprint)
                && b.levels <= 3.0
                && b.eave - b.base <= 11.0
                && (b.kind.is_empty() || b.kind == "yes")
                && roads.near(pt.0, 24.0).is_some_and(|(_, _, k)| matches!(c.map.streets[k].class.as_str(), "residential" | "living_street"))
            {
                b.class = if b.units.unwrap_or(0) > 1 || b.levels > 3.0 || footprint > 600.0 {
                    "apartments".into()
                } else if footprint < res_outbuilding_max && b.levels <= 1.0 && b.units.is_none() {
                    ld.accessory_class.clone()
                } else {
                    ld.house_class.clone()
                };
                b.inferred.push("class".into());
                b.filled.push("class".into());
                local_cls += 1;
                reclassed += 1;
            }
        }
    }
    for lot in &mut c.map.lots {
        let main = lot
            .buildings
            .iter()
            .copied()
            .filter(|&bi| bi < c.map.buildings.len())
            .max_by(|&a, &b| bld_areas[a].total_cmp(&bld_areas[b]).then(b.cmp(&a)));
        if let Some(m) = main {
            let cls_none = was_none(&c.map.buildings[m].inferred, "class") || c.map.buildings[m].class.is_empty();
            if lot.dwelling == Some(true) && cls_none && !matches(Some(&c.map.buildings[m].class), &ld.dwelling_classes) {
                c.map.buildings[m].class = ld.house_class.clone();
                c.map.buildings[m].inferred.push("class".into());
                c.map.buildings[m].filled.push("class".into());
                site_cls += 1;
                reclassed += 1;
            }
            if c.map.buildings[m].class == ld.house_class && lot.dwelling != Some(false) {
                lot.house = Some(c.map.buildings[m].id);
                lot.dwelling = Some(true);
                for &b in &lot.buildings {
                    if b != m && b < c.map.buildings.len() && c.map.buildings[b].class == ld.house_class
                        && was_none(&c.map.buildings[b].inferred, "class") && bld_areas[b] < 0.5 * bld_areas[m] {
                        c.map.buildings[b].class = ld.accessory_class.clone();
                        c.map.buildings[b].inferred.push("class".into());
                        c.map.buildings[b].filled.push("class".into());
                        local_cls += 1;
                        reclassed += 1;
                    }
                }
            }
        }
    }
    for (i, b) in c.map.buildings.iter_mut().enumerate() {
        if b.class.is_empty() {
            b.class = if bld_areas[i] < 40.0 { ld.accessory_class.clone() } else { "other".into() };
            b.inferred.push("class".into());
            b.filled.push("class".into());
            default_cls += 1;
            reclassed += 1;
        }
        if b.kind.is_empty() {
            b.kind = b.class.clone();
            b.inferred.push("kind".into());
            b.filled.push("kind".into());
        }
        if !bd.class.contains_key(&b.class) {
            b.class = "other".into();
        }
    }
    crate::signals::record_provenance(c.ledger, "complete", "building_class", crate::signals::Tier::SiteObservedDist, site_cls);
    crate::signals::record_provenance(c.ledger, "complete", "building_class", crate::signals::Tier::LocalNeighbour, local_cls);
    crate::signals::record_provenance(c.ledger, "complete", "building_class", crate::signals::Tier::GlobalDefault, default_cls);

    if let Some(area) = c.area {
        if !area.blocks.is_empty() {
            let blocks = poly_of_pts(&area.blocks);
            let mut owner = vec![None::<usize>; c.map.buildings.len()];
            for (li, l) in c.map.lots.iter().enumerate() {
                for &bi in &l.buildings {
                    if bi < owner.len() {
                        owner[bi] = Some(li);
                    }
                }
            }
            let covered = gx::union_all(&c.map.lots.iter().map(|l| poly_of_pts(&l.rings)).collect::<Vec<_>>());
            let public = gx::union_all(
                &area
                    .landuse
                    .iter()
                    .filter(|lu| matches(Some(&lu.use_), &ld.public_use))
                    .map(|lu| poly_of_pts(&lu.rings))
                    .collect::<Vec<_>>(),
            );
            let free = gx::minus(&gx::minus(&blocks, &covered), &public);
            let seeds: Vec<usize> = (0..c.map.buildings.len())
                .filter(|&b| owner[b].is_none() && bd.class.get(&c.map.buildings[b].class).is_some_and(|k| k.main) && bld_polys[b].intersects(&free))
                .collect();
            let added = derive_voronoi_lots(c, &ld, &free, &seeds, &mut bld_polys, &mut owner);
            if added > 0 {
                crate::signals::record_provenance(c.ledger, "complete", "derived_lots", crate::signals::Tier::LocalNeighbour, added);
                c.ledger.infer("lots derived from building outlines (fill/complete)", added);
            }
        }
    }
    if reclassed > 0 {
        c.ledger.infer("building classes refined by parcels, land use and street frontage (fill/complete)", reclassed);
    }

    let drive_polys: Vec<MultiPolygon> = c.map.surfaces.iter().filter(|s| s.kind == "driveway").map(|s| poly_of_pts(&s.rings)).collect();
    for (li, lot) in c.map.lots.iter_mut().enumerate() {
        let lp = poly_of_pts(&lot.rings);
        lot.driveway = c.map.surfaces.iter().any(|s| s.kind == "driveway" && s.lot == Some(li))
            || drive_polys.iter().any(|dp| dp.intersects(&lp));
    }
    Ok(())
}

fn derive_voronoi_lots(c: &mut Ctx, ld: &LotDef, free: &MultiPolygon, houses: &[usize], bld_polys: &mut [MultiPolygon], owner: &mut [Option<usize>]) -> usize {
    if houses.is_empty() || free.0.is_empty() {
        return 0;
    }
    let Some(r) = free.bounding_rect() else { return 0 };
    let mut idx = gx::SegIndex::new();
    let house_boxes: Vec<(usize, geo::Rect)> = houses.iter().enumerate().filter_map(|(k, &b)| bld_polys[b].bounding_rect().map(|rc| (k, rc))).collect();
    for (k, &b) in houses.iter().enumerate() {
        idx.add_mp(&bld_polys[b], k);
    }
    let other_blds: Vec<(usize, geo::Rect)> = (0..c.map.buildings.len())
        .filter(|b| !houses.contains(b) && c.map.buildings[*b].class != ld.accessory_class)
        .filter_map(|b| bld_polys[b].bounding_rect().map(|rc| (b, rc)))
        .collect();
    for &(b, _) in &other_blds {
        idx.add_mp(&bld_polys[b], usize::MAX);
    }
    let cell = ld.derived.cell;
    let (nx, ny) = (((r.max().x - r.min().x) / cell).ceil() as usize, ((r.max().y - r.min().y) / cell).ceil() as usize);
    if nx == 0 || ny == 0 {
        return 0;
    }
    let (x0, y0) = (r.min().x, r.min().y);
    use rayon::prelude::*;
    let mut label = vec![usize::MAX; nx * ny];
    label.par_chunks_mut(nx).enumerate().for_each(|(j, row)| {
        let y = y0 + (j as f64 + 0.5) * cell;
        for (i, slot) in row.iter_mut().enumerate() {
            let p = P { x: x0 + (i as f64 + 0.5) * cell, y };
            let pt = geo::Point(p);
            if let Some((k, _)) = house_boxes.iter().find(|(k, bb)| bb.intersects(&pt) && bld_polys[houses[*k]].contains(&pt)) {
                *slot = *k;
                continue;
            }
            if other_blds.iter().any(|&(b, bb)| bb.intersects(&pt) && bld_polys[b].contains(&pt)) {
                continue;
            }
            if let Some((_, _, t)) = idx.near(p, ld.derived.max_dist) {
                *slot = t;
            }
        }
    });
    let mut h_bb: Vec<[usize; 4]> = vec![[usize::MAX, usize::MAX, 0, 0]; houses.len()];
    for j in 0..ny {
        for i in 0..nx {
            let k = label[j * nx + i];
            if k < houses.len() {
                let bb = &mut h_bb[k];
                bb[0] = bb[0].min(i);
                bb[1] = bb[1].min(j);
                bb[2] = bb[2].max(i);
                bb[3] = bb[3].max(j);
            }
        }
    }
    let shapes: Vec<Option<MultiPolygon>> = houses
        .par_iter()
        .enumerate()
        .map(|(k, &b)| {
            let bb = h_bb[k];
            if bb[0] > bb[2] {
                return None;
            }
            let (snx, sny) = (bb[2] - bb[0] + 1, bb[3] - bb[1] + 1);
            let grid = gx::grid_region(snx, sny, x0 + bb[0] as f64 * cell, y0 + bb[1] as f64 * cell, cell, |di, dj| label[(bb[1] + dj) * nx + (bb[0] + di)] == k);
            let mut a = gx::clean(gx::union_all(&[gx::inter(&grid, free), gx::inter(&bld_polys[b], free)]));
            a.0.retain(|p| p.intersects(&bld_polys[b]));
            (a.unsigned_area() >= ld.derived.min_area).then_some(a)
        })
        .collect();
    let zone_polys: Vec<(Option<geo::Rect>, MultiPolygon, &map::area::ObservedLanduse)> = c
        .area
        .map(|area| {
            area.landuse
                .iter()
                .map(|lu| {
                    let p = poly_of_pts(&lu.rings);
                    (p.bounding_rect(), p, lu)
                })
                .collect()
        })
        .unwrap_or_default();
    let start = c.map.lots.len();
    for (&b, shape) in houses.iter().zip(shapes) {
        let Some(a) = shape else { continue };
        let id = c.map.lots.len();
        let mut blds = vec![b];
        owner[b] = Some(id);
        for (ob, own) in owner.iter_mut().enumerate() {
            if own.is_none() && c.map.buildings[ob].class == ld.accessory_class && bld_polys[ob].interior_point().is_some_and(|p| a.contains(&p)) {
                *own = Some(id);
                blds.push(ob);
            }
        }
        let b_cls = c.map.buildings[b].class.as_str();
        let is_dwelling = matches(Some(b_cls), &ld.dwelling_classes);
        let zone_use = bld_polys[b].interior_point().and_then(|pt| {
            zone_polys
                .iter()
                .filter(|(bb, poly, _)| bb.is_some_and(|r| r.intersects(&pt)) && poly.contains(&pt))
                .map(|(_, _, lu)| lu)
                .max_by_key(|lu| lu.priority)
                .map(|lu| lu.use_.clone())
        });
        let land_use = if is_dwelling {
            "residential".into()
        } else if matches!(b_cls, "industrial" | "commercial" | "civic") {
            b_cls.to_string()
        } else if !c.map.buildings[b].use_.is_empty() {
            c.map.buildings[b].use_.clone()
        } else {
            zone_use.unwrap_or_else(|| "non_residential".into())
        };
        c.map.lots.push(Lot {
            id,
            rings: gx::rings_of(&a),
            land_use,
            house: (b_cls == ld.house_class).then_some(c.map.buildings[b].id),
            buildings: blds,
            street: None,
            frontage: vec![],
            driveway: false,
            source: "derived".into(),
            flags: vec!["derived_lot".into()],
            barriers: vec![],
            attrs: BTreeMap::new(),
            filled: vec!["lot".into(), "land_use".into()],
            facts: BTreeMap::new(),
            dwelling: Some(is_dwelling),
            yards: vec![],
        });
    }
    c.map.lots.len() - start
}

fn touching_groups(polys: &[MultiPolygon], d: &TouchDef) -> (Vec<Vec<usize>>, Vec<usize>) {
    let n = polys.len();
    let mut adj = vec![Vec::<usize>::new(); n];
    let bbs: Vec<Option<geo::Rect>> = polys.iter().map(|p| p.bounding_rect()).collect();
    for i in 0..n {
        let Some(bi) = bbs[i] else { continue };
        for j in (i + 1)..n {
            let Some(bj) = bbs[j] else { continue };
            if bi.min().x - d.gap <= bj.max().x && bi.max().x + d.gap >= bj.min().x && bi.min().y - d.gap <= bj.max().y && bi.max().y + d.gap >= bj.min().y {
                if Euclidean.distance(&polys[i], &polys[j]) <= d.gap {
                    adj[i].push(j);
                    adj[j].push(i);
                }
            }
        }
    }
    let mut g = vec![usize::MAX; n];
    let mut gid = 0usize;
    for i in 0..n {
        if g[i] != usize::MAX {
            continue;
        }
        let mut q = vec![i];
        g[i] = gid;
        let mut k = 0;
        while k < q.len() {
            let u = q[k];
            k += 1;
            for &v in &adj[u] {
                if g[v] == usize::MAX {
                    g[v] = gid;
                    q.push(v);
                }
            }
        }
        gid += 1;
    }
    (adj, g)
}

fn era(y: i32, starts: &[i32]) -> usize {
    starts.iter().take_while(|s| **s <= y).count()
}

fn buildings(c: &mut Ctx) -> Result<()> {
    let bd: BldDef = defs::load("concepts/building")?;
    let ad: AttachDef = defs::load("concepts/building_attach")?;
    let sd: StoreysDef = defs::load("concepts/storeys")?;
    let rd: RoofDef = defs::load("concepts/roof")?;
    let dd: DoorDef = defs::load("concepts/door")?;

    let n = c.map.buildings.len();
    let polys: Vec<MultiPolygon> = c.map.buildings.iter().map(|b| poly_of_pts(&b.rings)).collect();
    let areas: Vec<f64> = polys.iter().map(|p| p.unsigned_area()).collect();
    let centres: Vec<Option<P>> = polys.iter().map(|p| p.centroid().map(|pt| pt.0)).collect();
    let (adj, groups) = touching_groups(&polys, &ad.touch);

    let main_of = |cls: &str| bd.class.get(cls).is_some_and(|k| k.main);
    let mut ext = 0usize;
    let mut walls = 0usize;
    for i in 0..n {
        if main_of(&c.map.buildings[i].class) && !was_none(&c.map.buildings[i].inferred, "class") {
            continue;
        }
        let host = adj[i]
            .iter()
            .copied()
            .filter(|&o| main_of(&c.map.buildings[o].class) && areas[i] <= ad.extension_ratio * areas[o])
            .max_by(|a, b| areas[*a].total_cmp(&areas[*b]));
        let Some(h) = host else { continue };
        c.map.buildings[i].attached_to = Some(h);
        ext += 1;
        if c.map.buildings[i].wall_material.is_empty() && !c.map.buildings[h].wall_material.is_empty() {
            c.map.buildings[i].wall_material = c.map.buildings[h].wall_material.clone();
            if c.map.buildings[i].wall_colour.is_empty() {
                c.map.buildings[i].wall_colour = c.map.buildings[h].wall_colour.clone();
            }
            c.map.buildings[i].inferred.push("wall_material".into());
            walls += 1;
        }
    }

    for i in 0..n {
        if !c.map.buildings[i].wall_material.is_empty() || adj[i].is_empty() {
            continue;
        }
        let mut counts: BTreeMap<String, usize> = BTreeMap::new();
        for &o in &adj[i] {
            let wm = &c.map.buildings[o].wall_material;
            if !wm.is_empty() && wm != "unknown" {
                *counts.entry(wm.clone()).or_default() += 1;
            }
        }
        if let Some((wm, _)) = counts.into_iter().max_by(|a, b| a.1.cmp(&b.1).then(b.0.cmp(&a.0))) {
            c.map.buildings[i].wall_material = wm;
            c.map.buildings[i].inferred.push("wall_material".into());
            walls += 1;
        }
    }

    let mut houses_in: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
    for i in 0..n {
        if matches(Some(&c.map.buildings[i].class), &ad.house_class) && adj[i].iter().any(|&o| matches(Some(&c.map.buildings[o].class), &ad.house_class)) {
            houses_in.entry(groups[i]).or_default().push(i);
        }
    }
    let mut terraced = 0usize;
    for v in houses_in.values().filter(|v| v.len() >= ad.min_row) {
        for &i in v {
            if !c.map.buildings[i].record.contains_key("form") {
                c.map.buildings[i].record.insert("form".into(), ad.terrace_form.clone());
                c.map.buildings[i].inferred.push("record.form".into());
                terraced += 1;
            }
        }
    }

    let mut base_filled = 0usize;
    for b in &mut c.map.buildings {
        if was_none(&b.inferred, "base") {
            b.base = 0.0;
            b.inferred.push("base".into());
            b.filled.push("base".into());
            base_filled += 1;
        }
    }
    if base_filled > 0 {
        crate::signals::record_provenance(c.ledger, "complete", "building_base", crate::signals::Tier::GlobalDefault, base_filled);
        c.ledger.infer("building ground bases defaulted to terrain level (fill/complete)", base_filled);
    }

    let mut eave_none: Vec<bool> = c.map.buildings.iter().map(|b| was_none(&b.inferred, "eave") || b.eave <= 0.0).collect();
    let lv_none: Vec<bool> = c.map.buildings.iter().map(|b| was_none(&b.inferred, "levels") || b.levels <= 0.0).collect();

    let mut by_levels = 0usize;
    for i in 0..n {
        if eave_none[i] && !lv_none[i] {
            let k = bd.class.get(&c.map.buildings[i].class).unwrap_or(&bd.class["other"]);
            c.map.buildings[i].eave = c.map.buildings[i].base + k.plinth + c.map.buildings[i].levels * k.floor_height;
            c.map.buildings[i].inferred.push("height".into());
            eave_none[i] = false;
            by_levels += 1;
        }
    }

    let sigs = crate::signals::EnvSignals::from_ctx(c);
    let measured: Vec<bool> = (0..n).map(|i| !eave_none[i]).collect();
    let tops: Vec<f64> = c.map.buildings.iter().map(|b| (b.eave - b.base).max(0.0)).collect();
    let (mut by_group, mut by_near, mut by_zoning, mut by_default_h) = (0usize, 0usize, 0usize, 0usize);
    for i in 0..n {
        if !eave_none[i] {
            continue;
        }
        let cls = c.map.buildings[i].class.clone();
        let same = |o: usize| o != i && measured[o] && c.map.buildings[o].class == cls;
        let mut in_group: Vec<f64> = (0..n).filter(|&o| groups[o] == groups[i] && same(o)).map(|o| tops[o]).collect();
        let top = if let Some(m) = map::median(&mut in_group) {
            by_group += 1;
            m
        } else if let Some(ci) = centres[i] {
            let mut near: Vec<f64> = (0..n).filter(|&o| same(o) && centres[o].is_some_and(|p| gx::dist(p, ci) <= ad.radius)).map(|o| tops[o]).collect();
            if near.len() >= ad.min_samples {
                by_near += 1;
                if let Some(m) = map::median(&mut near) { m } else { 4.5 }
            } else if let Some((z_lv, _)) = sigs.zoning_levels_at(c, ci) {
                by_zoning += 1;
                let k = match bd.class.get(&cls) { Some(k) => k, None => &bd.class["other"] };
                let levels = match cls.as_str() {
                    "outbuilding" => 1.0,
                    "house" => z_lv.min(if areas[i] < 120.0 { 2.0 } else { 3.0 }),
                    _ => z_lv,
                };
                k.plinth + levels * k.floor_height
            } else {
                by_default_h += 1;
                let k = match bd.class.get(&cls) { Some(k) => k, None => &bd.class["other"] };
                k.plinth + k.levels.default_val() * k.floor_height
            }
        } else {
            by_default_h += 1;
            let k = match bd.class.get(&cls) { Some(k) => k, None => &bd.class["other"] };
            k.plinth + k.levels.default_val() * k.floor_height
        };
        let b = &mut c.map.buildings[i];
        b.eave = (b.base + top).clamp(bd.height_valid[0], bd.height_valid[1]);
        b.inferred.push("height".into());
    }
    crate::signals::record_provenance(c.ledger, "complete", "building_height", crate::signals::Tier::LocalNeighbour, by_group + by_near);
    crate::signals::record_provenance(c.ledger, "complete", "building_height", crate::signals::Tier::SiteObservedDist, by_zoning);
    crate::signals::record_provenance(c.ledger, "complete", "building_height", crate::signals::Tier::GlobalDefault, by_default_h);

    let mut seen_fh: BTreeMap<String, Vec<f64>> = BTreeMap::new();
    let mut seen_era_fh: BTreeMap<(String, usize), Vec<f64>> = BTreeMap::new();
    let mut lidar_fh: BTreeMap<String, Vec<f64>> = BTreeMap::new();
    for i in 0..n {
        if lv_none[i] || eave_none[i] || c.map.buildings[i].levels < 1.0 {
            continue;
        }
        let b = &c.map.buildings[i];
        let k = bd.class.get(&b.class).unwrap_or(&bd.class["other"]);
        let fh = (b.eave - b.base - k.plinth) / b.levels;
        if b.attrs.get("__src:eave").is_some_and(|s| s.starts_with("lidar")) && (2.1..=6.5).contains(&fh) {
            lidar_fh.entry(b.class.clone()).or_default().push(fh);
        }
        if fh >= sd.floor_valid[0] && fh <= sd.floor_valid[1] {
            seen_fh.entry(b.class.clone()).or_default().push(fh);
            if let Some(y) = b.year {
                seen_era_fh.entry((b.class.clone(), era(y, &sd.era_starts))).or_default().push(fh);
            }
        }
    }
    let cal_lidar_fh: BTreeMap<String, f64> = lidar_fh.into_iter().filter(|(_, v)| v.len() >= sd.learn_min).filter_map(|(k, mut v)| Some((k, map::median(&mut v)?))).collect();
    let learnt_fh: BTreeMap<String, f64> = seen_fh.into_iter().filter(|(_, v)| v.len() >= sd.learn_min).filter_map(|(k, mut v)| Some((k, map::median(&mut v)?))).collect();
    let learnt_era_fh: BTreeMap<(String, usize), f64> = seen_era_fh.into_iter().filter(|(_, v)| v.len() >= sd.learn_min).filter_map(|(k, mut v)| Some((k, map::median(&mut v)?))).collect();

    let mut counted_lv = 0usize;
    let mut lv_site = 0usize;
    let mut lv_def = 0usize;
    for i in 0..n {
        if !lv_none[i] {
            continue;
        }
        let b = &mut c.map.buildings[i];
        let k = bd.class.get(&b.class).unwrap_or(&bd.class["other"]);
        let walls_h = (b.eave - b.base - k.plinth).max(0.5);
        let is_lidar = b.attrs.get("__src:eave").is_some_and(|s| s.starts_with("lidar"));
        let cal = if is_lidar { cal_lidar_fh.get(&b.class).copied() } else { None };
        let learned = cal
            .or_else(|| b.year.and_then(|y| learnt_era_fh.get(&(b.class.clone(), era(y, &sd.era_starts))).copied()))
            .or_else(|| learnt_fh.get(&b.class).copied())
            .or_else(|| cal_lidar_fh.get(&b.class).copied());
        let fh = learned.unwrap_or(k.floor_height);
        let est_roof_pad = if cal.is_none() && is_lidar && b.class == "house" && (b.eave - b.base) > 4.0 && b.roof != "flat" && (b.ridge - b.eave).abs() < 0.01 {
            0.8
        } else {
            0.0
        };
        b.levels = ((walls_h - est_roof_pad).max(1.0) / fh).round().clamp(sd.min_storeys.max(bd.levels_valid[0]), bd.levels_valid[1]);
        b.inferred.push("levels".into());
        b.filled.push("levels".into());
        if learned.is_some() {
            lv_site += 1;
        } else {
            lv_def += 1;
        }
        counted_lv += 1;
    }
    crate::signals::record_provenance(c.ledger, "complete", "building_levels", crate::signals::Tier::SiteObservedDist, lv_site);
    crate::signals::record_provenance(c.ledger, "complete", "building_levels", crate::signals::Tier::GlobalDefault, lv_def);

    let mut roof_counts: BTreeMap<String, BTreeMap<String, usize>> = BTreeMap::new();
    let mut samples: BTreeMap<String, Vec<RoofSample>> = BTreeMap::new();
    let mut all_samples: Vec<RoofSample> = Vec::new();
    for i in 0..n {
        let b = &c.map.buildings[i];
        if !was_none(&b.inferred, "roof") && !b.roof.is_empty() && !matches(Some(&b.roof), &rd.not_learnt) {
            *roof_counts.entry(b.class.clone()).or_default().entry(b.roof.clone()).or_default() += 1;
            if let Some(centre) = centres[i] {
                let slope = gx::obb(&polys[i]).map(|(.., half)| (b.ridge - b.eave) / half).filter(|s| {
                    measured[i] && !was_none(&b.inferred, "ridge") && matches(Some(&b.roof), &rd.sloped)
                        && (rd.pitch.valid[0]..=rd.pitch.valid[1]).contains(&s.atan().to_degrees())
                });
                samples.entry(b.class.clone()).or_default().push(RoofSample { centre, shape: b.roof.clone(), slope });
                all_samples.push(RoofSample { centre, shape: b.roof.clone(), slope });
            }
        }
    }
    let learnt_roof: BTreeMap<String, String> = roof_counts
        .into_iter()
        .filter_map(|(cls, counts)| {
            let total: usize = counts.values().sum();
            let (shape, cnt) = counts.into_iter().max_by(|a, b| a.1.cmp(&b.1).then(b.0.cmp(&a.0)))?;
            (total >= rd.learn_min && cnt as f64 >= rd.learn_share * total as f64).then_some((cls, shape))
        })
        .collect();

    let mut roofed = 0usize;
    let mut roof_risen = 0usize;
    for i in 0..n {
        let b = &mut c.map.buildings[i];
        let obb = gx::obb(&polys[i]);
        let half_short = obb.map(|(.., h)| h).unwrap_or(4.0);
        let missing = was_none(&b.inferred, "roof") || b.roof.is_empty();
        let ridge_missing = was_none(&b.inferred, "ridge") || b.ridge < b.eave;
        let (class_shape, class_slope) = centres[i].zip(samples.get(&b.class))
            .filter(|_| missing || ridge_missing)
            .map(|(p, group)| nearby_roofs(group, p, ad.radius, ad.min_samples.max(3), rd.learn_share))
            .unwrap_or_default();
        let (any_shape, any_slope) = if (class_shape.is_none() || class_slope.is_none()) && (missing || ridge_missing) {
            centres[i]
                .map(|p| nearby_roofs(&all_samples, p, ad.radius, ad.min_samples.max(3), rd.learn_share))
                .unwrap_or_default()
        } else {
            (None, None)
        };
        let local_shape = class_shape.or_else(|| (b.class == "other").then_some(any_shape).flatten());
        let slope = class_slope.or(any_slope);
        if missing {
            b.roof = if !ridge_missing && b.ridge - b.eave >= rd.min_rise {
                local_shape
                    .filter(|s| matches(Some(s), &rd.sloped))
                    .map(str::to_owned)
                    .or_else(|| learnt_roof.get(&b.class).filter(|s| matches(Some(s), &rd.sloped)).cloned())
                    .or_else(|| any_shape.filter(|s| matches(Some(s), &rd.sloped)).map(str::to_owned))
                    .unwrap_or_else(|| "gabled".into())
            } else {
                local_shape
                    .map(str::to_owned)
                    .or_else(|| learnt_roof.get(&b.class).cloned())
                    .or_else(|| rd.class.get(&b.class).map(|e| e.shape.default_val()))
                    .unwrap_or_else(|| rd.default.shape.clone())
            };
            b.inferred.push("roof".into());
            roofed += 1;
        }
        if was_none(&b.inferred, "roof_dir") {
            if let Some((_, u, _, _)) = obb {
                b.roof_dir = [u.x, u.y];
                b.inferred.push("roof_dir".into());
            }
        }
        let sloped = matches(Some(&b.roof), &rd.sloped);
        if sloped && (ridge_missing || b.ridge <= b.eave + rd.min_rise - 1e-3) {
            let rise = (half_short.min(rd.max_pitched_width * 0.5) * slope.unwrap_or_else(|| rd.pitch.default.to_radians().tan())).max(rd.min_rise);
            let min_eave_h = b.levels.max(1.0) * 2.134;
            if !ridge_missing && b.ridge - b.base >= min_eave_h + rise {
                b.eave = b.ridge - rise;
            } else {
                b.ridge = b.eave + rise;
            }
            b.inferred.push("roof_height".into());
            roof_risen += 1;
        } else if !sloped && ridge_missing {
            b.ridge = b.eave;
        }
        if b.roof_levels.is_none() {
            let rise = b.ridge - b.eave;
            let lit = b.elements.iter().any(|e| e.kind == "dormer" && e.source == "lidar");
            if lit && rise > sd.head && (1.0 - sd.head / rise >= sd.head_share || rise >= rd.level_height) {
                b.roof_levels = Some(1.0);
                b.inferred.push("roof_levels".into());
            }
        }
        for p in &mut b.parts {
            if p.base < 0.0 {
                p.base = b.base;
                p.inferred.push("base".into());
            }
            if p.eave < 0.0 {
                p.eave = b.eave;
                p.inferred.push("eave".into());
            }
            if p.ridge < 0.0 {
                p.ridge = p.eave.max(b.ridge);
                p.inferred.push("ridge".into());
            }
            if p.levels <= 0.0 {
                p.levels = b.levels;
            }
            if p.roof.is_empty() {
                p.roof = if b.roof.is_empty() { "flat".into() } else { b.roof.clone() };
                p.inferred.push("roof".into());
            }
            if p.roof_dir == [0.0, 0.0] {
                p.roof_dir = b.roof_dir;
            }
            if matches(Some(&p.roof), &rd.sloped) && p.ridge <= p.eave + rd.min_rise - 1e-3 {
                let p_half = gx::obb(&poly_of_pts(&p.rings)).map(|(.., h)| h).unwrap_or(half_short);
                let p_rise = (p_half.min(rd.max_pitched_width * 0.5) * slope.unwrap_or_else(|| rd.pitch.default.to_radians().tan())).max(rd.min_rise);
                let p_min_eave = p.levels.max(1.0) * 2.134;
                if p.ridge - p.base >= p_min_eave + p_rise {
                    p.eave = p.ridge - p_rise;
                } else {
                    p.ridge = p.eave + p_rise;
                }
                p.inferred.push("roof_height".into());
            }
        }
    }

    let mut street_seg = gx::SegIndex::new();
    for s in c.map.streets.iter().filter(|s| !s.bridge) {
        street_seg.add_line(&crate::common::line(&s.line), 0);
    }
    let mut lot_front = vec![None; n];
    let mut bld_lot = vec![None::<usize>; n];
    for (li, lot) in c.map.lots.iter().enumerate() {
        for &bi in &lot.buildings {
            if bi < n && bld_lot[bi].is_none() {
                bld_lot[bi] = Some(li);
            }
        }
        let Some(front) = lot.frontage.first().and_then(|r| r.get(r.len() / 2)) else { continue };
        for &bi in &lot.buildings {
            if let Some(slot) = lot_front.get_mut(bi) {
                *slot = Some(crate::common::p(*front));
            }
        }
    }
    let walk_surfaces: Vec<(MultiPolygon, Option<geo::Rect>)> = c
        .map
        .surfaces
        .iter()
        .filter(|s| s.kind == "walk")
        .map(|s| {
            let mp = poly_of_pts(&s.rings);
            let bb = mp.bounding_rect();
            (mp, bb)
        })
        .collect();
    let drive_surfaces: Vec<(Option<usize>, MultiPolygon, Option<geo::Rect>)> = c
        .map
        .surfaces
        .iter()
        .filter(|s| s.kind == "driveway")
        .map(|s| {
            let mp = poly_of_pts(&s.rings);
            let bb = mp.bounding_rect();
            (s.lot, mp, bb)
        })
        .collect();
    let path_lines: Vec<(Vec<P>, Option<geo::Rect>)> = c
        .area
        .map(|area| {
            area.paths
                .iter()
                .filter(|p| matches(Some(&p.class), "footway|path|steps|pedestrian") && p.line.len() >= 2)
                .map(|p| {
                    let line: Vec<P> = p.line.iter().map(|q| P { x: q[0], y: q[1] }).collect();
                    let bb = geo::LineString::new(line.clone()).bounding_rect();
                    (line, bb)
                })
                .collect()
        })
        .unwrap_or_default();
    let bld_bbs: Vec<Option<geo::Rect>> = polys.iter().map(|p| p.bounding_rect()).collect();
    let dist_to_mp = |p: P, mp: &MultiPolygon| -> f64 {
        if mp.0.is_empty() { f64::INFINITY } else { Euclidean.distance(&geo::Point(p), mp) }
    };
    let mut walk_doors_added = 0usize;
    for i in 0..n {
        let b = &c.map.buildings[i];
        if !b.doors.is_empty() || b.open || areas[i] < 20.0 {
            continue;
        }
        if !b.shop && !matches(Some(&b.class), &dd.door_classes) {
            continue;
        }
        if matches(Some(&b.kind), "garage|garages|shed|carport") {
            continue;
        }
        let Some(bb) = bld_bbs[i] else { continue };
        let pad = dd.walk_snap + 0.5;
        let walks: Vec<&MultiPolygon> = walk_surfaces
            .iter()
            .filter(|(_, wbb)| wbb.is_some_and(|r| r.max().x >= bb.min().x - pad && r.min().x <= bb.max().x + pad && r.max().y >= bb.min().y - pad && r.min().y <= bb.max().y + pad))
            .map(|(mp, _)| mp)
            .collect();
        let paths: Vec<&Vec<P>> = path_lines
            .iter()
            .filter(|(_, pbb)| pbb.is_some_and(|r| r.max().x >= bb.min().x - pad && r.min().x <= bb.max().x + pad && r.max().y >= bb.min().y - pad && r.min().y <= bb.max().y + pad))
            .map(|(l, _)| l)
            .collect();
        if walks.is_empty() && paths.is_empty() {
            continue;
        }
        let lot_idx = bld_lot[i];
        let drives: Vec<&MultiPolygon> = drive_surfaces
            .iter()
            .filter(|(dlot, _, dbb)| {
                (lot_idx.is_some() && *dlot == lot_idx)
                    || dbb.is_some_and(|r| r.max().x >= bb.min().x - pad && r.min().x <= bb.max().x + pad && r.max().y >= bb.min().y - pad && r.min().y <= bb.max().y + pad)
            })
            .map(|(_, mp, _)| mp)
            .collect();
        let fronts: Vec<(P, P)> = lot_idx
            .and_then(|li| c.map.lots.get(li))
            .map(|l| {
                l.frontage
                    .iter()
                    .filter_map(|r| (r.len() >= 2).then(|| (crate::common::p(r[0]), crate::common::p(r[r.len() - 1]))))
                    .collect()
            })
            .unwrap_or_default();
        let other_blds: Vec<usize> = (0..n)
            .filter(|&oi| oi != i && bld_bbs[oi].is_some_and(|r| r.max().x >= bb.min().x - 1.0 && r.min().x <= bb.max().x + 1.0 && r.max().y >= bb.min().y - 1.0 && r.min().y <= bb.max().y + 1.0))
            .collect();
        let mut best: Option<(f64, P, P)> = None;
        for pg in &polys[i].0 {
            let pg = geo::Orient::orient(pg, geo::orient::Direction::Default);
            for seg in pg.exterior().0.windows(2) {
                let (a, c_pt) = (seg[0], seg[1]);
                let len = gx::dist(a, c_pt);
                if len < 1.2 {
                    continue;
                }
                let t_dir = gx::norm(gx::sub(c_pt, a));
                let n_dir = gx::mul(gx::perp(t_dir), -1.0);
                let steps = ((len / 0.5).floor() as usize).max(2);
                for s_idx in 1..steps {
                    let frac = s_idx as f64 / steps as f64;
                    let p = gx::lerp(a, c_pt, frac);
                    let probe = gx::add(p, gx::mul(n_dir, 0.35));
                    if other_blds.iter().any(|&oi| polys[oi].contains(&geo::Point(probe))) {
                        continue;
                    }
                    let d_walk = walks.iter().map(|wk| dist_to_mp(p, wk).min(dist_to_mp(probe, wk))).fold(f64::INFINITY, f64::min);
                    let d_path = paths.iter().map(|l| gx::line_dist(p, l)).fold(f64::INFINITY, f64::min);
                    let d_contact = d_walk.min(d_path);
                    if d_contact > dd.walk_snap {
                        continue;
                    }
                    if !drives.is_empty() {
                        let d_drive = drives.iter().map(|dr| dist_to_mp(gx::add(p, gx::mul(n_dir, 0.5)), dr)).fold(f64::INFINITY, f64::min);
                        if d_drive <= 0.3 && d_walk > 0.6 && d_path > 0.8 {
                            continue;
                        }
                    }
                    let front_bonus = if !fronts.is_empty()
                        && fronts.iter().any(|&(fa, fb)| {
                            let mid = gx::lerp(fa, fb, 0.5);
                            gx::dot(n_dir, gx::norm(gx::sub(mid, p))) > 0.3
                        }) {
                        0.15
                    } else {
                        0.0
                    };
                    let score = d_contact - front_bonus;
                    if best.is_none_or(|x| score < x.0) {
                        best = Some((score, p, n_dir));
                    }
                }
            }
        }
        if let Some((_, p, n_dir)) = best {
            let (kind, dim) = if b.shop || b.class == "commercial" { ("shop", &dd.size.shop) } else { ("front", &dd.size.door) };
            c.map.buildings[i].doors.push(Door {
                p: gx::round_pt(p),
                dir: [n_dir.x, n_dir.y],
                width: dim.width,
                height: dim.height,
                kind: kind.into(),
                inferred: true,
                filled_by: "fill/complete/walk".into(),
            });
            walk_doors_added += 1;
        }
    }
    let access = entrance::Access::new(&polys, c.map.meta.half_size, dd.clearance);
    let mut doors_added = 0usize;
    let mut doors_front = 0usize;
    let mut doors_street = 0usize;
    for i in 0..n {
        if !c.map.buildings[i].doors.is_empty() || !main_of(&c.map.buildings[i].class) {
            continue;
        }
        let Some(center) = centres[i] else { continue };
        let from_front = lot_front[i].is_some();
        let target = lot_front[i].or_else(|| street_seg.near(center, 120.0).map(|(q, _, _)| q));
        let Some(t) = target else { continue };
        let (kind, dim) = if c.map.buildings[i].shop { ("shop", &dd.size.shop) } else { ("front", &dd.size.door) };
        if let Some((m, dir)) = access.choose(&polys[i], t, dim.width) {
            c.map.buildings[i].doors.push(Door {
                p: gx::round_pt(m),
                dir: [dir.x, dir.y],
                width: dim.width,
                height: dim.height,
                kind: kind.into(),
                inferred: true,
                filled_by: "fill/complete".into(),
            });
            doors_added += 1;
            if from_front {
                doors_front += 1;
            } else {
                doors_street += 1;
            }
        }
    }
    crate::signals::record_provenance(c.ledger, "complete", "building_doors", crate::signals::Tier::LocalNeighbour, walk_doors_added);
    crate::signals::record_provenance(c.ledger, "complete", "building_doors", crate::signals::Tier::SiteObservedDist, doors_front);
    crate::signals::record_provenance(c.ledger, "complete", "building_doors", crate::signals::Tier::GlobalDefault, doors_street);

    for b in &mut c.map.buildings {
        b.inferred.retain(|x| !x.starts_with("__none:"));
        b.inferred.sort();
        b.inferred.dedup();
        b.attrs.retain(|k, _| k != "__source" && !k.starts_with("__src:"));
    }

    if ext > 0 {
        c.ledger.infer("buildings attached to main host building (fill/complete)", ext);
    }
    if walls > 0 {
        c.ledger.infer("building wall materials from attached host or shared walls (fill/complete)", walls);
    }
    if terraced > 0 {
        c.ledger.infer("buildings in touching house rows tagged terrace (fill/complete)", terraced);
    }
    if by_levels + by_group + by_near + by_default_h > 0 {
        c.ledger.infer("building heights inferred from levels, group, neighbours or defaults (fill/complete)", by_levels + by_group + by_near + by_default_h);
    }
    if counted_lv > 0 {
        c.ledger.infer("building storeys inferred from measured/completed heights (fill/complete)", counted_lv);
    }
    if roofed + roof_risen > 0 {
        c.ledger.infer("building roof shapes and heights completed (fill/complete)", roofed + roof_risen);
    }
    if walk_doors_added > 0 {
        c.ledger.infer("doors at walk/path building contacts (fill/complete)", walk_doors_added);
    }
    if doors_added > 0 {
        c.ledger.infer("building front doors inferred facing street frontage (fill/complete)", doors_added);
    }
    Ok(())
}

#[derive(Deserialize)]
struct WalkClassDef {
    sidewalk_share: Option<TomlValOrEst<f64>>,
}

#[derive(Deserialize)]
struct WalkConceptDef {
    sidewalk_width: TomlValOrEst<f64>,
    shared_min_width: f64,
    presence_share: f64,
    class: BTreeMap<String, WalkClassDef>,
}

fn trim_street_edges(roads: &MultiPolygon, surfaces: &mut Vec<Surface>, curbs: &mut Vec<Curb>) {
    use geo::{BooleanOps, Buffer, LineString, MultiLineString};
    if roads.0.is_empty() {
        return;
    }
    let boxes = gx::PolyBoxes::of(roads);
    surfaces.retain_mut(|s| {
        if s.lift <= 0.0 {
            return true;
        }
        let patch = gx::poly_of(&s.rings);
        let nearby = boxes.near(&patch);
        if !nearby.0.is_empty() {
            s.rings = gx::rings_of(&gx::minus(&patch, &nearby));
        }
        !s.rings.is_empty()
    });
    let Some(template) = curbs.first().cloned() else { return };
    let lines = MultiLineString(curbs.iter().map(|c| LineString::new(crate::common::line(&c.line))).collect());
    let interior = roads.buffer(-0.08);
    if interior.0.is_empty() {
        return;
    }
    *curbs = interior.clip(&lines, true).0.into_iter()
        .filter(|l| gx::length(&l.0) > 0.20)
        .map(|l| Curb { line: gx::line_of(&l.0), ..template.clone() })
        .collect();
}

fn lanes_for_w(class: &str, w_eff: f64, h_diff: f64, oneway: bool, lane_w: f64, q75: Option<f64>) -> u32 {
    if matches!(class, "service" | "alley" | "driveway" | "parking_aisle") {
        if w_eff >= 5.2 { 2 } else { 1 }
    } else if class == "link" || class == "busway" {
        if w_eff < 5.6 { 1 } else { (w_eff / lane_w).round().clamp(1.0, 4.0) as u32 }
    } else if oneway {
        if w_eff < 5.0 { 1 } else { (w_eff / lane_w).round().clamp(1.0, 8.0) as u32 }
    } else if matches!(class, "residential" | "unclassified" | "road") {
        if w_eff < 4.6 {
            1
        } else if w_eff < 11.2 {
            2
        } else {
            (((w_eff / lane_w).round() as u32) / 2 * 2).clamp(2, 6)
        }
    } else if w_eff < 5.0 && class == "tertiary" {
        1
    } else if w_eff < 11.0 || q75.is_some_and(|q| q < 10.8 && w_eff <= q) {
        2
    } else if w_eff < 13.0 {
        if h_diff >= 2.2 {
            3
        } else if w_eff >= 12.2 {
            4
        } else {
            2
        }
    } else {
        (((w_eff / lane_w).round() as u32) / 2 * 2).clamp(4, 10)
    }
}

fn streets_and_paths(c: &mut Ctx) -> Result<MultiPolygon> {
    let curbh = c.map.meta.curb_height.max(0.05);
    let mut name_half: BTreeMap<String, Vec<[f64; 2]>> = BTreeMap::new();
    let mut class_half: BTreeMap<String, Vec<f64>> = BTreeMap::new();
    let mut class_walk: BTreeMap<String, Vec<f64>> = BTreeMap::new();
    let mut class_verge: BTreeMap<String, Vec<f64>> = BTreeMap::new();
    let mut all_walk = vec![];
    let mut site_lane_w = vec![];
    let mut by_class_lw: BTreeMap<String, Vec<f64>> = BTreeMap::new();
    let mut by_class_w: BTreeMap<String, Vec<f64>> = BTreeMap::new();
    let mut by_class_oneway_w: BTreeMap<String, Vec<f64>> = BTreeMap::new();

    let park_deduct = |s: &map::schema::Street| -> f64 {
        [0, 1]
            .iter()
            .filter_map(|&side| (!s.parking[side].position.is_empty() && matches(Some(&s.parking[side].position), "lane|yes")).then_some(s.parking[side].depth))
            .sum()
    };

    for s in &c.map.streets {
        let mut obs_w = [None, None];
        for side in 0..2 {
            let h_key = if side == 0 { "half_0" } else { "half_1" };
            let w_key = if side == 0 { "sidewalk_0" } else { "sidewalk_1" };
            let v_key = if side == 0 { "verge_0" } else { "verge_1" };
            if !was_none(&s.inferred, h_key) && s.half[side] > 0.0 {
                class_half.entry(s.class.clone()).or_default().push(s.half[side]);
                obs_w[side] = Some(s.half[side]);
            }
            if !was_none(&s.inferred, w_key) && s.sidewalk[side] > 0.0 {
                class_walk.entry(s.class.clone()).or_default().push(s.sidewalk[side]);
                all_walk.push(s.sidewalk[side]);
            }
            if !was_none(&s.inferred, v_key) && s.verge[side] > 0.0 {
                class_verge.entry(s.class.clone()).or_default().push(s.verge[side]);
            }
        }
        if !s.name.is_empty() && !was_none(&s.inferred, "half_0") && !was_none(&s.inferred, "half_1") {
            name_half.entry(s.name.clone()).or_default().push(s.half);
        }
        if !s.context && !matches!(s.class.as_str(), "pedestrian" | "living_street") {
            let w_raw = match (obs_w[0], obs_w[1]) {
                (Some(h0), Some(h1)) => Some(h0 + h1),
                (Some(h), None) | (None, Some(h)) => Some(2.0 * h),
                (None, None) => None,
            };
            if let Some(wr) = w_raw {
                let w_eff = (wr - park_deduct(s)).max(2.0);
                by_class_w.entry(s.class.clone()).or_default().push(w_eff);
                if s.oneway && !was_none(&s.inferred, "oneway") {
                    by_class_oneway_w.entry(s.class.clone()).or_default().push(w_eff);
                }
                if !was_none(&s.inferred, "lanes") && s.lanes >= 1 {
                    let lw = w_eff / s.lanes as f64;
                    if (2.4..=4.6).contains(&lw) {
                        site_lane_w.push(lw);
                        by_class_lw.entry(s.class.clone()).or_default().push(lw);
                    }
                }
            }
        }
    }

    let sw = map::street::StreetWidths::load().ok();
    let walk_def = defs::load::<WalkConceptDef>("concepts/street").ok();
    let sw_lane_w = sw.as_ref().map_or(3.3, |w| w.lane_width);
    let lane_w_global = if site_lane_w.len() >= 5 {
        map::median(&mut site_lane_w).unwrap_or(sw_lane_w).clamp(2.7, 4.1)
    } else {
        sw_lane_w
    };
    let class_q: BTreeMap<String, (f64, f64, f64)> = by_class_w
        .into_iter()
        .filter_map(|(k, mut v)| (v.len() >= 2).then(|| Some((k, (map::quantile(&mut v, 0.25)?, map::quantile(&mut v, 0.50)?, map::quantile(&mut v, 0.75)?)))).flatten())
        .collect();
    let class_ow_med: BTreeMap<String, f64> = by_class_oneway_w
        .into_iter()
        .filter_map(|(k, mut v)| (v.len() >= 2).then(|| map::quantile(&mut v, 0.50)).flatten().map(|m| (k, m)))
        .collect();
    let med_class_lw: BTreeMap<String, f64> = by_class_lw
        .into_iter()
        .filter(|(_, v)| v.len() >= 3)
        .filter_map(|(k, mut v)| Some((k, map::quantile(&mut v, 0.50)?)))
        .collect();

    let place_walk = map::median(&mut all_walk);
    let med_class_half: BTreeMap<String, f64> = class_half.into_iter().filter_map(|(k, mut v)| Some((k, map::median(&mut v)?))).collect();
    let med_class_walk: BTreeMap<String, f64> = class_walk.into_iter().filter_map(|(k, mut v)| Some((k, map::median(&mut v)?))).collect();
    let med_class_verge: BTreeMap<String, f64> = class_verge.into_iter().filter_map(|(k, mut v)| Some((k, map::median(&mut v)?))).collect();

    let mut new_surfaces = vec![];
    let mut new_curbs = vec![];
    let mut filled_streets = 0usize;
    let mut lanes_site = 0usize;
    let mut lanes_def = 0usize;

    for s in &mut c.map.streets {
        let mut any_filled = false;
        let same_name = (!s.name.is_empty()).then(|| name_half.get(&s.name).and_then(|v| v.first().copied())).flatten();
        let fallback_h = med_class_half.get(&s.class).copied();
        let lanes = (!was_none(&s.inferred, "lanes")).then_some(s.lanes);
        let sw_surf = [s.attrs.remove("__sw_surf0").unwrap_or_else(|| "concrete".into()), s.attrs.remove("__sw_surf1").unwrap_or_else(|| "concrete".into())];
        let src = s.attrs.remove("__source").unwrap_or_else(|| "street".into());

        let h_missing = [was_none(&s.inferred, "half_0") || s.half[0] <= 0.0, was_none(&s.inferred, "half_1") || s.half[1] <= 0.0];
        let limit_half = match s.class.as_str() {
            "track" | "driveway" | "alley" => Some(2.5),
            "service" | "parking_aisle" => Some(3.5),
            "living_street" | "residential" => Some(4.25),
            _ => None,
        };
        let min_lane_half = lanes.unwrap_or(0) as f64 * (sw_lane_w * 0.5);
        for side in 0..2 {
            if h_missing[side] {
                let raw = same_name
                    .map(|nh| nh[side])
                    .or(fallback_h)
                    .unwrap_or_else(|| sw.as_ref().map_or(4.5, |w| w.half_and_verge(&s.class, None, lanes.map(|l| l as f64)).0));
                s.half[side] = if let Some(lim) = limit_half {
                    raw.clamp(min_lane_half, min_lane_half.max(lim))
                } else {
                    raw
                };
                s.inferred.push(if side == 0 { "half_0" } else { "half_1" }.into());
                s.filled.push("width".into());
                any_filled = true;
            }
        }
        if was_none(&s.inferred, "oneway") {
            s.oneway = s.class.ends_with("_link");
            s.inferred.push("oneway".into());
        }
        if (was_none(&s.inferred, "lanes") || s.lanes == 0) && !matches!(s.class.as_str(), "pedestrian" | "living_street") {
            let lane_w = med_class_lw.get(&s.class).copied().unwrap_or(lane_w_global).clamp(2.7, 4.1);
            let q75 = class_q.get(&s.class).map(|x| x.2);
            let pd = park_deduct(s);
            let (w_eff, h_diff, from_site) = if !h_missing[0] && !h_missing[1] {
                ((s.half[0] + s.half[1] - pd).max(2.0), (s.half[0] - s.half[1]).abs(), true)
            } else if !h_missing[0] || !h_missing[1] {
                let h_obs = if !h_missing[0] { s.half[0] } else { s.half[1] };
                ((2.0 * h_obs - pd).max(2.0), 0.0, true)
            } else if let Some(w_q50) = if s.oneway { class_ow_med.get(&s.class).copied() } else { class_q.get(&s.class).map(|x| x.1) } {
                ((w_q50 - pd).max(2.0), 0.0, true)
            } else {
                ((s.half[0] + s.half[1] - pd).max(2.0), (s.half[0] - s.half[1]).abs(), false)
            };
            s.lanes = lanes_for_w(&s.class, w_eff, h_diff, s.oneway, lane_w, q75);
            s.inferred.push("lanes".into());
            s.filled.push("lanes".into());
            if from_site {
                lanes_site += 1;
            } else {
                lanes_def += 1;
            }
            any_filled = true;
        }
        let v_missing = [was_none(&s.inferred, "verge_0"), was_none(&s.inferred, "verge_1")];
        for side in 0..2 {
            if v_missing[side] {
                s.verge[side] = med_class_verge.get(&s.class).copied().unwrap_or(0.0);
            }
        }
        let sp = [
            if s.inferred.iter().any(|x| x == "__sp0:false") {
                Some(false)
            } else if s.inferred.iter().any(|x| x == "__sp0:true") {
                Some(true)
            } else {
                None
            },
            if s.inferred.iter().any(|x| x == "__sp1:false") {
                Some(false)
            } else if s.inferred.iter().any(|x| x == "__sp1:true") {
                Some(true)
            } else {
                None
            },
        ];
        let w_missing = [was_none(&s.inferred, "sidewalk_0"), was_none(&s.inferred, "sidewalk_1")];
        let class_walk_def = walk_def.as_ref().map_or(0.0, |wd| {
            let resolved = if s.class.ends_with("_link") { "link" } else { s.class.as_str() };
            let share = wd
                .class
                .get(resolved)
                .and_then(|c| c.sidewalk_share.as_ref())
                .or_else(|| wd.class.get("default").and_then(|c| c.sidewalk_share.as_ref()))
                .map_or(0.0, TomlValOrEst::default_val);
            if share >= wd.presence_share { wd.shared_min_width } else { 0.0 }
        });
        let sw_min = walk_def.as_ref().map_or(1.5, |wd| wd.sidewalk_width.default_val());
        let sw_default = med_class_walk.get(&s.class).copied().or(place_walk).unwrap_or(class_walk_def);
        for side in 0..2 {
            if w_missing[side] {
                s.sidewalk[side] = match sp[side] {
                    Some(false) => 0.0,
                    Some(true) => sw_default.max(sw_min),
                    None => class_walk_def,
                };
                if s.sidewalk[side] > 0.0 {
                    s.inferred.push(if side == 0 { "sidewalk_0" } else { "sidewalk_1" }.into());
                    s.filled.push("sidewalk".into());
                    any_filled = true;
                }
            }
        }
        if s.surface.is_empty() {
            s.surface = if s.class == "track" { "gravel" } else { "asphalt" }.into();
            s.inferred.push("surface".into());
            s.filled.push("surface".into());
            any_filled = true;
        }
        let curbed = if s.inferred.iter().any(|x| x == "__set:curbed") {
            true
        } else if was_none(&s.inferred, "curbed") {
            let has_sw = s.sidewalk[0] > 0.0 || s.sidewalk[1] > 0.0;
            if has_sw {
                s.inferred.push("curbed".into());
                any_filled = true;
            }
            has_sw
        } else {
            false
        };

        let pts: Vec<P> = s.line.iter().map(|q| P { x: q[0], y: q[1] }).collect();
        if !s.context && pts.len() >= 2 && (h_missing[0] || h_missing[1] || w_missing[0] || w_missing[1] || v_missing[0] || v_missing[1]) {
            if h_missing[0] || h_missing[1] {
                let cw = gx::strip(&pts, s.half[0], s.half[1]);
                if !cw.0.is_empty() {
                    let cw_kind = map::surface::normalize_carriageway_surface(&s.surface).unwrap_or("paved").to_string();
                    new_surfaces.push(Surface {
                        kind: cw_kind.clone(),
                        rings: gx::rings_of(&cw),
                        lot: None,
                        inferred: true,
                        source: src.clone(),
                        lift: 0.0,
                        area_use: String::new(),
                        filled_by: "fill/complete".into(),
                        material: cw_kind,
                        colour: vec![],
                    });
                }
            }
            for side in 0..2 {
                if s.verge[side] > 0.0 && (v_missing[side] || h_missing[side]) {
                    let from = s.half[side];
                    let to = from + s.verge[side];
                    let vg = if side == 0 { gx::strip(&pts, to, -from) } else { gx::strip(&pts, -from, to) };
                    if !vg.0.is_empty() {
                        new_surfaces.push(Surface {
                            kind: "grass".into(),
                            rings: gx::rings_of(&vg),
                            lot: None,
                            inferred: true,
                            source: src.clone(),
                            lift: curbh,
                            area_use: String::new(),
                            filled_by: "fill/complete".into(),
                            material: String::new(),
                            colour: vec![],
                        });
                    }
                }
                if s.sidewalk[side] > 0.0 && (w_missing[side] || v_missing[side] || h_missing[side]) {
                    let from = s.half[side] + s.verge[side];
                    let to = from + s.sidewalk[side];
                    let wk = if side == 0 { gx::strip(&pts, to, -from) } else { gx::strip(&pts, -from, to) };
                    if !wk.0.is_empty() {
                        new_surfaces.push(Surface {
                            kind: map::surface::normalize_surface(&sw_surf[side]).unwrap_or("concrete").into(),
                            rings: gx::rings_of(&wk),
                            lot: None,
                            inferred: true,
                            source: src.clone(),
                            lift: curbh,
                            area_use: String::new(),
                            filled_by: "fill/complete".into(),
                            material: String::new(),
                            colour: vec![],
                        });
                    }
                }
                if curbed && h_missing[side] {
                    let offset = if side == 0 { s.half[0] } else { -s.half[1] };
                    let cl = shift_line(&pts, offset);
                    if cl.len() >= 2 {
                        new_curbs.push(Curb {
                            line: gx::line_of(&cl),
                            height: curbh,
                            lowered: false,
                            inferred: true,
                            filled_by: "fill/complete".into(),
                        });
                    }
                }
            }
        }
        s.inferred.retain(|x| !x.starts_with("__none:") && !x.starts_with("__set:") && !x.starts_with("__sp"));
        s.filled.sort();
        s.filled.dedup();
        if any_filled {
            filled_streets += 1;
        }
    }

    for cur in &mut c.map.curbs {
        if cur.height < 0.0 {
            cur.height = curbh;
            cur.inferred = true;
            cur.filled_by = "fill/complete".into();
        }
    }
    for s in &mut c.map.surfaces {
        if s.lift < 0.0 {
            s.lift = 0.0;
        }
    }
    let roads = crate::common::carriageways(c.map);
    trim_street_edges(&roads, &mut new_surfaces, &mut new_curbs);
    c.map.surfaces.extend(new_surfaces);
    c.map.curbs.extend(new_curbs);

    for br in &mut c.map.bridges {
        if br.parapet_height < 0.0 {
            br.parapet_height = 1.1;
            br.inferred.push("parapet_height".into());
        }
        if br.parapet.is_empty() {
            br.parapet = "steel".into();
            br.inferred.push("parapet".into());
        }
    }
    for rl in &mut c.map.rails {
        if rl.gauge < 0.0 {
            rl.gauge = 1.435;
            rl.inferred = true;
        }
    }

    if let Some(area) = c.area {
        let pd: PathDef = defs::load("concepts/path")?;
        let mut path_surfaces = 0usize;
        for ap in &area.paths {
            if ap.class == "tree_row" || ap.line.len() < 2 {
                continue;
            }
            let pts: Vec<P> = ap.line.iter().map(|q| P { x: q[0], y: q[1] }).collect();
            let wd = ap.width.unwrap_or_else(|| pd.width.get(&ap.class).map(|w| w.default_val()).unwrap_or(1.5));
            let surf = ap
                .surface
                .as_deref()
                .and_then(map::surface::normalize_surface)
                .unwrap_or_else(|| {
                    if ap.class == "cycleway" {
                        "asphalt"
                    } else {
                        map::surface::normalize_surface(&pd.default_surface).unwrap_or("walk")
                    }
                })
                .to_string();
            let strip = gx::strip(&pts, wd / 2.0, wd / 2.0);
            if !strip.0.is_empty() {
                c.map.surfaces.push(Surface {
                    kind: surf.clone(),
                    rings: gx::rings_of(&strip),
                    lot: None,
                    inferred: ap.width.is_none() || ap.surface.is_none(),
                    source: ap.source.clone(),
                    lift: 0.0,
                    area_use: String::new(),
                    filled_by: if ap.width.is_none() || ap.surface.is_none() { "fill/complete".into() } else { String::new() },
                    material: surf,
                    colour: vec![],
                });
                path_surfaces += 1;
            }
            if ap.steps {
                let len = gx::length(&pts);
                let count = ap.step_count.unwrap_or_else(|| (len / pd.steps.going).round().max(2.0) as u32);
                c.map.steps.push(Steps {
                    line: ap.line.clone(),
                    width: wd,
                    count,
                    riser: pd.steps.riser,
                    handrail: [false, false],
                    source: ap.source.clone(),
                    inferred: if ap.step_count.is_none() { vec!["count".into()] } else { vec![] },
                });
            }
        }
        if path_surfaces > 0 {
            c.ledger.infer("unmeasured path surfaces/steps completed from path claims (fill/complete)", path_surfaces);
        }
    }
    if filled_streets > 0 {
        c.ledger.infer("street profiles, widths and curbs completed (fill/complete)", filled_streets);
    }
    crate::signals::record_provenance(c.ledger, "complete", "street_lanes", crate::signals::Tier::SiteObservedDist, lanes_site);
    crate::signals::record_provenance(c.ledger, "complete", "street_lanes", crate::signals::Tier::GlobalDefault, lanes_def);
    Ok(roads)
}

fn barriers_drives_and_yards(c: &mut Ctx) -> Result<()> {
    let mut drive_mats: BTreeMap<String, usize> = BTreeMap::new();
    for s in &c.map.surfaces {
        if s.kind == "driveway" && !s.material.is_empty() {
            *drive_mats.entry(s.material.clone()).or_default() += 1;
        }
    }
    let drive_mode = drive_mats.into_iter().max_by(|a, b| a.1.cmp(&b.1).then(b.0.cmp(&a.0))).map(|(m, _)| m).unwrap_or_else(|| "asphalt".into());
    let mut drive_filled = 0usize;
    for s in &mut c.map.surfaces {
        if s.kind == "driveway" && s.material.is_empty() {
            s.material = drive_mode.clone();
            s.inferred = true;
            s.filled_by = "fill/complete".into();
            drive_filled += 1;
        }
    }
    if drive_filled > 0 {
        c.ledger.infer("driveway materials completed from place mode (fill/complete)", drive_filled);
    }

    let bd: BarrierDef = defs::load("concepts/barrier")?;
    let mut kind_heights: BTreeMap<String, Vec<f64>> = BTreeMap::new();
    for b in &c.map.barriers {
        if b.height > 0.0 && b.height.is_finite() {
            kind_heights.entry(b.kind.clone()).or_default().push(b.height);
        }
    }
    let kind_med: BTreeMap<String, f64> = kind_heights.into_iter().filter_map(|(k, mut v)| Some((k, map::median(&mut v)?))).collect();

    let lot_polys: Vec<MultiPolygon> = c.map.lots.iter().map(|l| poly_of_pts(&l.rings)).collect();
    for l in &mut c.map.lots {
        l.barriers.clear();
    }
    let masonry_mat = crate::terrain::masonry_wall_material(c.map);
    let mut bar_filled = 0usize;
    for (bi, b) in c.map.barriers.iter_mut().enumerate() {
        let mut did = false;
        if b.form.is_empty() || b.form == bd.unknown {
            b.form = bd
                .kind_form
                .get(&b.kind)
                .cloned()
                .unwrap_or_else(|| if matches(Some(&b.kind), &bd.wall_kinds) { "wall".into() } else { "panel".into() });
            b.attr_src.insert("form".into(), "fill/complete".into());
            did = true;
        }
        if (b.kind.is_empty() || b.kind == bd.untyped) && bd.form_kind.contains_key(&b.form) {
            b.kind = bd.form_kind[&b.form].clone();
            b.attr_src.insert("kind".into(), "fill/complete".into());
            did = true;
        }
        if b.material.is_empty() || b.material == bd.unknown {
            let mat = if matches(Some(&b.kind), &bd.wall_kinds) || b.form == "wall" {
                masonry_mat.into()
            } else if let Some(m) = bd.form_material.get(&b.form) {
                m.clone()
            } else {
                "wood".into()
            };
            b.material = mat;
            b.attr_src.insert("material".into(), "fill/complete".into());
            did = true;
        }
        if !b.height.is_finite() || b.height < 0.0 {
            b.height = kind_med.get(&b.kind).copied().or_else(|| bd.kind.get(&b.kind).map(|k| k.height.default_val())).unwrap_or(1.5);
            b.attr_src.insert("height".into(), "fill/complete".into());
            did = true;
        }
        if let Some(base) = b.base.as_mut().filter(|x| !x.height.is_finite()) {
            base.height = bd.plinth_height;
            b.attr_src.insert("base_height".into(), "fill/complete".into());
            did = true;
        }
        if did {
            b.inferred = true;
            if b.filled_by.is_empty() {
                b.filled_by = "fill/complete".into();
            }
            bar_filled += 1;
        }
        if b.line.len() >= 2 {
            let pts: Vec<P> = b.line.iter().map(|q| P { x: q[0], y: q[1] }).collect();
            let (m, t) = gx::along(&pts, gx::length(&pts) / 2.0);
            let at = |s: f64| {
                let q = geo::Point(gx::add(m, gx::mul(gx::perp(t), s * bd.lot_probe)));
                lot_polys.iter().position(|lp| lp.contains(&q))
            };
            let (l, r) = (at(1.0), at(-1.0));
            b.lot = l.or(r).or(b.lot);
            b.neighbour = r.filter(|_| l.is_some()).filter(|x| Some(*x) != l);
        }
        for x in [b.lot, b.neighbour].into_iter().flatten() {
            if let Some(lot) = c.map.lots.get_mut(x) {
                lot.barriers.push(bi);
            }
        }
    }
    if bar_filled > 0 {
        c.ledger.infer("barrier forms, materials and heights completed (fill/complete)", bar_filled);
    }

    let bld_polys: Vec<MultiPolygon> = c.map.buildings.iter().map(|b| poly_of_pts(&b.rings)).collect();
    let blds_union = gx::union_all(&bld_polys);
    let blds_idx = gx::PolyBoxes::of(&blds_union);
    let drive_polys: Vec<MultiPolygon> = c.map.surfaces.iter().filter(|s| s.kind == "driveway").map(|s| poly_of_pts(&s.rings)).collect();
    let mut yards_n = 0usize;
    let map_ro = c.map.clone();
    for (li, lot) in c.map.lots.iter_mut().enumerate() {
        let Some(h) = lot.house.and_then(|id| map_ro.buildings.iter().position(|b| b.id == id)) else { continue };
        let Some(front) = crate::anchor::lot::front_of(&map_ro, lot) else { continue };
        let hp = &bld_polys[h];
        let lp = &lot_polys[li];
        let (fc, fnrm) = front;
        let t = gx::perp(fnrm);
        let ring: Vec<P> = hp.0.iter().flat_map(|p| p.exterior().0.clone()).collect();
        let d_front = ring.iter().map(|p| gx::dot(gx::sub(*p, fc), fnrm)).fold(0.0f64, f64::max);
        let d_back = ring.iter().map(|p| -gx::dot(gx::sub(*p, fc), fnrm)).fold(0.0f64, f64::max);
        let (u0, u1) = ring.iter().map(|p| gx::dot(gx::sub(*p, fc), t)).fold((f64::MAX, f64::MIN), |m, u| (m.0.min(u), m.1.max(u)));
        let open = gx::minus(lp, &blds_idx.near(lp));
        let Some(r) = open.bounding_rect() else { continue };
        let cell = 2.0;
        let (nx, ny) = ((r.width() / cell).ceil() as usize, (r.height() / cell).ceil() as usize);
        if nx == 0 || ny == 0 {
            continue;
        }
        let at = |i: usize, j: usize| P { x: r.min().x + (i as f64 + 0.5) * cell, y: r.min().y + (j as f64 + 0.5) * cell };
        lot.yards.clear();
        for name in ["front", "back", "side"] {
            let reg = gx::grid_region(nx, ny, r.min().x, r.min().y, cell, |i, j| {
                let s = gx::dot(gx::sub(at(i, j), fc), fnrm);
                let role = if s > d_front { "front" } else if s < -d_back { "back" } else { "side" };
                role == name
            });
            let y = gx::clean(geo::Simplify::simplify(&gx::inter(&reg, &open), 0.35));
            if y.unsigned_area() < 6.0 {
                continue;
            }
            let pts: Vec<P> = y.0.iter().flat_map(|p| p.exterior().0.clone()).collect();
            let depth = match name {
                "front" => pts.iter().map(|p| gx::dot(gx::sub(*p, fc), fnrm) - d_front).fold(0.0, f64::max),
                "back" => pts.iter().map(|p| -gx::dot(gx::sub(*p, fc), fnrm) - d_back).fold(0.0, f64::max),
                _ => pts.iter().map(|p| { let u = gx::dot(gx::sub(*p, fc), t); (u - u1).max(u0 - u) }).fold(0.0, f64::max),
            };
            lot.yards.push(Yard { role: name.into(), rings: gx::rings_of(&y), depth });
            yards_n += 1;
        }
        if let Some(dr) = c.map.surfaces.iter().zip(&drive_polys).find(|(s, dp)| s.kind == "driveway" && (s.lot == Some(li) || dp.intersects(lp))).map(|x| x.1) {
            if let Some(rb) = dr.bounding_rect() {
                let mid = P { x: (rb.min().x + rb.max().x) / 2.0, y: (rb.min().y + rb.max().y) / 2.0 };
                let u = gx::dot(gx::sub(mid, fc), t);
                let side = if u > u1 { "right" } else if u < u0 { "left" } else { "front" };
                lot.facts.entry("drive_side".into()).or_insert_with(|| side.into());
            }
        }
        if lot.buildings.iter().any(|&b| b != h && b < c.map.buildings.len() && c.map.buildings[b].class == "outbuilding") {
            lot.facts.entry("outbuilding".into()).or_insert_with(|| "detached".into());
        }
    }
    if yards_n > 0 {
        c.ledger.infer("front, back and side yards mapped on dwelling lots (fill/complete)", yards_n);
    }
    synthesize_lot_fact_outbuildings(c, &lot_polys);
    Ok(())
}

fn synthesize_lot_fact_outbuildings(c: &mut Ctx, lot_polys: &[MultiPolygon]) {
    let check = crate::check::Check::new(c.map);
    let mut next_id = c.map.buildings.iter().map(|b| b.id).max().map(|m| m + 1).unwrap_or(1);
    let mut added_blds: Vec<(usize, Building)> = vec![];
    let n_lots = c.map.lots.len();
    for li in 0..n_lots {
        let lot = &c.map.lots[li];
        let n_gar = lot.facts.get("garages_detached").and_then(|v| v.parse::<usize>().ok()).unwrap_or(0);
        let n_carport = lot.facts.get("carports").and_then(|v| v.parse::<usize>().ok()).unwrap_or(0);
        if n_gar == 0 && n_carport == 0 {
            continue;
        }
        let is_carport = n_gar == 0 && n_carport > 0;
        let has_existing = lot.buildings.iter().filter_map(|&bi| c.map.buildings.get(bi)).any(|b| {
            matches!(b.class.as_str(), "garage" | "garages" | "carport" | "outbuilding")
                || matches!(b.kind.as_str(), "garage" | "garages" | "carport")
        });
        if has_existing {
            continue;
        }
        let Some(h_idx) = lot.house.and_then(|id| c.map.buildings.iter().position(|b| b.id == id)) else {
            continue;
        };
        let Some(front) = crate::anchor::lot::front_of(c.map, lot) else {
            continue;
        };
        let house_poly = poly_of_pts(&c.map.buildings[h_idx].rings);
        let Some(hb) = house_poly.bounding_rect() else { continue };
        let lot_poly = &lot_polys[li];
        let Some(lb) = lot_poly.bounding_rect() else { continue };
        let house_c = house_poly.centroid().map(|p| P { x: p.x(), y: p.y() }).unwrap_or(P {
            x: 0.5 * (hb.min().x + hb.max().x),
            y: 0.5 * (hb.min().y + hb.max().y),
        });
        let fc = front.0;
        let back_dir = gx::norm(gx::sub(house_c, fc));
        let t = if gx::len(back_dir) > 1e-4 {
            P { x: -back_dir.y, y: back_dir.x }
        } else {
            front.1
        };
        let n_back = if gx::len(back_dir) > 1e-4 { back_dir } else { gx::perp(t) };
        let w = 3.4;
        let d = 5.4;
        let hw = (hb.max().x - hb.min().x).max(hb.max().y - hb.min().y) * 0.5;
        let drive_sign = match lot.facts.get("drive_side").map(String::as_str) {
            Some("left") => -1.0,
            Some("right") => 1.0,
            _ => 1.0,
        };
        let mut candidates = vec![
            gx::add(house_c, gx::add(gx::mul(t, drive_sign * (hw + 2.8)), gx::mul(n_back, 1.5))),
            gx::add(house_c, gx::add(gx::mul(t, -drive_sign * (hw + 2.8)), gx::mul(n_back, 1.5))),
            gx::add(house_c, gx::mul(n_back, hw + 4.5)),
            gx::add(house_c, gx::add(gx::mul(t, drive_sign * (hw + 2.5)), gx::mul(n_back, hw + 3.5))),
        ];
        if (lb.max().x - lb.min().x) > 8.0 && (lb.max().y - lb.min().y) > 8.0 {
            candidates.push(P {
                x: 0.5 * (lb.min().x + lb.max().x) + t.x * drive_sign * 3.5,
                y: 0.5 * (lb.min().y + lb.max().y) + t.y * drive_sign * 3.5,
            });
        }
        let mut placed_ring: Option<(P, Vec<[f64; 2]>)> = None;
        for cand in candidates {
            let rect = crate::common::rect(cand, t, w, d);
            let pts: Vec<P> = rect.iter().map(|q| P { x: q[0], y: q[1] }).collect();
            let corners_in = pts.iter().all(|p| lot_poly.contains(&geo::Point(*p)))
                && lot_poly.contains(&geo::Point(cand));
            if !corners_in {
                continue;
            }
            let clear = pts.iter().chain(std::iter::once(&cand)).all(|p| {
                !check.in_building(*p, 1.1)
                    && !check.on_carriageway(*p, 1.2)
                    && !check.on_barrier(*p, 0.7)
                    && !check.in_water(*p, 0.8)
            }) && !added_blds.iter().any(|(_, ob)| {
                let oc = ob.rings[0][0];
                gx::dist(cand, P { x: oc[0], y: oc[1] }) < 6.0
            });
            if clear {
                let mut closed = rect;
                if let Some(first) = closed.first().copied() {
                    closed.push(first);
                }
                placed_ring = Some((cand, closed));
                break;
            }
        }
        let Some((cand, ring)) = placed_ring else { continue };
        let base = c.map.terrain.as_ref().map(|tr| tr.at([cand.x, cand.y])).unwrap_or(0.0);
        let eave = base + 2.7;
        let ridge = if is_carport { eave } else { eave + 0.65 };
        let wall_mat = if is_carport {
            "metal".into()
        } else if !c.map.buildings[h_idx].wall_material.is_empty() {
            c.map.buildings[h_idx].wall_material.clone()
        } else {
            String::new()
        };
        let bld = Building {
            id: next_id,
            class: if is_carport { "carport" } else { "garage" }.into(),
            kind: if is_carport { "carport" } else { "garage" }.into(),
            rings: vec![ring],
            base,
            eave,
            ridge,
            levels: 1.0,
            roof: if is_carport { "flat" } else { "gable" }.into(),
            roof_dir: [(t.x * 1000.0).round() / 1000.0, (t.y * 1000.0).round() / 1000.0],
            wall_material: wall_mat,
            filled: vec!["fill/complete".into()],
            inferred: vec!["lot_facts".into()],
            ..Default::default()
        };
        next_id += 1;
        added_blds.push((li, bld));
    }
    let count = added_blds.len();
    for (li, bld) in added_blds {
        let bi = c.map.buildings.len();
        c.map.buildings.push(bld);
        c.map.lots[li].buildings.push(bi);
    }
    if count > 0 {
        c.ledger.infer("detached garages/carports synthesized from lot.facts (fill/complete)", count);
        crate::signals::record_provenance(
            c.ledger,
            "complete",
            "lot_facts_outbuildings",
            crate::signals::Tier::SiteObservedDist,
            count,
        );
    }
}

fn clear_tree_site(q: P, clearance: f64, reach: f64, roads: &gx::PolyBoxes, walls: &gx::PolyBoxes,
                   road_edges: &gx::SegIndex, wall_edges: &gx::SegIndex, occupied: &[P]) -> Option<P> {
    let blocked = |p| roads.contains_pt(p) || walls.contains_pt(p)
        || road_edges.near(p, clearance).is_some() || wall_edges.near(p, clearance).is_some();
    if !blocked(q) {
        return None;
    }
    let available = |p| !blocked(p) && !occupied.iter().any(|&other| gx::dist(other, p) < 2.0 * clearance);
    let mut best = None;
    let mut distance = reach;
    let mut consider = |p| {
        let d = gx::dist(q, p);
        if d < distance && available(p) {
            best = Some(p);
            distance = d;
        }
    };
    for edges in [road_edges, wall_edges] {
        edges.for_each_near(q, reach, |a, b, _| {
            let (edge, _) = gx::seg_closest(q, a, b);
            if gx::dist(edge, q) > reach {
                return;
            }
            let tangent = gx::norm(gx::sub(b, a));
            for side in [-1.0, 1.0] {
                let base = gx::add(edge, gx::mul(gx::perp(tangent), side * (clearance + 0.08)));
                for offset in [0.0, -0.8, 0.8, -1.6, 1.6] {
                    consider(gx::add(base, gx::mul(tangent, offset)));
                }
            }
        });
    }
    if best.is_none() {
        for ring in 1..=12 {
            let radius = reach * ring as f64 / 12.0;
            for sector in 0..48 {
                let angle = std::f64::consts::TAU * sector as f64 / 48.0;
                let p = gx::add(q, P { x: radius * angle.cos(), y: radius * angle.sin() });
                if available(p) {
                    return Some(p);
                }
            }
        }
    }
    best
}

fn clear_shrubs(map: &mut map::schema::Map) {
    if map.shrubs.is_empty() {
        return;
    }
    let exclusions = map::ground::shrub_exclusions(map);
    let boxes = gx::PolyBoxes::of(&exclusions);
    let shrubs = std::mem::take(&mut map.shrubs);
    for shrub in shrubs {
        if !shrub.inferred && shrub.source != "lidar" {
            map.shrubs.push(shrub);
            continue;
        }
        let patch = gx::poly_of(&shrub.rings);
        let area = patch.unsigned_area();
        let remaining = boxes.subtract_from(patch);
        if (area - remaining.unsigned_area()).abs() < 0.0001 {
            map.shrubs.push(shrub);
            continue;
        }
        for part in remaining.0 {
            if part.unsigned_area() < 0.20 {
                continue;
            }
            let rings = gx::rings_of(&gx::mp(part));
            if !rings.is_empty() {
                map.shrubs.push(Shrub { rings, ..shrub.clone() });
            }
        }
    }
}

fn trees_shrubs_water_ground(c: &mut Ctx, carriage: &MultiPolygon) -> Result<()> {
    let mut point_shrubs = vec![];
    c.map.props.retain(|pr| {
        if pr.kind == "shrub" {
            point_shrubs.push(pr.clone());
            false
        } else {
            true
        }
    });
    for pr in point_shrubs {
        let h = if pr.height > 0.0 { pr.height } else { -1.0 };
        let rad = if h > 0.0 { h / 2.0 } else { 0.6 };
        let disc = geo::Buffer::buffer(&geo::Point(P { x: pr.p[0], y: pr.p[1] }), rad);
        c.map.shrubs.push(Shrub {
            rings: gx::rings_of(&disc),
            height: h,
            source: pr.source,
            species: pr.attrs.get("species").cloned().unwrap_or_default(),
            form: pr.attrs.get("form").cloned().unwrap_or_default(),
            inferred: true,
            filled_by: "fill/complete".into(),
        });
    }
    for pr in &mut c.map.props {
        if pr.height < 0.0 {
            pr.height = if pr.kind == "culvert" { 0.0 } else { 1.0 };
            pr.inferred = true;
            if pr.filled_by.is_empty() {
                pr.filled_by = "fill/complete".into();
            }
        }
        if !pr.yaw.is_finite() {
            pr.yaw = 0.0;
        }
    }
    clear_shrubs(c.map);
    let mut shrub_hs: Vec<f64> = c.map.shrubs.iter().filter(|s| s.height > 0.0).map(|s| s.height).collect();
    let med_shrub = map::median(&mut shrub_hs).unwrap_or(1.2);
    for s in &mut c.map.shrubs {
        if s.height < 0.0 {
            s.height = med_shrub;
            s.inferred = true;
            if s.filled_by.is_empty() {
                s.filled_by = "fill/complete".into();
            }
        }
    }

    let td: TreeDef = defs::load("concepts/tree")?;
    let bld_polys: Vec<MultiPolygon> = c.map.buildings.iter().map(|b| poly_of_pts(&b.rings)).collect();
    let bld_union = gx::union_all(&bld_polys);
    let mut bld_edges = gx::SegIndex::new();
    bld_edges.add_mp(&bld_union, 0);
    let mut carriage_edges = gx::SegIndex::new();
    carriage_edges.add_mp(carriage, 0);
    let carriage_boxes = gx::PolyBoxes::of(carriage);
    let bld_boxes = gx::PolyBoxes::of(&bld_union);
    let mut props_shifted = 0usize;
    for pr in &mut c.map.props {
        if matches!(pr.kind.as_str(), "manhole" | "car" | "refuge_bollard" | "storm_inlet" | "speed_hump" | "speed_table" | "speed_cushion" | "rumble_strip" | "pothole") {
            continue;
        }
        let q = P { x: pr.p[0], y: pr.p[1] };
        let in_b = bld_boxes.contains_pt(q);
        let deep_c = carriage_boxes.contains_pt(q) && carriage_edges.near(q, 0.5).is_none();
        if !in_b && !deep_c {
            continue;
        }
        let target = if in_b { bld_edges.near(q, 6.0) } else { carriage_edges.near(q, 14.0) };
        if let Some((foot, _, _)) = target {
            let dir = gx::norm(gx::sub(foot, q));
            if gx::len(dir) > 0.0 {
                let mut best = None;
                for extra in [0.35, 0.75, 1.25, 2.0, 3.0, 4.5] {
                    let cand = gx::add(foot, gx::mul(dir, extra));
                    if !bld_boxes.contains_pt(cand) && !carriage_boxes.contains_pt(cand) {
                        best = Some(cand);
                        break;
                    }
                }
                if let Some(cand) = best {
                    pr.p = gx::round_pt(cand);
                    props_shifted += 1;
                }
            }
        }
    }
    if props_shifted > 0 {
        c.ledger.infer("props shifted clear of carriageways and buildings (fill/complete)", props_shifted);
    }

    if let Some(area) = c.area {
        let rows: Vec<&map::area::ObservedPath> = area.paths.iter().filter(|p| p.class == "tree_row" && p.line.len() >= 2).collect();
        if !rows.is_empty() {
            let pts: Vec<P> = c.map.trees.iter().map(|t| P { x: t.p[0], y: t.p[1] }).collect();
            let mut nn: Vec<f64> = pts.iter().enumerate().filter_map(|(i, p)| pts.iter().enumerate().filter(|(k, _)| *k != i).map(|(_, q)| gx::dist(*p, *q)).filter(|x| *x > 0.0).min_by(f64::total_cmp)).collect();
            let spacing = (nn.len() >= td.row.min_samples).then(|| map::median(&mut nn)).flatten().unwrap_or(8.0);
            let half = c.map.meta.half_size;
            let mut added = 0usize;
            for r in rows {
                let l: Vec<P> = r.line.iter().map(|q| P { x: q[0], y: q[1] }).collect();
                let len = gx::length(&l);
                let k = (len / spacing).floor() as usize;
                for i in 0..=k {
                    let (p, _) = gx::along(&l, i as f64 * spacing);
                    if p.x.abs() > half || p.y.abs() > half || bld_boxes.contains_pt(p) || carriage_boxes.contains_pt(p) {
                        continue;
                    }
                    if bld_edges.near(p, td.wall_clear).is_some() || carriage_edges.near(p, td.trunk_slack).is_some() {
                        continue;
                    }
                    if c.map.trees.iter().any(|t| gx::dist(P { x: t.p[0], y: t.p[1] }, p) < spacing * 0.5) {
                        continue;
                    }
                    let leaf = if ["broadleaved", "needleleaved"].contains(&r.source.as_str()) { r.source.clone() } else { String::new() };
                    c.map.trees.push(Tree {
                        p: gx::round_pt(p),
                        height: td.default_height.default_val(),
                        crown: -1.0,
                        crown_base: -1.0,
                        leaf,
                        species: r.surface.clone().unwrap_or_default(),
                        genus: String::new(),
                        leaf_cycle: String::new(),
                        trunk: -1.0,
                        form: String::new(),
                        form_from: String::new(),
                        profile: vec![],
                        source: "tree_row".into(),
                        inferred: true,
                        filled_by: "fill/complete".into(),
                    });
                    added += 1;
                }
            }
            if added > 0 {
                c.ledger.infer("young trees placed along mapped tree rows (fill/complete)", added);
            }
        }
    }

    let mut ratio_samples: Vec<f64> = c.map.trees.iter().filter(|t| t.height > 0.0 && t.crown > 0.0).map(|t| t.crown / t.height).collect();
    let global_ratio = if ratio_samples.len() >= td.min_crowns {
        map::median(&mut ratio_samples).unwrap_or(td.crown_per_height)
    } else {
        td.crown_per_height
    };
    let mut by_genus_crown: BTreeMap<String, Vec<f64>> = BTreeMap::new();
    let mut by_genus_base: BTreeMap<String, Vec<f64>> = BTreeMap::new();
    let mut form_counts: BTreeMap<String, usize> = BTreeMap::new();
    let mut leaf_counts: BTreeMap<String, usize> = BTreeMap::new();
    let mut cycle_counts: BTreeMap<String, usize> = BTreeMap::new();
    for t in &c.map.trees {
        if !t.genus.is_empty() && t.height > 0.0 {
            if t.crown > 0.0 {
                by_genus_crown.entry(t.genus.clone()).or_default().push(t.crown / t.height);
            }
            if t.crown_base > 0.0 {
                by_genus_base.entry(t.genus.clone()).or_default().push(t.crown_base / t.height);
            }
        }
        if !t.form.is_empty() && !matches!(t.form.as_str(), "conical" | "pyramidal" | "palm" | "fan_palm" | "saguaro" | "agave") {
            *form_counts.entry(t.form.clone()).or_default() += 1;
        }
        if !t.leaf.is_empty() {
            *leaf_counts.entry(t.leaf.clone()).or_default() += 1;
        }
        if !t.leaf_cycle.is_empty() && t.leaf == "broadleaved" {
            *cycle_counts.entry(t.leaf_cycle.clone()).or_default() += 1;
        }
    }
    let genus_crown: BTreeMap<String, f64> = by_genus_crown.into_iter().filter(|(_, v)| v.len() >= td.habit_min).filter_map(|(g, mut v)| Some((g, map::median(&mut v)?))).collect();
    let genus_base: BTreeMap<String, f64> = by_genus_base.into_iter().filter(|(_, v)| v.len() >= td.habit_min).filter_map(|(g, mut v)| Some((g, map::median(&mut v)?))).collect();
    let sigs = crate::signals::EnvSignals::from_ctx(c);
    let cold_conifer = sigs.freezing_months >= 4
        || sigs.frost_days.is_some_and(|d| d >= 100.0)
        || c.map.terrain.as_ref().is_some_and(|t| t.datum >= 900.0);
    let (biome_leaf, biome_cycle, biome_form) = match sigs.fabric.climate_biome.as_deref() {
        Some("polar") => ("needleleaved", "evergreen", "conical"),
        Some("continental") if cold_conifer => ("needleleaved", "evergreen", "conical"),
        Some("tropical") => ("broadleaved", "evergreen", "spreading"),
        Some("arid") => ("broadleaved", "evergreen", "spreading"),
        Some("mediterranean") => ("broadleaved", "evergreen", "round"),
        _ => ("broadleaved", "deciduous", "round"),
    };
    let leaf_observed = !leaf_counts.is_empty();
    let cycle_observed = !cycle_counts.is_empty();
    let modal_leaf = leaf_counts.into_iter().max_by(|a, b| a.1.cmp(&b.1).then(b.0.cmp(&a.0))).map(|x| x.0).unwrap_or_else(|| biome_leaf.into());
    let modal_cycle = cycle_counts.into_iter().max_by(|a, b| a.1.cmp(&b.1).then(b.0.cmp(&a.0))).map(|x| x.0).unwrap_or_else(|| biome_cycle.into());
    let modal_form = form_counts.into_iter().max_by(|a, b| a.1.cmp(&b.1).then(b.0.cmp(&a.0))).map(|x| x.0).unwrap_or_else(|| biome_form.into());

    let mut occupied: Vec<_> = c.map.trees.iter().map(|t| P { x: t.p[0], y: t.p[1] })
        .filter(|&p| !carriage_boxes.contains_pt(p) && !bld_boxes.contains_pt(p)
            && carriage_edges.near(p, td.trunk_slack).is_none() && bld_edges.near(p, td.trunk_slack).is_none())
        .collect();
    let mut moved = 0;
    let mut rejected = 0;
    let mut habit_filled = 0usize;
    c.map.trees.retain_mut(|t| {
        let mut did = false;
        if !t.height.is_finite() || t.height <= 0.0 {
            t.height = td.default_height.default_val();
            did = true;
        }
        if !t.crown.is_finite() || t.crown <= 0.0 {
            t.crown = genus_crown.get(&t.genus).copied().unwrap_or(global_ratio) * t.height;
            did = true;
        }
        if !t.crown_base.is_finite() || t.crown_base <= 0.0 {
            t.crown_base = genus_base
                .get(&t.genus)
                .map(|r| (r * t.height).min(t.height))
                .unwrap_or_else(|| (td.crown_base_share * t.height).max(td.crown_base_min).min(t.height * 0.65));
            did = true;
        }
        if !t.trunk.is_finite() || t.trunk <= 0.0 {
            t.trunk = (0.03 * t.height).clamp(0.12, 0.8);
            did = true;
        }
        if t.leaf.is_empty() {
            t.leaf = match t.form.as_str() {
                "palm" | "fan_palm" => "palm".into(),
                "conical" | "pyramidal" => "needleleaved".into(),
                "" => modal_leaf.clone(),
                _ => "broadleaved".into(),
            };
            did = true;
            habit_filled += 1;
        }
        if t.leaf_cycle.is_empty() {
            let taxon = format!("{} {}", t.genus, t.species).to_ascii_lowercase();
            t.leaf_cycle = if taxon.contains("larix") || taxon.contains("taxodium") {
                "deciduous".into()
            } else if matches!(t.leaf.as_str(), "needleleaved" | "needle" | "palm")
                || matches!(t.form.as_str(), "palm" | "fan_palm" | "eucalyptus" | "casuarina" | "saguaro" | "agave")
                || ["pinus", "picea", "abies", "cedrus", "cupressus", "eucalyptus", "thuja"].iter().any(|g| taxon.contains(g)) {
                "evergreen".into()
            } else {
                modal_cycle.clone()
            };
            did = true;
        }
        if t.form.is_empty() {
            t.form = if t.leaf == "needleleaved" { "conical".into() } else { modal_form.clone() };
            t.form_from = "fill/complete".into();
            did = true;
        }
        let q = P { x: t.p[0], y: t.p[1] };
        let clearance = td.trunk_slack.max(t.trunk * 0.5 + 0.1);
        let reach = (t.crown + clearance).clamp(5.5, 9.0);
        if let Some(site) = clear_tree_site(q, clearance, reach, &carriage_boxes, &bld_boxes, &carriage_edges, &bld_edges, &occupied) {
            t.p = gx::round_pt(site);
            occupied.push(site);
            moved += 1;
            did = true;
        } else if t.source == "canopy" && (carriage_boxes.contains_pt(q) || bld_boxes.contains_pt(q)) {
            rejected += 1;
            return false;
        }
        if let Some((_, dist, _)) = bld_edges.near(P { x: t.p[0], y: t.p[1] }, t.crown * 0.5 + 1.0) {
            let max_crown = ((dist - 0.35) * 2.0).max(0.8);
            if t.crown > max_crown {
                t.crown = max_crown;
                did = true;
            }
        }
        if did {
            t.inferred = true;
            if t.filled_by.is_empty() {
                t.filled_by = "fill/complete".into();
            }
        }
        true
    });

    if habit_filled > 0 {
        let tier = if leaf_observed || cycle_observed {
            crate::signals::Tier::SiteObservedDist
        } else if sigs.fabric.climate_biome.is_some() {
            crate::signals::Tier::FabricPrior
        } else {
            crate::signals::Tier::GlobalDefault
        };
        crate::signals::record_provenance(c.ledger, "complete", "tree_habit", tier, habit_filled);
    }

    if rejected > 0 {
        c.ledger.infer("canopy peaks without a viable stem location omitted (fill/complete)", rejected);
    }
    if moved > 0 {
        c.ledger.infer("tree stems shifted clear of roads and buildings (fill/complete)", moved);
    }

    let walks: Vec<(MultiPolygon, geo::Rect, f64)> = c
        .map
        .surfaces
        .iter()
        .filter(|s| matches(Some(&s.kind), &td.pit.on) || matches!(s.kind.as_str(), "paving_stones" | "island" | "patio"))
        .filter_map(|s| {
            let m = poly_of_pts(&s.rings);
            let b = m.bounding_rect()?;
            Some((m, b, s.lift))
        })
        .collect();
    if !walks.is_empty() {
        let mut raw_beds = vec![];
        for t in &c.map.trees {
            let p = P { x: t.p[0], y: t.p[1] };
            let pt = geo::Point(p);
            let near_walk = walks.iter().any(|(m, b, _)| {
                let min = b.min();
                let max = b.max();
                p.x >= min.x - 0.5
                    && p.x <= max.x + 0.5
                    && p.y >= min.y - 0.5
                    && p.y <= max.y + 0.5
                    && (m.contains(&pt) || Euclidean.distance(&pt, m) <= 0.5)
            });
            if !near_walk {
                continue;
            }
            let along = carriage_edges.near(p, 40.0).map(|(q, _, _)| gx::perp(gx::norm(gx::sub(q, p)))).filter(|v| gx::len(*v) > 0.0).unwrap_or(P { x: 1.0, y: 0.0 });
            let across = gx::perp(along);
            let [wd, ln] = td.pit.size;
            let (a, cc) = (gx::mul(along, ln / 2.0), gx::mul(across, wd / 2.0));
            let ring = vec![gx::sub(gx::sub(p, a), cc), gx::sub(gx::add(p, a), cc), gx::add(gx::add(p, a), cc), gx::add(gx::sub(p, a), cc), gx::sub(gx::sub(p, a), cc)];
            let rect = gx::mp(gx::poly(ring));
            let Some(rb) = rect.bounding_rect() else { continue };
            let near_union = gx::union_all(&walks.iter().filter(|(_, b, _)| b.intersects(&rb)).map(|(m, _, _)| m.clone()).collect::<Vec<_>>());
            let bed = gx::clean(gx::inter(&rect, &near_union));
            if !bed.0.is_empty() {
                let mut lift = 0.0f64;
                if let Some(bb) = bed.bounding_rect() {
                    for (m, b, l) in &walks {
                        if b.intersects(&bb) && m.intersects(&bed) {
                            lift = lift.max(*l);
                        }
                    }
                }
                let outer = geo::Buffer::buffer(&bed, 0.14);
                raw_beds.push((bed, outer, near_union, lift));
            }
        }
        let n_pits = raw_beds.len();
        if n_pits > 0 {
            let all_beds = gx::union_all(&raw_beds.iter().map(|(b, _, _, _)| b.clone()).collect::<Vec<_>>());
            for (bed, outer, near_union, lift) in raw_beds {
                let collar = gx::clean(gx::minus(&gx::inter(&outer, &near_union), &all_beds));
                c.map.surfaces.push(Surface {
                    kind: "tree_pit".into(),
                    rings: gx::rings_of(&bed),
                    lot: None,
                    inferred: true,
                    source: "tree".into(),
                    lift,
                    area_use: String::new(),
                    filled_by: "fill/complete".into(),
                    material: String::new(),
                    colour: vec![],
                });
                if !collar.0.is_empty() {
                    c.map.surfaces.push(Surface {
                        kind: "concrete".into(),
                        rings: gx::rings_of(&collar),
                        lot: None,
                        inferred: true,
                        source: "tree".into(),
                        lift: lift + 0.07,
                        area_use: "tree_pit_collar".into(),
                        filled_by: "fill/complete".into(),
                        material: "concrete".into(),
                        colour: vec![],
                    });
                }
            }
            c.ledger.infer("tree pits with collars generated under walk trees (fill/complete)", n_pits);
        }
    }

    for wb in &mut c.map.water {
        if !wb.level.is_finite() {
            wb.level = 0.0;
            if wb.level_from.is_empty() {
                wb.level_from = "datum".into();
            }
        }
    }

    let half = c.map.meta.half_size;
    let bounds = gx::mp(gx::rect_poly(-half, -half, half, half));
    let taken = gx::union_all(&c.map.surfaces.iter().map(|s| poly_of_pts(&s.rings)).chain(bld_polys.iter().cloned()).collect::<Vec<_>>());
    let mut uncovered = gx::clean(gx::minus(&bounds, &taken));
    if !uncovered.0.is_empty() && !c.map.shrubs.is_empty() {
        let planting = gx::union_all(&c.map.shrubs.iter().map(|sh| gx::poly_of(&sh.rings)).collect::<Vec<_>>());
        let beds = gx::clean(gx::inter(&uncovered, &planting));
        if !beds.0.is_empty() {
            uncovered = gx::minus(&uncovered, &beds);
            c.map.surfaces.push(Surface {
                kind: "mulch".into(),
                rings: gx::rings_of(&beds),
                inferred: true,
                source: "fill/complete".into(),
                filled_by: "fill/complete".into(),
                ..Default::default()
            });
        }
    }
    if !uncovered.0.is_empty() {
        let sigs = crate::signals::EnvSignals::from_ctx(c);
        let default_ground = sigs.bare_open_ground_kind();
        let soil_mat = sigs.soil_surface_material().unwrap_or("");
        let ground_tier = if sigs.has_soil() || sigs.vacancy_share.is_some() || sigs.phenology_green.is_some() {
            crate::signals::Tier::SiteObservedDist
        } else if sigs.fabric.climate_biome.is_some() {
            crate::signals::Tier::FabricPrior
        } else {
            crate::signals::Tier::GlobalDefault
        };
        let lot_polys: Vec<MultiPolygon> = c.map.lots.iter().map(|l| poly_of_pts(&l.rings)).collect();
        let unc_idx = gx::PolyBoxes::of(&uncovered);
        let mut ground_added = 0usize;
        let mut rem = uncovered.clone();
        for (li, lot) in c.map.lots.iter().enumerate() {
            let piece = gx::clean(gx::inter(&lot_polys[li], &unc_idx.near(&lot_polys[li])));
            if piece.0.is_empty() || piece.unsigned_area() < 2.0 {
                continue;
            }
            rem = gx::minus(&rem, &piece);
            let comm = matches!(lot.land_use.as_str(), "commercial" | "industrial" | "retail")
                || lot.buildings.iter().filter_map(|&bi| c.map.buildings.get(bi)).any(|b| matches!(b.class.as_str(), "commercial" | "retail" | "industrial"));
            let kind = if comm {
                "asphalt"
            } else if default_ground == "grass" && sigs.vacancy_share.is_some_and(|v| v >= 0.14) {
                "long_grass"
            } else {
                default_ground
            };
            let mat = if comm { "" } else { soil_mat };
            c.map.surfaces.push(Surface {
                kind: kind.into(),
                rings: gx::rings_of(&piece),
                lot: Some(li),
                inferred: true,
                source: "fill/complete".into(),
                lift: 0.0,
                area_use: String::new(),
                filled_by: "fill/complete".into(),
                material: mat.into(),
                colour: vec![],
            });
            ground_added += 1;
        }
        let rem = gx::clean(rem);
        if !rem.0.is_empty() && rem.unsigned_area() >= 2.0 {
            let rem_kind = if default_ground == "grass" && sigs.vacancy_share.is_some_and(|v| v >= 0.18) {
                "long_grass"
            } else {
                default_ground
            };
            c.map.surfaces.push(Surface {
                kind: rem_kind.into(),
                rings: gx::rings_of(&rem),
                lot: None,
                inferred: true,
                source: "fill/complete".into(),
                lift: 0.0,
                area_use: String::new(),
                filled_by: "fill/complete".into(),
                material: soil_mat.into(),
                colour: vec![],
            });
            ground_added += 1;
        }
        if ground_added > 0 {
            c.ledger.infer("unobserved/occluded open ground patches completed (fill/complete)", ground_added);
            crate::signals::record_provenance(c.ledger, "complete", "open_ground", ground_tier, ground_added);
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use map::ledger::Ledger;
    use map::schema::{Barrier, Map, Meta, Street, Terrain};

    #[test]
    fn parking_lots_do_not_imply_multilane_access_roads() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap().parent().unwrap();
        map::defs::init(root);
        let missing = || vec!["__none:half_0".into(), "__none:half_1".into(), "__none:lanes".into(), "__none:verge_0".into(), "__none:verge_1".into(), "__none:sidewalk_0".into(), "__none:sidewalk_1".into()];
        let mut m = Map {
            meta: Meta { half_size: 40.0, curb_height: 0.14, ..Meta::default() },
            streets: vec![
                Street { class: "parking_aisle".into(), line: vec![[0.0, 0.0], [10.0, 0.0]], half: [10.0, 10.0], ..Street::default() },
                Street { class: "parking_aisle".into(), line: vec![[0.0, 5.0], [10.0, 5.0]], inferred: missing(), ..Street::default() },
                Street { class: "service".into(), line: vec![[0.0, 10.0], [10.0, 10.0]], inferred: missing(), ..Street::default() },
                Street { class: "residential".into(), name: "Oak".into(), line: vec![[0.0, 15.0], [10.0, 15.0]], half: [3.1, 3.1], inferred: vec!["__none:lanes".into()], ..Street::default() },
                Street { class: "residential".into(), name: "Oak".into(), line: vec![[0.0, 20.0], [10.0, 20.0]], inferred: missing(), ..Street::default() },
                Street { class: "residential".into(), line: vec![[0.0, 25.0], [10.0, 25.0]], lanes: 4, inferred: vec!["__none:half_0".into(), "__none:half_1".into()], ..Street::default() },
            ],
            ..Map::default()
        };
        let mut ledger = Ledger::default();
        let mut ctx = Ctx { map: &mut m, area: None, ledger: &mut ledger, country: None };
        streets_and_paths(&mut ctx).unwrap();
        assert_eq!(ctx.map.streets[1].half[0], 3.5);
        assert_eq!(ctx.map.streets[2].half[0], 2.5);
        assert_eq!(ctx.map.streets[4].half[0], 3.1);
        assert!((ctx.map.streets[5].half[0] - 6.6).abs() < 1e-9);
    }

    #[test]
    fn inferred_walks_and_kerbs_break_at_cross_streets() {
        map::defs::init(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap().parent().unwrap());
        let roads = gx::union_polys(&[gx::rect_poly(-8.0, -4.0, 8.0, 0.0), gx::rect_poly(-2.0, -6.0, 2.0, 6.0)]);
        let mut curbs = vec![Curb {
            line: vec![[-8.0, 0.0], [8.0, 0.0]], height: 0.14, lowered: false, inferred: true, filled_by: "fill/complete".into(),
        }];
        let rings = gx::rings_of(&gx::mp(gx::rect_poly(-8.0, 0.0, 8.0, 1.5)));
        let mut surfaces = vec![
            Surface { kind: "concrete".into(), rings, lift: 0.14, ..Default::default() },
            Surface { kind: "asphalt".into(), rings: gx::rings_of(&roads), ..Default::default() },
        ];
        trim_street_edges(&roads, &mut surfaces, &mut curbs);
        assert_eq!(surfaces.len(), 2);
        let walk = gx::poly_of(&surfaces[0].rings);
        assert!((walk.unsigned_area() - 18.0).abs() < 0.01);
        assert_eq!(gx::poly_of(&surfaces[1].rings).unsigned_area(), roads.unsigned_area());
        assert_eq!(curbs.len(), 2);
        assert!(curbs.iter().all(|c| c.line.iter().all(|p| p[0].abs() >= 1.9)));
    }

    #[test]
    fn shrub_cover_is_split_at_the_road_and_preserved_on_islands() {
        map::defs::init(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap().parent().unwrap());
        let rect = |a, b, c, d| gx::rings_of(&gx::mp(gx::rect_poly(a, b, c, d))).remove(0);
        let mut m = Map {
            surfaces: vec![Surface {
                kind: "asphalt".into(),
                rings: vec![rect(-3.0, -10.0, 3.0, 10.0), rect(-1.0, -2.0, 1.0, 2.0)],
                ..Default::default()
            }],
            shrubs: vec![
                Shrub { rings: vec![rect(-5.0, -1.0, 5.0, 1.0)], height: 1.3, source: "lidar".into(), ..Default::default() },
                Shrub { rings: vec![rect(-1.0, 4.0, 1.0, 6.0)], height: 2.0, source: "lidar".into(), ..Default::default() },
            ],
            ..Default::default()
        };
        clear_shrubs(&mut m);
        assert_eq!(m.shrubs.len(), 3);
        let blocked = map::ground::shrub_exclusions(&m);
        let boxes = gx::PolyBoxes::of(&blocked);
        for sh in &m.shrubs {
            assert_eq!(sh.height, 1.3);
            assert!((gx::poly_of(&sh.rings).unsigned_area() - 4.0).abs() < 0.01);
            let q = map::ground::shrub_interior(&sh.rings).unwrap();
            assert!(!boxes.contains_pt(P { x: q[0], y: q[1] }));
        }
    }

    #[test]
    fn trees_can_move_into_a_block_enclosed_by_roads() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap().parent().unwrap();
        map::defs::init(root);
        let square = |r: f64| gx::mp(gx::rect_poly(-r, -r, r, r));
        let roads = gx::minus(&square(12.0), &square(6.0));
        let walls = square(3.0);
        let mut road_edges = gx::SegIndex::new();
        road_edges.add_mp(&roads, 0);
        let mut wall_edges = gx::SegIndex::new();
        wall_edges.add_mp(&walls, 0);
        let find = |x| clear_tree_site(P { x, y: 0.0 }, 0.5, 3.0, &gx::PolyBoxes::of(&roads),
            &gx::PolyBoxes::of(&walls), &road_edges, &wall_edges, &[]);
        let site = find(7.0).unwrap();
        assert!(site.x > 3.5 && site.x < 5.5);
        assert!(find(4.0).is_none());
    }

    #[test]
    fn local_roof_consensus_excludes_distant_blocks_and_resists_outliers() {
        let sample = |x, shape: &str, slope| RoofSample { centre: P { x, y: 0.0 }, shape: shape.into(), slope };
        let group = [sample(1.0, "hipped", Some(0.4)), sample(3.0, "hipped", Some(0.42)),
            sample(4.0, "gabled", Some(1.5)), sample(80.0, "flat", None)];
        let p = P { x: 0.0, y: 0.0 };
        assert_eq!(nearby_roofs(&group, p, 20.0, 3, 0.5), (Some("hipped"), Some(0.42)));
        assert_eq!(nearby_roofs(&group, p, 100.0, 3, 0.5).0, None);
        assert_eq!(nearby_roofs(&group, p, 3.0, 3, 0.5), (None, None));
    }

    #[test]
    fn retaining_wall_defaults_to_masonry_not_wood() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap().parent().unwrap();
        map::defs::init(root);
        let mut m = Map {
            meta: Meta { half_size: 40.0, ..Meta::default() },
            barriers: vec![Barrier {
                kind: "retaining_wall".into(),
                line: vec![[-10.0, 0.0], [10.0, 0.0]],
                ..Barrier::default()
            }],
            ..Map::default()
        };
        m.meta.fabric.era_regime = Some("1980_plus".into());
        let mut ledger = Ledger::default();
        let mut ctx = Ctx { map: &mut m, area: None, ledger: &mut ledger, country: Some("CHE".into()) };
        barriers_drives_and_yards(&mut ctx).unwrap();
        assert_eq!(m.barriers[0].form, "wall");
        assert_ne!(m.barriers[0].material, "wood");
        assert!(matches!(m.barriers[0].material.as_str(), "stone" | "concrete" | "brick"));
    }

    #[test]
    fn residential_inference_respects_other_uses_and_recorded_classes() {
        map::defs::init(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap().parent().unwrap());
        let rect = |x: f64, w: f64| vec![vec![[x, 0.0], [x+w, 0.0], [x+w, 10.0], [x, 10.0], [x, 0.0]]];
        let zone = |use_: &str, rings| map::area::ObservedLanduse { use_: use_.into(), rings, ..Default::default() };
        let area = map::area::ObservedArea {
            landuse: vec![zone("residential", rect(0.0, 80.0)), zone("school", rect(40.0, 12.0))],
            ..Default::default()
        };
        let mut m = Map::default();
        for (i, class) in ["", "industrial", "", "", "", ""].into_iter().enumerate() {
            m.buildings.push(Building { id: i, class: class.into(), rings: rect(i as f64 * 20.0, 8.0), ..Default::default() });
        }
        m.lots.push(Lot { dwelling: Some(false), buildings: vec![3], rings: rect(60.0, 10.0), ..Default::default() });
        m.streets.push(Street { class: "residential".into(), line: vec![[40.0, -5.0], [90.0, -5.0]], ..Default::default() });
        m.streets.push(Street { class: "trunk".into(), line: vec![[100.0, -5.0], [110.0, -5.0]], ..Default::default() });
        let mut ledger = Ledger::default();
        lots_and_reclass(&mut Ctx { map: &mut m, area: Some(&area), ledger: &mut ledger, country: None }).unwrap();
        assert_eq!(m.buildings.iter().map(|b| b.class.as_str()).collect::<Vec<_>>(), ["house", "industrial", "other", "other", "house", "other"]);
    }

    #[test]
    fn zoning_far_bcr_estimates_missing_building_levels_and_eave() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap().parent().unwrap();
        map::defs::init(root);
        let mut m = Map {
            meta: Meta { half_size: 50.0, ..Meta::default() },
            buildings: vec![Building {
                id: 1,
                class: "apartments".into(),
                rings: vec![vec![[0.0, 0.0], [10.0, 0.0], [10.0, 10.0], [0.0, 10.0], [0.0, 0.0]]],
                base: 0.0,
                eave: -1.0,
                levels: -1.0,
                inferred: vec!["eave".into(), "levels".into()],
                ..Building::default()
            }],
            ..Map::default()
        };
        m.meta.rates.insert("zoning_far_pct".into(), (240.0, "zoning".into()));
        m.meta.rates.insert("zoning_bcr_pct".into(), (40.0, "zoning".into()));
        let mut ledger = Ledger::default();
        let mut ctx = Ctx { map: &mut m, area: None, ledger: &mut ledger, country: Some("CHE".into()) };
        buildings(&mut ctx).unwrap();
        assert!((m.buildings[0].levels - 6.0).abs() <= 0.5, "expected ~6 storeys from FAR/BCR 240/40, got {}", m.buildings[0].levels);
    }

    #[test]
    fn lot_facts_synthesizes_detached_garage_and_carport() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap().parent().unwrap();
        map::defs::init(root);
        let mut m = Map {
            meta: Meta { half_size: 60.0, ..Meta::default() },
            terrain: Some(Terrain { cell: 4.0, x0: -60.0, y0: -60.0, nx: 31, ny: 31, datum: 0.0, z: vec![0.0; 961], filled: vec![] }),
            streets: vec![Street {
                id: 1,
                lanes: 2,
                half: [3.0, 3.0],
                sidewalk: [1.5, 1.5],
                line: vec![[-30.0, -15.0], [30.0, -15.0]],
                ..Street::default()
            }],
            buildings: vec![Building {
                id: 10,
                class: "house".into(),
                rings: vec![vec![[-5.0, 0.0], [3.0, 0.0], [3.0, 8.0], [-5.0, 8.0], [-5.0, 0.0]]],
                base: 0.0,
                eave: 6.0,
                ridge: 8.5,
                levels: 2.0,
                wall_material: "brick".into(),
                ..Building::default()
            }],
            lots: vec![Lot {
                rings: vec![vec![[-18.0, -10.5], [18.0, -10.5], [18.0, 22.0], [-18.0, 22.0], [-18.0, -10.5]]],
                buildings: vec![0],
                house: Some(10),
                facts: BTreeMap::from([("garages_detached".into(), "1".into()), ("drive_side".into(), "right".into())]),
                ..Lot::default()
            }],
            ..Map::default()
        };
        let mut ledger = Ledger::default();
        let mut ctx = Ctx { map: &mut m, area: None, ledger: &mut ledger, country: Some("USA".into()) };
        barriers_drives_and_yards(&mut ctx).unwrap();
        assert_eq!(m.buildings.len(), 2, "expected synthesized detached garage from lot.facts");
        assert_eq!(m.buildings[1].class, "garage");
        assert!(m.buildings[1].filled.iter().any(|s| s == "fill/complete"));
        assert_eq!(m.lots[0].buildings.len(), 2);
    }

    #[test]
    fn soilgrids_conditions_bare_open_ground_surface() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap().parent().unwrap();
        map::defs::init(root);
        let mut m = Map {
            meta: Meta { half_size: 20.0, ..Meta::default() },
            ..Map::default()
        };
        m.meta.fabric.climate_biome = Some("arid".into());
        m.meta.rates.insert("soil_cfvo".into(), (320.0, "soilgrids".into()));
        m.meta.rates.insert("soil_soc".into(), (80.0, "soilgrids".into()));
        let mut ledger = Ledger::default();
        let mut ctx = Ctx { map: &mut m, area: None, ledger: &mut ledger, country: Some("ARE".into()) };
        let roads = crate::common::carriageways(ctx.map);
        trees_shrubs_water_ground(&mut ctx, &roads).unwrap();
        assert!(!m.surfaces.is_empty());
        assert_eq!(m.surfaces[0].kind, "gravel");
        assert_eq!(m.surfaces[0].material, "gravel");
    }

    #[test]
    fn meta_driving_side_climate_biome_tree_habit_and_tree_pit_collar_work() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap().parent().unwrap();
        map::defs::init(root);
        let mut m = Map {
            meta: Meta { half_size: 40.0, ..Meta::default() },
            terrain: Some(Terrain { cell: 4.0, x0: -40.0, y0: -40.0, nx: 21, ny: 21, datum: 1800.0, z: vec![0.0; 441], filled: vec![] }),
            surfaces: vec![Surface {
                kind: "walk".into(),
                rings: vec![vec![[-20.0, -3.0], [20.0, -3.0], [20.0, 3.0], [-20.0, 3.0], [-20.0, -3.0]]],
                lift: 0.14,
                ..Default::default()
            }],
            trees: vec![Tree {
                p: [0.0, 0.0],
                height: 8.0,
                crown: 4.0,
                crown_base: 2.0,
                leaf: String::new(),
                species: String::new(),
                genus: String::new(),
                leaf_cycle: String::new(),
                trunk: 0.25,
                form: String::new(),
                form_from: String::new(),
                profile: vec![],
                source: "canopy".into(),
                inferred: false,
                filled_by: String::new(),
            }],
            ..Map::default()
        };
        m.meta.fabric.climate_biome = Some("continental".into());
        let area = map::area::ObservedArea {
            meta: map::area::ObservedMeta { driving_side: Some("left".into()), ..Default::default() },
            ..Default::default()
        };
        let mut ledger = Ledger::default();
        let mut ctx = Ctx { map: &mut m, area: Some(&area), ledger: &mut ledger, country: Some("USA".into()) };
        meta_and_grids(&mut ctx);
        assert_eq!(ctx.map.meta.driving_side, "left");
        let roads = crate::common::carriageways(ctx.map);
        trees_shrubs_water_ground(&mut ctx, &roads).unwrap();
        assert_eq!(m.trees[0].leaf, "needleleaved");
        assert_eq!(m.trees[0].leaf_cycle, "evergreen");
        assert_eq!(m.trees[0].form, "conical");
        let pit = m.surfaces.iter().find(|s| s.kind == "tree_pit").expect("tree_pit emitted");
        assert_eq!(pit.lift, 0.14);
        assert_eq!(pit.source, "tree");
        let collar = m.surfaces.iter().find(|s| s.area_use == "tree_pit_collar").expect("collar emitted");
        assert_eq!(collar.kind, "concrete");
        assert!((collar.lift - 0.21).abs() < 1e-6);
    }

    #[test]
    fn tree_pits_cover_patio_and_nearby_walk_with_consistent_collar_lift() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap().parent().unwrap();
        map::defs::init(root);
        let mut m = Map {
            meta: Meta { half_size: 40.0, ..Meta::default() },
            surfaces: vec![
                Surface {
                    kind: "patio".into(),
                    rings: vec![vec![[-20.0, -20.0], [-10.0, -20.0], [-10.0, -10.0], [-20.0, -10.0], [-20.0, -20.0]]],
                    lift: 0.0,
                    ..Default::default()
                },
                Surface {
                    kind: "walk".into(),
                    rings: vec![vec![[5.0, 0.0], [20.0, 0.0], [20.0, 4.0], [5.0, 4.0], [5.0, 0.0]]],
                    lift: 0.14,
                    ..Default::default()
                },
            ],
            trees: vec![
                Tree { p: [-15.0, -15.0], height: 6.0, crown: 3.0, crown_base: 2.0, leaf: "broadleaved".into(), species: String::new(), genus: String::new(), leaf_cycle: "deciduous".into(), trunk: 0.2, form: "round".into(), form_from: String::new(), profile: vec![], source: "canopy".into(), inferred: false, filled_by: String::new() },
                Tree { p: [10.0, -0.35], height: 6.0, crown: 3.0, crown_base: 2.0, leaf: "broadleaved".into(), species: String::new(), genus: String::new(), leaf_cycle: "deciduous".into(), trunk: 0.2, form: "round".into(), form_from: String::new(), profile: vec![], source: "canopy".into(), inferred: false, filled_by: String::new() },
            ],
            ..Map::default()
        };
        let mut ledger = Ledger::default();
        let mut ctx = Ctx { map: &mut m, area: None, ledger: &mut ledger, country: None };
        let roads = crate::common::carriageways(ctx.map);
        trees_shrubs_water_ground(&mut ctx, &roads).unwrap();
        let pits: Vec<_> = m.surfaces.iter().filter(|s| s.kind == "tree_pit").collect();
        let collars: Vec<_> = m.surfaces.iter().filter(|s| s.area_use == "tree_pit_collar").collect();
        assert_eq!(pits.len(), 2);
        assert_eq!(collars.len(), 2);
        assert!((pits[0].lift - 0.0).abs() < 1e-6);
        assert!((collars[0].lift - 0.07).abs() < 1e-6);
        assert!((pits[1].lift - 0.14).abs() < 1e-6);
        assert!((collars[1].lift - 0.21).abs() < 1e-6);
    }

    #[test]
    fn relocated_purity_rules_fill_base_levels_class_doors_lanes_surfaces_and_non_dwelling_lots() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap().parent().unwrap();
        map::defs::init(root);
        let sq = |x0: f64, y0: f64, w: f64, h: f64| vec![vec![[x0, y0], [x0 + w, y0], [x0 + w, y0 + h], [x0, y0 + h], [x0, y0]]];
        let mut blds = vec![];
        for k in 0..10 {
            let x0 = -45.0 + k as f64 * 8.0;
            blds.push(map::area::ObservedBuilding {
                id: k,
                fid: format!("h{k}"),
                class: Some("house".into()),
                rings: sq(x0, -3.5, 6.0, 7.0),
                eave: Some(8.2),
                ridge: Some(8.2),
                levels: Some(2.0),
                attr_sources: [("eave".into(), "lidar.height".into())].into(),
                ..Default::default()
            });
        }
        blds.push(map::area::ObservedBuilding {
            id: 10,
            fid: "target_house".into(),
            class: Some("house".into()),
            rings: sq(40.0, -3.5, 6.0, 7.0),
            eave: Some(8.2),
            ridge: Some(8.2),
            attr_sources: [("eave".into(), "lidar.height".into())].into(),
            ..Default::default()
        });
        blds.push(map::area::ObservedBuilding {
            id: 11,
            fid: "ind_bld".into(),
            rings: sq(-20.0, 30.0, 20.0, 15.0),
            eave: Some(6.0),
            ridge: Some(6.0),
            ..Default::default()
        });
        blds.push(map::area::ObservedBuilding {
            id: 12,
            fid: "small_shed".into(),
            rings: sq(20.0, 30.0, 4.0, 5.0),
            eave: Some(2.5),
            ridge: Some(2.5),
            ..Default::default()
        });
        let area = map::area::ObservedArea {
            meta: map::area::ObservedMeta { half_size: 80.0, ..Default::default() },
            blocks: sq(-60.0, 20.0, 120.0, 40.0),
            landuse: vec![map::area::ObservedLanduse {
                use_: "industrial".into(),
                rings: sq(-35.0, 22.0, 45.0, 35.0),
                source: "osm".into(),
                priority: 10,
                ..Default::default()
            }],
            buildings: blds,
            streets: vec![
                map::area::ObservedStreet {
                    id: 0,
                    class: "residential".into(),
                    line: vec![[-60.0, -15.0], [60.0, -15.0]],
                    half: [Some(3.5), Some(3.5)],
                    surface: Some("compacted".into()),
                    ..Default::default()
                },
                map::area::ObservedStreet {
                    id: 1,
                    class: "residential".into(),
                    line: vec![[-60.0, 15.0], [60.0, 15.0]],
                    half: [Some(3.5), Some(3.5)],
                    surface: Some("concrete:plates".into()),
                    ..Default::default()
                },
                map::area::ObservedStreet {
                    id: 2,
                    class: "residential".into(),
                    line: vec![[-60.0, 65.0], [60.0, 65.0]],
                    surface: Some("mystery_unmapped_surface".into()),
                    ..Default::default()
                },
            ],
            surfaces: vec![map::area::ObservedSurface {
                kind: "walk".into(),
                rings: sq(41.0, -10.0, 4.0, 6.2),
                source: "street".into(),
                ..Default::default()
            }],
            ..Default::default()
        };
        let mut ledger = Ledger::default();
        let mut m = area.to_unfilled_map();
        let mut ctx = Ctx { map: &mut m, area: Some(&area), ledger: &mut ledger, country: None };
        run(&mut ctx).unwrap();

        assert_eq!(m.buildings[10].base, 0.0);
        assert!(m.buildings[10].filled.contains(&"base".into()));
        assert_eq!(m.buildings[10].levels, 2.0);
        assert!(m.buildings[10].filled.contains(&"levels".into()));
        assert!(!m.buildings[10].doors.is_empty());
        assert_eq!(m.buildings[10].doors[0].filled_by, "fill/complete/walk");

        assert_eq!(m.buildings[11].class, "industrial");
        assert!(m.buildings[11].filled.contains(&"class".into()));
        assert_eq!(m.buildings[12].class, "outbuilding");

        let ind_lot = m.lots.iter().find(|l| l.buildings.contains(&11)).expect("industrial building gets voronoi lot");
        assert_eq!(ind_lot.land_use, "industrial");
        assert_eq!(ind_lot.dwelling, Some(false));

        assert_eq!(m.streets[0].lanes, 2);
        assert!(m.streets[0].filled.contains(&"lanes".into()));
        assert_eq!(m.streets[2].lanes, 2);

        let pal = map::defs::raw("render/palette").unwrap();
        let order: Vec<&str> = pal["surface_order"].as_array().unwrap().iter().filter_map(|v| v.as_str()).collect();
        for s in &m.surfaces {
            assert!(order.contains(&s.kind.as_str()), "unexpected surface kind {}", s.kind);
        }
        assert!(m.surfaces.iter().any(|s| s.kind == "paved"));
        assert!(ledger.output.get("fill_provenance").is_some());
    }
}
