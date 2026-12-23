use super::{rect, shape, Found, Shape};
use map::gx::{self, P};
use map::grid::Mask;
use observe::world::World;
use geo::{Contains, Distance, Euclidean, Intersects};
use serde::Deserialize;
use std::collections::BTreeMap;

#[derive(Deserialize, Clone)]
#[serde(deny_unknown_fields)]
pub struct Colour {
    pub kind: String,
    small_kind: String,
    pub raster: String,
    blue_over_red: f64,
    green_slack: f64,
    cyan: [f64; 3],
    cyan_bright: [f64; 2],
    deep_cyan: [f64; 3],
    ndvi: [f64; 2],
    min_piece: f64,
    area: [f64; 2],
    min_width: f64,
    min_fill: f64,
    small_area: [f64; 2],
    small_length: f64,
    small_pixel: f64,
    lidar: String,
    density_band: String,
    ring: f64,
    max_density_ratio: f64,
    above_ground: [f64; 2],
    max_house_dist: f64,
    max_on_street: f64,
    house_class: String,
}

#[derive(Deserialize, Clone)]
#[serde(deny_unknown_fields)]
pub struct Class {
    pub kind: String,
    pub layer: String,
    pub class: String,
    #[serde(default)]
    classes: Vec<String>,
    length: [f64; 2],
    width: [f64; 2],
    min_fill: f64,
    off_carriageway: bool,
    #[serde(default)]
    curb_edge_max: f64,
    parking_facts: String,
    height: f64,
}

fn default_true() -> bool {
    true
}

#[derive(Deserialize, Clone)]
#[serde(deny_unknown_fields)]
pub struct RaisedBed {
    pub kind: String,
    cover_classes: Vec<String>,
    pub raster: String,
    length: [f64; 2],
    width: [f64; 2],
    area: [f64; 2],
    min_fill: f64,
    min_fill_no_lidar: f64,
    min_aspect: f64,
    ring: f64,
    max_luma: f64,
    min_luma_drop: f64,
    min_luma_drop_no_lidar: f64,
    min_colour_diff: f64,
    min_colour_diff_no_lidar: f64,
    min_red_over_blue: f64,
    min_red_over_blue_no_lidar: f64,
    max_ndvi: f64,
    lidar_height_layer: String,
    lidar_height: [f64; 2],
    min_lidar_step: f64,
    max_lidar_spread: f64,
    #[serde(default = "default_true")]
    require_lidar_step: bool,
    max_house_dist: f64,
    height: f64,
}

fn pieces(w: &World, f: &dyn Fn(usize, P) -> bool) -> Option<(Vec<Vec<P>>, f64)> {
    let cv = w.cover.as_ref()?;
    let mut m = Mask::empty(cv.nx, cv.ny, cv.x0, cv.y0, cv.cell);
    for j in 0..cv.ny {
        for i in 0..cv.nx {
            let k = j * cv.nx + i;
            m.v[k] = f(k, cv.centre(i, j));
        }
    }
    Some((m.parts().into_iter().map(|p| p.into_iter().map(|k| cv.centre(k % cv.nx, k / cv.nx)).collect()).collect(), cv.cell))
}

pub(super) fn colour(w: &World, d: &Colour) -> Result<Vec<Found>, String> {
    let r = w.raster(&d.raster).ok_or_else(|| format!("no {} raster here", d.raster))?;
    let (Some(rb), Some(gb), Some(bb)) = (r.band("red"), r.band("green"), r.band("blue")) else { return Err(format!("the {} raster has no red, green and blue bands", d.raster)) };
    let cv = w.cover.as_ref().ok_or("no aerial cover here")?;
    let ndvi = cv.layers.get("ndvi");
    use rayon::prelude::*;
    let xs: Vec<Option<usize>> = (0..cv.nx).map(|i| r.col_x(cv.x0 + (i as f64 + 0.5) * cv.cell)).collect();
    let mut m = Mask::empty(cv.nx, cv.ny, cv.x0, cv.y0, cv.cell);
    m.v.par_chunks_mut(cv.nx).enumerate().for_each(|(j, row)| {
        let Some(iy) = r.row_y(cv.y0 + (j as f64 + 0.5) * cv.cell) else { return };
        let base = j * cv.nx;
        for (i, dst) in row.iter_mut().enumerate() {
            let Some(ix) = xs[i] else { continue };
            let rr = r.get(rb, ix, iy) as f64;
            let g = r.get(gb, ix, iy) as f64;
            let b = r.get(bb, ix, iy) as f64;
            let bright = (rr + g + b) / 3.0;
            let sat = rr.max(g).max(b) - rr.min(g).min(b);
            let cyan = (g > rr + d.cyan[0] && bright > d.cyan[1] && sat > d.cyan[2]) || (g > rr + d.cyan_bright[0] && bright > d.cyan_bright[1]);
            let deep = b > rr + d.deep_cyan[0] && g > rr + d.deep_cyan[1] && sat > d.deep_cyan[2];
            let v = ndvi.map(|l| l[base + i] as f64).filter(|v| v.is_finite());
            let wet = v.is_none_or(|v| v < d.ndvi[0] || (deep && v < d.ndvi[1]));
            *dst = b > rr + d.blue_over_red && b + d.green_slack >= g && cyan && wet;
        }
    });
    let parts: Vec<Vec<P>> = m.parts().into_iter().map(|p| p.into_iter().map(|k| cv.centre(k % cv.nx, k / cv.nx)).collect()).collect();
    let cell = cv.cell;
    let lid = w.raster(&d.lidar);
    let dens = lid.and_then(|l| l.band(&d.density_band));
    let height = cv.layers.get("height");
    let houses: Vec<&geo::MultiPolygon> = w.bld.iter().filter(|b| super::is_dwelling_bld(b.b.class.as_deref(), &d.house_class)).map(|b| &b.poly).collect();
    let mut out = vec![];
    for p in parts {
        let Some(s) = shape(&p, cell) else { continue };
        if s.area < d.min_piece || s.fill < d.min_fill {
            continue;
        }
        let small = s.area >= d.small_area[0] && s.area < d.small_area[1] && 2.0 * s.hl < d.small_length && r.pixel_m() <= d.small_pixel;
        let pool = s.area >= d.area[0] && s.area <= d.area[1] && 2.0 * s.hw >= d.min_width;
        if !small && !pool {
            continue;
        }
        let outline = rect(&s);
        let mut attrs = BTreeMap::new();
        if let (Some(l), Some(db)) = (lid, dens) {
            let ring = gx::minus(&geo::Buffer::buffer(&outline, d.ring), &outline);
            let mut inside_v: Vec<f64> = p.iter().filter_map(|q| l.at(db, *q)).map(|v| v as f64).filter(|v| v.is_finite()).collect();
            let mut around_v: Vec<f64> = sample(&ring, l.pixel_m()).into_iter().filter_map(|q| l.at(db, q)).map(|v| v as f64).filter(|v| v.is_finite()).collect();
            let inside = map::median(&mut inside_v);
            let around = map::median(&mut around_v);
            if let (Some(a), Some(b)) = (inside, around) {
                if b > 0.0 {
                    let ratio = a / b;
                    attrs.insert("lidar_density_ratio".into(), format!("{ratio:.2}"));
                    if ratio > d.max_density_ratio {
                        continue;
                    }
                }
            }
        }
        if let Some(h) = height.and_then(|hl| map::median(&mut p.iter().filter_map(|q| cv_index(cv, *q).map(|k| hl[k] as f64)).filter(|v| v.is_finite()).collect::<Vec<_>>())) {
            if h > d.above_ground[1] {
                continue;
            }
            if h > d.above_ground[0] {
                attrs.insert("above_ground".into(), "yes".into());
            }
        }
        let near_house = houses.iter().any(|h| geo::Distance::distance(&geo::Euclidean, *h, &geo::Point(s.c)) <= d.max_house_dist);
        let on_street = super::share_in(&outline, &w.net.carriage);
        let lot = w.lots.iter().find(|l| l.poly.contains(&geo::Point(s.c)));
        if !near_house || on_street > d.max_on_street || lot.is_some_and(|l| l.rec.dwelling == Some(false)) {
            continue;
        }
        let kind = if small && !pool { &d.small_kind } else { &d.kind };
        out.push(Found { kind: kind.clone(), outline, c: s.c, u: s.u, height: 0.0, attrs, source: d.raster.clone() });
    }
    Ok(out)
}

