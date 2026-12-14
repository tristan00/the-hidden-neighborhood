//! What is built onto buildings and observed: porches, bay windows, solar panels (Building.elements,
//! each with its source).
//! - Porches measured in the lidar at a house's door: in front of the wall holding the door, columns
//!   of samples standing at a porch roof's height (crowns left out), outside every footprint and off
//!   the carriageway, reaching at least `min_depth` out (the house's eave over the porch skipped
//!   near the wall); the unbroken run of such columns at the door, its reach out from the wall, is
//!   the porch, its height their median. Kept only when the orthophoto under it is not mostly
//!   vegetation (decks found in the lidar were shrubs and parked cars in the earlier version, N43:
//!   a porch roof stands above a car and is not green).
//! - Mapped porches (building=porch) are open structures (building.toml open_types).
//! - Bay windows where a detailed outline shows them: a stretch of wall standing out from the wall
//!   line by a bay's depth over a bay's width, the wall either side running on in line; splayed
//!   when its sides are canted.
//! - Solar panels mapped as areas (OSM generator:source=solar) on a roof, at the roof's height.

use map::claims::matches;
use map::gx::{self, P};
use map::layers::Element;
use observe::world::World;
use anyhow::Result;
use geo::{Area, Contains, Intersects};
use serde::Deserialize;
use std::collections::BTreeMap;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Porch {
    /// buildings of these classes get porches measured
    classes: String,
    /// porch roofs stand this high (m) over the ground
    height: [f64; 2],
    /// columns scanned from this far to this far (m) out from the wall
    out: [f64; 2],
    /// a column counts when it reaches this far (m) out
    min_depth: f64,
    /// samples nearer the wall than this (m) standing above a porch roof are the house's eave over it
    eave: f64,
    /// a porch is at least this wide (m) and this large (m2)
    min_width: f64,
    min_area: f64,
    /// the orthophoto cover under it may be this share vegetation at most
    max_vegetation: f64,
    vegetation: Vec<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Bay {
    /// a bay stands out this far (m) from the wall line, over this width (m)
    depth: [f64; 2],
    width: [f64; 2],
    /// the wall either side runs on within this cosine of the bay's wall line
    aligned: f64,
    /// sides canted further than this cosine from square make a splayed bay
    square: f64,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Def {
    porch: Porch,
    bay: Bay,
}

/// bays in one outline ring (counter-clockwise): (wall point, outward normal, width, depth, splayed)
fn bays(ring: &[P], d: &Bay) -> Vec<(P, P, f64, f64, bool)> {
    let r: Vec<P> = if ring.first() == ring.last() { ring[..ring.len().saturating_sub(1)].to_vec() } else { ring.to_vec() };
    let n = r.len();
    let mut out = vec![];
    for i in 0..n {
        // a = r[i], b = r[i + k] on one wall line; the k - 1 corners between stand out
        for k in [3usize, 4] {
            let (a, b) = (r[i], r[(i + k) % n]);
            let ab = gx::sub(b, a);
            let w = gx::len(ab);
            if w < d.width[0] || w > d.width[1] {
                continue;
            }
            let t = gx::mul(ab, 1.0 / w);
            // outward is right of a counter-clockwise ring's direction
            let o = P { x: t.y, y: -t.x };
            let mid: Vec<P> = (1..k).map(|j| r[(i + j) % n]).collect();
            let deps: Vec<f64> = mid.iter().map(|p| gx::dot(gx::sub(*p, a), o)).collect();
            let depth = deps.iter().cloned().fold(f64::INFINITY, f64::min);
            if depth < d.depth[0] || deps.iter().cloned().fold(f64::NEG_INFINITY, f64::max) > d.depth[1] {
                continue;
            }
            // the wall runs on in line either side
            let before = gx::norm(gx::sub(a, r[(i + n - 1) % n]));
            let after = gx::norm(gx::sub(r[(i + k + 1) % n], b));
            if gx::dot(before, t) < d.aligned || gx::dot(after, t) < d.aligned {
                continue;
            }
            let side = gx::norm(gx::sub(mid[0], a));
            let splayed = gx::dot(side, o) < d.square;
            out.push((gx::lerp(a, b, 0.5), o, w, depth, splayed));
        }
    }
    out
}

pub fn run(w: &mut World) -> Result<()> {
    let d: Def = w.def("building_elements")?;
    let rd: crate::roof_lidar::Def = w.def("roof_lidar")?;
    let lidar = crate::roof_lidar::sample::Lidar::of(w, &rd.lidar);
    if let Err(why) = &lidar {
        w.ledger.gap("porches measured in the lidar", why.clone());
    }
    let step = rd.sample.step;
    let carriage = w.net.carriage.clone();
    let polys: Vec<geo::MultiPolygon> = w.bld.iter().map(|b| b.poly.clone()).collect();
    let boxes: Vec<Option<geo::Rect>> = polys.iter().map(geo::BoundingRect::bounding_rect).collect();
    let in_building = |p: P| boxes.iter().zip(&polys).any(|(bx, m)| bx.is_some_and(|r| p.x >= r.min().x && p.x <= r.max().x && p.y >= r.min().y && p.y <= r.max().y) && m.contains(&geo::Point(p)));
    let cover = w.cover.clone();
    let veg: Vec<&str> = d.porch.vegetation.iter().map(String::as_str).collect();
    let (mut porches, mut green, mut n_bays) = (0, 0, 0);
    let mut new: Vec<(usize, Element)> = vec![];
    for (bi, b) in w.bld.iter().enumerate() {
        // bays from the outline
        if let Some(pg) = b.poly.0.first() {
            let pg = geo::Orient::orient(pg, geo::orient::Direction::Default);
            for (p, o, width, depth, splayed) in bays(&pg.exterior().0, &d.bay) {
                let attrs: BTreeMap<String, String> = [("form".to_string(), if splayed { "splayed" } else { "box" }.to_string())].into();
                new.push((bi, Element { kind: "bay_window".into(), p: gx::round_pt(p), dir: [o.x, o.y], z: 0.0, size: [width, depth, b.b.eave - b.b.base], attrs, source: "outline".into(), ..Default::default() }));
                n_bays += 1;
            }
        }
        // porches at the doors of houses
        let Ok(l) = &lidar else { continue };
        if !matches(Some(&b.b.class), &d.porch.classes) || b.b.doors.is_empty() {
            continue;
        }
        let Some(ground) = b.b.ground.zip(w.map.terrain.as_ref()).map(|(g, t)| g + t.datum) else { continue };
        let Some(pg) = b.poly.0.first() else { continue };
        let ring = &geo::Orient::orient(pg, geo::orient::Direction::Default).exterior().0.clone();
        let mut seen_walls = vec![];
        for door in &b.b.doors {
            let dp = P { x: door.p[0], y: door.p[1] };
            let Some(e) = (0..ring.len().saturating_sub(1)).min_by(|&x, &y| gx::seg_dist(dp, ring[x], ring[x + 1]).total_cmp(&gx::seg_dist(dp, ring[y], ring[y + 1]))) else { continue };
            if seen_walls.contains(&e) {
                continue;
            }
            seen_walls.push(e);
            let (a, c) = (ring[e], ring[e + 1]);
            let len = gx::dist(a, c);
            let t = gx::norm(gx::sub(c, a));
            let o = P { x: t.y, y: -t.x };
            // the porch columns: (position along the wall, reach out, heights)
            let mut cols: Vec<(f64, f64, Vec<f64>)> = vec![];
            let mut s = step / 2.0;
            while s < len {
                let mut off = d.porch.out[0];
                let mut col = 0.0;
                let mut col_hs = vec![];
                while off < d.porch.out[1] {
                    let p = gx::add(gx::add(a, gx::mul(t, s)), gx::mul(o, off));
                    // the top whatever covers it: an eave's edge splits pulses as a crown does
                    // (crowns are left out by the cover check below)
                    let Some(h) = l.top(p).map(|z| z - ground) else { break };
                    // the house's own eave hides the porch roof under it near the wall
                    if h > d.porch.height[1] && off < d.porch.eave {
                        off += step;
                        continue;
                    }
                    if h < d.porch.height[0] || h > d.porch.height[1] {
                        break;
                    }
                    if in_building(p) || carriage.contains(&geo::Point(p)) {
                        break;
                    }
                    col = off;
                    col_hs.push(h);
                    off += step;
                }
                if col >= d.porch.min_depth {
                    cols.push((s, col, col_hs));
                }
                s += step;
            }
            // the unbroken run of columns at the door (or nearest it): a porch is one roof
            let at = gx::dot(gx::sub(dp, a), t);
            let mut runs: Vec<Vec<&(f64, f64, Vec<f64>)>> = vec![];
            for c in &cols {
                match runs.last_mut() {
                    Some(r) if c.0 - r[r.len() - 1].0 <= step + step / 2.0 => r.push(c),
                    _ => runs.push(vec![c]),
                }
            }
            let gap = |r: &Vec<&(f64, f64, Vec<f64>)>| (r[0].0 - at).max(at - r[r.len() - 1].0).max(0.0);
            let Some(run) = runs.iter().min_by(|x, y| gap(x).total_cmp(&gap(y))).filter(|r| gap(r) <= d.porch.min_width) else { continue };
            let (s0, s1) = (run[0].0, run[run.len() - 1].0);
            let depth = run.iter().map(|c| c.1).fold(0.0, f64::max);
            let mut hs: Vec<f64> = run.iter().flat_map(|c| c.2.iter().copied()).collect();
            let cells = hs.len();
            let width = s1 - s0 + step;
            if hs.is_empty() || width < d.porch.min_width || cells as f64 * step * step < d.porch.min_area {
                continue;
            }
            let depth = depth + step / 2.0;
            let outline = gx::mp(gx::poly(vec![gx::add(a, gx::mul(t, s0 - step / 2.0)), gx::add(a, gx::mul(t, s1 + step / 2.0)), gx::add(gx::add(a, gx::mul(t, s1 + step / 2.0)), gx::mul(o, depth)), gx::add(gx::add(a, gx::mul(t, s0 - step / 2.0)), gx::mul(o, depth)), gx::add(a, gx::mul(t, s0 - step / 2.0))]));
            if let Some(c) = &cover {
                let (sh, _) = c.shares(&outline);
                if veg.iter().map(|k| sh.get(*k).copied().unwrap_or(0.0)).sum::<f64>() > d.porch.max_vegetation {
                    green += 1;
                    continue;
                }
            }
            if outline.unsigned_area() <= 0.0 || polys.iter().enumerate().any(|(k, m)| k != bi && m.intersects(&outline)) {
                continue;
            }
            let h = crate::roof_lidar::sample::quantile(&mut hs, 0.5);
            let mid = gx::add(a, gx::mul(t, (s0 + s1) / 2.0));
            new.push((bi, Element { kind: "porch".into(), p: gx::round_pt(mid), dir: [o.x, o.y], z: 0.0, size: [width, depth, h], source: "lidar".into(), ..Default::default() }));
            porches += 1;
        }
    }
    // solar panels mapped on roofs
    let mut solar = 0;
    let panels: Vec<(geo::MultiPolygon, String)> = w.facts.get("solar").iter().filter_map(|c| Some((c.area()?.clone(), c.key()))).collect();
    for (a, key) in panels {
        let Some(c) = geo::Centroid::centroid(&a).map(|p| p.0) else { continue };
        let Some(bi) = w.bld.iter().position(|b| b.poly.contains(&geo::Point(c))) else { continue };
        let Some((_, u, hl, hs)) = gx::obb(&a) else { continue };
        let b = &w.bld[bi].b;
        new.push((bi, Element { kind: "solar_panel".into(), p: gx::round_pt(c), dir: [u.x, u.y], z: b.eave - b.base, size: [2.0 * hl, 2.0 * hs, 0.0], source: key, ..Default::default() }));
        solar += 1;
    }
    // solar panels the imagery detector sees on roofs (SRC135): its pieces of the class, per roof
    let seen = solar_seen(w);
    let seen_n = seen.len();
    new.extend(seen);
    for (bi, e) in new {
        w.bld[bi].b.elements.push(e);
    }
    w.ledger.observe("porches measured in the lidar at house doors", porches);
    w.ledger.observe("porch candidates left out: the orthophoto shows vegetation there", green);
    w.ledger.observe("bay windows in mapped outlines", n_bays);
    w.ledger.observe("solar panels mapped on roofs", solar);
    if w.cover.as_ref().is_some_and(|c| c.layers.contains_key(SOLAR_LAYER)) {
        w.ledger.observe("solar panels seen on roofs by the imagery detector", seen_n);
    } else {
        w.ledger.gap("solar panels seen in imagery", format!("no {SOLAR_LAYER} layer in the aerial cover here"));
    }
    Ok(())
}

/// the aerial cover layer and class of the imagery detector's solar panels (aerial_cover.toml owl)
const SOLAR_LAYER: &str = "owl";
const SOLAR_CLASS: &str = "solar_panel";

/// solar panel elements from the detector's cells on each footprint: the cells of the class inside a
/// roof as one panel array, its oriented box at the eave
fn solar_seen(w: &World) -> Vec<(usize, Element)> {
    let Some(cv) = w.cover.as_ref() else { return vec![] };
    let Some(l) = cv.layers.get(SOLAR_LAYER) else { return vec![] };
    let Some(k) = owl_classes().iter().position(|c| c == SOLAR_CLASS) else { return vec![] };
    let mut out = vec![];
    for (bi, b) in w.bld.iter().enumerate() {
        let cells = map::grid::Mask::of(&cv.mask(&[], &b.poly, cv.cell), &b.poly);
        let at = |i: usize| geo::Coord { x: cells.x0 + ((i % cells.nx) as f64 + 0.5) * cells.cell, y: cells.y0 + ((i / cells.nx) as f64 + 0.5) * cells.cell };
        // the cover grid's own cell under a window cell
        let global = |q: geo::Coord| {
            let (gi, gj) = (((q.x - cv.x0) / cv.cell).floor(), ((q.y - cv.y0) / cv.cell).floor());
            (gi >= 0.0 && gj >= 0.0 && (gi as usize) < cv.nx && (gj as usize) < cv.ny).then(|| gj as usize * cv.nx + gi as usize)
        };
        let pts: Vec<geo::Coord> = (0..cells.v.len()).filter(|&i| cells.v[i]).map(at).filter(|q| global(*q).and_then(|g| l.get(g)).is_some_and(|v| *v == k as f32)).collect();
        if pts.len() < 3 {
            continue;
        }
        let hull = geo::ConvexHull::convex_hull(&geo::MultiPoint::from(pts.clone()));
        let mp = geo::MultiPolygon::new(vec![hull]);
        let (Some(c), Some((_, u, hl, hs))) = (geo::Centroid::centroid(&mp).map(|p| p.0), gx::obb(&mp)) else { continue };
        out.push((bi, Element { kind: "solar_panel".into(), p: gx::round_pt(c), dir: [u.x, u.y], z: b.b.eave - b.b.base, size: [2.0 * hl, 2.0 * hs, 0.0], source: "detect_owl".into(), ..Default::default() }));
    }
    out
}

/// the detector layer's classes, as aerial_cover.toml lists them
fn owl_classes() -> Vec<String> {
    #[derive(serde::Deserialize)]
    struct L {
        layer: Vec<Lay>,
    }
    #[derive(serde::Deserialize)]
    struct Lay {
        name: String,
        #[serde(default)]
        classes: Vec<String>,
    }
    map::defs::load::<L>("concepts/aerial_cover").ok().and_then(|l| l.layer.into_iter().find(|x| x.name == SOLAR_LAYER)).map(|x| x.classes).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_splayed_bay_stands_out_of_a_wall() {
        map::defs::init(&map::defs::test_root());
        let d: Def = map::defs::load("concepts/building_elements").unwrap();
        let p = |x: f64, y: f64| P { x, y };
        // a 10 x 8 m house, south wall with a splayed bay 2.4 m wide, 0.8 m deep
        let ring = vec![p(0.0, 0.0), p(3.0, 0.0), p(3.4, -0.8), p(5.0, -0.8), p(5.4, 0.0), p(10.0, 0.0), p(10.0, 8.0), p(0.0, 8.0), p(0.0, 0.0)];
        let b = bays(&ring, &d.bay);
        assert_eq!(b.len(), 1, "{b:?}");
        let (at, o, width, depth, splayed) = b[0];
        assert!((at.x - 4.2).abs() < 1e-9 && o.y < -0.99 && (width - 2.4).abs() < 1e-9 && (depth - 0.8).abs() < 1e-9 && splayed);
    }
}
