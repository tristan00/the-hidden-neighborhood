//! Lot anchors: `frontage` (the middle of each frontage, facing the street), `front_yard` (between
//! the house and the street), `back_yard` (a grid over the lot behind the house; one site a lot
//! with `nth`), `lot_line`
//! (along the lot's edges, inside), `lot_corner` (the back corners).

use super::{Args, Shape, Site, Sites};
use crate::common::{centroid, inside, line, outer};
use map::gx::{self, P};
use map::schema::{Lot, Map};

/// the lot's house (its main building) as an index into the map's buildings
pub fn house(m: &Map, l: &Lot) -> Option<usize> {
    let id = l.house?;
    m.buildings.iter().position(|b| b.id == id)
}

/// the frontage's middle and the unit direction from the lot towards the street
pub fn front(l: &Lot) -> Option<(P, P)> {
    let f = l.frontage.iter().max_by(|a, b| gx::length(&line(a)).total_cmp(&gx::length(&line(b))))?;
    let fl = line(f);
    let (mid, _) = gx::along(&fl, gx::length(&fl) * 0.5);
    let c = centroid(&line(l.rings.first()?));
    Some((mid, gx::norm(gx::sub(mid, c))))
}

fn tags(s: Site, m: &Map, l: &Lot) -> Site {
    let class = house(m, l).map(|h| m.buildings[h].class.clone()).unwrap_or_default();
    s.tag("use", l.land_use.clone()).tag("class", class).tag("house", if l.house.is_some() { "yes" } else { "no" })
}

pub fn sites(m: &Map, a: &Args) -> Option<Sites> {
    let mut list = vec![];
    let shape = match a.name {
        "frontage" | "front_yard" => {
            for (i, l) in m.lots.iter().enumerate() {
                let Some((mid, dir)) = front(l) else { continue };
                let q = if a.name == "frontage" {
                    gx::sub(mid, gx::mul(dir, a.offset))
                } else {
                    let Some(h) = house(m, l) else { continue };
                    let r = outer(&m.buildings[h]);
                    let (w, _, _) = gx::line_closest(mid, &r);
                    gx::add(gx::lerp(w, mid, 0.5), gx::mul(dir, a.offset))
                };
                list.push(tags(Site::new(q, dir, i, 1.0), m, l));
            }
            Shape::Point
        }
        "back_yard" => {
            let step = a.step.max(gx::gd().eps_len);
            for (i, l) in m.lots.iter().enumerate() {
                let Some(r) = l.rings.first().map(|r| line(r)) else { continue };
                let behind = match (front(l), house(m, l)) {
                    (Some((_, dir)), Some(h)) => Some((centroid(&outer(&m.buildings[h])), dir)),
                    _ => None,
                };
                let (lo, hi) = r.iter().fold((r[0], r[0]), |(lo, hi), q| (P { x: lo.x.min(q.x), y: lo.y.min(q.y) }, P { x: hi.x.max(q.x), y: hi.y.max(q.y) }));
                let mut mine = vec![];
                let mut y = lo.y + step * 0.5;
                while y < hi.y {
                    let mut x = lo.x + step * 0.5;
                    while x < hi.x {
                        let q = P { x, y };
                        let back = behind.is_none_or(|(c, dir)| gx::dot(gx::sub(q, c), dir) < 0.0);
                        let in_house = house(m, l).is_some_and(|h| inside(q, &outer(&m.buildings[h])));
                        if back && !in_house && inside(q, &r) && gx::line_dist(q, &r) >= a.offset {
                            let dir = behind.map(|(_, d)| gx::mul(d, -1.0)).unwrap_or(P { x: 0.0, y: 1.0 });
                            mine.push(tags(Site::new(q, dir, i, step * step), m, l));
                        }
                        x += step;
                    }
                    y += step;
                }
                // `nth`: one site a lot, the nth from the house (from the far end when negative)
                match a.f("nth") {
                    Some(k) if !mine.is_empty() => {
                        let from = behind.map(|(c, _)| c).unwrap_or(mine[0].p);
                        mine.sort_by(|x, y| gx::dist(x.p, from).total_cmp(&gx::dist(y.p, from)));
                        let n = mine.len() as i64;
                        let at = (k as i64).rem_euclid(n).min(n - 1) as usize;
                        list.push(mine.swap_remove(at));
                    }
                    Some(_) => {}
                    None => list.extend(mine),
                }
            }
            if a.f("nth").is_some() { Shape::Point } else { Shape::Area }
        }
        "lot_line" => {
            for (i, l) in m.lots.iter().enumerate() {
                let Some(r) = l.rings.first().map(|r| line(r)) else { continue };
                let fr = front(l);
                for (q, n, _, _) in crate::common::ring_walk(&r, a.step, a.step * 0.5) {
                    // the walk's normal points out of the lot: sites stand inside
                    let at = gx::sub(q, gx::mul(n, a.offset));
                    let side = match fr {
                        Some((_, dir)) if gx::dot(n, dir) > 0.5 => "front",
                        Some((_, dir)) if gx::dot(n, dir) < -0.5 => "back",
                        _ => "side",
                    };
                    list.push(tags(Site::new(at, gx::mul(n, -1.0), i, a.step), m, l).tag("side", side));
                }
            }
            Shape::Line
        }
        "lot_corner" => {
            for (i, l) in m.lots.iter().enumerate() {
                let Some(r) = l.rings.first().map(|r| line(r)) else { continue };
                let Some((mid, dir)) = front(l) else { continue };
                let c = centroid(&r);
                // the two vertices farthest behind the frontage
                let mut back: Vec<P> = r.iter().copied().take(r.len().saturating_sub(1)).collect();
                back.sort_by(|x, y| gx::dot(gx::sub(*x, mid), dir).total_cmp(&gx::dot(gx::sub(*y, mid), dir)));
                for v in back.into_iter().take(2) {
                    let inward = gx::norm(gx::sub(c, v));
                    list.push(tags(Site::new(gx::add(v, gx::mul(inward, a.offset)), inward, i, 1.0), m, l));
                }
            }
            Shape::Point
        }
        _ => return None,
    };
    Some(Sites { shape, list })
}
