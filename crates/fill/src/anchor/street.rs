//! Street anchors: `street_edge` (along each side, on the kerb, the kit line or the back of the
//! walk), `corner` (where the kerbs of two arms of a junction meet), `junction` (its centre),
//! `dead_end`, `crossing` (each end of a crosswalk), `kerb_low` (the sag of each kerb run in the
//! terrain), `lane_start` (a cycle lane just past each junction, `after` m beyond the crossing
//! carriageway). Values in `defs/fill/anchor.toml`.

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
    /// kit line: how far (m) into a walk from the kerb face furniture stands, when there is no verge
    pub kit_into_walk: f64,
    /// and how far (m) off the carriageway's edge where there is no walk and no verge
    pub kit_off_edge: f64,
    /// a street end this close (m) to the map's edge is cut by the map, not a dead end
    pub edge_margin: f64,
    /// arms meeting at a smaller angle than this sine make a long gore, not a corner
    pub corner_min_sine: f64,
    /// a kerb's lowest point closer than this many terrain cells to the run's end is the end's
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

/// the kit line's distance from the centre line on one side
pub fn kit(st: &Street, side: usize) -> f64 {
    let d = def();
    let h = st.half[side];
    if st.verge[side] > 0.0 {
        h + st.verge[side] * 0.5
    } else if st.sidewalk[side] > 0.0 {
        h + d.kit_into_walk
    } else {
        h + d.kit_off_edge
    }
}

/// a point `off` metres to one side of the line at distance s, and the outward normal
fn beside(l: &[P], s: f64, side: usize, off: f64) -> (P, P, P) {
    let (q, u) = gx::along(l, s);
    let n = if side == 0 { gx::perp(u) } else { gx::mul(gx::perp(u), -1.0) };
    (gx::add(q, gx::mul(n, off)), n, u)
}

/// every vertex where streets meet: key -> (point, arms (street, unit direction away))
pub fn junctions(m: &Map) -> Vec<(P, Vec<(usize, P, usize)>)> {
    let mut at: BTreeMap<String, (P, Vec<(usize, P, usize)>)> = BTreeMap::new();
    for (i, s) in m.streets.iter().enumerate() {
        let l = line(&s.line);
        for k in 0..l.len() {
            let e = at.entry(format!("{:?}", s.line[k])).or_insert((l[k], vec![]));
            if k > 0 {
                // the arm runs against the line's direction: its left kerb is the line's right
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
            for (i, st) in m.streets.iter().enumerate() {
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
                            // a wheel track: the middle of the lane on that side
                            "wheel" => st.half[side] * 0.5,
                            "back" => st.half[side] + st.verge[side] + st.sidewalk[side],
                            _ => kit(st, side),
                        } + a.offset;
                        let (q, n, _) = beside(&l, s, side, off);
                        list.push(tags(Site::new(q, n, i, a.step), st, side));
                    }
                    k += 1;
                    s += a.step;
                }
            }
            Shape::Line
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
                    // arm 2 lies to arm 1's left; arm 1 to arm 2's right
                    let h1 = m.streets[s1].half[left1] + a.offset;
                    let h2 = m.streets[s2].half[1 - left2] + a.offset;
                    let q = gx::add(v, gx::add(gx::mul(u1, h2 / sine), gx::mul(u2, h1 / sine)));
                    let st = &m.streets[s1];
                    let named = !st.name.is_empty() && !m.streets[s2].name.is_empty();
                    // face along arm 1 (the governed minor arm for stop/yield signs), not the corner bisector
                    let s = Site::new(q, u1, j, 1.0)
                        .tag("class", st.class.clone())
                        .tag("other_class", m.streets[s2].class.clone())
                        .tag("named", if named { "yes" } else { "no" })
                        .tag("walk", if st.sidewalk[left1] > 0.0 { "yes" } else { "no" })
                        .tag("arms", arms.len().to_string())
                        .tag("text", format!("{}|{}", st.name, m.streets[s2].name))
                        // the junction's first corner between named arms (counterclockwise from east)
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
                    // `min_length`: only dead ends longer than this (m) from their street's other end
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
            // a sag: the lowest point of a street side's kerb, when it lies inside the run (farther
            // than `low_window_cells` terrain cells from both ends); a run lowest at an end drains
            // to the street it meets there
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
                // past the widest crossing carriageway
                let beyond = arms.iter().map(|x| m.streets[x.0].half[0].max(m.streets[x.0].half[1])).fold(0.0, f64::max);
                for (si, u, left) in arms {
                    let st = &m.streets[si];
                    // the side traffic leaves the junction on: the right of the arm for a two-way street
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
