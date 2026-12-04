use crate::aerial::Aerial;
use crate::authority::{SidewalkClaim, SourceKind};
use crate::cross::Section;
use crate::models::{load_bundle_with, load_with, min_rect, Gbdt};
use crate::scene::{dist_to_way, Scene, Vec2, DEFAULT_WALK_M};
use crate::util::{median, pct_sorted};
use area::geom::{bbox, centroid, dist_to_boundary, dist_to_line, line_length, point_in_polygon, polyline_at, signed_area};
use std::collections::HashMap;
use std::sync::OnceLock;

macro_rules! gbdt_loader {
    ($fn_name:ident, $name:literal, $path:literal, $feats:expr) => {
        fn $fn_name() -> Option<&'static Gbdt> {
            static M: OnceLock<Option<Gbdt>> = OnceLock::new();
            M.get_or_init(|| load_with($name, include_str!($path), $feats)).as_ref()
        }
    };
}

pub const FEATS: &[&str] = &[
    "area", "perim", "compact", "elong", "n_verts", "rect_fill", "short_side", "long_side",
    "shared_walls", "row_len", "near_30m", "near_area_med", "near_elong_med",
    "dist_road", "lot_area", "lot_cover", "roof_r", "roof_g", "roof_b",
    "lat", "lon", "abs_lat", "is_us", "is_eu",
    "cc_ch", "cc_nl", "cc_fr", "cc_de", "cc_gb",
    "clim_mean_temp", "clim_min_temp", "clim_max_temp",
    "clim_precip_yr", "clim_humidity", "clim_frost_mo", "clim_arid",
    "obs_height", "obs_ridge", "obs_rise", "obs_storeys",
    "roof_is_flat", "roof_is_gable", "roof_is_hip",
    "nbr_h_med", "nbr_st_med",
    "nbr_roof_flat", "nbr_roof_gable", "nbr_roof_hip",
    "nbr_wall_brick", "nbr_wall_wood", "nbr_wall_stucco",
    "nbr_rm_tile", "nbr_rm_shingle",
];

fn clim7(climate: Option<&area::Climate>) -> [f32; 7] {
    match climate {
        Some(c) => [
            c.mean_temp_c, c.min_temp_c, c.max_temp_c,
            c.precip_mm_yr, c.humidity_pct, c.frost_months as f32,
            if c.arid { 1.0 } else { 0.0 },
        ],
        None => [f32::NAN; 7],
    }
}

gbdt_loader!(height_model, "height_prior", "../models/height_prior.json", FEATS);
gbdt_loader!(rise_model, "rise_prior", "../models/rise_prior.json", FEATS);
gbdt_loader!(storeys_model, "storeys_prior", "../models/storeys_prior.json", FEATS);
gbdt_loader!(roof_model, "roof_prior", "../models/roof_prior.json", FEATS);
gbdt_loader!(wall_model, "wall_prior", "../models/wall_prior.json", FEATS);
gbdt_loader!(style_model, "style_prior", "../models/style_prior.json", FEATS);
gbdt_loader!(roof_material_model, "roof_material_prior", "../models/roof_material_prior.json", FEATS);

pub const SURFACE_FEATS: &[&str] = &[
    "mean_r", "mean_g", "mean_b",
    "med_r", "med_g", "med_b",
    "std_r", "std_g", "std_b",
    "lum_mean", "lum_std", "sat_mean",
    "rg_diff", "rb_diff", "grad_mean",
    "area", "mean_width", "is_walk",
    "lat", "lon", "is_us",
    "clim_mean_temp", "clim_min_temp", "clim_precip_yr", "clim_arid",
];

gbdt_loader!(surface_model, "surface_prior", "../models/surface_prior.json", SURFACE_FEATS);

pub fn sample_roof_rgb(aerial: Option<&Aerial>, buildings: &[crate::scene::Building]) -> Vec<[f32; 3]> {
    let Some(a) = aerial else { return Vec::new() };
    buildings.iter().map(|b| {
        let c = centroid(&b.footprint);
        let Some((px, py)) = a.px(c.x as f64, c.y as f64) else { return [f32::NAN; 3] };
        if px < 2 || py < 2 || px + 2 >= a.w || py + 2 >= a.h {
            return [f32::NAN; 3];
        }
        let mut s = [0.0f32; 3];
        for dy in 0..5 {
            for dx in 0..5 {
                let p = a.rgb_at(px + dx - 2, py + dy - 2);
                s[0] += p[0] as f32;
                s[1] += p[1] as f32;
                s[2] += p[2] as f32;
            }
        }
        if s[0] + s[1] + s[2] < 10.0 {
            return [f32::NAN; 3];
        }
        let k = 1.0 / (25.0 * 255.0);
        [s[0] * k, s[1] * k, s[2] * k]
    }).collect()
}

fn poly_near(a: &[Vec2], b: &[Vec2], tol: f32) -> bool {
    a.iter().any(|&p| point_in_polygon(p, b) || dist_to_boundary(b, p) < tol)
        || b.iter().any(|&p| point_in_polygon(p, a) || dist_to_boundary(a, p) < tol)
}

fn poly_near_line(fp: &[Vec2], line: &[Vec2], d: f32) -> bool {
    fp.iter().any(|&q| dist_to_line(q, line) <= d)
        || line.iter().any(|&q| point_in_polygon(q, fp) || dist_to_boundary(fp, q) <= d)
}

fn road_lengths(out: &area::Area) -> (f32, f32, f32) {
    let (mut tot, mut maj, mut pav) = (0.0f32, 0.0f32, 0.0f32);
    for s in out.streets.iter().filter(|s| s.kind == area::StreetKind::Road) {
        let l = line_length(&s.line);
        tot += l;
        if matches!(s.class, Some(area::StreetClass::Motorway | area::StreetClass::Arterial | area::StreetClass::Collector)) {
            maj += l;
        }
        if s.paved {
            pav += l;
        }
    }
    (tot, maj, pav)
}

fn roof_shape(c: &str) -> Option<area::RoofShape> {
    Some(match c {
        "flat" => area::RoofShape::Flat,
        "gable" => area::RoofShape::Gable,
        "hip" => area::RoofShape::Hip,
        "shed" => area::RoofShape::Shed,
        "complex" => area::RoofShape::Complex,
        _ => return None,
    })
}

fn wall_kind(c: &str) -> Option<area::Wall> {
    Some(match c {
        "brick" => area::Wall::Brick,
        "stone" => area::Wall::Stone,
        "stucco" => area::Wall::Plaster,
        "wood" => area::Wall::Wood,
        _ => return None,
    })
}

fn house_style_kind(c: &str) -> Option<area::HouseStyle> {
    use area::HouseStyle::*;
    Some(match c {
        "colonial" => Colonial,
        "ranch" => Ranch,
        "cape" => Cape,
        "raised_ranch" => RaisedRanch,
        "split" => SplitLevel,
        "contemporary" => Contemporary,
        "conventional" => Conventional,
        "townhouse" => Townhouse,
        "multi_family" => MultiFamily,
        "bungalow" => Bungalow,
        _ => return None,
    })
}

fn roof_material_kind(c: &str) -> Option<area::RoofMaterial> {
    use area::RoofMaterial::*;
    Some(match c {
        "shingle" => Shingle,
        "bitumen" => Bitumen,
        "wood" => Wood,
        "slate" => Slate,
        "metal" => Metal,
        "clay_tile" => ClayTile,
        _ => return None,
    })
}

fn surface_kind(c: &str) -> Option<area::StreetSurface> {
    use area::StreetSurface::*;
    Some(match c {
        "asphalt" => Asphalt,
        "concrete" => Concrete,
        "gravel" => Gravel,
        "paving_stones" => PavingStones,
        "dirt" => Dirt,
        _ => return None,
    })
}

pub fn is_europe(lat: f64, lon: f64) -> bool {
    (35.0..=71.0).contains(&lat) && (-11.0..=32.0).contains(&lon)
}

