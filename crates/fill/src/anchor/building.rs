//! Building anchors: `wall` (along the outer walls, out from them), `building_corner` (the outer corners;
//! `eave` tags the ends of eaves, where gutters drain), `door` (each door, out from it), `roof`
//! (the top of each building).

use super::{Args, Host, Shape, Site, Sites};
use crate::common::{centroid, line, nearest_street, outer, p, ring_area};
use map::gx::{self, SegIndex, P};
use map::schema::{Building, Map};

fn street_index(m: &Map) -> SegIndex {
    let mut idx = SegIndex::new();
    for (i, s) in m.streets.iter().enumerate() {
        if s.line.len() >= 2 {
            idx.add_line(&line(&s.line), i);
        }
    }
    idx
}

/// unit direction from a point to its nearest street
fn to_street(m: &Map, idx: &SegIndex, c: P) -> Option<P> {
    if let Some((q, _, _)) = idx.near(c, 80.0) {
        return Some(gx::norm(gx::sub(q, c)));
    }
    nearest_street(m, c).map(|(_, _, q, _)| gx::norm(gx::sub(q, c)))
}

fn side(n: P, street: Option<P>) -> &'static str {
    match street {
        Some(s) if gx::dot(n, s) > 0.5 => "front",
        Some(s) if gx::dot(n, s) < -0.5 => "back",
        _ => "side",
    }
}

fn tags(s: Site, b: &Building) -> Site {
    let category = b.business.first().map(|x| x.category.clone()).unwrap_or_default();
    s.tag("class", b.class.clone())
        .tag("roof", b.roof.clone())
        .tag("wall_material", b.wall_material.clone())
        .tag("use", b.use_.clone())
        .tag("shop", if b.shop { "yes" } else { "no" })
        .tag("category", category)
        .tag("year", b.year.map(|y| y.to_string()).unwrap_or_default())
        .tag("basement", match b.levels_underground { Some(l) if l > 0.0 => "yes", Some(_) => "no", None => "" })
        .tag("foundation", b.attrs.get("foundation").cloned().unwrap_or_default())
}

fn building_matches(a: &Args, b: &Building) -> bool {
    let category = b.business.first().map(|x| x.category.as_str()).unwrap_or("");
    let basement = match b.levels_underground { Some(l) if l > 0.0 => "yes", Some(_) => "no", None => "" };
    let foundation = b.attrs.get("foundation").map(String::as_str).unwrap_or("");
    if !a.allows("class", &b.class)
        || !a.allows("roof", &b.roof)
        || !a.allows("wall_material", &b.wall_material)
        || !a.allows("use", &b.use_)
        || !a.allows("shop", if b.shop { "yes" } else { "no" })
        || !a.allows("category", category)
        || !a.allows("basement", basement)
        || !a.allows("foundation", foundation)
    {
        return false;
    }
    if a.when.is_some_and(|w| w.contains_key("year")) {
        let yr = b.year.map(|y| y.to_string()).unwrap_or_default();
        if !a.allows("year", &yr) {
            return false;
        }
    }
    true
}

