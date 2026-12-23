use super::{Args, Shape, Site, Sites};
use crate::common::line;
use map::defs;
use map::gx::{self, P};
use map::schema::{Map, Street};
use serde::Deserialize;
use std::collections::BTreeMap;
use std::sync::OnceLock;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Def {
    pub kit_into_walk: f64,
    pub kit_off_edge: f64,
    pub edge_margin: f64,
    pub corner_min_sine: f64,
    pub low_window_cells: f64,
}

static D: OnceLock<Def> = OnceLock::new();
pub fn def() -> &'static Def {
    defs::once(&D, "fill/anchor")
}

fn tags(s: Site, st: &Street, side: usize) -> Site {
    let walk = st.sidewalk[side] > 0.0;
    s.tag("class", st.class.clone()).tag("side", side.to_string()).tag("walk", if walk { "yes" } else { "no" }).tag("named", if st.name.is_empty() { "no" } else { "yes" }).tag("oneway", if st.oneway { "yes" } else { "no" }).tag("smoothness", st.attrs.get("smoothness").cloned().unwrap_or_default())
}

pub fn kit(st: &Street, side: usize) -> f64 {
    let d = def();
    let h = st.half[side];
    if st.verge[side] > 0.0 {
        h + st.verge[side] * 0.5
    } else if st.sidewalk[side] > 0.0 {
        h + (st.sidewalk[side] * 0.45).clamp(0.22, d.kit_into_walk)
    } else {
        h + d.kit_off_edge
    }
}

fn beside(l: &[P], s: f64, side: usize, off: f64) -> (P, P, P) {
    let (q, u) = gx::along(l, s);
    let n = if side == 0 { gx::perp(u) } else { gx::mul(gx::perp(u), -1.0) };
    (gx::add(q, gx::mul(n, off)), n, u)
}

pub fn junctions(m: &Map) -> Vec<(P, Vec<(usize, P, usize)>)> {
    let mut at: BTreeMap<String, (P, Vec<(usize, P, usize)>)> = BTreeMap::new();
    for (i, s) in m.streets.iter().enumerate() {
        let l = line(&s.line);
        for k in 0..l.len() {
            let e = at.entry(format!("{:?}", s.line[k])).or_insert((l[k], vec![]));
            if k > 0 {
                e.1.push((i, gx::norm(gx::sub(l[k - 1], l[k])), 1));
            }
            if k + 1 < l.len() {
                e.1.push((i, gx::norm(gx::sub(l[k + 1], l[k])), 0));
            }
        }
    }
    at.into_values().filter(|(_, a)| a.len() >= 3).collect()
}