pub fn fill_buildings(buildings: &mut [area::Building], scene: &Scene, roof_rgb: &[[f32; 3]], lat: f64, lon: f64, country: Option<&str>, climate: Option<&area::Climate>) {
    let is_us = country == Some("US");
    let is_eu = !is_us && is_europe(lat, lon);
    let n = buildings.len();
    if n == 0 || !buildings.iter().any(|b| b.eaves_m.is_none() || b.ridge_m.is_none() || b.storeys.is_none() || b.roof.shape.is_none() || b.roof.material.is_none() || (is_us && b.style.is_none()) || (b.wall.is_none() && !b.kind.is_outbuilding())) {
        return;
    }
    let (hm, rsm, sm, rm, wm, stm, rmm) = (height_model(), rise_model(), storeys_model(), roof_model(), wall_model(), style_model(), roof_material_model());
    if hm.is_none() && rsm.is_none() && sm.is_none() && rm.is_none() && wm.is_none() && stm.is_none() && rmm.is_none() {
        return;
    }
    let areas: Vec<f32> = buildings.iter().map(|b| signed_area(&b.footprint).abs()).collect();
    let perims: Vec<f32> = buildings.iter().map(|b| (0..b.footprint.len()).map(|i| {
        let (p, q) = (b.footprint[i], b.footprint[(i + 1) % b.footprint.len()]);
        (q.x - p.x).hypot(q.y - p.y)
    }).sum()).collect();
    let dims: Vec<(f32, f32)> = buildings.iter().map(|b| {
        let (_, _, hl, hw) = min_rect(&b.footprint);
        (2.0 * hw, 2.0 * hl)
    }).collect();
    let elongs: Vec<f32> = dims.iter().map(|&(s, l)| l / s.max(0.1)).collect();
    let cents: Vec<Vec2> = buildings.iter().map(|b| centroid(&b.footprint)).collect();
    let boxes: Vec<(Vec2, Vec2)> = buildings.iter().map(|b| bbox(&b.footprint)).collect();
    let mut adj: Vec<Vec<usize>> = vec![Vec::new(); n];
    for i in 0..n {
        if areas[i] < 35.0 { continue; }
        for j in i + 1..n {
            if areas[j] < 35.0 { continue; }
            if boxes[i].1.x + 0.5 < boxes[j].0.x || boxes[j].1.x + 0.5 < boxes[i].0.x || boxes[i].1.y + 0.5 < boxes[j].0.y || boxes[j].1.y + 0.5 < boxes[i].0.y {
                continue;
            }
            if poly_near(&buildings[i].footprint, &buildings[j].footprint, 0.5) {
                adj[i].push(j);
                adj[j].push(i);
            }
        }
    }
    let mut comp = vec![0usize; n];
    for i in 0..n {
        if areas[i] < 35.0 || comp[i] > 0 {
            continue;
        }
        let mut stack = vec![i];
        let mut seen = vec![i];
        comp[i] = 1;
        while let Some(u) = stack.pop() {
            for &v in &adj[u] {
                if comp[v] == 0 {
                    comp[v] = 1;
                    seen.push(v);
                    stack.push(v);
                }
            }
        }
        let sz = seen.len();
        for u in seen {
            comp[u] = sz;
        }
    }
    let lot_areas: Vec<f32> = scene.lots.iter().map(|l| signed_area(&l.outline).abs()).collect();
    let lot_boxes: Vec<(Vec2, Vec2)> = scene.lots.iter().map(|l| bbox(&l.outline)).collect();
    let roads: Vec<&[Vec2]> = scene.roads.iter().chain(&scene.alleys).map(|w| w.points.as_slice()).filter(|l| l.len() > 1).collect();
    let obs_h: Vec<Option<f32>> = buildings.iter().map(|b| b.eaves_m).collect();
    let obs_r: Vec<Option<f32>> = buildings.iter().map(|b| b.ridge_m).collect();
    let obs_st: Vec<Option<f32>> = buildings.iter().map(|b| b.storeys).collect();
    let obs_roof: Vec<Option<area::RoofShape>> = buildings.iter().map(|b| b.roof.shape).collect();
    let obs_wall: Vec<Option<area::Wall>> = buildings.iter().map(|b| b.wall).collect();
    let obs_rm: Vec<Option<area::RoofMaterial>> = buildings.iter().map(|b| b.roof.material).collect();
    let cc_flag = |k: &str| if country == Some(k) { 1.0 } else { 0.0 };
    let cl = clim7(climate);
    let mut rows: Vec<[f32; 53]> = vec![[f32::NAN; 53]; n];
    let mut na = Vec::new();
    let mut ne = Vec::new();
    let mut nh = Vec::new();
    let mut ns = Vec::new();
    for i in 0..n {
        if areas[i] < 35.0 {
            continue;
        }
        let c = cents[i];
        let mut near30 = 0usize;
        na.clear();
        ne.clear();
        nh.clear();
        ns.clear();
        let (mut nr_tot, mut nr_flat, mut nr_gable, mut nr_hip) = (0u32, 0u32, 0u32, 0u32);
        let (mut nw_tot, mut nw_brick, mut nw_wood, mut nw_stucco) = (0u32, 0u32, 0u32, 0u32);
        let (mut nrm_tot, mut nrm_tile, mut nrm_shingle) = (0u32, 0u32, 0u32);
        for j in 0..n {
            if j == i || areas[j] < 35.0 {
                continue;
            }
            let d2 = (cents[j].x - c.x).powi(2) + (cents[j].y - c.y).powi(2);
            if d2 <= 900.0 {
                near30 += 1;
            }
            if d2 <= 3600.0 {
                na.push(areas[j]);
                ne.push(elongs[j]);
                if let Some(h) = obs_h[j] { nh.push(h); }
                if let Some(st) = obs_st[j] { ns.push(st); }
                if let Some(rf) = obs_roof[j] {
                    nr_tot += 1;
                    match rf {
                        area::RoofShape::Flat => nr_flat += 1,
                        area::RoofShape::Gable => nr_gable += 1,
                        area::RoofShape::Hip | area::RoofShape::HalfHip | area::RoofShape::Pyramid => nr_hip += 1,
                        _ => {}
                    }
                }
                if let Some(w) = obs_wall[j] {
                    nw_tot += 1;
                    match w {
                        area::Wall::Brick => nw_brick += 1,
                        area::Wall::Wood => nw_wood += 1,
                        area::Wall::Plaster | area::Wall::Concrete | area::Wall::Glass => nw_stucco += 1,
                        _ => {}
                    }
                }
                if let Some(rm) = obs_rm[j] {
                    nrm_tot += 1;
                    match rm {
                        area::RoofMaterial::ClayTile => nrm_tile += 1,
                        area::RoofMaterial::Shingle => nrm_shingle += 1,
                        _ => {}
                    }
                }
            }
        }
        let near_area_med = if na.is_empty() { areas[i] } else { median(&mut na) };
        let near_elong_med = if ne.is_empty() { elongs[i] } else { median(&mut ne) };
        let nbr_h_med = if nh.is_empty() { f32::NAN } else { median(&mut nh) };
        let nbr_st_med = if ns.is_empty() { f32::NAN } else { median(&mut ns) };
        let share = |k: u32, tot: u32| if tot == 0 { f32::NAN } else { k as f32 / tot as f32 };
        let dist_road = roads.iter().map(|r| dist_to_line(c, r)).fold(f32::INFINITY, f32::min);
        let dist_road = if dist_road.is_finite() { dist_road } else { f32::NAN };
        let lot_area = scene.lots.iter().enumerate()
            .filter(|&(k, l)| c.x >= lot_boxes[k].0.x && c.x <= lot_boxes[k].1.x && c.y >= lot_boxes[k].0.y && c.y <= lot_boxes[k].1.y && point_in_polygon(c, &l.outline))
            .map(|(k, _)| lot_areas[k])
            .fold(f32::INFINITY, f32::min);
        let (lot_area, lot_cover) = if lot_area.is_finite() { (lot_area, areas[i] / lot_area.max(1.0)) } else { (f32::NAN, f32::NAN) };
        let rgb = roof_rgb.get(i).copied().unwrap_or([f32::NAN; 3]);
        let (s, l) = dims[i];
        let rise_obs = match (obs_h[i], obs_r[i]) {
            (Some(e), Some(r)) if r >= e => r - e,
            _ => f32::NAN,
        };
        rows[i] = [
            areas[i],
            perims[i],
            4.0 * std::f32::consts::PI * areas[i] / (perims[i] * perims[i]).max(1e-6),
            elongs[i],
            buildings[i].footprint.len().max(3) as f32,
            areas[i] / (s * l).max(1e-6),
            s,
            l,
            adj[i].len() as f32,
            comp[i] as f32,
            near30 as f32,
            near_area_med,
            near_elong_med,
            dist_road,
            lot_area,
            lot_cover,
            rgb[0],
            rgb[1],
            rgb[2],
            lat as f32,
            lon as f32,
            lat.abs() as f32,
            if is_us { 1.0 } else { 0.0 },
            if is_eu { 1.0 } else { 0.0 },
            cc_flag("CH"),
            cc_flag("NL"),
            cc_flag("FR"),
            cc_flag("DE"),
            cc_flag("GB"),
            cl[0],
            cl[1],
            cl[2],
            cl[3],
            cl[4],
            cl[5],
            cl[6],
            obs_h[i].unwrap_or(f32::NAN),
            obs_r[i].unwrap_or(f32::NAN),
            rise_obs,
            obs_st[i].unwrap_or(f32::NAN),
            f32::NAN,
            f32::NAN,
            f32::NAN,
            nbr_h_med,
            nbr_st_med,
            share(nr_flat, nr_tot),
            share(nr_gable, nr_tot),
            share(nr_hip, nr_tot),
            share(nw_brick, nw_tot),
            share(nw_wood, nw_tot),
            share(nw_stucco, nw_tot),
            share(nrm_tile, nrm_tot),
            share(nrm_shingle, nrm_tot),
        ];
    }
    let set_roof_flags = |row: &mut [f32; 53], rs: Option<area::RoofShape>| {
        if let Some(s) = rs {
            row[40] = if s == area::RoofShape::Flat { 1.0 } else { 0.0 };
            row[41] = if s == area::RoofShape::Gable { 1.0 } else { 0.0 };
            row[42] = if matches!(s, area::RoofShape::Hip | area::RoofShape::HalfHip | area::RoofShape::Pyramid) { 1.0 } else { 0.0 };
        }
    };
    for i in 0..n {
        if areas[i] < 35.0 { continue; }
        let row = &mut rows[i];
        let b = &mut buildings[i];
        set_roof_flags(row, b.roof.shape);
        if b.eaves_m.is_none() {
            if let Some(m) = hm {
                let v = m.predict_with(FEATS, row)[0] as f32;
                if v.is_finite() {
                    let cap = b.ridge_m.map_or(40.0, |r| (r - 0.3).max(r.min(1.8)));
                    let e = (v.clamp(cap.min(1.8), cap) * 100.0).round() / 100.0;
                    b.modelled.eaves_m = Some(e);
                    row[36] = e;
                    if let Some(r) = obs_r[i].filter(|&r| r >= e) {
                        row[38] = r - e;
                    }
                }
            }
        }
        if b.storeys.is_none() {
            if let Some(m) = sm {
                let v = m.predict_with(FEATS, row)[0] as f32;
                if v.is_finite() {
                    b.modelled.storeys = Some((v.clamp(1.0, 15.0) * 2.0).round() * 0.5);
                }
            }
        }
        if let Some(st) = b.storeys.or(b.modelled.storeys) {
            row[39] = st;
        }
        if b.roof.shape.is_none() {
            if let Some(m) = rm {
                b.modelled.roof_shape = roof_shape(m.best_class(FEATS, row));
            }
        }
        let shape = b.roof.shape.or(b.modelled.roof_shape);
        set_roof_flags(row, shape);
        let eaves = b.eaves_m.or(b.modelled.eaves_m);
        if b.ridge_m.is_none() {
            if shape == Some(area::RoofShape::Flat) {
                if let Some(e) = eaves {
                    b.modelled.ridge_m = Some(e);
                    row[37] = e;
                    row[38] = 0.0;
                }
            } else if let (Some(e), Some(m)) = (eaves, rsm) {
                let rise = (m.predict_with(FEATS, row)[0] as f32).clamp(0.4, 10.0);
                if rise.is_finite() {
                    let r = ((e + rise) * 100.0).round() / 100.0;
                    b.modelled.ridge_m = Some(r);
                    row[37] = r;
                    row[38] = rise;
                }
            }
        }
        if b.roof.material.is_none() {
            if let Some(m) = rmm {
                b.modelled.roof_material = roof_material_kind(m.best_class(FEATS, row));
            }
        }
        if b.wall.is_none() && !b.kind.is_outbuilding() {
            if let Some(m) = wm {
                b.modelled.wall = wall_kind(m.best_class(FEATS, row));
            }
        }
        if is_us && b.style.is_none() && matches!(b.kind, area::BuildingKind::House | area::BuildingKind::Terrace | area::BuildingKind::Apartments) {
            if let Some(m) = stm {
                b.modelled.style = house_style_kind(m.best_class(FEATS, row));
            }
        }
    }
}

