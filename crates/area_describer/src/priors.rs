use crate::aerial::Aerial;
use crate::models::{load_with, min_rect, Gbdt};
use crate::scene::{dist_to_way, Scene, Vec2, DEFAULT_WALK_M};
use area::geom::{bbox, centroid, dist_to_boundary, dist_to_line, line_length, point_in_polygon, signed_area};
use std::sync::OnceLock;

pub const FEATS: &[&str] = &[
    "area", "perim", "compact", "elong", "n_verts", "rect_fill", "short_side", "long_side",
    "shared_walls", "row_len", "near_30m", "near_area_med", "near_elong_med",
    "dist_road", "lot_area", "lot_cover", "roof_r", "roof_g", "roof_b", "is_us",
];

fn height_model() -> Option<&'static Gbdt> {
    static M: OnceLock<Option<Gbdt>> = OnceLock::new();
    M.get_or_init(|| load_with("height_prior", include_str!("../models/height_prior.json"), FEATS)).as_ref()
}

fn storeys_model() -> Option<&'static Gbdt> {
    static M: OnceLock<Option<Gbdt>> = OnceLock::new();
    M.get_or_init(|| load_with("storeys_prior", include_str!("../models/storeys_prior.json"), FEATS)).as_ref()
}

fn roof_model() -> Option<&'static Gbdt> {
    static M: OnceLock<Option<Gbdt>> = OnceLock::new();
    M.get_or_init(|| load_with("roof_prior", include_str!("../models/roof_prior.json"), FEATS)).as_ref()
}

fn wall_model() -> Option<&'static Gbdt> {
    static M: OnceLock<Option<Gbdt>> = OnceLock::new();
    M.get_or_init(|| load_with("wall_prior", include_str!("../models/wall_prior.json"), FEATS)).as_ref()
}

fn style_model() -> Option<&'static Gbdt> {
    static M: OnceLock<Option<Gbdt>> = OnceLock::new();
    M.get_or_init(|| load_with("style_prior", include_str!("../models/style_prior.json"), FEATS)).as_ref()
}

fn roof_material_model() -> Option<&'static Gbdt> {
    static M: OnceLock<Option<Gbdt>> = OnceLock::new();
    M.get_or_init(|| load_with("roof_material_prior", include_str!("../models/roof_material_prior.json"), FEATS)).as_ref()
}

pub const SURFACE_FEATS: &[&str] = &[
    "mean_r", "mean_g", "mean_b",
    "med_r", "med_g", "med_b",
    "std_r", "std_g", "std_b",
    "lum_mean", "lum_std", "sat_mean",
    "rg_diff", "rb_diff", "grad_mean",
    "area", "mean_width", "is_walk",
];

fn surface_model() -> Option<&'static Gbdt> {
    static M: OnceLock<Option<Gbdt>> = OnceLock::new();
    M.get_or_init(|| load_with("surface_prior", include_str!("../models/surface_prior.json"), SURFACE_FEATS)).as_ref()
}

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

