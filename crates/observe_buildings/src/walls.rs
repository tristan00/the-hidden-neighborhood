use crate::door::on_wall;
use map::claims::{matches, Claim};
use map::gx::{self, P};
use map::layers::Element;
use observe::world::World;
use anyhow::Result;
use geo::{Area, BoundingRect, Centroid, Contains, Distance, Euclidean, Intersects};
use serde::Deserialize;
use std::collections::BTreeMap;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Frame {
    frame: String,
    excludes: String,
}

fn default_relaxed_area() -> f64 {
    0.015
}
fn default_relaxed_min_frames() -> usize {
    2
}
fn default_max_views_per_building() -> usize {
    4
}
fn default_min_mat_conf() -> f64 {
    0.30
}
fn default_min_relaxed_mat_conf() -> f64 {
    0.22
}

#[derive(Deserialize)]
struct Def {
    facade_kind: String,
    photo_reach: f64,
    #[serde(default = "default_relaxed_area")]
    relaxed_area: f64,
    #[serde(default = "default_relaxed_min_frames")]
    relaxed_min_frames: usize,
    #[serde(default = "default_max_views_per_building")]
    max_views_per_building: usize,
    #[serde(default = "default_min_mat_conf")]
    min_mat_conf: f64,
    #[serde(default = "default_min_relaxed_mat_conf")]
    min_relaxed_mat_conf: f64,
    frames: Vec<Frame>,
    mad_scale: f64,
    outlier_z: f64,
    colour_min: usize,
    balcony_types: String,
    balcony_reach: f64,
    guard_height: f64,
}

pub(crate) fn normalize_wall_tag(raw: &str) -> Option<String> {
    let t = raw.trim().to_ascii_lowercase().replace(['-', ' '], "_");
    if t.is_empty() || matches!(t.as_str(), "unknown" | "other" | "none" | "unspecified" | "mixed") {
        return None;
    }
    let mapped = match t.as_str() {
        "brick" | "masonry" | "clay_brick" | "baked_brick" | "terracotta" | "terra_cotta" | "clinker" | "brique" | "ziegel" | "brick_veneer" => "brick",
        "stone" | "sandstone" | "limestone" | "granite" | "fieldstone" | "ashlar" | "cobblestone" | "rubble" | "slate" | "pierre" | "stein" | "naturstein" => "stone",
        "plaster" | "render" | "stucco" | "roughcast" | "lime_plaster" | "eifs" | "enduit" | "crepis" | "crépis" | "putz" | "verputz" | "pebble_dash" => "plaster",
        "concrete" | "cement_block" | "concrete_block" | "cinder_block" | "cmu" | "precast" | "reinforced_concrete" | "beton" | "béton" | "block" => "concrete",
        "wood" | "timber" | "timber_framing" | "log" | "clapboard" | "weatherboard" | "wood_shingle" | "bois" | "holz" | "cedar" => "wood",
        "siding" | "vinyl" | "vinyl_siding" | "aluminium" | "aluminum" | "fiber_cement" | "fibre_cement" | "hardiplank" | "hardie" | "asbestos" | "cladding" => "siding",
        "metal" | "steel" | "sheet_metal" | "corrugated_metal" | "tin" | "zinc" | "copper" | "metall" | "stahl" | "tole" | "tôle" => "metal",
        "glass" | "mirror" | "curtain_wall" | "glas" | "verre" => "glass",
        "adobe" | "mud" | "rammed_earth" | "cob" => "adobe",
        other => other,
    };
    Some(mapped.to_string())
}

pub(crate) fn normalize_roof_tag(raw: &str) -> Option<String> {
    let t = raw.trim().to_ascii_lowercase().replace(['-', ' '], "_");
    if t.is_empty() || matches!(t.as_str(), "unknown" | "other" | "none" | "unspecified") {
        return None;
    }
    let mapped = match t.as_str() {
        "tile" | "tiles" | "roof_tiles" | "clay" | "clay_tile" | "terracotta" | "ceramic" | "tuile" | "ziegel" => "tile",
        "slate" | "ardoise" | "schiefer" => "slate",
        "shingle" | "shingles" | "asphalt" | "asphalt_shingle" | "composition" | "tar_paper" | "bitumen" => "asphalt",
        "metal" | "steel" | "tin" | "zinc" | "copper" | "sheet_metal" | "corrugated_metal" | "metall" | "tole" => "metal",
        "concrete" | "beton" | "béton" => "concrete",
        "gravel" | "built_up" | "tar" | "ballast" => "gravel",
        "thatch" | "reed" | "chaume" => "thatch",
        "wood" | "wood_shingle" | "shake" | "bois" | "holz" => "wood",
        "glass" | "glas" | "verre" => "glass",
        other => other,
    };
    Some(mapped.to_string())
}