pub fn predict_surface(image: &Aerial, outline: &[Vec2], shift: (f64, f64), is_walk: bool, lat: f64, lon: f64, is_us: bool, climate: Option<&area::Climate>) -> Option<area::StreetSurface> {
    let m = surface_model()?;
    if outline.len() < 3 {
        return None;
    }
    let area = signed_area(outline).abs();
    let perim: f32 = (0..outline.len()).map(|i| {
        let (p, q) = (outline[i], outline[(i + 1) % outline.len()]);
        (q.x - p.x).hypot(q.y - p.y)
    }).sum();
    if area < 4.0 || perim < 1.0 {
        return None;
    }
    let mw = 2.0 * area / perim;
    let (lo, hi) = bbox(outline);
    let step = (image.m_per_px() as f32).max(0.2);
    let inset = (image.m_per_px() as f32).max(0.2);
    let mut rs = Vec::new();
    let mut gs = Vec::new();
    let mut bs = Vec::new();
    let mut lums = Vec::new();
    let mut sat_sum = 0.0f32;
    let mut grad_sum = 0.0f32;
    let mut total = 0usize;
    let mut y = lo.y + step * 0.5;
    while y < hi.y {
        let mut x = lo.x + step * 0.5;
        while x < hi.x {
            let p = Vec2::new(x, y);
            if point_in_polygon(p, outline) && dist_to_boundary(outline, p) >= inset {
                total += 1;
                if let Some((col, row)) = image.px(x as f64 - shift.0, y as f64 - shift.1) {
                    if col >= 1 && row >= 1 && col + 1 < image.w && row + 1 < image.h {
                        let px = image.rgb_at(col, row);
                        let (r, g, b) = (px[0] as f32 / 255.0, px[1] as f32 / 255.0, px[2] as f32 / 255.0);
                        let lum = (r + g + b) / 3.0;
                        if (18.0 / 255.0..=238.0 / 255.0).contains(&lum) {
                            rs.push(r);
                            gs.push(g);
                            bs.push(b);
                            lums.push(lum);
                            let mx = r.max(g).max(b);
                            let mn = r.min(g).min(b);
                            sat_sum += (mx - mn) / mx.max(1e-4);
                            let gray = |c: usize, r0: usize| {
                                let q = image.rgb_at(c, r0);
                                (q[0] as f32 + q[1] as f32 + q[2] as f32) / (3.0 * 255.0)
                            };
                            let gx = (gray(col + 1, row) - gray(col - 1, row)).abs();
                            let gy = (gray(col, row + 1) - gray(col, row - 1)).abs();
                            grad_sum += 0.5 * (gx + gy);
                        }
                    }
                }
            }
            x += step;
        }
        y += step;
    }
    let n = rs.len();
    if n < 9 || n * 2 < total {
        return None;
    }
    let nf = n as f32;
    let stat = |v: &mut [f32]| -> (f32, f32, f32) {
        let mean = v.iter().sum::<f32>() / nf;
        let std = (v.iter().map(|x| (x - mean).powi(2)).sum::<f32>() / nf).sqrt();
        (mean, median(v), std)
    };
    let (mr, dr, sr) = stat(&mut rs);
    let (mg, dg, sg) = stat(&mut gs);
    let (mb, db, sb) = stat(&mut bs);
    let (ml, _, sl) = stat(&mut lums);
    let cl = clim7(climate);
    let row = [
        mr, mg, mb, dr, dg, db, sr, sg, sb,
        ml, sl, sat_sum / nf,
        mr - mg, mr - mb, grad_sum / nf,
        area, mw, if is_walk { 1.0 } else { 0.0 },
        lat as f32, lon as f32, if is_us { 1.0 } else { 0.0 },
        cl[0], cl[1], cl[3], cl[6],
    ];
    surface_kind(m.best_class(SURFACE_FEATS, &row))
}

