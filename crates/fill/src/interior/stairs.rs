//! Stairs and hatches between levels (part of fill/interior/connect). A stair climbs from a level to
//! the next where their halls overlap most (where no halls overlap, where any rooms but bathrooms
//! do): a straight flight when it fits with a landing at its foot, else two flights side by side
//! turning on a landing. Risers and treads from a stair code; a top storey under an attic gets a
//! hatch. A stair that fits nowhere is a reported gap, never dropped silently.

use geo::{Area, BooleanOps, Contains, InteriorPoint, MultiPolygon, Polygon};
use map::gx::{self, P};
use map::layers::{Interior, Level, Stair};
use map::schema::Pt;
use serde::Deserialize;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Def {
    pub max_rise: f64,
    pub min_going: f64,
    pub width: f64,
    pub hatch: [f64; 2],
}

/// the risers on a climb of `dz`, each one's height, and the run of its treads
pub fn climb(dz: f64, d: &Def) -> (usize, f64, f64) {
    let n = ((dz / d.max_rise).ceil() as usize).max(1);
    (n, dz / n as f64, (n - 1) as f64 * d.min_going)
}

/// the length of the hall a straight stair of this climb needs: its run and a landing at its foot
pub fn hall_len(dz: f64, d: &Def) -> f64 {
    climb(dz, d).2 + d.width
}

fn rect(c: P, u: P, len: f64, wid: f64) -> Polygon {
    let v = gx::perp(u);
    let (a, b) = (gx::mul(u, len / 2.0), gx::mul(v, wid / 2.0));
    gx::poly(vec![gx::sub(gx::sub(c, a), b), gx::sub(gx::add(c, a), b), gx::add(gx::add(c, a), b), gx::add(gx::sub(c, a), b), gx::sub(gx::sub(c, a), b)])
}

fn pt(p: P) -> Pt {
    [p.x, p.y]
}

/// the plan a stair covers: its flights and landings
pub fn footprint(s: &Stair) -> MultiPolygon {
    let mut path = vec![s.from];
    path.extend(s.via.iter().copied());
    path.push(s.to);
    let parts: Vec<Polygon> = path
        .windows(2)
        .filter_map(|w| {
            let (a, b) = (P { x: w[0][0], y: w[0][1] }, P { x: w[1][0], y: w[1][1] });
            let l = gx::dist(a, b);
            (l > 0.0).then(|| rect(gx::mul(gx::add(a, b), 0.5), gx::norm(gx::sub(b, a)), l, s.width))
        })
        .collect();
    gx::union_polys(&parts)
}

/// a stair of `dz` inside `region`, leaving a way `pass` wide beside it: straight, else turning
/// once; steps along the region's long axis every `step` m
fn fit(region: &MultiPolygon, dz: f64, d: &Def, step: f64, pass: f64) -> Option<(Pt, Vec<Pt>, Pt)> {
    let (n, _, run) = climb(dz, d);
    let w = d.width;
    let mut parts: Vec<&Polygon> = region.0.iter().collect();
    parts.sort_by(|a, b| b.unsigned_area().total_cmp(&a.unsigned_area()));
    for part in parts {
        let Some((c, u, hl, hw)) = gx::obb(&gx::mp(part.clone())) else { continue };
        // the rooms' corners are rounded to the map's decimals: the region's sides may lie that
        // far inside its rectangle, so the stair keeps that far off them
        let tol = 2.0 / map::units::decimal_scale(gx::gd().decimals);
        let (hl, hw) = (hl - tol, hw - tol);
        let v = gx::perp(u);
        let inside = |p: &Polygon| part.contains(p);
        // straight: the flight and a landing at its foot, against either long side, either way up
        let len = run + w;
        let flight2 = (n.div_ceil(2) - 1) as f64 * d.min_going;
        let len2 = flight2 + 2.0 * w;
        for (l, wid, turn) in [(len, w, false), (len2, 2.0 * w, true)] {
            // a hall keeps a way past the stair as wide as a door
            if l > 2.0 * hl || wid + pass > 2.0 * hw {
                continue;
            }
            let mut s = -hl + l / 2.0;
            while s <= hl - l / 2.0 {
                for side in [-1.0, 1.0] {
                    let ctr = gx::add(gx::add(c, gx::mul(u, s)), gx::mul(v, side * (hw - wid / 2.0)));
                    if !inside(&rect(ctr, u, l, wid)) {
                        continue;
                    }
                    for dir in [-1.0, 1.0] {
                        let du = gx::mul(u, dir);
                        let back = gx::sub(ctr, gx::mul(du, l / 2.0));
                        if !turn {
                            // foot after the landing, head at the far end
                            let from = gx::add(back, gx::mul(du, w));
                            return Some((pt(from), vec![], pt(gx::add(back, gx::mul(du, l)))));
                        }
                        // first flight up one half, a landing across the far end, back down the other
                        let half = gx::mul(v, w / 2.0);
                        let from = gx::add(gx::add(back, gx::mul(du, w)), half);
                        let far = gx::add(back, gx::mul(du, l - w / 2.0));
                        let via = vec![pt(gx::add(far, half)), pt(gx::sub(far, half))];
                        return Some((pt(from), via, pt(gx::sub(gx::add(back, gx::mul(du, w)), half))));
                    }
                }
                s += step;
            }
        }
    }
    None
}