pub fn sites(m: &Map, a: &Args) -> Option<Sites> {
    let mut list = vec![];
    let min_area = a.f("min_area").unwrap_or(0.0);
    let shape = match a.name {
        "wall" => {
            let need_side = a.need_tags || a.when.is_some_and(|w| w.contains_key("side"));
            let mut st_idx: Option<SegIndex> = None;
            for (bi, b) in m.buildings.iter().enumerate() {
                if !building_matches(a, b) {
                    continue;
                }
                let r = outer(b);
                if r.len() < 4 || ring_area(&r) < min_area {
                    continue;
                }
                let st = if need_side {
                    let idx = st_idx.get_or_insert_with(|| street_index(m));
                    to_street(m, idx, centroid(&r))
                } else {
                    None
                };
                for (q, n, edge, along) in crate::common::ring_walk(&r, a.step, a.step * 0.5) {
                    let s_name = side(n, st);
                    if need_side && !a.allows("side", s_name) {
                        continue;
                    }
                    let mut s = Site::new(gx::add(q, gx::mul(n, a.offset)), n, bi, a.step);
                    if a.need_tags || a.when.is_some() {
                        s = tags(s, b).tag("side", s_name);
                    }
                    s.host = Host::Wall { building: bi, edge, along };
                    list.push(s);
                }
            }
            Shape::Line
        }
        "building_corner" => {
            let need_side = a.need_tags || a.when.is_some_and(|w| w.contains_key("side"));
            let mut st_idx: Option<SegIndex> = None;
            for (bi, b) in m.buildings.iter().enumerate() {
                if !building_matches(a, b) {
                    continue;
                }
                let r = outer(b);
                if r.len() < 4 || ring_area(&r) < min_area {
                    continue;
                }
                let ccw = r.windows(2).map(|w| gx::cross(w[0], w[1])).sum::<f64>() > 0.0;
                let ridge = p(b.roof_dir);
                let st = if need_side {
                    let idx = st_idx.get_or_insert_with(|| street_index(m));
                    to_street(m, idx, centroid(&r))
                } else {
                    None
                };
                let n = r.len() - 1;
                for k in 0..n {
                    let (prev, v, next) = (r[(k + n - 1) % n], r[k], r[k + 1]);
                    let (u0, u1) = (gx::norm(gx::sub(v, prev)), gx::norm(gx::sub(next, v)));
                    let turn = gx::cross(u0, u1);
                    // convex corners only: the ring turns the way it winds
                    if (turn > 0.0) != ccw {
                        continue;
                    }
                    let out = gx::norm(gx::sub(u0, u1));
                    let eave = [u0, u1].iter().any(|u| gx::dot(*u, ridge).abs() > 0.5) && b.roof != "flat";
                    let eave_str = if eave { "yes" } else { "no" };
                    let s_name = side(out, st);
                    if !a.allows("eave", eave_str) || (need_side && !a.allows("side", s_name)) {
                        continue;
                    }
                    let mut s = Site::new(gx::add(v, gx::mul(out, a.offset)), out, bi, 1.0);
                    if a.need_tags || a.when.is_some() {
                        s = tags(s, b).tag("eave", eave_str).tag("side", s_name);
                    }
                    s.host = Host::Wall { building: bi, edge: k, along: 0.0 };
                    s.z = b.eave;
                    list.push(s);
                }
            }
            Shape::Point
        }
        "door" => {
            for (bi, b) in m.buildings.iter().enumerate() {
                if !building_matches(a, b) {
                    continue;
                }
                let r = outer(b);
                for dr in &b.doors {
                    if !a.allows("kind", &dr.kind) {
                        continue;
                    }
                    let (q, n) = (p(dr.p), p(dr.dir));
                    let (_, _, edge) = if r.len() >= 2 { gx::line_closest(q, &r) } else { (q, 0.0, 0) };
                    let along = if r.len() >= 2 { gx::dist(r[edge], q) } else { 0.0 };
                    let mut s = Site::new(gx::add(q, gx::mul(n, a.offset)), n, bi, 1.0);
                    if a.need_tags || a.when.is_some() {
                        s = tags(s, b).tag("kind", dr.kind.clone()).tag("units", b.units.map(|u| u.to_string()).unwrap_or_default());
                    }
                    s.host = Host::Wall { building: bi, edge, along };
                    list.push(s);
                }
            }
            Shape::Point
        }
        "roof" => {
            for (bi, b) in m.buildings.iter().enumerate() {
                if !building_matches(a, b) {
                    continue;
                }
                let r = outer(b);
                if r.len() < 4 || ring_area(&r) < min_area {
                    continue;
                }
                let mut s = Site::new(centroid(&r), p(b.roof_dir), bi, 1.0);
                if a.need_tags || a.when.is_some() {
                    s = tags(s, b);
                }
                s.z = b.ridge.max(b.eave);
                s.host = Host::Building(bi);
                list.push(s);
            }
            Shape::Point
        }
        _ => return None,
    };
    Some(Sites { shape, list })
}