fn majority(votes: &BTreeMap<String, usize>, excl: &str, min: usize) -> Option<String> {
    let mut ranked: Vec<(&String, usize)> = votes
        .iter()
        .filter(|(m, _)| excl.is_empty() || !matches(Some(m), excl))
        .map(|(m, &c)| (m, c))
        .collect();
    let n: usize = ranked.iter().map(|(_, c)| *c).sum();
    if n < min || ranked.is_empty() {
        return None;
    }
    ranked.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(b.0)));
    let (best_m, best_c) = ranked[0];
    let second_c = ranked.get(1).map_or(0, |x| x.1);
    (best_c > second_c && best_c * 5 >= n * 2).then(|| best_m.clone())
}

pub fn attached_groups(polys: &[geo::MultiPolygon], touch: f64, shared_min: f64) -> Vec<usize> {
    let n = polys.len();
    let mut parent: Vec<usize> = (0..n).collect();
    fn find(p: &mut [usize], mut i: usize) -> usize {
        while p[i] != i {
            p[i] = p[p[i]];
            i = p[i];
        }
        i
    }
    let raw_boxes: Vec<Option<[f64; 4]>> = polys
        .iter()
        .map(|p| p.bounding_rect().map(|r| [r.min().x, r.min().y, r.max().x, r.max().y]))
        .collect();
    let pad = 2.0 * touch + 1e-6;
    let mut order: Vec<usize> = (0..n).filter(|&i| raw_boxes[i].is_some()).collect();
    order.sort_by(|&a, &b| raw_boxes[a].unwrap()[0].total_cmp(&raw_boxes[b].unwrap()[0]));
    let mut pairs: Vec<(usize, usize)> = Vec::new();
    let mut need = vec![false; n];
    for pos in 0..order.len() {
        let i = order[pos];
        let [_, ay0, ax1, ay1] = raw_boxes[i].unwrap();
        for &j in &order[pos + 1..] {
            let [bx0, by0, _, by1] = raw_boxes[j].unwrap();
            if bx0 > ax1 + pad {
                break;
            }
            if by0 <= ay1 + pad && by1 >= ay0 - pad {
                pairs.push((i, j));
                need[i] = true;
                need[j] = true;
            }
        }
    }
    if pairs.is_empty() {
        return parent;
    }
    use rayon::prelude::*;
    let grown: Vec<Option<geo::MultiPolygon>> = polys
        .par_iter()
        .enumerate()
        .map(|(i, p)| need[i].then(|| geo::Buffer::buffer(p, touch)))
        .collect();
    let min_area = 2.0 * touch * shared_min;
    let linked: Vec<(usize, usize)> = pairs
        .into_par_iter()
        .filter(|&(i, j)| {
            let (Some(gi), Some(gj)) = (grown[i].as_ref(), grown[j].as_ref()) else { return false };
            gi.intersects(gj) && gx::inter(gi, gj).unsigned_area() >= min_area
        })
        .collect();
    for (i, j) in linked {
        let (ri, rj) = (find(&mut parent, i), find(&mut parent, j));
        parent[ri] = rj;
    }
    (0..n).map(|i| find(&mut parent, i)).collect()
}

fn ray_seg_hit(p: P, dir: P, max_d: f64, a: P, b: P) -> Option<f64> {
    let ab = gx::sub(b, a);
    let denom = gx::cross(dir, ab);
    if denom.abs() <= 1e-12 {
        return None;
    }
    let ap = gx::sub(a, p);
    let t = gx::cross(ap, ab) / denom;
    let u = gx::cross(ap, dir) / denom;
    (t >= 0.0 && t <= max_d && (-1e-9..=1.0 + 1e-9).contains(&u)).then_some(t)
}