fn cv_index(cv: &observe::cover::Cover, p: P) -> Option<usize> {
    let (i, j) = (((p.x - cv.x0) / cv.cell).floor(), ((p.y - cv.y0) / cv.cell).floor());
    (i >= 0.0 && j >= 0.0 && (i as usize) < cv.nx && (j as usize) < cv.ny).then(|| j as usize * cv.nx + i as usize)
}

fn sample(m: &geo::MultiPolygon, step: f64) -> Vec<P> {
    let Some(r) = geo::BoundingRect::bounding_rect(m) else { return vec![] };
    let (nx, ny) = (((r.width()) / step).ceil() as usize, ((r.height()) / step).ceil() as usize);
    (0..nx * ny).map(|k| P { x: r.min().x + ((k % nx) as f64 + 0.5) * step, y: r.min().y + ((k / nx) as f64 + 0.5) * step }).filter(|p| m.contains(&geo::Point(*p))).collect()
}

fn cv_share(pts: &[P], cv: &observe::cover::Cover, pred: impl Fn(usize) -> bool) -> f64 {
    let (mut hit, mut tot) = (0usize, 0usize);
    for &q in pts {
        if let Some(k) = cv_index(cv, q) {
            tot += 1;
            if pred(k) {
                hit += 1;
            }
        }
    }
    if tot > 0 { hit as f64 / tot as f64 } else { 0.0 }
}

fn cv_median(pts: &[P], cv: &observe::cover::Cover, layer: &[f32]) -> Option<f64> {
    let mut v: Vec<f64> = pts.iter().filter_map(|&q| cv_index(cv, q).map(|k| layer[k] as f64)).filter(|x| x.is_finite()).collect();
    map::median(&mut v)
}

fn lidar_stats(pts: &[P], cv: &observe::cover::Cover, hl: &[f32]) -> Option<(f64, f64)> {
    let mut hs: Vec<f64> = pts.iter().filter_map(|&q| cv_index(cv, q).map(|k| hl[k] as f64)).filter(|v| v.is_finite()).collect();
    if hs.is_empty() {
        return None;
    }
    hs.sort_by(f64::total_cmp);
    let med = hs[hs.len() / 2];
    let mean = hs.iter().sum::<f64>() / hs.len() as f64;
    let sd = (hs.iter().map(|x| (x - mean) * (x - mean)).sum::<f64>() / hs.len() as f64).sqrt();
    Some((med, sd))
}