pub fn enrich_aerial_surfaces(registered: Option<&Aerial>, yard_objects: &mut [crate::scene::YardObject], yard: Option<&mut crate::found::Found>, lat: f64, lon: f64, is_us: bool, climate: Option<&area::Climate>) {
    let Some(img) = registered else { return };
    for o in yard_objects.iter_mut() {
        if matches!(o.kind, crate::scene::YardKind::Pool | crate::scene::YardKind::Patio | crate::scene::YardKind::Deck | crate::scene::YardKind::Driveway) && o.colour.is_none() {
            o.colour = crate::observations::feature_colour(img, &o.outline, (0.0, 0.0));
        }
        if matches!(o.kind, crate::scene::YardKind::Driveway | crate::scene::YardKind::Patio) && o.surface.is_none() {
            o.surface = predict_surface(img, &o.outline, (0.0, 0.0), o.kind == crate::scene::YardKind::Patio, lat, lon, is_us, climate);
        }
    }
    let Some(found) = yard else { return };
    for f in &mut found.features {
        if matches!(f.kind, area::FeatureKind::Pool | area::FeatureKind::Patio | area::FeatureKind::Deck | area::FeatureKind::Driveway) && f.colour.is_none() {
            f.colour = crate::observations::feature_colour(img, &f.outline, (0.0, 0.0));
        }
        if matches!(f.kind, area::FeatureKind::Driveway | area::FeatureKind::Patio) && f.surface.is_none() {
            f.surface = predict_surface(img, &f.outline, (0.0, 0.0), f.kind == area::FeatureKind::Patio, lat, lon, is_us, climate);
        }
    }
    for g in &mut found.ground {
        if matches!(g.kind, area::GroundKind::CarPark | area::GroundKind::Paved) && g.surface.is_none() {
            g.surface = predict_surface(img, &g.outline, (0.0, 0.0), false, lat, lon, is_us, climate);
        }
    }
}

pub const STREET_FEATS: &[&str] = &[
    "cls", "default_w", "lanes", "oneway", "speed", "lit", "unpaved", "road_len",
    "junc_deg", "has_sep_foot", "bld_left_med", "bld_right_med", "bld_corridor", "bld_near_15m", "bld_density",
    "lat", "lon", "abs_lat", "is_us", "is_eu",
    "clim_mean_temp", "clim_min_temp", "clim_max_temp",
    "clim_precip_yr", "clim_humidity", "clim_frost_mo", "clim_arid",
    "cross_w", "cross_walk", "cross_verge", "cross_stations", "cross_has_walk",
];

gbdt_loader!(street_width_model, "street_width", "../models/street_width.json", STREET_FEATS);
gbdt_loader!(street_sidewalk_model, "street_sidewalk", "../models/street_sidewalk.json", STREET_FEATS);

fn ray_poly_dist(o: Vec2, dir: Vec2, poly: &[Vec2], max_d: f32) -> f32 {
    if point_in_polygon(o, poly) {
        return 0.0;
    }
    let mut best = max_d;
    for i in 0..poly.len() {
        let (a, b) = (poly[i], poly[(i + 1) % poly.len()]);
        let (ex, ey) = (b.x - a.x, b.y - a.y);
        let det = dir.x * ey - dir.y * ex;
        if det.abs() < 1e-6 {
            continue;
        }
        let (rx, ry) = (a.x - o.x, a.y - o.y);
        let t = (rx * ey - ry * ex) / det;
        let u = (rx * dir.y - ry * dir.x) / det;
        if t >= 0.0 && t < best && (0.0..=1.0).contains(&u) {
            best = t;
        }
    }
    best
}

fn street_cls_default(c: Option<area::StreetClass>) -> (f32, f32) {
    use area::StreetClass::*;
    match c {
        Some(Motorway) => (0.0, 14.0),
        Some(Arterial) => (1.0, 10.5),
        Some(Collector) => (2.0, 8.5),
        Some(Residential) => (3.0, 7.0),
        Some(LivingStreet) => (4.0, 5.5),
        _ => (3.0, 7.0),
    }
}