pub(crate) fn ray_poly_hit(p: P, dir: P, max_d: f64, poly: &geo::MultiPolygon) -> Option<f64> {
    if poly.contains(&geo::Point(p)) {
        return Some(0.0);
    }
    let mut best: Option<f64> = None;
    for pg in &poly.0 {
        for ring in std::iter::once(pg.exterior()).chain(pg.interiors()) {
            for w in ring.0.windows(2) {
                if let Some(t) = ray_seg_hit(p, dir, max_d, w[0], w[1]) {
                    if best.is_none_or(|b| t < b) {
                        best = Some(t);
                    }
                }
            }
        }
    }
    best
}

pub(crate) fn ray_bbox_hit(p: P, dir: P, max_d: f64, bb: &geo::Rect) -> bool {
    let (mut tmin, mut tmax) = (0.0f64, max_d);
    for (orig, d, lo, hi) in [(p.x, dir.x, bb.min().x, bb.max().x), (p.y, dir.y, bb.min().y, bb.max().y)] {
        if d.abs() <= 1e-12 {
            if orig < lo || orig > hi {
                return false;
            }
        } else {
            let mut t0 = (lo - orig) / d;
            let mut t1 = (hi - orig) / d;
            if t0 > t1 {
                std::mem::swap(&mut t0, &mut t1);
            }
            tmin = tmin.max(t0);
            tmax = tmax.min(t1);
            if tmin > tmax {
                return false;
            }
        }
    }
    true
}

fn assign_facades<'a>(claims: &'a [Claim], polys: &[geo::MultiPolygon], centres: &[P], reach: f64) -> Vec<Vec<&'a Claim>> {
    let mut out: Vec<Vec<&'a Claim>> = vec![vec![]; polys.len()];
    let bbs: Vec<Option<geo::Rect>> = polys.iter().map(|p| p.bounding_rect()).collect();
    let max_d = (reach * 10.0).max(50.0);
    let unheaded_reach = (reach * 5.0).max(25.0);
    const FAN_DEG: &[f64] = &[0.0, -8.0, 8.0, -16.0, 16.0, -24.0, 24.0, -32.0, 32.0, -40.0, 40.0, -48.0, 48.0];
    const TIGHT_FAN_DEG: &[f64] = &[0.0, -5.0, 5.0, -10.0, 10.0, -18.0, 18.0];
    let cast_first = |p: P, dir: P, limit: f64| -> Option<(usize, f64)> {
        let mut best: Option<(usize, f64)> = None;
        for (i, poly) in polys.iter().enumerate() {
            if !bbs[i].as_ref().is_some_and(|bb| ray_bbox_hit(p, dir, limit, bb)) {
                continue;
            }
            if let Some(t) = ray_poly_hit(p, dir, limit, poly) {
                if best.is_none_or(|b| t < b.1) {
                    best = Some((i, t));
                }
            }
        }
        best
    };
    for k in claims {
        match (k.point(), k.area()) {
            (Some(p), _) => {
                if let Some(inside_i) = polys
                    .iter()
                    .enumerate()
                    .find(|(i, poly)| {
                        bbs[*i].as_ref().is_some_and(|bb| p.x >= bb.min().x && p.x <= bb.max().x && p.y >= bb.min().y && p.y <= bb.max().y)
                            && poly.contains(&geo::Point(p))
                    })
                    .map(|(i, _)| i)
                {
                    out[inside_i].push(k);
                    continue;
                }
                if let Some(hdg) = k.f("heading") {
                    let fan = if k.f("az_offset_deg").is_some() { TIGHT_FAN_DEG } else { FAN_DEG };
                    let mut winner: Option<(usize, f64)> = None;
                    for &off in fan {
                        let a = (hdg + off).to_radians();
                        let dir = P { x: a.sin(), y: a.cos() };
                        if let Some((i, t)) = cast_first(p, dir, max_d) {
                            let score = t / off.to_radians().cos().max(0.1);
                            if winner.is_none_or(|w| score < w.1) {
                                winner = Some((i, score));
                            }
                        }
                    }
                    if let Some((i, _)) = winner {
                        out[i].push(k);
                    }
                } else {
                    let mut best_near: Option<(usize, f64)> = None;
                    for (i, poly) in polys.iter().enumerate() {
                        let Some(bb) = bbs[i].as_ref() else { continue };
                        if p.x < bb.min().x - unheaded_reach || p.x > bb.max().x + unheaded_reach || p.y < bb.min().y - unheaded_reach || p.y > bb.max().y + unheaded_reach {
                            continue;
                        }
                        let Some((q, _, dd)) = on_wall(poly, p) else { continue };
                        if dd > unheaded_reach || dd <= 0.0 {
                            continue;
                        }
                        let dir = gx::norm(gx::sub(q, p));
                        let unoccluded = cast_first(p, dir, dd + 0.05).is_none_or(|(hit_i, _)| hit_i == i);
                        if unoccluded && best_near.is_none_or(|b| dd < b.1) {
                            best_near = Some((i, dd));
                        }
                    }
                    if let Some((i, _)) = best_near {
                        out[i].push(k);
                    }
                }
            }
            (None, Some(a)) => {
                for (i, c) in centres.iter().enumerate() {
                    if a.contains(&geo::Point(*c)) {
                        out[i].push(k);
                    }
                }
            }
            _ => {}
        }
    }
    out
}