fn polys(l: &Level, keep: impl Fn(&map::layers::Room) -> bool) -> MultiPolygon {
    gx::union_all(&l.rooms.iter().filter(|r| keep(r)).map(|r| gx::poly_of(&r.rings)).collect::<Vec<_>>())
}

/// stairs and hatches for one building's levels; returns how many climbs found no room
pub fn place(it: &mut Interior, d: &Def, hall: &str, step: f64, pass: f64, filled_by: &str) -> usize {
    let mut gaps = 0;
    for lo in 0..it.levels.len().saturating_sub(1) {
        let hi = lo + 1;
        let (a, b) = (&it.levels[lo], &it.levels[hi]);
        let dz = b.z - a.z;
        if a.kind == "crawlspace" {
            continue;
        }
        if b.kind == "attic" {
            // a hatch in the top storey's hall (else any room but a bathroom) under each attic
            // polygon part, using the overlap polygon's interior point so inset attics are found
            let attic = gx::poly_of(&b.outline);
            let mut hatches: Vec<Pt> = vec![];
            for part in &attic.0 {
                let part_mp = gx::mp(part.clone());
                let under = |k: &str| -> Option<Pt> {
                    a.rooms.iter().filter(|r| (k.is_empty() && r.kind != "bathroom") || r.kind == k).find_map(|r| {
                        let overlap = gx::inter(&gx::poly_of(&r.rings), &part_mp);
                        let p = overlap.interior_point()?;
                        Some([p.x(), p.y()])
                    })
                };
                if let Some(p) = under(hall).or_else(|| under("")) {
                    hatches.push(p);
                }
            }
            for p in hatches {
                let s = Stair { from: p, to: p, width: d.hatch[0], to_level: hi, kind: "hatch".into(), filled_by: filled_by.into(), ..Default::default() };
                it.levels[lo].stairs.push(s);
            }
            continue;
        }
        let has_shared = |l: &Level| l.rooms.iter().any(|r| r.unit.is_none()) && l.rooms.iter().any(|r| r.unit.is_some());
        let shared_halls = |l: &Level| {
            if l.kind == "basement" {
                polys(l, |_| true)
            } else if has_shared(l) {
                polys(l, |r| r.unit.is_none() && r.kind == hall)
            } else {
                polys(l, |r| r.kind == hall)
            }
        };
        let shared_rooms = |l: &Level| {
            if l.kind == "basement" {
                polys(l, |_| true)
            } else if has_shared(l) {
                polys(l, |r| r.unit.is_none() && r.kind != "bathroom")
            } else {
                polys(l, |r| r.kind != "bathroom")
            }
        };
        let halls = |l: &Level| if l.kind == "basement" { polys(l, |_| true) } else { polys(l, |r| r.kind == hall) };
        let rooms = |l: &Level| polys(l, |r| r.kind != "bathroom");
        // a flight up to each part of the upper floor (a wing over its own part of the floor below
        // gets its own stair): on multi-dwelling storeys, keep stairs in shared halls/rooms so a
        // building's staircase never lands inside a private dwelling. Compute coarser fallback
        // tiers lazily since most buildings fit in tier 1 (`sh`).
        let parts = gx::poly_of(&b.outline);
        let multi_part = parts.0.len() > 1;
        let split_shared = has_shared(a) || has_shared(b);
        let mut sh_cache: Option<MultiPolygon> = None;
        let mut sr_cache: Option<MultiPolygon> = None;
        let mut hh_cache: Option<MultiPolygon> = None;
        let mut rr_cache: Option<MultiPolygon> = None;
        let mut climbs = vec![];
        for part_poly in &parts.0 {
            let part = multi_part.then(|| gx::mp(part_poly.clone()));
            let fit_in = |m: &MultiPolygon, p_pass: f64| -> Option<(Pt, Vec<Pt>, Pt)> {
                match &part {
                    Some(p) => fit(&gx::inter(m, p), dz, d, step, p_pass),
                    None => fit(m, dz, d, step, p_pass),
                }
            };
            let sh = sh_cache.get_or_insert_with(|| gx::clean(shared_halls(a).intersection(&shared_halls(b))));
            let mut found = fit_in(sh, pass);
            if found.is_none() {
                let sr = sr_cache.get_or_insert_with(|| gx::clean(shared_rooms(a).intersection(&shared_rooms(b))));
                found = fit_in(sr, pass)
                    .or_else(|| fit_in(sh, 0.0))
                    .or_else(|| fit_in(sr, 0.0));
                if found.is_none() && split_shared {
                    let hh = hh_cache.get_or_insert_with(|| gx::clean(halls(a).intersection(&halls(b))));
                    found = fit_in(hh, pass);
                    if found.is_none() {
                        let rr = rr_cache.get_or_insert_with(|| gx::clean(rooms(a).intersection(&rooms(b))));
                        found = fit_in(rr, pass)
                            .or_else(|| fit_in(hh, 0.0))
                            .or_else(|| fit_in(rr, 0.0));
                    }
                }
            }
            match found {
                Some((from, via, to)) => climbs.push((from, via, to)),
                None => gaps += 1,
            }
        }
        for (from, via, to) in climbs {
            let (n, rise, _) = climb(dz, d);
            let s = Stair { from, to, via, width: d.width, to_level: hi, kind: "stair".into(), rise, risers: n, filled_by: filled_by.into() };
            it.levels[lo].stairs.push(s);
        }
    }
    gaps
}