pub fn fill_streets(m: &mut Scene, sections: &[Option<Section>], lat: f64, lon: f64, is_us: bool, climate: Option<&area::Climate>) {
    let is_eu = !is_us && is_europe(lat, lon);
    let cl = clim7(climate);
    let (wm, sm) = (street_width_model(), street_sidewalk_model());
    if wm.is_none() && sm.is_none() {
        return;
    }
    let need = |w: &crate::scene::Way| !w.service && ((!w.width_claim.is_known() && wm.is_some()) || (!w.walk_claim.is_known() && sm.is_some()));
    if !m.roads.iter().any(need) {
        return;
    }
    let blds: Vec<(&[Vec2], (Vec2, Vec2))> = m.buildings.iter()
        .filter(|b| b.footprint.len() >= 3 && signed_area(&b.footprint).abs() >= 15.0)
        .map(|b| (b.footprint.as_slice(), bbox(&b.footprint)))
        .collect();
    let foots: Vec<(&[Vec2], f32)> = m.paths.iter().map(|p| (p.points.as_slice(), line_length(&p.points))).filter(|(_, l)| *l >= 12.0).collect();
    let road_lens: Vec<f32> = m.roads.iter().map(|r| line_length(&r.points)).collect();
    let is_major_road = |j: usize| !m.roads[j].service && road_lens[j] >= 25.0;
    let line_near_line = |a: &[Vec2], b: &[Vec2], d: f32| {
        a.iter().any(|&q| dist_to_line(q, b) <= d) || b.iter().any(|&q| dist_to_line(q, a) <= d)
    };
    let mut updates: Vec<(usize, Option<f32>, Option<bool>)> = Vec::new();
    for (idx, w) in m.roads.iter().enumerate() {
        if !need(w) || w.points.len() < 2 {
            continue;
        }
        let len = road_lens[idx];
        if len < 5.0 {
            continue;
        }
        let (p0, p1) = (w.points[0], *w.points.last().unwrap());
        let deg = m.roads.iter().enumerate().filter(|&(j, o)| j != idx && is_major_road(j) && (dist_to_way(p0, o) < 5.0 || dist_to_way(p1, o) < 5.0)).count();
        let sep_foot = foots.iter().any(|(f, _)| line_near_line(f, &w.points, 10.0));
        let (rlo, rhi) = bbox(&w.points);
        let near_blds: Vec<(&[Vec2], (Vec2, Vec2))> = blds.iter().copied()
            .filter(|(_, (blo, bhi))| bhi.x + 45.0 >= rlo.x && blo.x <= rhi.x + 45.0 && bhi.y + 45.0 >= rlo.y && blo.y <= rhi.y + 45.0)
            .collect();
        let bld_cnt40 = near_blds.iter().filter(|(fp, _)| poly_near_line(fp, &w.points, 40.0)).count();
        let bld_dens = bld_cnt40 as f32 / (len / 100.0).max(0.5);
        let mut bld_l = Vec::new();
        let mut bld_r = Vec::new();
        let (mut near15_hits, mut near15_tot) = (0usize, 0usize);
        for seg in w.points.windows(2) {
            let sl = (seg[1].x - seg[0].x).hypot(seg[1].y - seg[0].y);
            if sl < 1.0 {
                continue;
            }
            let u = Vec2::new((seg[1].x - seg[0].x) / sl, (seg[1].y - seg[0].y) / sl);
            let (nl, nr) = (Vec2::new(-u.y, u.x), Vec2::new(u.y, -u.x));
            let mut s = 1.5f32;
            while s < sl {
                let c = Vec2::new(seg[0].x + u.x * s, seg[0].y + u.y * s);
                s += 6.0;
                if m.roads.iter().enumerate().any(|(j, o)| j != idx && is_major_road(j) && dist_to_way(c, o) < 9.0) {
                    continue;
                }
                near15_tot += 1;
                let (mut dl, mut dr) = (50.0f32, 50.0f32);
                for &(fp, (blo, bhi)) in &near_blds {
                    if bhi.x + 45.0 < c.x || blo.x - 45.0 > c.x || bhi.y + 45.0 < c.y || blo.y - 45.0 > c.y {
                        continue;
                    }
                    dl = dl.min(ray_poly_dist(c, nl, fp, dl));
                    dr = dr.min(ray_poly_dist(c, nr, fp, dr));
                }
                if dl < 45.0 { bld_l.push(dl); }
                if dr < 45.0 { bld_r.push(dr); }
                if dl.min(dr) <= 15.0 { near15_hits += 1; }
            }
        }
        let blm = if bld_l.len() >= 2 { median(&mut bld_l) } else { f32::NAN };
        let brm = if bld_r.len() >= 2 { median(&mut bld_r) } else { f32::NAN };
        let bcor = if blm.is_finite() && brm.is_finite() { blm + brm } else { f32::NAN };
        let bn15 = if near15_tot > 0 { near15_hits as f32 / near15_tot as f32 } else { 0.0 };
        let (cls_code, def_w) = street_cls_default(w.class);
        let (cw, cwk, cvg, cst, chas) = match sections.get(idx).and_then(|s| s.as_ref()) {
            Some(s) => (s.width, s.walk, s.verge, s.stations as f32, if s.walk > 0.0 { 1.0 } else { 0.0 }),
            None => (f32::NAN, f32::NAN, f32::NAN, f32::NAN, f32::NAN),
        };
        let row = [
            cls_code,
            def_w,
            w.lanes.map_or(f32::NAN, |n| n as f32),
            w.oneway.map_or(f32::NAN, |v| if v { 1.0 } else { 0.0 }),
            w.speed_limit_kph.map_or(f32::NAN, |v| v as f32),
            if w.lit { 1.0 } else if w.unlit { 0.0 } else { f32::NAN },
            if w.unpaved { 1.0 } else { 0.0 },
            len,
            deg as f32,
            if sep_foot { 1.0 } else { 0.0 },
            blm,
            brm,
            bcor,
            bn15,
            bld_dens,
            lat as f32,
            lon as f32,
            lat.abs() as f32,
            if is_us { 1.0 } else { 0.0 },
            if is_eu { 1.0 } else { 0.0 },
            cl[0],
            cl[1],
            cl[2],
            cl[3],
            cl[4],
            cl[5],
            cl[6],
            cw,
            cwk,
            cvg,
            cst,
            chas,
        ];
        let pred_w = (!w.width_claim.is_known()).then(|| wm.map(|g| g.predict_with(STREET_FEATS, &row)[0] as f32)).flatten().filter(|v| v.is_finite());
        let pred_s = (!w.walk_claim.is_known()).then(|| sm.map(|g| g.best_class(STREET_FEATS, &row) == "yes")).flatten();
        updates.push((idx, pred_w, pred_s));
    }
    let tenth = |v: f32| (v * 10.0).round() / 10.0;
    for (idx, pw, ps) in updates {
        let sec = sections.get(idx).and_then(|s| s.as_ref());
        let src = if sec.is_some() { SourceKind::FineModel } else { SourceKind::Prior };
        let w = &mut m.roads[idx];
        if let Some(v) = pw {
            let width = tenth(v.clamp(2.5, 40.0).max(w.lanes.map_or(0.0, |n| n as f32 * 2.5)));
            w.set_width(src, width);
        }
        if let Some(has_walk) = ps {
            let (walk_src, claim) = if has_walk {
                match sec {
                    Some(s) if s.walk > 0.0 => (SourceKind::FineModel, SidewalkClaim::Present { walk_m: Some(tenth(s.walk.min(4.0))), verge_m: Some(tenth(s.verge.min(6.0))), sides: s.sides }),
                    Some(_) => (SourceKind::FineModel, SidewalkClaim::Absent),
                    None => (SourceKind::Prior, SidewalkClaim::Present { walk_m: Some(DEFAULT_WALK_M), verge_m: Some(0.0), sides: w.walk_sides }),
                }
            } else {
                (src, SidewalkClaim::Absent)
            };
            w.set_sidewalk(walk_src, claim);
        }
    }
}

pub const AADT_FEATS: &[&str] = &[
    "cls", "width_m", "speed",
    "junc_deg", "bld_near_40m", "dist_major_m", "is_us", "is_eu",
];

gbdt_loader!(aadt_model, "aadt_prior", "../models/aadt_prior.json", AADT_FEATS);

pub fn fill_aadt(streets: &mut [area::Street], buildings: &[area::Building], lat: f64, lon: f64, country: Option<&str>) {
    let Some(m) = aadt_model() else { return };
    if !streets.iter().any(|s| s.kind == area::StreetKind::Road && s.aadt.is_none()) {
        return;
    }
    let is_us = if country == Some("US") { 1.0 } else { 0.0 };
    let is_eu = if is_us == 0.0 && is_europe(lat, lon) { 1.0 } else { 0.0 };
    let blds: Vec<(&[Vec2], (Vec2, Vec2))> = buildings.iter()
        .filter(|b| b.footprint.len() >= 3 && signed_area(&b.footprint).abs() >= 20.0)
        .map(|b| (b.footprint.as_slice(), bbox(&b.footprint)))
        .collect();
    let road_lens: Vec<f32> = streets.iter().map(|s| line_length(&s.line)).collect();
    let major_lines: Vec<&[Vec2]> = streets.iter()
        .filter(|s| s.kind == area::StreetKind::Road && matches!(s.class, Some(area::StreetClass::Motorway | area::StreetClass::Arterial)) && s.line.len() >= 2)
        .map(|s| s.line.as_slice())
        .collect();
    let mut preds: Vec<(usize, u32)> = Vec::new();
    for (idx, s) in streets.iter().enumerate() {
        if s.kind != area::StreetKind::Road || s.aadt.is_some() || s.line.len() < 2 {
            continue;
        }
        let len = road_lens[idx];
        if len < 5.0 {
            continue;
        }
        let (cls_code, _) = street_cls_default(s.class);
        let (p0, p1) = (s.line[0], *s.line.last().unwrap());
        let deg = streets.iter().enumerate()
            .filter(|&(j, o)| j != idx && o.kind == area::StreetKind::Road && road_lens[j] >= 10.0 && (dist_to_line(p0, &o.line) < 5.0 || dist_to_line(p1, &o.line) < 5.0))
            .count();
        let (rlo, rhi) = bbox(&s.line);
        let bld_cnt = blds.iter()
            .filter(|(_, (blo, bhi))| bhi.x + 40.0 >= rlo.x && blo.x <= rhi.x + 40.0 && bhi.y + 40.0 >= rlo.y && blo.y <= rhi.y + 40.0)
            .filter(|(fp, _)| poly_near_line(fp, &s.line, 40.0))
            .count();
        let bld_near_40m = bld_cnt as f32 / (len / 100.0).max(0.5);
        let mid = polyline_at(&s.line, len * 0.5);
        let dist_major = if cls_code <= 1.0 {
            0.0
        } else {
            major_lines.iter().map(|ml| dist_to_line(mid, ml)).fold(500.0f32, f32::min).min(500.0)
        };
        let row = [
            cls_code,
            s.width_m.unwrap_or(f32::NAN),
            s.speed_limit_kph.map_or(f32::NAN, |v| v as f32),
            deg as f32,
            bld_near_40m,
            dist_major,
            is_us,
            is_eu,
        ];
        let log_v = m.predict_with(AADT_FEATS, &row)[0];
        if log_v.is_finite() {
            let v = (log_v.exp() - 1.0).clamp(100.0, 250_000.0);
            let rounded = ((v / 10.0).round() * 10.0) as u32;
            preds.push((idx, rounded.max(100)));
        }
    }
    for (idx, v) in preds {
        streets[idx].aadt = Some(v);
        streets[idx].aadt_modelled = true;
    }
}