fn pool_views<'a>(seen: &[&'a Claim], cap: usize) -> Vec<&'a Claim> {
    if seen.len() <= cap {
        return seen.to_vec();
    }
    let mut ranked: Vec<(usize, f64, &'a Claim)> = seen
        .iter()
        .enumerate()
        .map(|(idx, &c)| {
            let area = c.f("area").unwrap_or(0.05);
            let conf = c.f("mat_p").unwrap_or(0.5);
            (idx, area * (0.5 + conf), c)
        })
        .collect();
    ranked.sort_by(|a, b| b.1.total_cmp(&a.1).then(a.0.cmp(&b.0)));
    let mut picked: Vec<&'a Claim> = Vec::with_capacity(cap);
    let mut used_bins: Vec<i32> = Vec::with_capacity(cap);
    let mut used_idx: Vec<usize> = Vec::with_capacity(cap);
    for (idx, _, c) in &ranked {
        if picked.len() >= cap {
            break;
        }
        let bin = c.f("heading").map(|h| (h.rem_euclid(360.0) / 45.0).floor() as i32).unwrap_or(-1);
        if bin < 0 || !used_bins.contains(&bin) {
            picked.push(*c);
            if bin >= 0 {
                used_bins.push(bin);
            }
            used_idx.push(*idx);
        }
    }
    for (idx, _, c) in ranked {
        if picked.len() >= cap {
            break;
        }
        if !used_idx.contains(&idx) {
            picked.push(c);
            used_idx.push(idx);
        }
    }
    picked
}

