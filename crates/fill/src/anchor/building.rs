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

fn building_category(b: &Building) -> &str {
    b.business
        .iter()
        .find(|x| matches!(x.category.as_str(), "cafe" | "restaurant" | "bar" | "pub" | "fast_food" | "ice_cream"))
        .or_else(|| b.business.first())
        .map(|x| x.category.as_str())
        .unwrap_or("")
}

fn tags(s: Site, b: &Building) -> Site {
    let category = building_category(b).to_string();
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
    let category = building_category(b);
    let basement = match b.levels_underground { Some(l) if l > 0.0 => "yes", Some(_) => "no", None => "" };
    let foundation = b.attrs.get("foundation").map(String::as_str).unwrap_or("");
    let cat_ok = a.allows("category", category) || b.business.iter().any(|x| a.allows("category", &x.category));
    if !a.allows("class", &b.class)
        || !a.allows("roof", &b.roof)
        || !a.allows("wall_material", &b.wall_material)
        || !a.allows("use", &b.use_)
        || !a.allows("shop", if b.shop { "yes" } else { "no" })
        || !cat_ok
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
                    let door_dir = b
                        .doors
                        .iter()
                        .find(|dr| matches!(dr.kind.as_str(), "shop" | "front" | "main" | "entrance" | "yes" | "home"))
                        .map(|dr| gx::norm(p(dr.dir)));
                    door_dir.or_else(|| {
                        let idx = st_idx.get_or_insert_with(|| street_index(m));
                        to_street(m, idx, centroid(&r))
                    })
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
                    let door_dir = b
                        .doors
                        .iter()
                        .find(|dr| matches!(dr.kind.as_str(), "shop" | "front" | "main" | "entrance" | "yes" | "home"))
                        .map(|dr| gx::norm(p(dr.dir)));
                    door_dir.or_else(|| {
                        let idx = st_idx.get_or_insert_with(|| street_index(m));
                        to_street(m, idx, centroid(&r))
                    })
                } else {
                    None
                };
                let n = r.len() - 1;
                for k in 0..n {
                    let (prev, v, next) = (r[(k + n - 1) % n], r[k], r[k + 1]);
                    let (u0, u1) = (gx::norm(gx::sub(v, prev)), gx::norm(gx::sub(next, v)));
                    let turn = gx::cross(u0, u1);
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
            let side_shift = a.f("side").unwrap_or(0.0);
            let side_pad = a.f("side_pad");
            for (bi, b) in m.buildings.iter().enumerate() {
                if !building_matches(a, b) {
                    continue;
                }
                let r = outer(b);
                for dr in &b.doors {
                    if !a.allows("kind", &dr.kind) {
                        continue;
                    }
                    let (mut q, n) = (p(dr.p), p(dr.dir));
                    let shift = side_pad.map(|pad| dr.width * 0.5 + pad).unwrap_or(side_shift);
                    if shift != 0.0 {
                        let lat = gx::perp(n);
                        let cand = gx::add(q, gx::mul(lat, shift));
                        if r.len() < 2 || gx::line_dist(cand, &r) < 0.25 {
                            q = cand;
                        } else {
                            let alt = gx::sub(q, gx::mul(lat, shift));
                            if gx::line_dist(alt, &r) < 0.25 {
                                q = alt;
                            } else {
                                continue;
                            }
                        }
                    }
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
            let is_grid = a.s("grid") == Some("yes");
            let inset = a.f("inset").unwrap_or(2.5);
            let step = a.step.max(2.0);
            for (bi, b) in m.buildings.iter().enumerate() {
                if !building_matches(a, b) {
                    continue;
                }
                let r = outer(b);
                if r.len() < 4 || ring_area(&r) < min_area {
                    continue;
                }
                let z = b.ridge.max(b.eave);
                if is_grid {
                    let Some((ctr, u, hl, hw)) = gx::obb(&gx::poly_of(&b.rings)) else { continue };
                    let v = gx::perp(u);
                    let mut x = -hl + inset + step * 0.5;
                    while x <= hl - inset {
                        let mut y = -hw + inset + step * 0.5;
                        while y <= hw - inset {
                            let q = gx::add(ctr, gx::add(gx::mul(u, x), gx::mul(v, y)));
                            if crate::common::inside(q, &r) && gx::line_dist(q, &r) >= inset {
                                let mut s = Site::new(q, u, bi, step * step);
                                if a.need_tags || a.when.is_some() {
                                    s = tags(s, b);
                                }
                                s.z = z;
                                s.host = Host::Building(bi);
                                list.push(s);
                            }
                            y += step;
                        }
                        x += step;
                    }
                } else {
                    let mut s = Site::new(centroid(&r), p(b.roof_dir), bi, 1.0);
                    if a.need_tags || a.when.is_some() {
                        s = tags(s, b);
                    }
                    s.z = z;
                    s.host = Host::Building(bi);
                    list.push(s);
                }
            }
            if is_grid { Shape::Area } else { Shape::Point }
        }
        _ => return None,
    };
    Some(Sites { shape, list })
}