pub fn sites(m: &Map, a: &Args) -> Option<Sites> {
    let d = def();
    let mut list = vec![];
    let shape = match a.name {
        "street_edge" => {
            let which = a.s("line").unwrap_or("kit");
            let side_opt = a.s("side").unwrap_or("both");
            let jpts: Vec<P> = if matches!(which, "kit" | "back") {
                junctions(m).into_iter().map(|(v, _)| v).collect()
            } else {
                vec![]
            };
            for (i, st) in m.streets.iter().enumerate() {
                if st.context {
                    continue;
                }
                let l = line(&st.line);
                let len = gx::length(&l);
                let mut k = 0usize;
                let mut s = a.step * 0.5;
                while s < len && a.step > 0.0 {
                    for side in [0, 1] {
                        let keep = match side_opt {
                            "alternate" => k % 2 == side,
                            "left" => side == 0,
                            "right" => side == 1,
                            _ => true,
                        };
                        if !keep {
                            continue;
                        }
                        let off = match which {
                            "kerb" => st.half[side],
                            "wheel" => st.half[side] * 0.5,
                            "back" => st.half[side] + st.verge[side] + st.sidewalk[side],
                            _ => kit(st, side),
                        } + a.offset;
                        let (q, n, _) = beside(&l, s, side, off);
                        if !jpts.is_empty() && jpts.iter().any(|jv| gx::dist(*jv, q) < st.half[side] + 3.5) {
                            continue;
                        }
                        list.push(tags(Site::new(q, n, i, a.step), st, side));
                    }
                    k += 1;
                    s += a.step;
                }
            }
            Shape::Line
        }
        "kerb_parking" => {
            let base_stall = a.f("stall").unwrap_or(6.0);
            let keep_right = m.meta.driving_side != "left";
            let jpts: Vec<P> = junctions(m).into_iter().map(|(v, _)| v).collect();
            let crossings: Vec<Vec<P>> = m.markings.iter().filter(|mk| mk.kind.contains("cross") && mk.line.len() >= 2).map(|mk| line(&mk.line)).collect();
            let islands: Vec<P> = m.surfaces.iter().filter(|s| s.kind == "island").flat_map(|s| s.rings.iter()).filter_map(|r| {
                let l = line(r);
                (!l.is_empty()).then(|| crate::common::centroid(&l))
            }).collect();
            let drives: Vec<geo::MultiPolygon> = m.surfaces.iter().filter(|s| s.kind == "driveway").map(|s| gx::poly_of(&s.rings)).collect();
            let bus_stops: Vec<P> = m.props.iter().filter(|p| matches!(p.kind.as_str(), "bus_stop" | "shelter")).map(|p| crate::common::p(p.p)).collect();
            let hydrants: Vec<P> = m.props.iter().filter(|p| p.kind == "fire_hydrant").map(|p| crate::common::p(p.p)).collect();
            let shop_pts: Vec<P> = m.buildings.iter().filter(|b| b.shop).filter_map(|b| {
                let r = crate::common::outer(b);
                (!r.is_empty()).then(|| crate::common::centroid(&r))
            }).collect();
            let first = if keep_right { 1usize } else { 0usize };
            for (i, st) in m.streets.iter().enumerate() {
                if st.context || st.bridge || st.lanes == 0 || st.line.len() < 2 || st.parking_regime.as_deref() == Some("none") {
                    continue;
                }
                let l = line(&st.line);
                let len = gx::length(&l);
                if len < base_stall {
                    continue;
                }
                let width = st.half[0] + st.half[1];
                let res_cls = matches!(st.class.as_str(), "residential" | "living_street" | "unclassified");
                let town_cls = matches!(st.class.as_str(), "tertiary" | "secondary" | "primary");
                let no_park_cls = matches!(st.class.as_str(), "motorway" | "motorway_link" | "trunk" | "trunk_link" | "footway" | "path" | "cycleway" | "steps" | "pedestrian" | "track");
                let regime_ok = matches!(st.parking_regime.as_deref(), Some("parallel_unmarked" | "parallel_marked" | "angled_bay"));
                for side in [0usize, 1usize] {
                    let pos = st.parking[side].position.as_str();
                    if pos == "no" {
                        continue;
                    }
                    let stated = matches!(pos, "lane" | "street_side" | "on_kerb" | "half_on_kerb");
                    if !stated && no_park_cls {
                        continue;
                    }
                    let cyc_tag = st.cycleway.get(side + 1).filter(|c| !c.is_empty()).or(st.cycleway.first()).map(String::as_str);
                    if !stated && matches!(cyc_tag, Some("lane" | "track")) && st.half[side] - st.cycleway_width[side] < 2.8 {
                        continue;
                    }
                    let rank = if side == first { 1 } else { 2 };
                    let fit_res = if width >= 8.2 { 2 } else if width >= 6.0 { 1 } else { 0 };
                    let fit_reg = if width >= 7.8 { 2 } else if width >= 5.5 { 1 } else { 0 };
                    let allow_reg = pos.is_empty() && regime_ok && st.half[side] >= 2.75 && fit_reg >= rank;
                    let allow_res = pos.is_empty() && res_cls && st.half[side] >= 3.0 && fit_res >= rank;
                    let allow_town = pos.is_empty() && town_cls && st.half[side] >= 3.2;
                    if !(stated || allow_reg || allow_res || allow_town) {
                        continue;
                    }
                    let walk_total = st.verge[side] + st.sidewalk[side];
                    let (off, perp_orient) = match pos {
                        "on_kerb" if walk_total >= 2.2 => (st.half[side] + 0.95, false),
                        "half_on_kerb" if walk_total >= 1.2 => (st.half[side] - 0.35, false),
                        _ => {
                            if st.half[side] < 2.25 {
                                continue;
                            }
                            let is_perp = st.parking[side].orientation == "perpendicular" && pos == "street_side" && st.half[side] >= 4.2;
                            ((st.half[side] - if is_perp { 2.4 } else { 1.05 }).max(1.05), is_perp)
                        }
                    };
                    let stall = if perp_orient { 2.8 } else { base_stall };
                    let j_clear = (st.half[side] + 5.0).max(8.5);
                    let mut s = stall * 0.5;
                    while s + stall * 0.5 <= len {
                        let (q, n, u) = beside(&l, s, side, off);
                        let near_shop = shop_pts.iter().any(|sp| {
                            let d = gx::dist(*sp, q);
                            d < 26.0 && gx::dot(gx::sub(*sp, q), n) > 0.0
                        });
                        if allow_town && !stated && !allow_reg && !near_shop {
                            s += stall;
                            continue;
                        }
                        if jpts.iter().any(|jv| gx::dist(*jv, q) < j_clear)
                            || islands.iter().any(|iv| gx::dist(*iv, q) < 12.0)
                            || crossings.iter().any(|cl| gx::line_dist(q, cl) < 6.5)
                            || bus_stops.iter().any(|bp| gx::dist(*bp, q) < 8.0)
                            || hydrants.iter().any(|hp| gx::dist(*hp, q) < 3.5)
                        {
                            s += stall;
                            continue;
                        }
                        let kerb_probe = gx::add(q, gx::mul(n, (st.half[side] - off + 0.6).max(0.5)));
                        let behind = gx::add(q, gx::mul(n, 2.2 + st.verge[side] + st.sidewalk[side]));
                        if drives.iter().any(|d| geo::Contains::contains(d, &geo::Point(kerb_probe)) || geo::Contains::contains(d, &geo::Point(behind))) {
                            s += stall;
                            continue;
                        }
                        let heading = if perp_orient {
                            n
                        } else if !st.oneway && (side == 0) == keep_right {
                            gx::mul(u, -1.0)
                        } else {
                            u
                        };
                        let use_tag = if near_shop { "commercial" } else { "residential" };
                        let mut site = tags(Site::new(q, heading, i, 1.0), st, side)
                            .tag("use", use_tag)
                            .tag("parking_pos", if pos.is_empty() { "lane" } else { pos });
                        if let Some(pr) = st.parking_regime.as_deref() {
                            site = site.tag("parking_regime", pr);
                        }
                        list.push(site);
                        s += stall;
                    }
                }
            }
            Shape::Point
        }
        "corner" | "junction" => {
            for (j, (v, mut arms)) in junctions(m).into_iter().enumerate() {
                if a.name == "junction" {
                    let classes: Vec<&str> = arms.iter().map(|x| m.streets[x.0].class.as_str()).collect();
                    let mut s = Site::new(v, P { x: 1.0, y: 0.0 }, j, 1.0).tag("arms", arms.len().to_string());
                    s = s.tag("class", classes.first().copied().unwrap_or(""));
                    list.push(s);
                    continue;
                }
                arms.sort_by(|x, y| x.1.y.atan2(x.1.x).total_cmp(&y.1.y.atan2(y.1.x)));
                let mut first = true;
                for k in 0..arms.len() {
                    let (s1, u1, left1) = arms[k];
                    let (s2, u2, left2) = arms[(k + 1) % arms.len()];
                    let sine = gx::cross(u1, u2);
                    if sine < d.corner_min_sine {
                        continue;
                    }
                    let h1 = m.streets[s1].half[left1] + a.offset;
                    let h2 = m.streets[s2].half[1 - left2] + a.offset;
                    let q = gx::add(v, gx::add(gx::mul(u1, h2 / sine), gx::mul(u2, h1 / sine)));
                    let st = &m.streets[s1];
                    let named = !st.name.is_empty() && !m.streets[s2].name.is_empty();
                    let s = Site::new(q, u1, j, 1.0)
                        .tag("class", st.class.clone())
                        .tag("other_class", m.streets[s2].class.clone())
                        .tag("named", if named { "yes" } else { "no" })
                        .tag("walk", if st.sidewalk[left1] > 0.0 { "yes" } else { "no" })
                        .tag("arms", arms.len().to_string())
                        .tag("text", format!("{}|{}", st.name, m.streets[s2].name))
                        .tag("first_named", if first && named { "yes" } else { "no" });
                    first &= !named;
                    list.push(s);
                }
            }
            Shape::Point
        }
        "dead_end" => {
            let js: Vec<P> = junctions(m).into_iter().map(|x| x.0).collect();
            let lim = m.meta.half_size - d.edge_margin;
            for (i, st) in m.streets.iter().enumerate() {
                let l = line(&st.line);
                if l.len() < 2 {
                    continue;
                }
                for (end, prev) in [(l[0], l[1]), (l[l.len() - 1], l[l.len() - 2])] {
                    let joined = js.iter().any(|q| gx::dist(*q, end) < gx::gd().eps_len);
                    if joined || end.x.abs() > lim || end.y.abs() > lim || gx::length(&l) < a.f("min_length").unwrap_or(0.0) {
                        continue;
                    }
                    list.push(tags(Site::new(end, gx::norm(gx::sub(end, prev)), i, 1.0), st, 0));
                }
            }
            Shape::Point
        }
        "crossing" => {
            for (i, mk) in m.markings.iter().enumerate().filter(|(_, mk)| mk.kind == a.s("marking").unwrap_or("crosswalk") && mk.line.len() >= 2) {
                let l = line(&mk.line);
                let (a0, a1) = (l[0], l[l.len() - 1]);
                let u = gx::norm(gx::sub(a1, a0));
                list.push(Site::new(gx::sub(a0, gx::mul(u, a.offset)), gx::mul(u, -1.0), i, 1.0));
                list.push(Site::new(gx::add(a1, gx::mul(u, a.offset)), u, i, 1.0));
            }
            Shape::Point
        }
        "kerb_low" => {
            let Some(t) = &m.terrain else { return Some(Sites { shape: Shape::Point, list }) };
            let step = a.step.max(gx::gd().eps_len);
            let keep_off = d.low_window_cells * t.cell;
            for (i, st) in m.streets.iter().enumerate() {
                let l = line(&st.line);
                let len = gx::length(&l);
                let n = (len / step).floor() as usize;
                for side in [0, 1] {
                    let low = (1..n)
                        .map(|k| {
                            let s = k as f64 * step;
                            let (q, nn, _) = beside(&l, s, side, st.half[side] + a.offset);
                            (q, nn, t.at([q.x, q.y]), s)
                        })
                        .min_by(|x, y| x.2.total_cmp(&y.2));
                    if let Some((q, nn, _, s)) = low.filter(|x| x.3 > keep_off && x.3 < len - keep_off) {
                        list.push(tags(Site::new(q, nn, i, 1.0), st, side).tag("along", s.to_string()));
                    }
                }
            }
            Shape::Point
        }
        "lane_start" => {
            for (j, (v, arms)) in junctions(m).into_iter().enumerate() {
                let beyond = arms.iter().map(|x| m.streets[x.0].half[0].max(m.streets[x.0].half[1])).fold(0.0, f64::max);
                for (si, u, left) in arms {
                    let st = &m.streets[si];
                    let side = if left == 0 { 1 } else { 0 };
                    let tag = st.cycleway.get(side + 1).filter(|c| !c.is_empty()).or(st.cycleway.first());
                    if tag.is_none_or(|c| c != a.s("lane").unwrap_or("lane")) {
                        continue;
                    }
                    let q = gx::add(v, gx::mul(u, beyond + a.f("after").unwrap_or(0.0)));
                    let n = if left == 0 { gx::mul(gx::perp(u), -1.0) } else { gx::perp(u) };
                    let lane = st.cycleway_width[side].max(0.0);
                    let at = gx::add(q, gx::mul(n, st.half[side] - lane * 0.5 - a.offset));
                    list.push(tags(Site::new(at, u, j, 1.0), st, side));
                }
            }
            Shape::Point
        }
        _ => return None,
    };
    Some(Sites { shape, list })
}