pub(super) fn class(w: &World, d: &Class) -> Result<Vec<Found>, String> {
    let cv = w.cover.as_ref().ok_or("no aerial cover here")?;
    let (parts, cell) = if d.layer == "aerial_cover" {
        let id = cv.names.iter().position(|c| *c == d.class).ok_or_else(|| format!("class {} is not among the aerial_cover classes", d.class))? as u8;
        pieces(w, &|k, _| cv.class[k] == id).ok_or("no aerial cover here")?
    } else {
        let l = cv.layers.get(&d.layer).ok_or_else(|| format!("no {} layer in the aerial cover here (no {} raster)", d.layer, d.layer))?;
        let id = d.classes.iter().position(|c| *c == d.class).ok_or_else(|| format!("class {} is not among the layer's classes", d.class))? as f32;
        pieces(w, &|k, _| l[k] == id).ok_or("no aerial cover here")?
    };
    let mut parks: Vec<geo::MultiPolygon> = w.facts.get(&d.parking_facts).iter().filter_map(|c| c.area().cloned()).collect();
    for s in &w.area.surfaces {
        if matches!(s.kind.as_str(), "parking" | "parking_lane" | "parking_bay") {
            let mp = gx::poly_of(&s.rings);
            if !mp.0.is_empty() {
                parks.push(mp);
            }
        }
    }
    let drives = gx::union_all(
        &w.lots
            .iter()
            .filter_map(|l| l.drive.clone())
            .chain(w.area.surfaces.iter().filter(|s| matches!(s.kind.as_str(), "driveway" | "paving")).map(|s| gx::poly_of(&s.rings)))
            .collect::<Vec<_>>(),
    );
    let blds_all = gx::union_all(&w.bld.iter().map(|b| b.poly.clone()).collect::<Vec<_>>());
    let water_all = gx::union_all(
        &w.area
            .water
            .iter()
            .map(|wa| gx::poly_of(&wa.rings))
            .chain(w.area.surfaces.iter().filter(|s| s.kind == "water").map(|s| gx::poly_of(&s.rings)))
            .collect::<Vec<_>>(),
    );
    let seg_layer = cv.layers.get("seg");
    let flair_layer = cv.layers.get("flair");
    let tree_id = cv.id("tree");
    let veg_id = cv.id("vegetation").or_else(|| cv.id("grass"));
    let roof_id = cv.id("roof");
    let pool_id = cv.id("pool");
    let water_id = cv.id("water");
    let paved_id = cv.id("paved");
    let concrete_id = cv.id("concrete");
    let gravel_id = cv.id("gravel");
    let sidewalk_zone = {
        let raw = gx::union_all(
            &w.net
                .edges
                .iter()
                .filter(|e| !e.bridge)
                .flat_map(|e| {
                    (0..2).filter_map(move |side| {
                        let wk = e.walk[side].filter(|&v| v > 0.0)?;
                        let from = e.hw[side].unwrap_or(0.0) + e.verge[side].unwrap_or(0.0);
                        let to = from + wk;
                        Some(if side == 0 { gx::strip(&e.pts, to, -from) } else { gx::strip(&e.pts, -from, to) })
                    })
                })
                .collect::<Vec<_>>(),
        );
        gx::minus(&raw, &w.net.carriage)
    };
    let mut curb_edges = gx::SegIndex::new();
    let mut intersections: Vec<(P, f64)> = Vec::new();
    curb_edges.add_mp(&w.net.carriage, 0);
    let mut node_deg: BTreeMap<(i64, i64), (P, usize, f64)> = BTreeMap::new();
    for e in w.net.edges.iter().filter(|e| !e.bridge) {
        if e.pts.len() < 2 {
            continue;
        }
        let hw = e.hw[0].unwrap_or(0.0).max(e.hw[1].unwrap_or(0.0));
        for &end in &[e.pts[0], *e.pts.last().unwrap()] {
            let key = ((end.x * 2.0).round() as i64, (end.y * 2.0).round() as i64);
            let ent = node_deg.entry(key).or_insert((end, 0, 0.0));
            ent.1 += 1;
            ent.2 = ent.2.max(hw);
        }
    }
    for (p, deg, hw) in node_deg.into_values() {
        if deg >= 3 {
            intersections.push((p, (hw + 2.0).max(5.0)));
        }
    }
    let carriage_ok = |c: P| -> (bool, bool) {
        let pt = geo::Point(c);
        if parks.iter().any(|a| a.contains(&pt)) {
            return (true, w.net.carriage.intersects(&pt));
        }
        if drives.contains(&pt) {
            return (true, false);
        }
        if !w.net.carriage.intersects(&pt) {
            if blds_all.contains(&pt) || water_all.contains(&pt) {
                return (false, false);
            }
            if curb_edges.near(c, 1.5).is_some() {
                let near_hw = w
                    .net
                    .edges
                    .iter()
                    .filter(|e| !e.bridge)
                    .map(|e| (e, gx::dist(c, gx::line_closest(c, &e.pts).0)))
                    .min_by(|a, b| a.1.total_cmp(&b.1));
                if let Some((edge, _)) = near_hw {
                    if !matches!(w.area.streets[edge.street].class.as_str(), "motorway" | "trunk" | "link") {
                        return (true, true);
                    }
                }
            }
            let lot = w.lots.iter().find(|l| l.poly.contains(&pt));
            let rural_or_park = lot.is_some_and(|l| {
                l.rec.land_use.as_deref().is_some_and(|u| {
                    map::claims::matches(Some(u), "park|forest|wood|meadow|grass|farmland|agricultural|recreation_ground|cemetery|water")
                })
            });
            if rural_or_park {
                return (false, false);
            }
            let mut paved_n = 0usize;
            let mut bad_n = 0usize;
            let mut tot_n = 0usize;
            for dy in -3i64..=3 {
                for dx in -3i64..=3 {
                    if dx.abs() <= 1 && dy.abs() <= 1 {
                        continue;
                    }
                    let q = P { x: c.x + dx as f64 * cell.max(0.5), y: c.y + dy as f64 * cell.max(0.5) };
                    let Some(k) = cv_index(cv, q) else { continue };
                    tot_n += 1;
                    let cls = cv.class[k];
                    let is_cov_paved = paved_id == Some(cls) || concrete_id == Some(cls) || gravel_id == Some(cls);
                    let is_cov_bad = tree_id == Some(cls) || veg_id == Some(cls) || water_id == Some(cls) || pool_id == Some(cls) || roof_id == Some(cls);
                    let is_fl_imp = flair_layer.is_some_and(|fl| (fl[k] - 2.0).abs() < 0.5);
                    let is_seg_imp = seg_layer.is_some_and(|sg| (sg[k] - 0.0).abs() < 0.5) && !is_cov_bad;
                    if is_cov_paved || is_fl_imp || is_seg_imp {
                        paved_n += 1;
                    }
                    if is_cov_bad {
                        bad_n += 1;
                    }
                }
            }
            if tot_n > 0 && (paved_n as f64 / tot_n as f64) >= 0.35 && (bad_n as f64 / tot_n as f64) < 0.55 {
                return (true, false);
            }
            return (false, false);
        }
        if d.off_carriageway || d.curb_edge_max <= 0.0 {
            return (false, false);
        }
        if intersections.iter().any(|(ip, rad)| gx::dist(c, *ip) <= *rad) {
            return (false, false);
        }
        let Some((_, cdist, _)) = curb_edges.near(c, d.curb_edge_max) else {
            return (false, false);
        };
        if cdist > d.curb_edge_max {
            return (false, false);
        }
        let nearest = w
            .net
            .edges
            .iter()
            .filter(|e| !e.bridge)
            .map(|e| (e, gx::dist(c, gx::line_closest(c, &e.pts).0)))
            .min_by(|a, b| a.1.total_cmp(&b.1));
        if let Some((edge, d_center)) = nearest {
            let st_class = w.area.streets[edge.street].class.as_str();
            if matches!(st_class, "motorway" | "trunk" | "link") {
                return (false, false);
            }
            if d_center < 1.0 {
                return (false, false);
            }
        }
        (true, true)
    };
    let mut out = vec![];
    for p in parts {
        let Some(mut s): Option<Shape> = shape(&p, cell) else { continue };
        let (raw_len, raw_wid) = (2.0 * s.hl, 2.0 * s.hw);
        if raw_len < d.length[0] || raw_len > d.length[1] || raw_wid < d.width[0] || raw_wid > d.width[1] || s.fill < d.min_fill {
            continue;
        }
        let (ok, mut curbside) = carriage_ok(s.c);
        if !ok {
            continue;
        }
        let emit_kind = d.kind.clone();
        let emit_height = d.height;
        let len = (raw_len - 0.40).clamp(3.6, 4.95);
        let wid = (raw_wid - 0.35).clamp(1.68, 1.98);
        s.hl = len * 0.5;
        s.hw = wid * 0.5;
        let mut outline = rect(&s);
        if !sidewalk_zone.0.is_empty() && super::share_in(&outline, &sidewalk_zone) > 0.04 {
            if let Some((cq, _, _)) = curb_edges.near(s.c, 6.0) {
                let away = gx::norm(gx::sub(s.c, cq));
                let tang = gx::perp(away);
                if gx::dot(s.u, tang).abs() > 0.65 {
                    s.u = if gx::dot(s.u, tang) >= 0.0 { tang } else { gx::mul(tang, -1.0) };
                    outline = rect(&s);
                }
                let mut best: Option<(P, geo::MultiPolygon, bool)> = None;
                'nudge: for &step in &[0.15, 0.30, 0.45, 0.65, 0.90, 1.25, 1.60] {
                    for &sign in &[-1.0, 1.0] {
                        let cand_c = gx::add(s.c, gx::mul(away, sign * step));
                        let (cand_ok, cand_curb) = carriage_ok(cand_c);
                        if !cand_ok {
                            continue;
                        }
                        let cand_out = rect(&Shape { c: cand_c, ..s });
                        if w.bld.iter().any(|b| b.poly.intersects(&cand_out)) {
                            continue;
                        }
                        if super::share_in(&cand_out, &sidewalk_zone) <= 0.03 {
                            best = Some((cand_c, cand_out, cand_curb));
                            break 'nudge;
                        }
                    }
                }
                if let Some((nc, nout, ncurb)) = best {
                    s.c = nc;
                    outline = nout;
                    curbside = ncurb;
                } else if super::share_in(&outline, &sidewalk_zone) > 0.15 {
                    continue;
                }
            }
        }
        let mut attrs = BTreeMap::new();
        attrs.insert("seen_in".into(), d.layer.clone());
        if curbside {
            attrs.insert("curbside".into(), "yes".into());
        }
        out.push(Found { kind: emit_kind, outline, c: s.c, u: s.u, height: emit_height, attrs, source: d.layer.clone() });
    }
    Ok(out)
}