pub const DEMO_FEATS: &[&str] = &[
    "bld_per_km2", "bld_area_med", "bld_area_p25", "bld_area_p75", "bld_area_p90", "bld_area_std",
    "bld_small_share", "bld_large_share", "bld_cover_ratio",
    "attached_share", "road_km_per_km2", "major_road_share",
    "abs_lat", "is_us", "is_eu", "is_au",
    "clim_mean_temp", "clim_min_temp", "clim_precip_yr", "clim_arid",
];

fn demographics_models() -> &'static HashMap<String, Gbdt> {
    static M: OnceLock<HashMap<String, Gbdt>> = OnceLock::new();
    M.get_or_init(|| load_bundle_with("demographics_fallback", include_str!("../models/demographics_fallback.json"), DEMO_FEATS))
}

pub fn fill_demographics(out: &mut area::Area) {
    if out.demographics.is_some() {
        return;
    }
    let models = demographics_models();
    let Some(ms_m) = models.get("mean_size") else { return };
    let blds: Vec<(&[Vec2], f32, (Vec2, Vec2))> = out.all_buildings()
        .filter_map(|b| {
            let a = signed_area(&b.footprint).abs();
            (35.0..=25_000.0).contains(&a).then(|| (b.footprint.as_slice(), a, bbox(&b.footprint)))
        })
        .collect();
    if blds.len() < 4 {
        return;
    }
    let sq_m2 = out.place.size_m.max(100.0).powi(2);
    let sq_km2 = sq_m2 / 1e6;
    let mut areas: Vec<f32> = blds.iter().map(|b| b.1).collect();
    areas.sort_by(|a, b| a.total_cmp(b));
    let n = areas.len() as f32;
    let area_sum: f32 = areas.iter().sum();
    let area_mean = area_sum / n;
    let area_std = (areas.iter().map(|a| (a - area_mean).powi(2)).sum::<f32>() / n).sqrt();
    let mut attached = 0usize;
    for i in 0..blds.len() {
        for j in 0..blds.len() {
            if i == j { continue; }
            if blds[i].2.1.x + 0.5 < blds[j].2.0.x || blds[j].2.1.x + 0.5 < blds[i].2.0.x || blds[i].2.1.y + 0.5 < blds[j].2.0.y || blds[j].2.1.y + 0.5 < blds[i].2.0.y {
                continue;
            }
            if poly_near(blds[i].0, blds[j].0, 0.5) {
                attached += 1;
                break;
            }
        }
    }
    let (tot_r, maj_r, _) = road_lengths(out);
    let cc = out.place.country.as_deref();
    let is_us = if cc == Some("US") { 1.0 } else { 0.0 };
    let is_eu = if is_us == 0.0 && is_europe(out.place.lat, out.place.lon) { 1.0 } else { 0.0 };
    let is_au = if cc == Some("AU") { 1.0 } else { 0.0 };
    let cl = clim7(out.climate.as_ref());
    let row = [
        n / sq_km2,
        pct_sorted(&areas, 0.5),
        pct_sorted(&areas, 0.25),
        pct_sorted(&areas, 0.75),
        pct_sorted(&areas, 0.90),
        area_std,
        areas.iter().filter(|&&a| a < 130.0).count() as f32 / n,
        areas.iter().filter(|&&a| a >= 350.0).count() as f32 / n,
        area_sum / sq_m2,
        attached as f32 / n,
        (tot_r / 1000.0) / sq_km2,
        maj_r / tot_r.max(1.0),
        out.place.lat.abs() as f32,
        is_us,
        is_eu,
        is_au,
        cl[0],
        cl[1],
        cl[3],
        cl[6],
    ];
    let pred = |k: &str, lo: f32, hi: f32| -> Option<f32> {
        let v = models.get(k)?.predict_with(DEMO_FEATS, &row)[0] as f32;
        v.is_finite().then(|| (v.clamp(lo, hi) * 1000.0).round() / 1000.0)
    };
    let mean_size = (ms_m.predict_with(DEMO_FEATS, &row)[0] as f32).clamp(1.2, 4.5);
    if !mean_size.is_finite() {
        return;
    }
    let mean_size = (mean_size * 100.0).round() / 100.0;
    out.demographics = Some(area::Demographics {
        source: "modelled fallback (GBDT)".into(),
        size: None,
        mean_size,
        children: pred("children", 0.04, 0.65),
        senior: pred("senior", 0.05, 0.65),
        no_car: pred("no_car", 0.02, 0.85),
        second_car: pred("second_car", 0.02, 0.85),
        owner_share: pred("owner_share", 0.05, 0.95),
        median_year_built: None,
        single_family_share: None,
        modelled: true,
    });
}

pub const ECOLOGY_FEATS: &[&str] = &[
    "lat", "lon", "abs_lat", "sin_lon", "cos_lon", "south_hemi",
    "is_na", "is_eu", "is_au_nz", "is_jp",
    "clim_mean_temp", "clim_min_temp", "clim_max_temp", "clim_temp_range",
    "clim_precip_yr", "clim_humidity", "clim_frost_mo", "clim_arid",
];

fn ecology_models() -> &'static HashMap<String, Gbdt> {
    static M: OnceLock<HashMap<String, Gbdt>> = OnceLock::new();
    M.get_or_init(|| load_bundle_with("ecology_fallback", include_str!("../models/ecology_fallback.json"), ECOLOGY_FEATS))
}

const ECO_GENERA: &[(&str, area::TreeGenus)] = &[
    ("acer", area::TreeGenus::Acer),
    ("quercus", area::TreeGenus::Quercus),
    ("pinus", area::TreeGenus::Pinus),
    ("betula", area::TreeGenus::Betula),
    ("platanus", area::TreeGenus::Platanus),
    ("prunus", area::TreeGenus::Prunus),
    ("fraxinus", area::TreeGenus::Fraxinus),
    ("tilia", area::TreeGenus::Tilia),
    ("eucalyptus", area::TreeGenus::Eucalyptus),
    ("cupressus", area::TreeGenus::Cupressus),
];

