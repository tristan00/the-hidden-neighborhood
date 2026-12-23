use super::grid::{BLD, CARR, WALK};
use super::scene::{at, pt, pts, Scene};
use super::{Check, Def};
use map::claims::matches;
use map::gx::{self, P};
use geo::{Area, BooleanOps, Contains};
use serde::Deserialize;
use std::collections::BTreeSet;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct StreetsDef {
    pub max_gap: f64,
    pub marking_slack: f64,
    pub crossings: String,
    pub landing: f64,
    pub no_walk_classes: String,
    pub rare_walk_classes: String,
    pub sidewalk_inferred: [String; 2],
    pub driveway: String,
}

pub(crate) fn checks(s: &Scene, d: &Def) -> Vec<Check> {
    vec![on_carriageway(s, d), markings(s, d), crossings(s, d), sidewalk_over(s, d), sidewalk_classes(s, d), driveway_over_sidewalk(s, d), fronted_sides(s, d)]
}

fn on_carriageway(s: &Scene, d: &Def) -> Check {
    let (c, st) = (&d.common, &d.streets);
    let mut k = Check::new("streets run on their carriageway", format!("hard: off its surface for more than {} m", st.max_gap));
    for t in &s.map.streets {
        let l = pts(&t.line);
        let len = gx::length(&l);
        let n = (len / c.sample).ceil().max(1.0) as usize;
        let (mut gap, mut worst, mut any) = (0.0f64, 0.0f64, false);
        for i in 0..=n {
            let (p, _) = gx::along(&l, len * i as f64 / n as f64);
            if !s.inside(p) {
                gap = 0.0;
                continue;
            }
            any = true;
            let on = s.road_surf.contains(&geo::Point(p)) || s.decks.contains(&geo::Point(p));
            gap = if on { 0.0 } else { gap + len / n as f64 };
            worst = worst.max(gap);
        }
        if any {
            k.tested += 1;
            if worst > st.max_gap {
                k.failed.push(format!("street {} {} off its surface for {:.0} m", t.id, t.name, worst));
            }
        }
    }
    k
}

fn markings(s: &Scene, d: &Def) -> Check {
    let (c, st) = (&d.common, &d.streets);
    let mut k = Check::new("markings on the carriageway", format!("hard: any sample more than {} m off a street's carriageway", st.marking_slack));
    let ground: Vec<_> = s.map.streets.iter().zip(&s.strips).filter(|(t, _)| !t.bridge).map(|(_, m)| geo::Buffer::buffer(m, st.marking_slack)).collect();
    let slack = gx::union_all(&ground);
    let bay_ok = gx::union_all(&[slack.clone(), geo::Buffer::buffer(&s.road_surf, st.marking_slack)]);
    for (i, m) in s.map.markings.iter().enumerate().filter(|(_, m)| !matches!(m.kind.as_str(), "pitch_line" | "stall" | "tactile")) {
        let l = pts(&m.line);
        let len = gx::length(&l);
        let n = (len / c.sample).ceil().max(1.0) as usize;
        let area = if m.kind == "parking" { &bay_ok } else { &slack };
        let off = (0..=n).filter(|j| !area.contains(&geo::Point(gx::along(&l, len * *j as f64 / n as f64).0))).count();
        k.tested += 1;
        if off > 0 {
            k.failed.push(format!("{} marking {i} ({}) leaves the carriageway at {off} of {} samples", m.kind, m.color, n + 1));
        }
    }
    k
}

fn crossings(s: &Scene, d: &Def) -> Check {
    let st = &d.streets;
    let mut k = Check::new("crossings land on a walk", format!("hard (inferred crossings) / soft (seen or stated): the {} m landing past an end is not walking surface", st.landing));
    let g = &s.grid;
    for (i, m) in s.map.markings.iter().enumerate().filter(|(_, m)| matches(Some(&m.kind), &st.crossings) && m.line.len() >= 2) {
        let l = pts(&m.line);
        let ends = [(l[0], gx::norm(gx::sub(l[0], l[1]))), (l[l.len() - 1], gx::norm(gx::sub(l[l.len() - 1], l[l.len() - 2])))];
        let mut bad = vec![];
        let mut tested = false;
        for (e, out) in ends {
            let q = gx::add(e, gx::mul(out, st.landing));
            let Some(c) = g.at(q) else { continue };
            tested = true;
            if !g.has(c, WALK) {
                let what = if g.has(c, BLD) { "a building" } else if g.has(c, CARR) { "the carriageway" } else { "ground no one walks on" };
                bad.push(format!("{} lands on {what}", at(q)));
            }
        }
        if !tested {
            continue;
        }
        k.tested += 1;
        if !bad.is_empty() {
            let txt = format!("crossing {i}: {}", bad.join(", "));
            if m.inferred { k.failed.push(txt) } else { k.flagged.push(txt) }
        }
    }
    k
}

fn offset_line(t: &map::schema::Street, side: usize, off: f64, step: f64) -> Vec<P> {
    let l = pts(&t.line);
    let len = gx::length(&l);
    let n = (len / step).ceil().max(1.0) as usize;
    let sign = if side == 0 { 1.0 } else { -1.0 };
    (0..=n).map(|i| gx::along(&l, len * i as f64 / n as f64)).map(|(p, u)| gx::add(p, gx::mul(gx::perp(u), sign * off))).collect()
}

