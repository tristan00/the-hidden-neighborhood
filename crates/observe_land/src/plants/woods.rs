use map::area::ObservedShrub;
use map::gx::{self, P};
use map::land::Wood;
use observe::world::World;
use anyhow::Result;
use geo::{Area, Contains};
use serde::Deserialize;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Def {
    kinds: Vec<String>,
    canopy: String,
    min_height: f64,
    min_cover: f64,
    min_area: f64,
    block: f64,
    lidar: String,
    mid_band: String,
    density_band: String,
    understory_min_returns: f64,
    understory_top: f64,
    understory_min_area: f64,
    leaf_share: f64,
    surface: String,
    area_use: String,
}

pub fn run(w: &mut World) -> Result<()> {
    let d: Def = w.def("woods")?;
    let blds = gx::union_all(&w.bld.iter().map(|b| b.poly.clone()).collect::<Vec<_>>());
    let built = gx::union_all(&w.lots.iter().filter(|l| !l.rec.buildings.is_empty()).map(|l| l.poly.clone()).collect::<Vec<_>>());
    let closed = gx::union_all(&[blds.clone(), built, w.net.outer.clone(), w.net.carriage.clone()]);
    let mut bodies: Vec<(geo::MultiPolygon, String, String)> = vec![];
    for k in &d.kinds {
        for c in w.facts.get(k) {
            if let Some(a) = c.area() {
                let a = gx::inter(a, &w.bounds);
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
        let n = (2.0 * w.half / d.block).ceil() as usize;
        let step = r.pixel_m();
        let per = (d.block / step).ceil() as usize;
        let mut wooded = vec![false; n * n];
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
                wooded[j * n + i] = 2 * open >= per * per && tree as f64 >= d.min_cover * open as f64;
            }
        }
        let mask = map::grid::Mask { nx: n, ny: n, x0: -w.half, y0: -w.half, cell: d.block, v: wooded };
        for part in mask.parts() {
            let m = map::grid::Mask::cells_polys(&mask, &part, 0.0);
            let open = gx::minus(&gx::inter(&m, &w.bounds), &closed);
            if open.unsigned_area() >= d.min_area && !bodies.iter().any(|b| gx::inter(&b.0, &open).unsigned_area() > 0.5 * open.unsigned_area()) {
                bodies.push((open, "canopy".into(), String::new()));
            }
        }
    }
    let mut woods = vec![];
    let mut understory = vec![];
    let mut prof_sum = [0.0f64; 7];
    let mut prof_cnt = [0usize; 7];
    let mut mid_veg_sum = 0.0f64;
    let mut mid_veg_cnt = 0usize;
    let prof_names = ["prof0", "prof1", "prof2", "prof3", "prof4", "prof5", "prof6"];
    for (body, source, stated_leaf) in bodies {
        let body = gx::clean(gx::minus(&gx::minus(&body, &blds), &w.mapped));
        if body.0.is_empty() {
            continue;
        }
        let (mut hs, mut cells, mut under, mut seen, mut dens) = (vec![], 0usize, 0usize, 0usize, vec![]);
        let lidar = w.raster(&d.lidar);
        let bands = lidar.and_then(|l| Some((l, l.band("mid_veg").or_else(|| l.band(&d.mid_band))?, l.band(&d.density_band)?)));
        let prof_bands: Option<(&map::raster::Raster, [Option<usize>; 7], Option<usize>)> = lidar.map(|l| {
            let pb = std::array::from_fn(|k| l.band(prof_names[k]));
            (l, pb, l.band("mid_veg"))
        });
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
                    if let Some((l, pb, mv)) = &prof_bands {
                        for k in 0..7 {
                            if let Some(bi) = pb[k] {
                                if let Some(val) = l.at(bi, p).filter(|x| x.is_finite()) {
                                    prof_sum[k] += val as f64;
                                    prof_cnt[k] += 1;
                                }
                            }
                        }
                        if let Some(mvi) = mv {
                            if let Some(val) = l.at(*mvi, p).filter(|x| x.is_finite()) {
                                mid_veg_sum += val as f64;
                                mid_veg_cnt += 1;
                            }
                        }
                    }
                }
            }
        }
        let cover = hs.len() as f64 / cells.max(1) as f64;
        let height = map::median(&mut hs).unwrap_or(0.0);
        let dense = map::median(&mut dens).is_some_and(|x| x >= d.understory_min_returns);
        let inside: Vec<&map::area::ObservedTree> = w.area.trees.iter().filter(|t| body.contains(&geo::Point(P { x: t.p[0], y: t.p[1] }))).collect();
        let needle = inside.iter().filter(|t| t.leaf.as_deref() == Some("needleleaved")).count() as f64;
        let broad = inside.iter().filter(|t| t.leaf.as_deref() == Some("broadleaved")).count() as f64;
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
        let _ = d.understory_top;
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
                understory.push(ObservedShrub {
                    rings: gx::rings_of(&gx::mp(poly)),
                    height: None,
                    source: d.lidar.clone(),
                    species: None,
                    form: None,
                });
            }
        }
        crate::cover::surface_of_use(w, &d.surface.clone(), &body, None, &source, &d.area_use);
        w.mapped = gx::union_all(&[w.mapped.clone(), body.clone()]);
        woods.push(Wood { rings: gx::rings_of(&body), canopy_height: height, cover, understory: share, understory_seen: dense, leaf, source });
    }
    w.ledger.observe("woods mapped", mapped);
    w.ledger.observe("woods seen in the canopy (FAO forest on open land)", woods.len() - mapped.min(woods.len()));
    w.ledger.observe("understory bodies seen in the lidar under wood canopy", understory.len());
    if woods.iter().any(|x| !x.understory_seen) {
        w.ledger.gap("wood understory", format!("fewer than {} returns per cell under the canopy in some woods: the understory there is not seen", d.understory_min_returns));
    }
    if mid_veg_cnt > 0 {
        w.area.meta.rates.insert("lidar_mid_veg".into(), (mid_veg_sum / mid_veg_cnt as f64, d.lidar.clone()));
    }
    let mut prof_means = vec![];
    for k in 0..7 {
        if prof_cnt[k] > 0 {
            let mean = prof_sum[k] / prof_cnt[k] as f64;
            w.area.meta.rates.insert(format!("wood_understory_{}", prof_names[k]), (mean, d.lidar.clone()));
            prof_means.push(mean);
        }
    }
    if !prof_means.is_empty() {
        w.ledger.param("woods.understory_profile", serde_json::json!(prof_means), true, prof_cnt[0]);
    }
    w.area.shrubs.extend(understory);
    w.area.woods = woods;
    Ok(())
}