pub fn fill_ecology(out: &mut area::Area) {
    if out.ecology.is_some() {
        return;
    }
    let models = ecology_models();
    if models.is_empty() {
        return;
    }
    let (lat, lon) = (out.place.lat, out.place.lon);
    let rad_lon = lon.to_radians();
    let is_na = if (15.0..=72.0).contains(&lat) && (-168.0..=-50.0).contains(&lon) { 1.0 } else { 0.0 };
    let is_eu = if is_europe(lat, lon) { 1.0 } else { 0.0 };
    let is_au_nz = if (-48.0..=-10.0).contains(&lat) && (110.0..=180.0).contains(&lon) { 1.0 } else { 0.0 };
    let is_jp = if (24.0..=46.0).contains(&lat) && (122.0..=146.0).contains(&lon) { 1.0 } else { 0.0 };
    let cl = clim7(out.climate.as_ref());
    let temp_range = if cl[2].is_finite() && cl[1].is_finite() { cl[2] - cl[1] } else { f32::NAN };
    let row = [
        lat as f32,
        lon as f32,
        lat.abs() as f32,
        rad_lon.sin() as f32,
        rad_lon.cos() as f32,
        if lat < 0.0 { 1.0 } else { 0.0 },
        is_na,
        is_eu,
        is_au_nz,
        is_jp,
        cl[0],
        cl[1],
        cl[2],
        temp_range,
        cl[3],
        cl[4],
        cl[5],
        cl[6],
    ];
    let palm_share = models.get("palm_share")
        .map(|m| (m.predict_with(ECOLOGY_FEATS, &row)[0] as f32).clamp(0.0, 0.65))
        .filter(|v| v.is_finite())
        .map_or(0.0, |v| (v * 1000.0).round() / 1000.0);
    let evergreen_share = models.get("evergreen_share")
        .map(|m| (m.predict_with(ECOLOGY_FEATS, &row)[0] as f32).clamp(0.0, 1.0))
        .filter(|v| v.is_finite())
        .map(|v| (v * 1000.0).round() / 1000.0);
    let mut wildlife = Vec::new();
    for &(_, _, sp) in crate::ecology::WILDLIFE {
        if let Some(m) = models.get(&format!("wildlife_{sp}")) {
            let p = m.proba_with(ECOLOGY_FEATS, &row);
            let idx = m.classes.iter().position(|c| c == "1").unwrap_or(p.len().saturating_sub(1));
            let prob = p.get(idx).copied().unwrap_or(0.0);
            if prob >= 0.5 {
                wildlife.push((sp.to_string(), (prob * 100.0).round() as u32));
            }
        }
    }
    wildlife.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
    let mut raw_gen: Vec<(area::TreeGenus, f32)> = Vec::new();
    for &(gname, gkind) in ECO_GENERA {
        if let Some(m) = models.get(&format!("genus_{gname}")) {
            let s = (m.predict_with(ECOLOGY_FEATS, &row)[0] as f32).clamp(0.0, 1.0);
            if s.is_finite() && s >= 0.03 {
                raw_gen.push((gkind, s));
            }
        }
    }
    raw_gen.sort_by(|a, b| b.1.total_cmp(&a.1));
    let gsum: f32 = raw_gen.iter().map(|x| x.1).sum();
    let tree_genera = if gsum > 0.0 {
        raw_gen.into_iter().map(|(g, v)| (g, ((v / gsum) * 1000.0).round() / 1000.0)).collect()
    } else {
        Vec::new()
    };
    out.ecology = Some(area::Ecology {
        source: "modelled fallback (GBDT)".into(),
        palm_share,
        evergreen_share,
        tree_genera,
        wildlife,
        modelled: true,
    });
}

pub const DRAINAGE_FEATS: &[&str] = &[
    "bld_per_km2", "bld_cover_ratio", "road_km_per_km2", "major_road_share",
    "paved_road_share", "abs_lat",
    "clim_mean_temp", "clim_precip_yr", "clim_humidity", "clim_frost_mo",
];

gbdt_loader!(drainage_model, "drainage_fallback", "../models/drainage_fallback.json", DRAINAGE_FEATS);