fn sidewalk_over(s: &Scene, d: &Def) -> Check {
    let (c, st) = (&d.common, &d.streets);
    let mut k = Check::new("sidewalks clear of carriageways and buildings", format!("hard (inferred width) / soft (stated): inside another street's carriageway longer than that carriageway's width, or under a building longer than {} m", c.overlap_len));
    let streets = &s.map.streets;
    for (i, side, _) in &s.sidewalks {
        let t = &streets[*i];
        let off = t.half[*side] + t.verge[*side] + t.sidewalk[*side] / 2.0;
        let line = offset_line(t, *side, off, c.sample);
        let (mut run, mut width, mut under, mut worst_under) = (0.0f64, 0.0f64, 0.0f64, 0.0f64);
        let mut over: Option<(usize, f64, P)> = None;
        let mut any = false;
        for q in &line {
            let Some(cell) = s.grid.at(*q) else {
                run = 0.0;
                under = 0.0;
                continue;
            };
            any = true;
            under = if s.grid.has(cell, BLD) { under + c.sample } else { 0.0 };
            worst_under = worst_under.max(under);
            let other = if s.grid.has(cell, CARR) {
                streets.iter().enumerate().find(|(j, o)| *j != *i && !o.bridge && o.lanes > 0 && s.strips[*j].contains(&geo::Point(*q)))
            } else {
                None
            };
            match other {
                Some((j, o)) => {
                    run += c.sample;
                    width = width.max(o.half[0] + o.half[1]);
                    if run > width && over.is_none_or(|(_, r, _)| run > r) {
                        over = Some((j, run, *q));
                    }
                }
                None => {
                    run = 0.0;
                    width = 0.0;
                }
            }
        }
        if !any {
            continue;
        }
        k.tested += 1;
        let inferred = t.inferred.iter().any(|x| *x == st.sidewalk_inferred[*side]);
        let mut push = |txt: String| if inferred { k.failed.push(txt) } else { k.flagged.push(txt) };
        if let Some((j, r, q)) = over {
            push(format!("street {} {} sidewalk {} runs {:.0} m over street {} {}'s carriageway at {}", t.id, t.name, ["left", "right"][*side], r, streets[j].id, streets[j].name, at(q)));
        }
        if worst_under > c.overlap_len {
            push(format!("street {} {} sidewalk {} runs {:.0} m under a building", t.id, t.name, ["left", "right"][*side], worst_under));
        }
    }
    k
}

fn sidewalk_classes(s: &Scene, d: &Def) -> Check {
    let st = &d.streets;
    let mut k = Check::new("sidewalks only where people walk", format!("hard: a sidewalk on {}; soft: an inferred sidewalk on {}", st.no_walk_classes, st.rare_walk_classes));
    for t in s.map.streets.iter().filter(|t| offset_line(t, 0, 0.0, d.common.sample).into_iter().any(|q| s.inside(q))) {
        k.tested += 1;
        for side in 0..2 {
            if t.sidewalk[side] <= 0.0 {
                continue;
            }
            let inferred = t.inferred.iter().any(|x| *x == st.sidewalk_inferred[side]);
            let txt = format!("street {} {} ({}) has a {} sidewalk {:.1} m ({})", t.id, t.name, t.class, ["left", "right"][side], t.sidewalk[side], if inferred { "inferred" } else { "stated" });
            if matches(Some(&t.class), &st.no_walk_classes) {
                k.failed.push(txt);
            } else if inferred && matches(Some(&t.class), &st.rare_walk_classes) {
                k.flagged.push(txt);
            }
        }
    }
    k
}

fn driveway_over_sidewalk(s: &Scene, d: &Def) -> Check {
    let (c, st) = (&d.common, &d.streets);
    let mut k = Check::new("driveways leave the sidewalk whole", format!("hard: a driveway surface covers more than {} m² of a sidewalk band", c.overlap_area));
    let walks = gx::union_all(&s.sidewalks.iter().map(|x| x.2.clone()).collect::<Vec<_>>());
    for (i, f) in s.map.surfaces.iter().enumerate().filter(|(_, f)| matches(Some(&f.kind), &st.driveway)) {
        let m = gx::poly_of(&f.rings);
        k.tested += 1;
        let a = m.intersection(&gx::parts_near(&walks, &m)).unsigned_area();
        if a > c.overlap_area {
            k.failed.push(format!("driveway surface {i} at {} covers {:.1} m² of sidewalk", super::scene::at_poly(&m), a));
        }
    }
    k
}

fn fronted_sides(s: &Scene, d: &Def) -> Check {
    let st = &d.streets;
    let mut k = Check::new("street sides fronted by homes have a sidewalk", "soft: a side homes front with no sidewalk".into());
    let mut seen = BTreeSet::new();
    for (li, l) in s.map.lots.iter().enumerate() {
        let (Some(_), Some(si)) = (l.house, l.street) else { continue };
        let Some(t) = s.map.streets.iter().find(|t| t.id == si) else { continue };
        if t.lanes == 0 || matches(Some(&t.class), &d.common.walk_classes) || matches(Some(&t.class), &st.no_walk_classes) {
            continue;
        }
        let Some(c) = geo::InteriorPoint::interior_point(&s.lot_polys[li]) else { continue };
        let (q, _, seg) = gx::line_closest(c.0, &pts(&t.line));
        let dir = gx::sub(pt(t.line[(seg + 1).min(t.line.len() - 1)]), pt(t.line[seg]));
        let side = if gx::cross(dir, gx::sub(c.0, q)) > 0.0 { 0 } else { 1 };
        if !seen.insert((si, side)) {
            continue;
        }
        k.tested += 1;
        if t.sidewalk[side] <= 0.0 {
            k.flagged.push(format!("street {} {} ({}) {} side: lot {} with a house, no sidewalk", t.id, t.name, t.class, ["left", "right"][side], l.id));
        }
    }
    k
}