pub fn run(w: &mut World) -> Result<()> {
    let d: Def = w.def("walls")?;
    balconies(w, &d)?;
    let n = w.bld.len();
    let centre: Vec<P> = w.bld.iter().map(|b| b.poly.centroid().map(|p| p.0).unwrap_or(P { x: 0.0, y: 0.0 })).collect();
    let excl: Vec<String> = w
        .bld
        .iter()
        .map(|b| {
            let f = b.b.record.get("frame").cloned().or_else(|| b.claim.s("frame").map(String::from));
            f.map(|f| d.frames.iter().filter(|r| matches(Some(&f), &r.frame)).map(|r| r.excludes.clone()).collect::<Vec<_>>().join("|")).unwrap_or_default()
        })
        .collect();
    let facades: Vec<Claim> = w.facts.get(&d.facade_kind).to_vec();
    let polys: Vec<geo::MultiPolygon> = w.bld.iter().map(|b| b.poly.clone()).collect();
    let assigned = assign_facades(&facades, &polys, &centre, d.photo_reach);
    let mut counts: BTreeMap<&str, usize> = BTreeMap::new();
    for i in 0..n {
        if w.bld[i].b.wall_material.is_none() {
            let extra = ["exterior_wall", "cladding", "facade_material", "building_wall_material"]
                .into_iter()
                .find_map(|k| w.bld[i].claim.s(k).or_else(|| w.bld[i].b.record.get(k).map(String::as_str)))
                .and_then(normalize_wall_tag);
            if let Some(m) = extra {
                w.bld[i].b.wall_material = Some(m);
                let src = w.bld[i].claim.source.clone();
                w.bld[i].b.attr_sources.insert("wall_material".into(), src);
                *counts.entry("building and cadastral tags").or_default() += 1;
            }
        }
        let ex = excl[i].as_str();
        let views = pool_views(assigned[i].as_slice(), d.max_views_per_building);
        let mut pv_strong: BTreeMap<String, usize> = BTreeMap::new();
        let mut pv_all: BTreeMap<String, usize> = BTreeMap::new();
        let mut rv_strong: BTreeMap<String, usize> = BTreeMap::new();
        let mut rv_all: BTreeMap<String, usize> = BTreeMap::new();
        for c in &views {
            let area = c.f("area").unwrap_or(1.0);
            let mat_p = c.f("mat_p").unwrap_or(1.0);
            if let Some(norm) = c.s("wall_material").and_then(normalize_wall_tag) {
                if area >= d.relaxed_area && mat_p >= d.min_mat_conf {
                    *pv_strong.entry(norm.clone()).or_default() += 1;
                }
                if mat_p >= d.min_relaxed_mat_conf {
                    *pv_all.entry(norm).or_default() += 1;
                }
            }
            if let Some(norm) = c.s("roof_material").or_else(|| c.s("facade_roof_cue")).and_then(normalize_roof_tag) {
                let rc_p = c.f("roof_cue_p").unwrap_or(1.0);
                if area >= d.relaxed_area && rc_p >= 0.35 {
                    *rv_strong.entry(norm.clone()).or_default() += 1;
                }
                *rv_all.entry(norm).or_default() += 1;
            }
        }
        let b = &mut w.bld[i].b;
        if b.wall_colour.is_none() {
            let mut cs_strong: Vec<[u8; 3]> = vec![];
            let mut cs_all: Vec<[u8; 3]> = vec![];
            for c in &views {
                if let Some(col) = c.s("colour").and_then(map::colour::parse) {
                    let area = c.f("area").unwrap_or(1.0);
                    let wall_px = c.f("wall_px").unwrap_or(0.0);
                    if area >= 0.012 || wall_px >= 120.0 {
                        cs_strong.push(col);
                    }
                    cs_all.push(col);
                }
            }
            let mut chosen = if !cs_strong.is_empty() {
                cs_strong
            } else if cs_all.len() >= d.relaxed_min_frames {
                cs_all
            } else {
                vec![]
            };
            if !chosen.is_empty() {
                let med = |k: usize, cs: &mut Vec<[u8; 3]>| {
                    cs.sort_by_key(|c| c[k]);
                    cs[cs.len() / 2][k]
                };
                b.wall_colour = Some([med(0, &mut chosen), med(1, &mut chosen), med(2, &mut chosen)]);
                b.attr_sources.insert("wall_colour".into(), d.facade_kind.clone());
                *counts.entry("wall colours from street photos").or_default() += 1;
            }
        }
        if b.roof_material.is_none() {
            if let Some(rm) = majority(&rv_all, "", d.relaxed_min_frames).or_else(|| majority(&rv_strong, "", 1)) {
                b.roof_material = Some(rm);
                b.attr_sources.insert("roof_material".into(), d.facade_kind.clone());
                *counts.entry("roof materials from street photos").or_default() += 1;
            }
        }
        if b.wall_material.is_some() {
            continue;
        }
        let Some(m) = majority(&pv_all, ex, d.relaxed_min_frames).or_else(|| majority(&pv_strong, ex, 1)) else { continue };
        b.wall_material = Some(m);
        b.attr_sources.insert("wall_material".into(), d.facade_kind.clone());
        *counts.entry("street photos").or_default() += 1;
    }
    for (why, k) in counts {
        w.ledger.observe(&format!("building wall materials from {why}"), k);
    }
    if facades.is_empty() {
        w.ledger.gap("wall materials and colours seen in street photos", format!("no {} source in the tree (train-split street-photo facade model)", d.facade_kind));
    }
    colour_outliers(w, &d);
    Ok(())
}