pub fn fill_drainage(out: &mut area::Area) {
    if out.drainage.is_some()
        || out.place.country.as_deref() != Some("US")
        || out.known.fixtures.contains(&area::FixtureKind::Drain)
    {
        return;
    }
    let Some(m) = drainage_model() else { return };
    let (tot_r, maj_r, pav_r) = road_lengths(out);
    if tot_r < 300.0 {
        return;
    }
    let sq_m2 = out.place.size_m.max(100.0).powi(2);
    let sq_km2 = sq_m2 / 1e6;
    let b_areas: Vec<f32> = out.all_buildings().map(|b| signed_area(&b.footprint).abs()).filter(|a| (35.0..=25_000.0).contains(a)).collect();
    let cl = clim7(out.climate.as_ref());
    let row = [
        b_areas.len() as f32 / sq_km2,
        b_areas.iter().sum::<f32>() / sq_m2,
        (tot_r / 1000.0) / sq_km2,
        maj_r / tot_r.max(1.0),
        pav_r / tot_r.max(1.0),
        out.place.lat.abs() as f32,
        cl[0],
        cl[3],
        cl[4],
        cl[5],
    ];
    let drain_spacing_m = (m.predict_with(DRAINAGE_FEATS, &row)[0].exp() as f32).clamp(10.0, 150.0);
    if drain_spacing_m.is_finite() {
        let v = (drain_spacing_m * 10.0).round() / 10.0;
        out.drainage = Some(area::Drainage { drain_spacing_m: Some(v), modelled: true });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rect(x0: f32, y0: f32, x1: f32, y1: f32) -> Vec<Vec2> {
        vec![Vec2::new(x0, y0), Vec2::new(x1, y0), Vec2::new(x1, y1), Vec2::new(x0, y1)]
    }

    #[test]
    fn priors_fill_missing_without_photo_or_lots_and_preserve_observed() {
        let scene = Scene { width: 200.0, height: 200.0, ..Default::default() };
        let mut b_missing = area::Building { id: "b0".into(), kind: area::BuildingKind::House, footprint: rect(10.0, 10.0, 22.0, 19.0), ..Default::default() };
        let mut b_observed = area::Building {
            id: "b1".into(),
            kind: area::BuildingKind::House,
            footprint: rect(40.0, 10.0, 52.0, 19.0),
            eaves_m: Some(7.25),
            storeys: Some(3.0),
            roof: area::Roof { shape: Some(area::RoofShape::Flat), ..Default::default() },
            wall: Some(area::Wall::Stone),
            ..Default::default()
        };
        let mut b_shed = area::Building { id: "b2".into(), kind: area::BuildingKind::Shed, footprint: rect(70.0, 10.0, 74.0, 14.0), ..Default::default() };
        let mut list = vec![b_missing.clone(), b_observed.clone(), b_shed.clone()];
        fill_buildings(&mut list, &scene, &[], 42.0, -71.0, Some("US"), None);
        b_missing = list[0].clone();
        b_observed = list[1].clone();
        b_shed = list[2].clone();
        assert!(b_missing.eaves_m.is_none());
        assert!(b_missing.ridge_m.is_none());
        assert!(b_missing.storeys.is_none());
        assert!(b_missing.roof.shape.is_none());
        assert!(b_missing.roof.material.is_none());
        assert!(b_missing.style.is_none());
        assert!(b_missing.wall.is_none());
        assert!(b_missing.modelled.eaves_m.is_some_and(|h| (2.2..=40.0).contains(&h)));
        assert!(b_missing.modelled.ridge_m.is_some_and(|r| r >= b_missing.modelled.eaves_m.unwrap()));
        assert!(b_missing.modelled.storeys.is_some_and(|s| (1.0..=15.0).contains(&s)));
        assert!(b_missing.modelled.roof_shape.is_some());
        assert!(b_missing.modelled.roof_material.is_some());
        assert!(b_missing.modelled.style.is_some());
        assert!(b_missing.modelled.wall.is_some());
        assert_eq!(b_observed.eaves_m, Some(7.25));
        assert_eq!(b_observed.ridge_m, None);
        assert_eq!(b_observed.modelled.ridge_m, Some(7.25));
        assert_eq!(b_observed.storeys, Some(3.0));
        assert_eq!(b_observed.roof.shape, Some(area::RoofShape::Flat));
        assert_eq!(b_observed.wall, Some(area::Wall::Stone));
        assert!(b_observed.modelled.eaves_m.is_none());
        assert!(b_observed.modelled.wall.is_none());
        assert!(b_shed.modelled.is_empty());
    }

    #[test]
    fn surface_classifier_enriches_yard_features_and_ground_without_overwriting() {
        let img = Aerial { w: 100, h: 100, size: 20.0, rgb: [85, 88, 92].repeat(10000), nir: Vec::new(), date: String::new(), items: String::new() };
        let mut yard = crate::found::Found {
            features: vec![
                area::Feature { kind: area::FeatureKind::Driveway, outline: rect(2.0, 2.0, 12.0, 6.0), height_m: None, colour: None, surface: None },
                area::Feature { kind: area::FeatureKind::Driveway, outline: rect(2.0, 10.0, 12.0, 14.0), height_m: None, colour: Some([1, 2, 3]), surface: Some(area::StreetSurface::Gravel) },
            ],
            ground: vec![area::Ground::new(area::GroundKind::CarPark, rect(14.0, 2.0, 18.0, 16.0))],
            ..Default::default()
        };
        enrich_aerial_surfaces(Some(&img), &mut [], Some(&mut yard), 42.0, -71.0, true, None);
        assert_eq!(yard.features[0].colour, Some([85, 88, 92]));
        assert!(yard.features[0].surface.is_some());
        assert_eq!(yard.features[1].colour, Some([1, 2, 3]));
        assert_eq!(yard.features[1].surface, Some(area::StreetSurface::Gravel));
        assert!(yard.ground[0].surface.is_some());
    }

    #[test]
    fn street_priors_model_missing_cross_sections_and_preserve_observed() {
        let mut m = Scene { width: 200.0, height: 200.0, ..Default::default() };
        let mut r_unmapped = crate::scene::Way::new(vec![Vec2::new(10.0, 100.0), Vec2::new(190.0, 100.0)], 7.0);
        r_unmapped.class = Some(area::StreetClass::Residential);
        let mut r_measured = crate::scene::Way::new(vec![Vec2::new(10.0, 40.0), Vec2::new(190.0, 40.0)], 8.25);
        r_measured.set_width(SourceKind::Osm, 8.25);
        r_measured.set_sidewalk(SourceKind::Osm, SidewalkClaim::Absent);
        m.roads.push(r_unmapped);
        m.roads.push(r_measured);
        for x in [30.0, 60.0, 90.0, 120.0, 150.0] {
            m.buildings.push(crate::scene::Building::new(crate::scene::BuildingKind::House, rect(x, 108.0, x + 10.0, 118.0), 7.0));
            m.buildings.push(crate::scene::Building::new(crate::scene::BuildingKind::House, rect(x, 82.0, x + 10.0, 92.0), 7.0));
        }
        fill_streets(&mut m, &[], 48.0, 11.5, false, None);
        assert!(m.roads[0].width_claim.is_modelled() && (3.0..=12.0).contains(&m.roads[0].width));
        assert!(m.roads[0].walk_claim.is_modelled() && m.roads[0].walk_claim.is_known());
        assert!(!m.roads[1].width_claim.is_modelled() && m.roads[1].width == 8.25);
        assert!(!m.roads[1].walk_claim.is_modelled() && m.roads[1].walk_m == 0.0);
    }

    #[test]
    fn fill_streets_never_fabricates_fine_model_sidewalk_when_cross_saw_zero() {
        let mut m = Scene { width: 200.0, height: 200.0, ..Default::default() };
        let mut road = crate::scene::Way::new(vec![Vec2::new(10.0, 100.0), Vec2::new(190.0, 100.0)], 7.0);
        road.class = Some(area::StreetClass::Residential);
        m.roads.push(road);
        for x in [20.0, 40.0, 60.0, 80.0, 100.0, 120.0, 140.0, 160.0] {
            m.buildings.push(crate::scene::Building::new(crate::scene::BuildingKind::House, rect(x, 108.0, x + 12.0, 118.0), 7.0));
            m.buildings.push(crate::scene::Building::new(crate::scene::BuildingKind::House, rect(x, 82.0, x + 12.0, 92.0), 7.0));
        }
        let sec = Some(Section { width: 6.5, verge: 0.0, walk: 0.0, sides: crate::scene::WalkSides::Both, stations: 12 });
        fill_streets(&mut m, &[sec], 48.0, 11.5, false, None);
        assert_eq!(m.roads[0].walk_claim.value, Some(SidewalkClaim::Absent));
        assert_eq!(m.roads[0].walk_m, 0.0);
    }

    #[test]
    fn modelled_fallbacks_fill_missing_and_never_override_observed() {
        let mut a = area::Area {
            schema: area::SCHEMA.into(),
            place: area::Place { lat: 43.65, lon: -79.38, size_m: 400.0, country: Some("CA".into()), ..Default::default() },
            climate: Some(area::Climate { mean_temp_c: 8.5, min_temp_c: -8.0, max_temp_c: 26.0, precip_mm_yr: 830.0, humidity_pct: 72.0, frost_months: 4, arid: false, ..Default::default() }),
            ..Default::default()
        };
        for i in 0..8 {
            let x = 20.0 + i as f32 * 25.0;
            a.buildings.push(area::Building { id: format!("b{i}"), kind: area::BuildingKind::House, footprint: rect(x, 20.0, x + 12.0, 32.0), ..Default::default() });
        }
        a.streets.push(area::Street { kind: area::StreetKind::Road, class: Some(area::StreetClass::Arterial), line: vec![Vec2::new(10.0, 80.0), Vec2::new(390.0, 80.0)], width_m: Some(11.0), paved: true, ..Default::default() });
        a.streets.push(area::Street { kind: area::StreetKind::Road, class: Some(area::StreetClass::Residential), line: vec![Vec2::new(10.0, 140.0), Vec2::new(390.0, 140.0)], width_m: Some(7.0), paved: true, aadt: Some(650), ..Default::default() });

        fill_aadt(&mut a.streets, &a.buildings, a.place.lat, a.place.lon, a.place.country.as_deref());
        assert!(a.streets[0].aadt.is_some_and(|v| v >= 100) && a.streets[0].aadt_modelled);
        assert_eq!(a.streets[1].aadt, Some(650));
        assert!(!a.streets[1].aadt_modelled);

        fill_demographics(&mut a);
        let d = a.demographics.as_ref().unwrap();
        assert!(d.modelled && (1.2..=4.5).contains(&d.mean_size) && d.no_car.is_some());

        fill_ecology(&mut a);
        let e = a.ecology.as_ref().unwrap();
        assert!(e.modelled && e.evergreen_share.is_some() && !e.wildlife.is_empty());

        fill_drainage(&mut a);
        assert!(a.drainage.is_none());

        a.place.country = Some("US".into());
        fill_drainage(&mut a);
        let dr = a.drainage.as_ref().unwrap();
        assert!(dr.modelled && dr.drain_spacing_m.is_some_and(|v| (10.0..=150.0).contains(&v)));

        let obs_demo = area::Demographics { source: "Observed Census".into(), mean_size: 3.1, modelled: false, ..Default::default() };
        let obs_eco = area::Ecology { source: "Observed GBIF".into(), palm_share: 0.42, modelled: false, ..Default::default() };
        a.demographics = Some(obs_demo.clone());
        a.ecology = Some(obs_eco.clone());
        a.drainage = None;
        a.known.fixtures = vec![area::FixtureKind::Drain, area::FixtureKind::Manhole];
        fill_demographics(&mut a);
        fill_ecology(&mut a);
        fill_drainage(&mut a);
        assert_eq!(a.demographics.as_ref(), Some(&obs_demo));
        assert_eq!(a.ecology.as_ref(), Some(&obs_eco));
        assert!(a.drainage.is_none());
    }
}