fn median_rgb(r: &map::raster::Raster, bands: [usize; 3], m: &geo::MultiPolygon, step: f64) -> Option<[f64; 3]> {
    let rb = geo::BoundingRect::bounding_rect(m)?;
    let (nx, ny) = (((rb.width() / step).ceil().max(1.0) as usize), ((rb.height() / step).ceil().max(1.0) as usize));
    let mut ch = [Vec::new(), Vec::new(), Vec::new()];
    for j in 0..ny {
        let y = rb.min().y + (j as f64 + 0.5) * step;
        for i in 0..nx {
            let p = P { x: rb.min().x + (i as f64 + 0.5) * step, y };
            if !m.contains(&geo::Point(p)) {
                continue;
            }
            for c in 0..3 {
                if let Some(v) = r.at(bands[c], p).filter(|v| v.is_finite()) {
                    ch[c].push(v as f64);
                }
            }
        }
    }
    Some([map::median(&mut ch[0])?, map::median(&mut ch[1])?, map::median(&mut ch[2])?])
}

pub(super) fn raised_bed(w: &World, d: &RaisedBed) -> Result<Vec<Found>, String> {
    let r = w.raster(&d.raster).ok_or_else(|| format!("no {} raster here", d.raster))?;
    let (Some(rb), Some(gb), Some(bb)) = (r.band("red"), r.band("green"), r.band("blue")) else {
        return Err(format!("the {} raster has no red, green and blue bands", d.raster));
    };
    let cv = w.cover.as_ref().ok_or("no aerial cover here")?;
    let gravel_id = cv.id("gravel");
    let soil_ids: Vec<u8> = d
        .cover_classes
        .iter()
        .filter(|n| n.as_str() != "gravel")
        .filter_map(|name| cv.id(name))
        .collect();
    let flair_layer = cv.layers.get("flair");
    if soil_ids.is_empty() && gravel_id.is_none() && flair_layer.is_none() {
        return Err("no soil cover classes in aerial cover here".into());
    }
    let Some((mut parts, cell)) = pieces(w, &|k, _| {
        soil_ids.contains(&cv.class[k]) || flair_layer.is_some_and(|fl| (fl[k] - 3.0).abs() < 0.5 || (fl[k] - 11.0).abs() < 0.5)
    }) else {
        return Err("no aerial cover here".into());
    };
    if let Some(gid) = gravel_id.filter(|_| d.cover_classes.iter().any(|n| n == "gravel")) {
        if let Some((gparts, _)) = pieces(w, &|k, _| cv.class[k] == gid) {
            parts.extend(gparts);
        }
    }
    let ndvi = cv.layers.get("ndvi");
    let exg_layer = cv.layers.get("exg");
    let seg_layer = cv.layers.get("seg");
    let height_layer = cv.layers.get(&d.lidar_height_layer);
    let pool_id = cv.id("pool");
    let water_id = cv.id("water");
    let blds_union = gx::union_all(&w.bld.iter().map(|b| b.poly.clone()).collect::<Vec<_>>());
    let drives = gx::union_all(
        &w.lots
            .iter()
            .filter_map(|l| l.drive.clone())
            .chain(w.area.surfaces.iter().filter(|s| s.kind == "driveway").map(|s| gx::poly_of(&s.rings)))
            .collect::<Vec<_>>(),
    );
    let mut out = vec![];
    for p in parts {
        let Some(s) = shape(&p, cell) else { continue };
        let (len, wid) = (2.0 * s.hl, 2.0 * s.hw);
        let aspect = if s.hl > 0.0 { s.hw / s.hl } else { 0.0 };
        if len < d.length[0] || len > d.length[1] || wid < d.width[0] || wid > d.width[1] {
            continue;
        }
        if s.area < d.area[0] || s.area > d.area[1] || aspect < d.min_aspect {
            continue;
        }
        let has_lidar = height_layer.is_some();
        let req_fill = if has_lidar { d.min_fill } else { d.min_fill_no_lidar };
        if s.fill < req_fill {
            continue;
        }
        let pt = geo::Point(s.c);
        if w.net.carriage.intersects(&pt) || blds_union.contains(&pt) {
            continue;
        }
        let Some(lot) = w.lots.iter().find(|l| l.poly.contains(&pt)) else {
            continue;
        };
        let is_allotment = lot.rec.land_use.as_deref().is_some_and(|u| u.to_ascii_lowercase().contains("allotment"));
        let is_dwelling = lot.rec.dwelling == Some(true);
        if !is_dwelling && !is_allotment {
            continue;
        }
        if is_dwelling && !is_allotment && !lot.rec.buildings.iter().any(|&bi| Euclidean.distance(&w.bld[bi].poly, &pt) <= d.max_house_dist) {
            continue;
        }
        if lot.drive.as_ref().is_some_and(|dr| dr.contains(&pt)) || lot.walk.as_ref().is_some_and(|wk| wk.contains(&pt)) {
            continue;
        }
        if ndvi.and_then(|nv| cv_median(&p, cv, nv)).is_some_and(|m| m > d.max_ndvi) {
            continue;
        }
        if !has_lidar && exg_layer.and_then(|ex| cv_median(&p, cv, ex)).is_some_and(|m| m > 0.25) {
            continue;
        }
        let outline = rect(&s);
        if super::share_in(&outline, &w.net.outer) > 0.05
            || super::share_in(&outline, &blds_union) > 0.05
            || super::share_in(&outline, &drives) > 0.10
            || lot.walk.as_ref().is_some_and(|wk| super::share_in(&outline, wk) > 0.10)
        {
            continue;
        }
        if seg_layer.is_some_and(|sg| cv_share(&p, cv, |k| (sg[k] - 4.0).abs() < 0.5) > 0.15) {
            continue;
        }
        let is_pool_water = cv_share(&p, cv, |k| {
            pool_id.is_some_and(|id| cv.class[k] == id)
                || water_id.is_some_and(|id| cv.class[k] == id)
                || flair_layer.is_some_and(|fl| (fl[k] - 4.0).abs() < 0.5 || (fl[k] - 12.0).abs() < 0.5)
        });
        if is_pool_water > 0.10 {
            continue;
        }
        let ring = gx::minus(&gx::minus(&geo::Buffer::buffer(&outline, d.ring), &outline), &blds_union);
        if ring.0.is_empty() {
            continue;
        }
        let step = r.pixel_m().max(0.25);
        let (Some(in_rgb), Some(out_rgb)) = (median_rgb(r, [rb, gb, bb], &outline, step), median_rgb(r, [rb, gb, bb], &ring, step)) else {
            continue;
        };
        let in_luma = (in_rgb[0] + in_rgb[1] + in_rgb[2]) / 3.0;
        let out_luma = (out_rgb[0] + out_rgb[1] + out_rgb[2]) / 3.0;
        let luma_drop = out_luma - in_luma;
        let rgb_diff = ((in_rgb[0] - out_rgb[0]).powi(2) + (in_rgb[1] - out_rgb[1]).powi(2) + (in_rgb[2] - out_rgb[2]).powi(2)).sqrt();
        let req_drop = if has_lidar { d.min_luma_drop } else { d.min_luma_drop_no_lidar };
        let req_diff = if has_lidar { d.min_colour_diff } else { d.min_colour_diff_no_lidar };
        let req_rb = if has_lidar { d.min_red_over_blue } else { d.min_red_over_blue_no_lidar };
        if in_luma > d.max_luma || (in_rgb[0] - in_rgb[2]) < req_rb || (luma_drop < req_drop && rgb_diff < req_diff) {
            continue;
        }
        let gravel_share = gravel_id.map_or(0.0, |gid| cv_share(&p, cv, |k| cv.class[k] == gid));
        let min_rb_warm = if gravel_share >= 0.5 { 6.0 } else { d.min_red_over_blue_no_lidar };
        let warm_soil_ring = in_luma <= 150.0
            && (in_rgb[0] - in_rgb[2]) >= min_rb_warm
            && (luma_drop >= d.min_luma_drop_no_lidar || out_rgb[1] > out_rgb[0] || rgb_diff >= 24.0);
        let mut h_val = d.height;
        let mut source_check = "ortho";
        if let Some(hl) = height_layer {
            let Some((in_med, sd)) = lidar_stats(&p, cv, hl) else { continue };
            if in_med > d.lidar_height[1] || sd > d.max_lidar_spread {
                continue;
            }
            if in_med >= d.lidar_height[0] {
                if !cv_median(&sample(&ring, cv.cell), cv, hl).is_some_and(|out_med| in_med - out_med >= d.min_lidar_step) {
                    continue;
                }
                h_val = in_med;
                source_check = "ortho+lidar";
            } else if d.require_lidar_step || s.fill < 0.66 || rgb_diff < d.min_colour_diff_no_lidar || !warm_soil_ring {
                continue;
            }
        } else if gravel_share >= 0.5 && !warm_soil_ring {
            continue;
        }
        let mut attrs = BTreeMap::new();
        attrs.insert("source_check".into(), source_check.into());
        attrs.insert("luma_drop".into(), format!("{luma_drop:.1}"));
        out.push(Found { kind: d.kind.clone(), outline, c: s.c, u: s.u, height: h_val, attrs, source: d.raster.clone() });
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use map::area::{ObservedBuilding, ObservedStreet, ObservedSurface};
    use map::claims::{ByKind, Claim, Geom};
    use map::ledger::Ledger;
    use map::raster::{Band, Raster};
    use observe::cover::Cover;
    use observe::world::{Bld, Edge, LotW, Place};

    fn make_ortho(lat: f64, lon: f64, half: f64, n: usize, fill: impl Fn(f64, f64) -> [f32; 3]) -> Raster {
        let proj = map::proj::Proj::new(lat, lon);
        let px = (2.0 * half) / n as f64;
        let mut r = vec![0.0f32; n * n];
        let mut g = vec![0.0f32; n * n];
        let mut b = vec![0.0f32; n * n];
        for j in 0..n {
            let y = half - (j as f64 + 0.5) * px;
            for i in 0..n {
                let x = -half + (i as f64 + 0.5) * px;
                let [rr, gg, bb] = fill(x, y);
                r[j * n + i] = rr;
                g[j * n + i] = gg;
                b[j * n + i] = bb;
            }
        }
        let merc = [
            map::proj::merc_x(proj.inv_x(-half)),
            map::proj::merc_y(proj.inv_y(-half)),
            map::proj::merc_x(proj.inv_x(half)),
            map::proj::merc_y(proj.inv_y(half)),
        ];
        Raster {
            source: "ortho".into(),
            bands: vec!["red".into(), "green".into(), "blue".into()],
            w: n,
            h: n,
            data: vec![Band::F32(r), Band::F32(g), Band::F32(b)],
            merc,
            proj,
            shift: P { x: 0.0, y: 0.0 },
        }
    }

    #[test]
    fn curbside_cars_kept_while_mid_lane_and_intersection_rejected() {
        let root = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
        map::defs::init(&root);
        let mut w = World::new(Place { lat: 52.21, lon: 5.39, half: 40.0, label: "nl_0013".into() }, ByKind::default(), vec![], Ledger::default());
        let l0 = vec![P { x: -40.0, y: 0.0 }, P { x: 0.0, y: 0.0 }];
        let l1 = vec![P { x: 0.0, y: 0.0 }, P { x: 40.0, y: 0.0 }];
        let l2 = vec![P { x: 0.0, y: 0.0 }, P { x: 0.0, y: 30.0 }];
        w.area.streets.push(ObservedStreet { id: 0, class: "residential".into(), line: gx::line_of(&l0), ..Default::default() });
        w.area.streets.push(ObservedStreet { id: 1, class: "residential".into(), line: gx::line_of(&l1), ..Default::default() });
        w.area.streets.push(ObservedStreet { id: 2, class: "residential".into(), line: gx::line_of(&l2), ..Default::default() });
        w.net.edges.push(Edge { street: 0, pts: l0.clone(), hw: [Some(6.0), Some(6.0)], verge: [None, None], walk: [None, None], bridge: false, kerb_seen: [false, false], curbed: None, shared: false, walk_line: [None, None] });
        w.net.edges.push(Edge { street: 1, pts: l1.clone(), hw: [Some(6.0), Some(6.0)], verge: [None, None], walk: [None, None], bridge: false, kerb_seen: [false, false], curbed: None, shared: false, walk_line: [None, None] });
        w.net.edges.push(Edge { street: 2, pts: l2.clone(), hw: [Some(3.5), Some(3.5)], verge: [None, None], walk: [None, None], bridge: false, kerb_seen: [false, false], curbed: None, shared: false, walk_line: [None, None] });
        w.net.carriage = gx::union_all(&[gx::strip(&l0, 6.0, 6.0), gx::strip(&l1, 6.0, 6.0), gx::strip(&l2, 3.5, 3.5)]);
        let bay = gx::mp(gx::rect_poly(15.0, -3.2, 23.0, -1.0));
        w.area.surfaces.push(ObservedSurface { kind: "parking_bay".into(), rings: gx::rings_of(&bay), lot: None, source: "street".into(), lift: None, area_use: None, material: None, colour: None });

        let n = 160usize;
        let cell = 0.5;
        let mut seg = vec![0.0f32; n * n];
        for j in 0..n {
            let y = -40.0 + (j as f64 + 0.5) * cell;
            for i in 0..n {
                let x = -40.0 + (i as f64 + 0.5) * cell;
                let curb_car = (-24.0..=-19.6).contains(&x) && (-5.6..=-3.8).contains(&y);
                let mid_car = (-24.0..=-19.6).contains(&x) && (-0.9..=0.9).contains(&y);
                let jct_car = (-2.2..=2.2).contains(&x) && (-5.6..=-3.8).contains(&y);
                let bay_car = (16.8..=21.2).contains(&x) && (-3.0..=-1.2).contains(&y);
                if curb_car || mid_car || jct_car || bay_car {
                    seg[j * n + i] = 4.0;
                }
            }
        }
        w.cover = Some(Cover {
            cell,
            nx: n,
            ny: n,
            x0: -40.0,
            y0: -40.0,
            names: vec!["impervious".into()],
            class: vec![0u8; n * n],
            under: vec![0u8; n * n],
            layers: std::iter::once(("seg".into(), seg)).collect(),
        });
        let cfg = Class {
            kind: "car".into(),
            layer: "seg".into(),
            class: "car".into(),
            classes: vec!["impervious".into(), "building".into(), "low_vegetation".into(), "tree".into(), "car".into(), "clutter".into()],
            length: [3.0, 6.0],
            width: [1.4, 2.6],
            min_fill: 0.6,
            off_carriageway: false,
            curb_edge_max: 1.85,
            parking_facts: "parking".into(),
            height: 1.5,
        };
        let found = class(&w, &cfg).unwrap();
        assert_eq!(found.len(), 2);
        assert!(found.iter().all(|f| f.attrs.get("curbside").map(String::as_str) == Some("yes")));
        assert!(found.iter().any(|f| f.c.x < -15.0 && f.c.y < -3.0));
        assert!(found.iter().any(|f| f.c.x > 15.0));
    }

    #[test]
    fn pool_colour_accepts_unclassified_and_rejects_commercial_buildings() {
        let root = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
        map::defs::init(&root);
        let mut w = World::new(Place { lat: -33.86, lon: 151.20, half: 40.0, label: "au_0017".into() }, ByKind::default(), vec![], Ledger::default());
        let b_none = gx::mp(gx::rect_poly(-30.0, -25.0, -20.0, -15.0));
        let b_comm = gx::mp(gx::rect_poly(15.0, 15.0, 25.0, 25.0));
        w.bld.push(Bld {
            b: ObservedBuilding { id: 0, class: None, rings: gx::rings_of(&b_none), ..Default::default() },
            poly: b_none.clone(),
            claim: Claim { kind: "building".into(), source: "osm".into(), unit: String::new(), fid: "b0".into(), priority: 1, attrs_only: false, geom: Geom::Area(b_none), attrs: Default::default() },
        });
        w.bld.push(Bld {
            b: ObservedBuilding { id: 1, class: Some("commercial".into()), rings: gx::rings_of(&b_comm), ..Default::default() },
            poly: b_comm.clone(),
            claim: Claim { kind: "building".into(), source: "osm".into(), unit: String::new(), fid: "b1".into(), priority: 1, attrs_only: false, geom: Geom::Area(b_comm), attrs: Default::default() },
        });
        w.rasters.push(make_ortho(-33.86, 151.20, 40.0, 160, |x, y| {
            let p1 = (-26.0..=-20.0).contains(&x) && (-12.0..=-8.0).contains(&y);
            let p2 = (18.0..=24.0).contains(&x) && (8.0..=12.0).contains(&y);
            if p1 || p2 { [30.0, 180.0, 230.0] } else { [90.0, 110.0, 70.0] }
        }));
        let n = 80usize;
        w.cover = Some(Cover {
            cell: 1.0,
            nx: n,
            ny: n,
            x0: -40.0,
            y0: -40.0,
            names: vec!["grass".into()],
            class: vec![0u8; n * n],
            under: vec![0u8; n * n],
            layers: BTreeMap::new(),
        });
        let cfg = Colour {
            kind: "pool".into(),
            small_kind: "hot_tub".into(),
            raster: "ortho".into(),
            blue_over_red: 25.0,
            green_slack: 12.0,
            cyan: [30.0, 80.0, 40.0],
            cyan_bright: [20.0, 150.0],
            deep_cyan: [60.0, 40.0, 60.0],
            ndvi: [0.02, 0.5],
            min_piece: 1.8,
            area: [9.0, 250.0],
            min_width: 2.0,
            min_fill: 0.6,
            small_area: [2.5, 7.5],
            small_length: 3.6,
            small_pixel: 0.25,
            lidar: "lidar".into(),
            density_band: "density".into(),
            ring: 2.0,
            max_density_ratio: 0.9,
            above_ground: [0.5, 2.5],
            max_house_dist: 15.0,
            max_on_street: 0.3,
            house_class: "house".into(),
        };
        let found = colour(&w, &cfg).unwrap();
        assert_eq!(found.len(), 1);
        assert!(found[0].c.x < 0.0);
    }

    #[test]
    fn raised_bed_requires_dark_rectangular_soil_and_dwelling_or_allotment_with_lidar_step() {
        let root = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
        map::defs::init(&root);
        let mut w = World::new(Place { lat: 52.21, lon: 5.39, half: 30.0, label: "nl_0013".into() }, ByKind::default(), vec![], Ledger::default());
        let bld = gx::mp(gx::rect_poly(-25.0, -25.0, -17.0, -17.0));
        w.bld.push(Bld {
            b: ObservedBuilding { id: 0, class: Some("house".into()), rings: gx::rings_of(&bld), ..Default::default() },
            poly: bld.clone(),
            claim: Claim { kind: "building".into(), source: "osm".into(), unit: String::new(), fid: "b0".into(), priority: 1, attrs_only: false, geom: Geom::Area(bld), attrs: Default::default() },
        });
        let mut lot_res = LotW::new(0, gx::mp(gx::rect_poly(-28.0, -28.0, -5.0, -5.0)), "parcel", Some("residential".into()));
        lot_res.rec.dwelling = Some(true);
        lot_res.rec.buildings = vec![0];
        let lot_allot = LotW::new(1, gx::mp(gx::rect_poly(5.0, 5.0, 25.0, 25.0)), "parcel", Some("allotments".into()));
        let mut lot_ind = LotW::new(2, gx::mp(gx::rect_poly(5.0, -25.0, 25.0, -5.0)), "parcel", Some("industrial".into()));
        lot_ind.rec.dwelling = Some(false);
        w.lots = vec![lot_res, lot_allot, lot_ind];
        let in_good_yard = |x: f64, y: f64| (-14.0..=-10.0).contains(&x) && (-21.0..=-19.8).contains(&y);
        let in_flat_yard = |x: f64, y: f64| (-14.0..=-10.0).contains(&x) && (-14.0..=-12.8).contains(&y);
        let in_good_allot = |x: f64, y: f64| (10.0..=14.0).contains(&x) && (12.0..=13.2).contains(&y);
        let in_ind = |x: f64, y: f64| (10.0..=14.0).contains(&x) && (-14.0..=-12.8).contains(&y);
        w.rasters.push(make_ortho(52.21, 5.39, 30.0, 120, |x, y| {
            if in_good_yard(x, y) || in_flat_yard(x, y) || in_good_allot(x, y) || in_ind(x, y) {
                [72.0, 56.0, 42.0]
            } else {
                [125.0, 150.0, 95.0]
            }
        }));
        let n = 120usize;
        let cell = 0.5;
        let mut cls = vec![0u8; n * n];
        let mut h = vec![0.0f32; n * n];
        for j in 0..n {
            let y = -30.0 + (j as f64 + 0.5) * cell;
            for i in 0..n {
                let x = -30.0 + (i as f64 + 0.5) * cell;
                let k = j * n + i;
                if in_good_yard(x, y) || in_good_allot(x, y) || in_ind(x, y) {
                    cls[k] = 1;
                    h[k] = 0.38;
                } else if in_flat_yard(x, y) {
                    cls[k] = 1;
                    h[k] = 0.0;
                }
            }
        }
        w.cover = Some(Cover {
            cell,
            nx: n,
            ny: n,
            x0: -30.0,
            y0: -30.0,
            names: vec!["grass".into(), "bare".into()],
            class: cls.clone(),
            under: cls,
            layers: std::iter::once(("height".into(), h)).collect(),
        });
        let cfg = RaisedBed {
            kind: "raised_bed".into(),
            cover_classes: vec!["bare".into()],
            raster: "ortho".into(),
            length: [1.4, 5.5],
            width: [0.7, 2.0],
            area: [1.0, 9.0],
            min_fill: 0.72,
            min_fill_no_lidar: 0.78,
            min_aspect: 0.22,
            ring: 0.8,
            max_luma: 135.0,
            min_luma_drop: 18.0,
            min_luma_drop_no_lidar: 22.0,
            min_colour_diff: 28.0,
            min_colour_diff_no_lidar: 32.0,
            min_red_over_blue: 0.0,
            min_red_over_blue_no_lidar: 6.0,
            max_ndvi: 0.45,
            lidar_height_layer: "height".into(),
            lidar_height: [0.08, 0.85],
            min_lidar_step: 0.10,
            max_lidar_spread: 0.30,
            require_lidar_step: true,
            max_house_dist: 35.0,
            height: 0.35,
        };
        let found = raised_bed(&w, &cfg).unwrap();
        assert_eq!(found.len(), 2);
        assert!(found.iter().any(|f| f.c.x < 0.0 && f.c.y < -18.0));
        assert!(found.iter().any(|f| f.c.x > 8.0 && f.c.y > 10.0));
        assert!(found.iter().all(|f| f.attrs.get("source_check").map(String::as_str) == Some("ortho+lidar")));
    }

    #[test]
    fn cars_restricted_to_road_parking_and_driveway() {
        let root = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
        map::defs::init(&root);
        let mut w = World::new(Place { lat: 40.0, lon: -74.0, half: 30.0, label: "test".into() }, ByKind::default(), vec![], Ledger::default());
        let house = gx::mp(gx::rect_poly(-20.0, -20.0, -10.0, -10.0));
        w.bld.push(Bld {
            b: ObservedBuilding { id: 0, class: Some("house".into()), rings: gx::rings_of(&house), ..Default::default() },
            poly: house.clone(),
            claim: Claim { kind: "building".into(), source: "osm".into(), unit: String::new(), fid: "b0".into(), priority: 1, attrs_only: false, geom: Geom::Area(house), attrs: Default::default() },
        });
        let mut lot = LotW::new(0, gx::mp(gx::rect_poly(-25.0, -25.0, 25.0, 25.0)), "parcel", Some("residential".into()));
        lot.rec.dwelling = Some(true);
        lot.rec.buildings = vec![0];
        lot.drive = Some(gx::mp(gx::rect_poly(-19.0, -25.0, -13.0, -20.0)));
        w.lots = vec![lot];
        let n = 120usize;
        let cell = 0.5;
        let mut seg = vec![0.0f32; n * n];
        for j in 0..n {
            let y = -30.0 + (j as f64 + 0.5) * cell;
            for i in 0..n {
                let x = -30.0 + (i as f64 + 0.5) * cell;
                let k = j * n + i;
                if (-18.0..=-14.0).contains(&x) && (-23.5..=-21.5).contains(&y) {
                    seg[k] = 4.0;
                }
                if (12.0..=16.0).contains(&x) && (12.0..=14.0).contains(&y) {
                    seg[k] = 4.0;
                }
            }
        }
        w.cover = Some(Cover {
            cell,
            nx: n,
            ny: n,
            x0: -30.0,
            y0: -30.0,
            names: vec!["grass".into()],
            class: vec![0u8; n * n],
            under: vec![0u8; n * n],
            layers: std::iter::once(("seg".into(), seg)).collect(),
        });
        let car_cfg = Class {
            kind: "car".into(),
            layer: "seg".into(),
            class: "car".into(),
            classes: vec!["impervious".into(), "building".into(), "low_vegetation".into(), "tree".into(), "car".into(), "clutter".into()],
            length: [3.0, 6.0],
            width: [1.4, 2.6],
            min_fill: 0.6,
            off_carriageway: false,
            curb_edge_max: 1.85,
            parking_facts: "parking".into(),
            height: 1.5,
        };
        let cars = class(&w, &car_cfg).unwrap();
        assert_eq!(cars.len(), 1);
        assert!(cars[0].c.x < 0.0);
    }
}