fn colour_outliers(w: &mut World, d: &Def) {
    let mut by: BTreeMap<String, Vec<(usize, [f64; 3])>> = BTreeMap::new();
    for (i, b) in w.bld.iter().enumerate() {
        if let (Some([r, g, bl]), Some(mat)) = (b.b.wall_colour, &b.b.wall_material) {
            if b.b.attr_sources.get("wall_colour").is_some_and(|s| s != &b.b.source) {
                continue;
            }
            by.entry(mat.clone()).or_default().push((i, [r as f64, g as f64, bl as f64]));
        }
    }
    let med = |mut v: Vec<f64>| {
        v.sort_by(|a, b| a.total_cmp(b));
        v[v.len() / 2]
    };
    let mut out: Vec<String> = vec![];
    for (m, v) in by.iter().filter(|(_, v)| v.len() >= d.colour_min) {
        let c: Vec<f64> = (0..3).map(|k| med(v.iter().map(|x| x.1[k]).collect())).collect();
        let dist: Vec<f64> = v.iter().map(|x| ((x.1[0] - c[0]).powi(2) + (x.1[1] - c[1]).powi(2) + (x.1[2] - c[2]).powi(2)).sqrt()).collect();
        let md = med(dist.clone());
        let mad = med(dist.iter().map(|x| (x - md).abs()).collect());
        if mad <= 0.0 {
            continue;
        }
        for (k, x) in dist.iter().enumerate() {
            if d.mad_scale * (x - md) / mad > d.outlier_z {
                out.push(format!("{} ({m}: {:?})", w.bld[v[k].0].claim.key(), w.bld[v[k].0].b.wall_colour));
            }
        }
    }
    if !out.is_empty() {
        w.ledger.gap("stated wall colours far from the others of their material (kept as stated)", format!("{} buildings: {:?}", out.len(), map::ledger::examples(out.iter())));
    }
}