fn median(v: &mut [f32]) -> f32 {
    v.sort_by(|a, b| a.total_cmp(b));
    let n = v.len();
    if n % 2 == 1 { v[n / 2] } else { 0.5 * (v[n / 2 - 1] + v[n / 2]) }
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

pub fn fill_buildings(buildings: &mut [area::Building], scene: &Scene, roof_rgb: &[[f32; 3]], is_us: bool) {
    let n = buildings.len();
    if n == 0 || !buildings.iter().any(|b| b.eaves_m.is_none() || b.storeys.is_none() || b.roof.shape.is_none() || b.roof.material.is_none() || b.style.is_none() || (b.wall.is_none() && !b.kind.is_outbuilding())) {
        return;
    }
    let (hm, sm, rm, wm, stm, rmm) = (height_model(), storeys_model(), roof_model(), wall_model(), style_model(), roof_material_model());
    if hm.is_none() && sm.is_none() && rm.is_none() && wm.is_none() && stm.is_none() && rmm.is_none() {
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
        for j in i + 1..n {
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
        if comp[i] > 0 {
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
    let mut na = Vec::new();
    let mut ne = Vec::new();
    for i in 0..n {
        if areas[i] < 35.0 {
            continue;
        }
        let need_h = buildings[i].eaves_m.is_none() && hm.is_some();
        let need_s = buildings[i].storeys.is_none() && sm.is_some();
        let need_r = buildings[i].roof.shape.is_none() && rm.is_some();
        let need_w = buildings[i].wall.is_none() && !buildings[i].kind.is_outbuilding() && wm.is_some();
        let need_st = buildings[i].style.is_none() && matches!(buildings[i].kind, area::BuildingKind::House | area::BuildingKind::Terrace | area::BuildingKind::Apartments) && stm.is_some();
        let need_rm = buildings[i].roof.material.is_none() && rmm.is_some();
        if !(need_h || need_s || need_r || need_w || need_st || need_rm) {
            continue;
        }
        let c = cents[i];
        let mut near30 = 0usize;
        na.clear();
        ne.clear();
        for j in 0..n {
            if j == i {
                continue;
            }
            let d2 = (cents[j].x - c.x).powi(2) + (cents[j].y - c.y).powi(2);
            if d2 <= 900.0 {
                near30 += 1;
            }
            if d2 <= 3600.0 {
                na.push(areas[j]);
                ne.push(elongs[j]);
            }
        }
        let near_area_med = if na.is_empty() { areas[i] } else { median(&mut na) };
        let near_elong_med = if ne.is_empty() { elongs[i] } else { median(&mut ne) };
        let dist_road = roads.iter().map(|r| dist_to_line(c, r)).fold(f32::INFINITY, f32::min);
        let dist_road = if dist_road.is_finite() { dist_road } else { f32::NAN };
        let lot_area = scene.lots.iter().enumerate()
            .filter(|&(k, l)| c.x >= lot_boxes[k].0.x && c.x <= lot_boxes[k].1.x && c.y >= lot_boxes[k].0.y && c.y <= lot_boxes[k].1.y && point_in_polygon(c, &l.outline))
            .map(|(k, _)| lot_areas[k])
            .fold(f32::INFINITY, f32::min);
        let (lot_area, lot_cover) = if lot_area.is_finite() { (lot_area, areas[i] / lot_area.max(1.0)) } else { (f32::NAN, f32::NAN) };
        let rgb = roof_rgb.get(i).copied().unwrap_or([f32::NAN; 3]);
        let (s, l) = dims[i];
        let row = [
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
            if is_us { 1.0 } else { 0.0 },
        ];
        if need_h {
            if let Some(m) = hm {
                let v = m.predict_with(FEATS, &row)[0] as f32;
                if v.is_finite() {
                    let cap = buildings[i].ridge_m.map_or(40.0, |r| (r - 0.3).max(2.2));
                    buildings[i].eaves_m = Some((v.clamp(2.2, cap) * 100.0).round() / 100.0);
                }
            }
        }
        if need_s {
            if let Some(m) = sm {
                let v = m.predict_with(FEATS, &row)[0] as f32;
                if v.is_finite() {
                    buildings[i].storeys = Some((v.clamp(1.0, 15.0) * 2.0).round() * 0.5);
                }
            }
        }
        if need_r {
            if let Some(m) = rm {
                let p = m.proba_with(FEATS, &row);
                let k = (0..p.len()).max_by(|&a, &b| p[a].total_cmp(&p[b])).unwrap_or(0);
                buildings[i].roof.shape = roof_shape(&m.classes[k]);
            }
        }
        if need_w {
            if let Some(m) = wm {
                let p = m.proba_with(FEATS, &row);
                let k = (0..p.len()).max_by(|&a, &b| p[a].total_cmp(&p[b])).unwrap_or(0);
                buildings[i].wall = wall_kind(&m.classes[k]);
            }
        }
        if need_st {
            if let Some(m) = stm {
                let p = m.proba_with(FEATS, &row);
                let k = (0..p.len()).max_by(|&a, &b| p[a].total_cmp(&p[b])).unwrap_or(0);
                buildings[i].style = house_style_kind(&m.classes[k]);
            }
        }
        if need_rm {
            if let Some(m) = rmm {
                let p = m.proba_with(FEATS, &row);
                let k = (0..p.len()).max_by(|&a, &b| p[a].total_cmp(&p[b])).unwrap_or(0);
                buildings[i].roof.material = roof_material_kind(&m.classes[k]);
            }
        }
        if buildings[i].roof.shape == Some(area::RoofShape::Flat) && buildings[i].ridge_m.is_none() {
            buildings[i].ridge_m = buildings[i].eaves_m;
        }
    }
}

pub fn predict_surface(image: &Aerial, outline: &[Vec2], shift: (f64, f64), is_walk: bool) -> Option<area::StreetSurface> {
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
    let row = [
        mr, mg, mb, dr, dg, db, sr, sg, sb,
        ml, sl, sat_sum / nf,
        mr - mg, mr - mb, grad_sum / nf,
        area, mw, if is_walk { 1.0 } else { 0.0 },
    ];
    let p = m.proba_with(SURFACE_FEATS, &row);
    let k = (0..p.len()).max_by(|&a, &b| p[a].total_cmp(&p[b])).unwrap_or(0);
    surface_kind(&m.classes[k])
}

pub fn enrich_aerial_surfaces(registered: Option<&Aerial>, yard_objects: &mut [crate::scene::YardObject], yard: Option<&mut crate::found::Found>) {
    let Some(img) = registered else { return };
    for o in yard_objects.iter_mut() {
        if matches!(o.kind, crate::scene::YardKind::Pool | crate::scene::YardKind::Patio | crate::scene::YardKind::Deck | crate::scene::YardKind::Driveway) && o.colour.is_none() {
            o.colour = crate::observations::feature_colour(img, &o.outline, (0.0, 0.0));
        }
        if matches!(o.kind, crate::scene::YardKind::Driveway | crate::scene::YardKind::Patio) && o.surface.is_none() {
            o.surface = predict_surface(img, &o.outline, (0.0, 0.0), o.kind == crate::scene::YardKind::Patio);
        }
    }
    let Some(found) = yard else { return };
    for f in &mut found.features {
        if matches!(f.kind, area::FeatureKind::Pool | area::FeatureKind::Patio | area::FeatureKind::Deck | area::FeatureKind::Driveway) && f.colour.is_none() {
            f.colour = crate::observations::feature_colour(img, &f.outline, (0.0, 0.0));
        }
        if matches!(f.kind, area::FeatureKind::Driveway | area::FeatureKind::Patio) && f.surface.is_none() {
            f.surface = predict_surface(img, &f.outline, (0.0, 0.0), f.kind == area::FeatureKind::Patio);
        }
    }
    for g in &mut found.ground {
        if matches!(g.kind, area::GroundKind::Footway | area::GroundKind::CarPark | area::GroundKind::Paved) && g.surface.is_none() {
            g.surface = predict_surface(img, &g.outline, (0.0, 0.0), g.kind == area::GroundKind::Footway);
        }
    }
}

pub const STREET_FEATS: &[&str] = &[
    "cls", "default_w", "lanes", "oneway", "speed", "lit", "unpaved", "road_len",
    "junc_deg", "has_sep_foot", "bld_left_med", "bld_right_med", "bld_corridor", "bld_near_15m", "bld_density", "is_us",
];

fn street_width_model() -> Option<&'static Gbdt> {
    static M: OnceLock<Option<Gbdt>> = OnceLock::new();
    M.get_or_init(|| load_with("street_width", include_str!("../models/street_width.json"), STREET_FEATS)).as_ref()
}

fn street_sidewalk_model() -> Option<&'static Gbdt> {
    static M: OnceLock<Option<Gbdt>> = OnceLock::new();
    M.get_or_init(|| load_with("street_sidewalk", include_str!("../models/street_sidewalk.json"), STREET_FEATS)).as_ref()
}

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

fn street_cls_code(c: Option<area::StreetClass>) -> f32 {
    use area::StreetClass::*;
    match c {
        Some(Motorway) => 0.0,
        Some(Arterial) => 1.0,
        Some(Collector) => 2.0,
        Some(Residential) => 3.0,
        Some(LivingStreet) => 4.0,
        _ => 3.0,
    }
}

pub fn fill_streets(m: &mut Scene, is_us: bool) {
    let (wm, sm) = (street_width_model(), street_sidewalk_model());
    if wm.is_none() && sm.is_none() {
        return;
    }
    let need = |w: &crate::scene::Way| !w.service && ((!w.width_measured && !w.width_modelled && wm.is_some()) || (!w.walk_measured && !w.walk_tagged && !w.walk_modelled && sm.is_some()));
    if !m.roads.iter().any(need) {
        return;
    }
    let blds: Vec<(&[Vec2], (Vec2, Vec2))> = m.buildings.iter()
        .filter(|b| b.footprint.len() >= 3 && signed_area(&b.footprint).abs() >= 15.0)
        .map(|b| (b.footprint.as_slice(), bbox(&b.footprint)))
        .collect();
    let foots: Vec<(&[Vec2], f32)> = m.paths.iter().map(|p| (p.points.as_slice(), line_length(&p.points))).filter(|(_, l)| *l >= 12.0).collect();
    let mut updates: Vec<(usize, Option<f32>, Option<bool>)> = Vec::new();
    for (idx, w) in m.roads.iter().enumerate() {
        if !need(w) || w.points.len() < 2 {
            continue;
        }
        let len = line_length(&w.points);
        if len < 5.0 {
            continue;
        }
        let (p0, p1) = (w.points[0], *w.points.last().unwrap());
        let deg = m.roads.iter().enumerate().filter(|&(j, o)| j != idx && (dist_to_way(p0, o) < 5.0 || dist_to_way(p1, o) < 5.0)).count();
        let sep_foot = foots.iter().any(|(f, _)| f.iter().any(|&q| dist_to_line(q, &w.points) <= 10.0));
        let (rlo, rhi) = bbox(&w.points);
        let near_blds: Vec<(&[Vec2], (Vec2, Vec2))> = blds.iter().copied()
            .filter(|(_, (blo, bhi))| bhi.x + 45.0 >= rlo.x && blo.x <= rhi.x + 45.0 && bhi.y + 45.0 >= rlo.y && blo.y <= rhi.y + 45.0)
            .collect();
        let bld_cnt40 = near_blds.iter().filter(|(fp, _)| dist_to_line(centroid(fp), &w.points) <= 45.0).count();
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
                if m.roads.iter().enumerate().any(|(j, o)| j != idx && dist_to_way(c, o) < 9.0) {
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
        let row = [
            street_cls_code(w.class),
            w.width,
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
            if is_us { 1.0 } else { 0.0 },
        ];
        let pred_w = (!w.width_measured && !w.width_modelled).then(|| wm.map(|g| g.predict_with(STREET_FEATS, &row)[0] as f32)).flatten().filter(|v| v.is_finite());
        let pred_s = (!w.walk_measured && !w.walk_tagged && !w.walk_modelled).then(|| {
            sm.map(|g| {
                let p = g.proba_with(STREET_FEATS, &row);
                let k = (0..p.len()).max_by(|&a, &b| p[a].total_cmp(&p[b])).unwrap_or(0);
                g.classes[k] == "yes"
            })
        }).flatten();
        updates.push((idx, pred_w, pred_s));
    }
    let tenth = |v: f32| (v * 10.0).round() / 10.0;
    for (idx, pw, ps) in updates {
        let w = &mut m.roads[idx];
        if let Some(v) = pw {
            w.width = tenth(v.clamp(2.5, 40.0).max(w.lanes.map_or(0.0, |n| n as f32 * 2.5)));
            w.width_modelled = true;
        }
        if let Some(has_walk) = ps {
            w.walk_m = if has_walk { DEFAULT_WALK_M } else { 0.0 };
            w.walk_measured = true;
            w.walk_modelled = true;
        }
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
        fill_buildings(&mut list, &scene, &[], true);
        b_missing = list[0].clone();
        b_observed = list[1].clone();
        b_shed = list[2].clone();
        assert!(b_missing.eaves_m.is_some_and(|h| (2.2..=40.0).contains(&h)));
        assert!(b_missing.storeys.is_some_and(|s| (1.0..=15.0).contains(&s)));
        assert!(b_missing.roof.shape.is_some());
        assert!(b_missing.roof.material.is_some());
        assert!(b_missing.style.is_some());
        assert!(b_missing.wall.is_some());
        assert_eq!(b_observed.eaves_m, Some(7.25));
        assert_eq!(b_observed.ridge_m, Some(7.25));
        assert_eq!(b_observed.storeys, Some(3.0));
        assert_eq!(b_observed.roof.shape, Some(area::RoofShape::Flat));
        assert_eq!(b_observed.wall, Some(area::Wall::Stone));
        assert!(b_shed.eaves_m.is_none());
        assert!(b_shed.wall.is_none());
        assert!(b_shed.style.is_none());
    }

    #[test]
    fn surface_classifier_enriches_yard_features_and_ground_without_overwriting() {
        let img = Aerial { w: 100, h: 100, size: 20.0, rgb: [85, 88, 92].repeat(10000), nir: Vec::new(), date: String::new(), items: String::new() };
        let mut yard = crate::found::Found {
            features: vec![
                area::Feature { kind: area::FeatureKind::Driveway, outline: rect(2.0, 2.0, 12.0, 6.0), height_m: None, colour: None, surface: None },
                area::Feature { kind: area::FeatureKind::Driveway, outline: rect(2.0, 10.0, 12.0, 14.0), height_m: None, colour: Some([1, 2, 3]), surface: Some(area::StreetSurface::Gravel) },
            ],
            ground: vec![area::Ground::new(area::GroundKind::Footway, rect(14.0, 2.0, 18.0, 16.0))],
            ..Default::default()
        };
        enrich_aerial_surfaces(Some(&img), &mut [], Some(&mut yard));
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
        r_measured.width_measured = true;
        r_measured.walk_tagged = true;
        r_measured.walk_m = 0.0;
        m.roads.push(r_unmapped);
        m.roads.push(r_measured);
        for x in [30.0, 60.0, 90.0, 120.0, 150.0] {
            m.buildings.push(crate::scene::Building::new(crate::scene::BuildingKind::House, rect(x, 108.0, x + 10.0, 118.0), 7.0));
            m.buildings.push(crate::scene::Building::new(crate::scene::BuildingKind::House, rect(x, 82.0, x + 10.0, 92.0), 7.0));
        }
        fill_streets(&mut m, false);
        assert!(m.roads[0].width_modelled && (3.0..=12.0).contains(&m.roads[0].width));
        assert!(m.roads[0].walk_modelled && m.roads[0].walk_measured);
        assert!(!m.roads[1].width_modelled && m.roads[1].width == 8.25);
        assert!(!m.roads[1].walk_modelled && m.roads[1].walk_m == 0.0);
    }
}