fn balconies(w: &mut World, d: &Def) -> Result<()> {
    let Some(parts) = w.facts.0.get_mut("building_part") else { return Ok(()) };
    let (balc, rest): (Vec<Claim>, Vec<Claim>) = std::mem::take(parts).into_iter().partition(|c| matches(c.s("type"), &d.balcony_types));
    *parts = rest;
    let (mut placed, mut unplaced) = (0, 0);
    for c in balc {
        let Some(a) = c.area() else { continue };
        let Some(ctr) = a.centroid().map(|p| p.0) else { continue };
        let holder = (0..w.bld.len()).map(|i| (i, Euclidean.distance(&w.bld[i].poly, a))).filter(|(_, dd)| *dd <= d.balcony_reach).min_by(|x, y| x.1.total_cmp(&y.1)).map(|(i, _)| i);
        let Some(i) = holder else {
            unplaced += 1;
            continue;
        };
        let Some((q, nrm, _)) = on_wall(&w.bld[i].poly, ctr) else { continue };
        let t = gx::perp(nrm);
        let vs: Vec<P> = a.0.iter().flat_map(|p| p.exterior().0.iter().copied()).collect();
        let along: Vec<f64> = vs.iter().map(|v| gx::dot(gx::sub(*v, q), t)).collect();
        let out: Vec<f64> = vs.iter().map(|v| gx::dot(gx::sub(*v, q), nrm)).collect();
        let (s0, s1) = (along.iter().cloned().fold(f64::INFINITY, f64::min), along.iter().cloned().fold(f64::NEG_INFINITY, f64::max));
        let depth = out.iter().cloned().fold(f64::NEG_INFINITY, f64::max).max(-out.iter().cloned().fold(f64::INFINITY, f64::min));
        let mut attrs = BTreeMap::new();
        let z = match (c.f("min_height"), c.f("min_level")) {
            (Some(h), _) => h,
            (None, Some(l)) => {
                attrs.insert("min_level".into(), l.to_string());
                0.0
            }
            (None, None) => {
                attrs.insert("z_unstated".into(), "true".into());
                0.0
            }
        };
        let h = c.f("height").map(|top| top - z).filter(|h| *h > 0.0).unwrap_or(d.guard_height);
        let mid = gx::add(q, gx::mul(t, (s0 + s1) / 2.0));
        w.bld[i].b.elements.push(Element { kind: "balcony".into(), p: gx::round_pt(mid), dir: [nrm.x, nrm.y], z, size: [s1 - s0, depth, h], attrs, source: c.key(), ..Default::default() });
        placed += 1;
    }
    w.ledger.observe("balconies mapped on a building's wall", placed);
    if unplaced > 0 {
        w.ledger.gap("mapped balconies with no building within reach (not drawn)", format!("{unplaced} balconies"));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use map::claims::Geom;

    #[test]
    fn ray_first_hit_blocks_background_building() {
        let fg = gx::mp(gx::rect_poly(-5.0, 10.0, 5.0, 20.0));
        let bg = gx::mp(gx::rect_poly(-5.0, 25.0, 5.0, 35.0));
        let side = gx::mp(gx::rect_poly(10.0, 10.0, 20.0, 20.0));
        let polys = vec![fg, bg, side];
        let centres = vec![P { x: 0.0, y: 15.0 }, P { x: 0.0, y: 30.0 }, P { x: 15.0, y: 15.0 }];
        let mut attrs = BTreeMap::new();
        attrs.insert("heading".into(), serde_json::json!(0.0));
        attrs.insert("wall_material".into(), serde_json::json!("brick"));
        let claim = Claim {
            source: "street_read".into(),
            unit: String::new(),
            fid: "f1".into(),
            kind: "facade".into(),
            geom: Geom::Point(P { x: 0.0, y: 0.0 }),
            attrs,
            priority: 0,
            attrs_only: false,
        };
        let claims = [claim];
        let assigned = assign_facades(&claims, &polys, &centres, 15.0);
        assert_eq!(assigned[0].len(), 1);
        assert_eq!(assigned[1].len(), 0);
        assert_eq!(assigned[2].len(), 0);
    }

    #[test]
    fn fan_sightline_matches_flanking_building_and_expanded_unheaded_reach_blocks_occluded() {
        let flank = gx::mp(gx::rect_poly(8.0, 12.0, 18.0, 22.0));
        let occluded = gx::mp(gx::rect_poly(22.0, 12.0, 32.0, 22.0));
        let polys = vec![flank, occluded];
        let centres = vec![P { x: 13.0, y: 17.0 }, P { x: 27.0, y: 17.0 }];
        let mk_claim = |fid: &str, hdg: Option<f64>, mat: &str, col: &str| {
            let mut attrs = BTreeMap::new();
            if let Some(h) = hdg {
                attrs.insert("heading".into(), serde_json::json!(h));
            }
            attrs.insert("wall_material".into(), serde_json::json!(mat));
            attrs.insert("colour".into(), serde_json::json!(col));
            Claim {
                source: "street_read".into(),
                unit: String::new(),
                fid: fid.into(),
                kind: "facade".into(),
                geom: Geom::Point(P { x: 0.0, y: 0.0 }),
                attrs,
                priority: 0,
                attrs_only: false,
            }
        };
        let claims = [
            mk_claim("f1", Some(0.0), "render", "#d8cbb8"),
            mk_claim("f2", None, "render", "#d8cbb8"),
        ];
        let assigned = assign_facades(&claims, &polys, &centres, 5.0);
        assert_eq!(assigned[0].len(), 2);
        assert_eq!(assigned[1].len(), 0);
    }

    #[test]
    fn majority_normalizes_and_uses_strict_plurality() {
        let mut votes = BTreeMap::new();
        votes.insert("plaster".into(), 2);
        votes.insert("brick".into(), 1);
        votes.insert("stone".into(), 1);
        assert_eq!(majority(&votes, "", 1).as_deref(), Some("plaster"));

        let mut tie = BTreeMap::new();
        tie.insert("brick".into(), 1);
        tie.insert("stone".into(), 1);
        assert_eq!(majority(&tie, "", 1), None);
    }

    #[test]
    fn multi_facade_pano_azimuths_hit_distinct_buildings_and_assign_roof_material() {
        let north = gx::mp(gx::rect_poly(-5.0, 12.0, 5.0, 22.0));
        let east = gx::mp(gx::rect_poly(12.0, -5.0, 22.0, 5.0));
        let west = gx::mp(gx::rect_poly(-22.0, -5.0, -12.0, 5.0));
        let mk_b = |id: usize, poly: geo::MultiPolygon, roof_mat: Option<&str>| observe::world::Bld {
            poly,
            claim: Claim { source: "osm".into(), unit: String::new(), fid: id.to_string(), kind: "building".into(), geom: Geom::Point(P { x: 0.0, y: 0.0 }), attrs: BTreeMap::new(), priority: 0, attrs_only: false },
            b: map::area::ObservedBuilding { id, roof_material: roof_mat.map(String::from), ..Default::default() },
        };
        let mk_f = |fid: &str, hdg: f64, off: f64, mat: &str, roof: &str| Claim {
            source: "street_read".into(),
            unit: "street_read".into(),
            fid: fid.into(),
            kind: "facade".into(),
            geom: Geom::Point(P { x: 0.0, y: 0.0 }),
            attrs: [
                ("heading".into(), serde_json::json!(hdg)),
                ("az_offset_deg".into(), serde_json::json!(off)),
                ("wall_material".into(), serde_json::json!(mat)),
                ("roof_material".into(), serde_json::json!(roof)),
            ].into(),
            priority: 0,
            attrs_only: false,
        };
        map::defs::init(&std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../.."));
        let facts = map::claims::ByKind::new(vec![
            mk_f("p1_facade_0", 0.0, 0.0, "brick", "tile"),
            mk_f("p1_facade_1", 90.0, 90.0, "render", "shingle"),
            mk_f("p1_facade_2", 270.0, -90.0, "stone", "slate"),
        ]);
        let mut w = World::new(
            observe::world::Place { lat: 0.0, lon: 0.0, half: 100.0, label: "t".into() },
            facts,
            vec![],
            map::ledger::Ledger::default(),
        );
        w.bld = vec![mk_b(0, north, None), mk_b(1, east, None), mk_b(2, west, Some("metal"))];
        run(&mut w).unwrap();
        assert_eq!(w.bld[0].b.wall_material.as_deref(), Some("brick"));
        assert_eq!(w.bld[0].b.roof_material.as_deref(), Some("tile"));
        assert_eq!(w.bld[1].b.wall_material.as_deref(), Some("plaster"));
        assert_eq!(w.bld[1].b.roof_material.as_deref(), Some("asphalt"));
        assert_eq!(w.bld[2].b.wall_material.as_deref(), Some("stone"));
        assert_eq!(w.bld[2].b.roof_material.as_deref(), Some("metal"));
    }

    #[test]
    fn relaxed_facade_share_requires_two_agreeing_frames() {
        let poly = gx::mp(gx::rect_poly(-5.0, 12.0, 5.0, 22.0));
        let mk_b = || observe::world::Bld {
            poly: poly.clone(),
            claim: Claim { source: "osm".into(), unit: String::new(), fid: "0".into(), kind: "building".into(), geom: Geom::Point(P { x: 0.0, y: 0.0 }), attrs: BTreeMap::new(), priority: 0, attrs_only: false },
            b: map::area::ObservedBuilding { id: 0, ..Default::default() },
        };
        let mk_f = |fid: &str, mat: &str, col: &str, area: f64| Claim {
            source: "street_read".into(),
            unit: "street_read".into(),
            fid: fid.into(),
            kind: "facade".into(),
            geom: Geom::Point(P { x: 0.0, y: 0.0 }),
            attrs: [
                ("heading".into(), serde_json::json!(0.0)),
                ("wall_material".into(), serde_json::json!(mat)),
                ("colour".into(), serde_json::json!(col)),
                ("area".into(), serde_json::json!(area)),
                ("mat_p".into(), serde_json::json!(0.26)),
            ].into(),
            priority: 0,
            attrs_only: false,
        };
        map::defs::init(&std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../.."));
        let mut w1 = World::new(
            observe::world::Place { lat: 0.0, lon: 0.0, half: 100.0, label: "t".into() },
            map::claims::ByKind::new(vec![mk_f("f0", "brick", "#aa5544", 0.008)]),
            vec![],
            map::ledger::Ledger::default(),
        );
        w1.bld = vec![mk_b()];
        run(&mut w1).unwrap();
        assert!(w1.bld[0].b.wall_material.is_none());
        assert!(w1.bld[0].b.wall_colour.is_none());

        let mut w2 = World::new(
            observe::world::Place { lat: 0.0, lon: 0.0, half: 100.0, label: "t".into() },
            map::claims::ByKind::new(vec![
                mk_f("f0", "brick", "#aa5544", 0.008),
                mk_f("f1", "brick", "#ac5646", 0.009),
            ]),
            vec![],
            map::ledger::Ledger::default(),
        );
        w2.bld = vec![mk_b()];
        run(&mut w2).unwrap();
        assert_eq!(w2.bld[0].b.wall_material.as_deref(), Some("brick"));
        assert!(w2.bld[0].b.wall_colour.is_some());
    }
}
