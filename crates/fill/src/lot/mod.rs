mod access;

use crate::check::Check;
use crate::common::{self, line, Cited, Dist, Near, Quota};
use crate::Ctx;
use anyhow::Result;
use map::defs;
use map::gx::{self, SegIndex, P};
use map::schema::{Barrier, FenceHole, Gate, Map};
use serde::Deserialize;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Def {
    pub sample: f64,
    pub reach: f64,
    pub unseen_if_gap: Vec<String>,
    pub min_edges: usize,
    pub min_gates: usize,
    pub gate_width: Vec<Cited>,
    pub min_length: f64,
    pub uses: Vec<String>,
    pub access: access::Def,
}

pub struct Crowns {
    near: Near,
    r: Vec<f64>,
    max: f64,
}

impl Crowns {
    pub fn new(m: &Map) -> Self {
        let max = m.trees.iter().map(|t| t.crown).fold(0.0, f64::max);
        let mut near = Near::new(max.max(gx::gd().eps_len));
        let mut r = vec![];
        for t in &m.trees {
            near.add(common::p(t.p));
            r.push(t.crown);
        }
        Crowns { near, r, max }
    }
    pub fn hides(&self, q: P) -> bool {
        if self.r.is_empty() {
            return false;
        }
        self.near.any_within(q, self.max, |i, d2| d2 <= self.r[i] * self.r[i])
    }
    pub fn hides_line(&self, l: &[P], step: f64) -> bool {
        let pts = samples(l, step);
        pts.iter().filter(|q| self.hides(**q)).count() * 2 > pts.len()
    }
}

pub fn samples(l: &[P], step: f64) -> Vec<P> {
    let len = gx::length(l);
    let n = (len / step.max(gx::gd().eps_len)).ceil().max(1.0) as usize;
    (0..=n).map(|k| gx::along(l, len * k as f64 / n as f64).0).collect()
}

fn side_of(n: P, front: Option<P>) -> &'static str {
    match front {
        Some(f) if gx::dot(n, f) > 0.5 => "front",
        Some(f) if gx::dot(n, f) < -0.5 => "back",
        _ => "side",
    }
}

pub fn run(c: &mut Ctx) -> Result<()> {
    let d: Def = defs::load("fill/lot")?;
    fences(c, &d)?;
    terrace_dividers(c, &d);
    perimeter_fences(c, &d);
    gates(c, &d);
    let mut check = Check::new(c.map);
    access::run(c, &d, &mut check)?;
    open_crossings(c, &d);
    door_front_gates(c, &d);
    tie_ends(c);
    fence_holes(c);
    crate::passages::run(c);
    Ok(())
}

struct Edge {
    lot: usize,
    line: Vec<P>,
    side: &'static str,
    commercial: bool,
    on: Vec<usize>,
    hidden: bool,
}

fn edges(c: &Ctx, d: &Def) -> Vec<Edge> {
    let m = &*c.map;
    let all_unseen = d.unseen_if_gap.iter().any(|g| c.ledger.gaps.contains_key(g));
    let crowns = Crowns::new(m);
    let mut idx = SegIndex::new();
    for (i, b) in m.barriers.iter().enumerate().filter(|(_, b)| b.filled_by.is_empty()) {
        idx.add_line(&line(&b.line), i);
    }
    let mut seen_keys = BTreeSet::new();
    let mut out = vec![];
    for (li, l) in m.lots.iter().enumerate() {
        let is_comm = matches!(l.land_use.as_str(), "commercial" | "industrial" | "retail");
        let built = l.house.is_some() || (is_comm && !l.buildings.is_empty());
        if !d.uses.iter().any(|u| u == "*" || *u == l.land_use) || !built {
            continue;
        }
        let Some(raw_r) = l.rings.first().map(|r| line(r)) else { continue };
        let r = geo::Simplify::simplify(&geo::LineString::new(raw_r), 0.65).0;
        if r.len() < 3 {
            continue;
        }
        let front = crate::anchor::lot::front_of(m, l).map(|x| x.1);
        let ccw = r.windows(2).map(|w| gx::cross(w[0], w[1])).sum::<f64>() > 0.0;
        for w in r.windows(2) {
            let key = if (w[0].x, w[0].y) < (w[1].x, w[1].y) { format!("{:?}{:?}", w[0], w[1]) } else { format!("{:?}{:?}", w[1], w[0]) };
            if !seen_keys.insert(key) || gx::dist(w[0], w[1]) < d.min_length.max(2.0) {
                continue;
            }
            let u = gx::norm(gx::sub(w[1], w[0]));
            let n = if ccw { P { x: u.y, y: -u.x } } else { gx::perp(u) };
            let pts = samples(&[w[0], w[1]], d.sample);
            let mut on: BTreeMap<usize, usize> = BTreeMap::new();
            for q in &pts {
                for t in idx.tags_near(*q, d.reach) {
                    *on.entry(t).or_default() += 1;
                }
            }
            let covered = pts.iter().filter(|q| idx.near(**q, d.reach).is_some()).count();
            let on: Vec<usize> = if covered * 2 > pts.len() { on.into_keys().collect() } else { vec![] };
            let hidden = all_unseen || pts.iter().filter(|q| crowns.hides(**q)).count() * 2 > pts.len();
            out.push(Edge { lot: li, line: vec![w[0], w[1]], side: side_of(n, front), commercial: is_comm && l.house.is_none(), on, hidden });
        }
    }
    out
}

fn fences(c: &mut Ctx, d: &Def) -> Result<()> {
    let es = edges(c, d);
    let mut share: BTreeMap<&str, (f64, f64, usize)> = BTreeMap::new();
    let mut mix: BTreeMap<&str, Dist> = BTreeMap::new();
    let mut heights: BTreeMap<String, Vec<f64>> = BTreeMap::new();
    for e in es.iter().filter(|e| !e.hidden && !e.commercial) {
        let len = gx::length(&e.line);
        let s = share.entry(e.side).or_default();
        s.1 += len;
        s.2 += 1;
        if let Some(&b) = e.on.first() {
            s.0 += len;
            let bar = &c.map.barriers[b];
            let key = format!("{}|{}|{}", bar.kind, bar.form, bar.material);
            mix.entry(e.side).or_default().add(&key);
            heights.entry(key).or_default().push(bar.height);
        }
    }
    let check = Check::new(c.map);
    let aprons = garage_aprons(&c.map.buildings);
    let mut existing_bar = SegIndex::new();
    for (i, b) in c.map.barriers.iter().enumerate() {
        existing_bar.add_line(&line(&b.line), i);
    }
    let mut street_idx = SegIndex::new();
    let street_outer: Vec<f64> = c
        .map
        .streets
        .iter()
        .enumerate()
        .map(|(i, s)| {
            if !s.line.is_empty() {
                street_idx.add_line(&line(&s.line), i);
            }
            (s.half[0] + s.verge[0] + s.sidewalk[0]).max(s.half[1] + s.verge[1] + s.sidewalk[1])
        })
        .collect();
    let near_street = |l: &[P]| {
        samples(l, d.sample).into_iter().any(|q| {
            street_idx.near(q, 14.0).is_some_and(|(_, dist, si)| dist < street_outer[si] + 1.8)
        })
    };
    let near_barrier = |idx: &SegIndex, l: &[P]| {
        let pts = samples(l, d.sample);
        pts.iter().filter(|q| idx.near(**q, 3.0).is_some()).count() * 2 >= pts.len()
    };
    let sidewalks = gx::union_all(
        &c.map
            .streets
            .iter()
            .filter(|s| !s.bridge && !s.context)
            .flat_map(|s| {
                let l = line(&s.line);
                (0..2).filter(|&side| s.sidewalk[side] > 0.0).map(move |side| {
                    let from = s.half[side] + s.verge[side];
                    let to = from + s.sidewalk[side];
                    if side == 0 { gx::strip(&l, to, -from) } else { gx::strip(&l, -from, to) }
                })
            })
            .collect::<Vec<_>>(),
    );
    let sidewalk_boxes = gx::PolyBoxes::of(&sidewalks);
    let doors: Vec<P> = c.map.buildings.iter().flat_map(|b| b.doors.iter().map(|dr| common::p(dr.p))).collect();
    let blocked_front = |l: &[P]| {
        samples(l, d.sample).into_iter().any(|q| {
            sidewalk_boxes.contains_pt(q) || doors.iter().any(|dp| gx::dist(q, *dp) < 1.8)
        })
    };
    let paved: Vec<Vec<P>> = c
        .map
        .surfaces
        .iter()
        .filter(|s| matches!(s.kind.as_str(), "parking_bay" | "driveway" | "walk" | "cycle_track" | "water" | "paving" | "asphalt"))
        .flat_map(|s| s.rings.iter().map(|r| line(r)))
        .collect();
    let crosses_paved = |l: &[P]| {
        samples(l, d.sample).into_iter().any(|q| paved.iter().any(|r| common::inside(q, r)))
    };
    let sigs = crate::signals::EnvSignals::from_ctx(c);
    let mut q: BTreeMap<(bool, &str), Quota> = BTreeMap::new();
    let (mut added, mut refused, mut obs_n, mut fabric_n, mut def_n) = (0usize, 0usize, 0usize, 0usize, 0usize);
    for side in ["front", "side", "back"] {
        let (fenced, total, n) = share.get(side).copied().unwrap_or((0.0, 0.0, 0));
        let measured = (total > 0.0).then(|| fenced / total);
        let measured_rate = common::measured_or(c, &format!("fill/lot fences/{side}/share"), measured, n, d.min_edges, &[]);
        let sparse_rear = matches!(side, "side" | "back")
            && measured_rate.is_some_and(|r| r > 0.0 && r < 0.25);
        for e in es.iter().filter(|e| e.on.is_empty() && e.side == side && (e.hidden || (sparse_rear && !e.commercial))) {
            if near_barrier(&existing_bar, &e.line) {
                continue;
            }
            let (rate, key, height, src_tier) = if e.commercial {
                if side == "front" || near_street(&e.line) {
                    continue;
                }
                (0.35, "fence|railing|metal".to_string(), 1.85, crate::signals::Tier::FabricPrior)
            } else if side == "front" {
                let h_far = crate::anchor::lot::house(c.map, &c.map.lots[e.lot]).is_some_and(|hi| {
                    let hr = common::outer(&c.map.buildings[hi]);
                    samples(&e.line, d.sample).into_iter().all(|pt| gx::line_dist(pt, &hr) >= 2.2)
                });
                if !h_far {
                    continue;
                }
                if let Some(r) = measured_rate {
                    if r <= 0.0 {
                        continue;
                    }
                    let Some(dist) = mix.get_mut("front") else { continue };
                    let Some(k) = dist.draw() else { continue };
                    let h = heights.get(&k).and_then(|v| {
                        let mut s = v.clone();
                        map::median(&mut s)
                    }).unwrap_or(0.95);
                    (r, k, h, crate::signals::Tier::SiteObservedDist)
                } else {
                    let hash = ((e.lot as u64).wrapping_mul(2654435761) >> 16) % 3;
                    match c.map.meta.fabric.frontage_enclosure.as_deref() {
                        Some("open") => {
                            if hash == 0 {
                                (0.10, "hedge|hedge|plant".to_string(), 0.90, crate::signals::Tier::FabricPrior)
                            } else {
                                (0.10, "fence|picket|wood".to_string(), 0.95, crate::signals::Tier::FabricPrior)
                            }
                        }
                        Some("walled") => match hash {
                            0 => (0.45, "wall|wall|brick".to_string(), 0.95, crate::signals::Tier::FabricPrior),
                            1 => (0.45, "fence|railing|metal".to_string(), 1.05, crate::signals::Tier::FabricPrior),
                            _ => (0.45, "hedge|hedge|plant".to_string(), 1.00, crate::signals::Tier::FabricPrior),
                        },
                        Some("hedged") => match hash {
                            0 | 1 => (0.40, "hedge|hedge|plant".to_string(), 1.05, crate::signals::Tier::FabricPrior),
                            _ => (0.40, "fence|picket|wood".to_string(), 0.95, crate::signals::Tier::FabricPrior),
                        },
                        Some("mixed") => match hash {
                            0 => (0.30, "hedge|hedge|plant".to_string(), 1.00, crate::signals::Tier::FabricPrior),
                            1 => (0.30, "fence|railing|metal".to_string(), 1.05, crate::signals::Tier::FabricPrior),
                            _ => (0.30, "wall|wall|brick".to_string(), 0.90, crate::signals::Tier::FabricPrior),
                        },
                        _ => {
                            if hash == 0 {
                                (0.15, "hedge|hedge|plant".to_string(), 0.95, crate::signals::Tier::GlobalDefault)
                            } else if hash == 1 {
                                (0.15, "fence|picket|wood".to_string(), 0.95, crate::signals::Tier::GlobalDefault)
                            } else {
                                (0.15, "fence|railing|metal".to_string(), 1.00, crate::signals::Tier::GlobalDefault)
                            }
                        }
                    }
                }
            } else if let Some(r) = measured_rate.filter(|_| !sparse_rear) {
                if r <= 0.0 {
                    continue;
                }
                let Some(dist) = mix.get_mut(side) else { continue };
                let Some(k) = dist.draw() else { continue };
                let h = heights.get(&k).and_then(|v| {
                    let mut s = v.clone();
                    map::median(&mut s)
                }).unwrap_or(1.65);
                (r, k, h, crate::signals::Tier::SiteObservedDist)
            } else {
                let (rate, key, h, tier) = rear_fence_prior(&sigs, side);
                (rate, key.to_string(), h, tier)
            };
            if !q.entry((e.commercial, side)).or_default().yes(rate) {
                continue;
            }
            if check.line_fault(&e.line, 0.25, d.sample).is_some()
                || blocked_front(&e.line)
                || crosses_paved(&e.line)
                || e.line.windows(2).any(|w| aprons.iter().any(|&(a, b, _)| gx::seg_cross(w[0], w[1], a, b).is_some()))
            {
                refused += 1;
                continue;
            }
            let parts: Vec<&str> = key.split('|').collect();
            let bi = c.map.barriers.len();
            c.map.barriers.push(Barrier {
                kind: parts[0].into(),
                form: parts[1].into(),
                material: parts.get(2).copied().unwrap_or("").into(),
                line: e.line.iter().map(|p| common::pt(*p)).collect(),
                height,
                gates: vec![],
                lot: Some(e.lot),
                inferred: false,
                source: "fill".into(),
                base: None,
                thickness: None,
                see_through: None,
                attr_src: Default::default(),
                filled_by: "lot".into(),
                ..Default::default()
            });
            existing_bar.add_line(&e.line, bi);
            c.map.lots[e.lot].barriers.push(bi);
            added += 1;
            match src_tier {
                crate::signals::Tier::LocalNeighbour | crate::signals::Tier::SiteObservedDist => obs_n += 1,
                crate::signals::Tier::FabricPrior => fabric_n += 1,
                crate::signals::Tier::GlobalDefault => def_n += 1,
            }
        }
    }
    crate::signals::record_provenance(c.ledger, "lot", "fences", crate::signals::Tier::SiteObservedDist, obs_n);
    crate::signals::record_provenance(c.ledger, "lot", "fences", crate::signals::Tier::FabricPrior, fabric_n);
    crate::signals::record_provenance(c.ledger, "lot", "fences", crate::signals::Tier::GlobalDefault, def_n);
    c.ledger.infer("fill/lot: fences on lot edges hidden from the sources (measured share and mix by side)", added);
    c.ledger.observe("fill/lot: fences refused by check (a building or carriageway on the edge)", refused);
    Ok(())
}

fn gates(c: &mut Ctx, d: &Def) {
    let m = &*c.map;
    let fenced: Vec<&Barrier> = m.barriers.iter().filter(|b| b.filled_by.is_empty() && matches!(b.kind.as_str(), "fence" | "wall" | "hedge")).collect();
    let length: f64 = fenced.iter().map(|b| gx::length(&line(&b.line))).sum();
    let mut observed: Vec<f64> = fenced.iter().flat_map(|b| b.gates.iter().filter(|g| g.filled_by.is_empty() && !g.vehicle).map(|g| g.to - g.from)).collect();
    let n = observed.len();
    let per = (n > 0).then(|| length / n as f64);
    let spacing = common::measured_or(c, "fill/lot gates/spacing", per, n, d.min_gates, &[]);
    let width = common::measured_or(c, "fill/lot gates/width", map::median(&mut observed), n, d.min_gates, &d.gate_width);
    let Some(width) = width else {
        c.ledger.gap("fill/lot gates", "no gate width measured or cited for the place");
        return;
    };
    let (mut by_rate, mut way_out) = (0, 0);
    let mut acc = 0.0;
    for b in c.map.barriers.iter_mut().filter(|b| b.filled_by == "lot") {
        let len = gx::length(&line(&b.line));
        acc += len;
        if spacing.is_some_and(|s| acc >= s) && len > width {
            acc = 0.0;
            b.gates.push(Gate { from: (len - width) * 0.5, to: (len + width) * 0.5, vehicle: false, inferred: false, filled_by: "lot".into() });
            by_rate += 1;
        }
    }
    let m = &*c.map;
    let mut need = vec![];
    for (li, l) in m.lots.iter().enumerate() {
        let mine: Vec<usize> = m.barriers.iter().enumerate().filter(|(_, b)| b.lot == Some(li)).map(|(i, _)| i).collect();
        if mine.iter().all(|&i| m.barriers[i].filled_by.is_empty()) || mine.iter().any(|&i| !m.barriers[i].gates.is_empty()) {
            continue;
        }
        let Some(r) = l.rings.first().map(|r| line(r)) else { continue };
        let ring_len = gx::length(&r);
        let fenced_len: f64 = mine.iter().map(|&i| gx::length(&line(&m.barriers[i].line))).sum();
        if fenced_len < ring_len - d.sample * r.len() as f64 {
            continue;
        }
        if let Some(&i) = mine.iter().filter(|&&i| m.barriers[i].filled_by == "lot").max_by(|&&a, &&b| gx::length(&line(&m.barriers[a].line)).total_cmp(&gx::length(&line(&m.barriers[b].line)))) {
            need.push(i);
        }
    }
    for i in need {
        let len = gx::length(&line(&c.map.barriers[i].line));
        if len > width {
            c.map.barriers[i].gates.push(Gate { from: (len - width) * 0.5, to: (len + width) * 0.5, vehicle: false, inferred: false, filled_by: "lot".into() });
            way_out += 1;
        }
    }
    c.ledger.infer("fill/lot: gates in filled fences at the observed rate", by_rate);
    c.ledger.infer("fill/lot: gates giving a fenced-in lot a way out", way_out);
}

fn garage_aprons(buildings: &[map::schema::Building]) -> Vec<(P, P, f64)> {
    buildings
        .iter()
        .flat_map(|b| b.doors.iter().filter(|dr| dr.kind == "garage"))
        .map(|dr| {
            let p = common::p(dr.p);
            let dir = gx::norm(common::p(dr.dir));
            (p, gx::add(p, gx::mul(dir, 5.2)), dr.width.max(3.0))
        })
        .collect()
}

fn door_front_gates(c: &mut Ctx, d: &Def) {
    let gw = d.gate_width.iter().find_map(|x| common::num(&x.value)).unwrap_or(1.1_f64).clamp(0.95, 1.4);
    let mut cuts: Vec<(usize, f64, f64)> = vec![];
    for (li, l) in c.map.lots.iter().enumerate() {
        let Some(hi) = l.house else { continue };
        let Some(b) = c.map.buildings.get(hi) else { continue };
        let fl: Vec<P> = l.frontage.iter().flat_map(|f| line(f)).collect();
        if fl.len() < 2 {
            continue;
        }
        for dr in b.doors.iter().filter(|dr| dr.kind != "garage") {
            let dp = common::p(dr.p);
            let fp = gx::line_closest(dp, &fl).0;
            for (bi, br) in c.map.barriers.iter().enumerate() {
                if br.filled_by.is_empty() && br.lot != Some(li) {
                    continue;
                }
                let bl = line(&br.line);
                let total = gx::length(&bl);
                if total < gw {
                    continue;
                }
                let mut acc = 0.0;
                for seg in bl.windows(2) {
                    let slen = gx::dist(seg[0], seg[1]);
                    if let Some((u, _)) = gx::seg_cross(seg[0], seg[1], dp, fp) {
                        let s = acc + u * slen;
                        if !br.gates.iter().any(|g| (g.from..=g.to).contains(&s) || (s - g.from).abs() < 1.0 || (s - g.to).abs() < 1.0) {
                            cuts.push((bi, (s - gw * 0.5).max(0.0), (s + gw * 0.5).min(total)));
                        }
                    }
                    acc += slen;
                }
            }
        }
    }
    for (bi, from, to) in cuts {
        if to - from >= 0.7 && !c.map.barriers[bi].gates.iter().any(|g| g.from <= to && g.to >= from) {
            c.map.barriers[bi].gates.push(Gate { from, to, vehicle: false, inferred: false, filled_by: "lot".into() });
        }
    }
}

fn open_crossings(c: &mut Ctx, d: &Def) {
    let aprons = garage_aprons(&c.map.buildings);
    let mut ways: Vec<(geo::MultiPolygon, geo::Rect, bool)> = vec![];
    for s in &c.map.surfaces {
        let drive = d.access.drive_kinds.iter().any(|k| k == &s.kind);
        let walk = d.access.walk_kinds.iter().any(|k| k == &s.kind);
        if !drive && !walk {
            continue;
        }
        let poly = gx::poly_of(&s.rings);
        if let Some(bb) = geo::BoundingRect::bounding_rect(&poly) {
            ways.push((poly, bb, drive));
        }
    }
    let mut opened = 0usize;
    for b in &mut c.map.barriers {
        let l = line(&b.line);
        let total = gx::length(&l);
        if total <= 0.0 {
            continue;
        }
        let before = b.gates.len();
        for &(dp, fp, apron_w) in &aprons {
            let mut acc = 0.0;
            for seg in l.windows(2) {
                let slen = gx::dist(seg[0], seg[1]);
                if let Some((u, _)) = gx::seg_cross(seg[0], seg[1], dp, fp) {
                    let s = acc + u * slen;
                    let (s0, s1) = ((s - apron_w * 0.5).max(0.0), (s + apron_w * 0.5).min(total));
                    if !b.gates.iter().any(|g| g.vehicle && g.from <= s && g.to >= s) {
                        b.gates.push(Gate { from: s0, to: s1, vehicle: true, inferred: false, filled_by: "lot".into() });
                    }
                }
                acc += slen;
            }
        }
        let (mut min_x, mut min_y, mut max_x, mut max_y) = (f64::INFINITY, f64::INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY);
        for q in &l {
            min_x = min_x.min(q.x);
            min_y = min_y.min(q.y);
            max_x = max_x.max(q.x);
            max_y = max_y.max(q.y);
        }
        let ls = geo::LineString::new(l.clone());
        for (poly, bb, vehicle) in &ways {
            if max_x < bb.min().x || min_x > bb.max().x || max_y < bb.min().y || min_y > bb.max().y {
                continue;
            }
            if !geo::Intersects::intersects(poly, &ls) {
                continue;
            }
            let n = (total / 0.25).ceil().max(1.0) as usize;
            let mut start: Option<f64> = None;
            let mut push_span = |a: f64, e: f64| {
                if !b.gates.iter().any(|g| (!*vehicle || g.vehicle) && g.from <= a && g.to >= e) {
                    b.gates.push(Gate { from: a, to: e, vehicle: *vehicle, inferred: false, filled_by: "lot".into() });
                }
            };
            for k in 0..=n {
                let s = total * k as f64 / n as f64;
                let inn = geo::Contains::contains(poly, &geo::Point(gx::along(&l, s).0));
                match (inn, start) {
                    (true, None) => start = Some(s),
                    (false, Some(a)) => {
                        push_span(a, s);
                        start = None;
                    }
                    _ => {}
                }
            }
            if let Some(a) = start {
                push_span(a, total);
            }
        }
        if b.gates.len() > before {
            opened += b.gates.len() - before;
            b.gates.sort_by(|a, b| a.from.total_cmp(&b.from));
            let mut merged: Vec<Gate> = Vec::with_capacity(b.gates.len());
            for g in b.gates.drain(..) {
                if let Some(last) = merged.last_mut() {
                    if g.from <= last.to + 0.05 {
                        last.to = last.to.max(g.to);
                        last.vehicle |= g.vehicle;
                        continue;
                    }
                }
                merged.push(g);
            }
            b.gates = merged;
        }
    }
    if opened > 0 {
        c.ledger.infer("fill/lot: gates opened where drives, walks, or garage aprons cross barriers", opened);
    }
}

fn shares_wall(a: &[P], b: &[P]) -> Option<P> {
    let mut hits = vec![];
    for wa in a.windows(2) {
        let len = gx::dist(wa[0], wa[1]);
        if len < 0.5 {
            continue;
        }
        let n = (len / 1.0).ceil().max(1.0) as usize;
        for k in 0..=n {
            let p = gx::lerp(wa[0], wa[1], k as f64 / n as f64);
            if gx::line_dist(p, b) < 0.35 {
                hits.push(p);
            }
        }
    }
    if hits.len() >= 3 {
        Some(common::centroid(&hits))
    } else {
        None
    }
}

fn building_frame(m: &Map, b: &map::schema::Building) -> Option<(P, P, P)> {
    let r = common::outer(b);
    if r.len() < 4 {
        return None;
    }
    let c = common::centroid(&r);
    let out = b
        .doors
        .iter()
        .find(|d| matches!(d.kind.as_str(), "front" | "main" | "entrance" | "yes" | "home"))
        .map(|d| gx::norm(common::p(d.dir)))
        .or_else(|| common::nearest_street(m, c).map(|(_, _, q, _)| gx::norm(gx::sub(q, c))))?;
    let along = P { x: out.y, y: -out.x };
    Some((c, along, out))
}

fn terrace_dividers(c: &mut Ctx, d: &Def) {
    let m = &*c.map;
    let check = Check::new(m);
    let res_lots: Vec<Vec<P>> = m
        .lots
        .iter()
        .filter(|l| l.house.is_some() || l.land_use == "residential")
        .filter_map(|l| l.rings.first().map(|r| line(r)))
        .filter(|r| r.len() >= 4)
        .collect();
    if res_lots.is_empty() {
        return;
    }
    let driveways: Vec<Vec<P>> = m
        .surfaces
        .iter()
        .filter(|s| s.kind == "driveway")
        .flat_map(|s| s.rings.iter().map(|r| line(r)))
        .filter(|r| r.len() >= 4)
        .collect();
    let bld_rings: Vec<Vec<P>> = m.buildings.iter().map(common::outer).collect();
    let mut bar_idx = SegIndex::new();
    for (i, b) in m.barriers.iter().enumerate() {
        bar_idx.add_line(&line(&b.line), i);
    }
    let terraces: Vec<usize> = m
        .buildings
        .iter()
        .enumerate()
        .filter(|(_, b)| b.kind == "terrace" || b.kind == "semidetached_house" || (b.class == "house" && b.units.is_some_and(|u| u >= 2)))
        .map(|(i, _)| i)
        .collect();
    if terraces.is_empty() {
        return;
    }
    let half = m.meta.half_size;
    let in_b = |p: P| half <= 0.0 || (p.x.abs() <= half - 0.5 && p.y.abs() <= half - 0.5);
    let mut added: Vec<Barrier> = vec![];
    let mut lay_divider = |origin: P, along: P, out: P, u_pos: f64, back_v: f64| {
        let to_world = |u: f64, v: f64| gx::add(origin, gx::add(gx::mul(along, u), gx::mul(out, v)));
        let probe = [3.5, 2.2, 1.4]
            .into_iter()
            .map(|off| to_world(u_pos, back_v - off))
            .find(|&p| in_b(p) && res_lots.iter().any(|r| common::inside(p, r)));
        let Some(probe) = probe else { return };
        if bar_idx.near(probe, 1.15).is_some() {
            return;
        }
        let valid = |p: P| {
            in_b(p)
                && res_lots.iter().any(|r| common::inside(p, r))
                && !check.in_building(p, 0.05)
                && !check.on_carriageway(p, 0.3)
                && !driveways.iter().any(|r| common::inside(p, r))
        };
        let mut runs: Vec<(f64, f64, Vec<P>)> = vec![];
        let mut cur: Vec<P> = vec![];
        let mut d0 = 0.0;
        let mut dist = 0.0;
        while dist <= 12.0 {
            let p = to_world(u_pos, back_v - dist);
            if valid(p) {
                if cur.is_empty() {
                    d0 = dist;
                }
                cur.push(p);
                if dist > 4.2 {
                    if let Some((q, _, _)) = bar_idx.near(p, 0.45) {
                        cur.push(q);
                        runs.push((d0, dist, std::mem::take(&mut cur)));
                        break;
                    }
                }
            } else if !cur.is_empty() {
                runs.push((d0, dist - 0.35, std::mem::take(&mut cur)));
            }
            dist += 0.35;
        }
        if !cur.is_empty() {
            runs.push((d0, dist - 0.35, cur));
        }
        let Some((_, _, mut pts)) = runs
            .into_iter()
            .filter(|(a, _, pts)| *a <= 0.8 && pts.len() >= 2 && gx::length(pts) >= 1.2)
            .min_by(|a, b| {
                let da = if (a.0..=a.1).contains(&3.5) { 0.0 } else { (a.0 - 3.5).abs().min((a.1 - 3.5).abs()) };
                let db = if (b.0..=b.1).contains(&3.5) { 0.0 } else { (b.0 - 3.5).abs().min((b.1 - 3.5).abs()) };
                da.total_cmp(&db)
            })
        else {
            return;
        };
        let snap = |p: P| -> Option<P> {
            bar_idx.near(p, 1.0).map(|x| x.0).or_else(|| {
                bld_rings
                    .iter()
                    .filter(|r| r.len() >= 4)
                    .map(|r| {
                        let (q, _, _) = gx::line_closest(p, r);
                        (q, gx::dist(p, q))
                    })
                    .filter(|(_, dd)| *dd < 1.2)
                    .min_by(|a, b| a.1.total_cmp(&b.1))
                    .map(|(q, _)| q)
            })
        };
        if let Some(a) = snap(pts[0]) {
            if gx::dist(a, pts[0]) > 0.05 {
                pts.insert(0, a);
            }
        }
        if let Some(b) = snap(*pts.last().unwrap()) {
            if gx::dist(b, *pts.last().unwrap()) > 0.05 {
                pts.push(b);
            }
        }
        let simple = geo::Simplify::simplify(&geo::LineString::new(pts), 0.05).0;
        if simple.len() < 2 || gx::length(&simple) < d.min_length.max(0.8) {
            return;
        }
        let tag = m.barriers.len() + added.len();
        bar_idx.add_line(&simple, tag);
        added.push(Barrier {
            kind: "fence".into(),
            form: "panel".into(),
            material: "wood".into(),
            line: simple.iter().map(|q| common::pt(*q)).collect(),
            height: 1.75,
            gates: vec![],
            holes: vec![],
            lot: None,
            inferred: false,
            source: "fill".into(),
            filled_by: "lot".into(),
            ..Default::default()
        });
    };
    for &bi in &terraces {
        let b = &m.buildings[bi];
        let Some((c0, along, out)) = building_frame(m, b) else { continue };
        let r = &bld_rings[bi];
        let (mut u0, mut u1, mut back) = (f64::INFINITY, f64::NEG_INFINITY, f64::INFINITY);
        for &p in r {
            let rel = gx::sub(p, c0);
            let u = gx::dot(rel, along);
            let v = gx::dot(rel, out);
            u0 = u0.min(u);
            u1 = u1.max(u);
            back = back.min(v);
        }
        let n = if let Some(units) = b.units.filter(|&u| u >= 2) {
            (units as usize).min(((u1 - u0) / 3.8).floor().max(1.0) as usize)
        } else if b.kind == "semidetached_house" {
            2
        } else {
            ((u1 - u0) / 6.5).floor() as usize
        };
        if n >= 2 {
            for k in 1..n {
                let u = u0 + (u1 - u0) * k as f64 / n as f64;
                lay_divider(c0, along, out, u, back);
            }
        }
    }
    for (idx, &bi) in terraces.iter().enumerate() {
        let Some((c0, along, out)) = building_frame(m, &m.buildings[bi]) else { continue };
        for &bj in &terraces[idx + 1..] {
            let Some(mid) = shares_wall(&bld_rings[bi], &bld_rings[bj]) else { continue };
            let u = gx::dot(gx::sub(mid, c0), along);
            let back = bld_rings[bi]
                .iter()
                .chain(&bld_rings[bj])
                .map(|p| gx::dot(gx::sub(*p, c0), out))
                .fold(f64::INFINITY, f64::min);
            lay_divider(c0, along, out, u, back);
        }
    }
    if !added.is_empty() {
        c.ledger.infer("fill/lot: rear garden divider fences behind terraces", added.len());
        c.map.barriers.extend(added);
    }
}

fn perimeter_fences(c: &mut Ctx, d: &Def) {
    let m = &*c.map;
    let check = Check::new(m);
    let mut targets: Vec<(Vec<P>, &'static str, f64, f64)> = vec![];
    for s in m.surfaces.iter().filter(|s| s.kind == "pitch") {
        let Some(r) = s.rings.first().map(|r| line(r)) else { continue };
        if r.len() >= 4 && common::ring_area(&r) >= 120.0 {
            targets.push((r, "chain_link", 2.6, 2.0));
        }
    }
    let is_ind_bld = |b: &map::schema::Building| {
        b.class == "industrial"
            || b.use_ == "industrial"
            || matches!(b.kind.as_str(), "industrial" | "warehouse" | "factory" | "hangar" | "storage")
    };
    for l in m.lots.iter().filter(|l| l.house.is_none() && matches!(l.land_use.as_str(), "industrial" | "non_residential")) {
        let Some(r) = l.rings.first().map(|r| line(r)) else { continue };
        if r.len() < 4 || common::ring_area(&r) < 250.0 {
            continue;
        }
        let has_ind = l.buildings.iter().filter_map(|&bi| m.buildings.get(bi)).any(is_ind_bld);
        let has_pub = l.buildings.iter().filter_map(|&bi| m.buildings.get(bi)).any(|b| b.shop || matches!(b.class.as_str(), "commercial" | "apartments" | "civic"));
        if has_ind && !has_pub {
            targets.push((r, "chain_link", 2.0, 5.0));
        }
    }
    if targets.is_empty() {
        return;
    }
    let mut bar_idx = SegIndex::new();
    for (i, b) in m.barriers.iter().enumerate() {
        bar_idx.add_line(&line(&b.line), i);
    }
    let water_rings: Vec<Vec<P>> = m.water.iter().flat_map(|w| w.rings.iter().map(|r| line(r))).filter(|r| r.len() >= 4).collect();
    let half = m.meta.half_size;
    let in_b = |p: P| half <= 0.0 || (p.x.abs() <= half - 0.4 && p.y.abs() <= half - 0.4);
    let mut added: Vec<Barrier> = vec![];
    for (poly, form, height, gap_w) in targets {
        let open_n = poly.len().saturating_sub(1);
        if open_n < 3 {
            continue;
        }
        let mut perim = 0.0;
        let mut fenced = 0.0;
        for w in poly.windows(2) {
            let len = gx::dist(w[0], w[1]);
            perim += len;
            let k = (len / 1.5).ceil().max(1.0) as usize;
            for j in 0..k {
                let p = gx::lerp(w[0], w[1], (j as f64 + 0.5) / k as f64);
                if bar_idx.near(p, 1.2).is_some() {
                    fenced += len / k as f64;
                }
            }
        }
        if perim < 12.0 || fenced > perim * 0.35 {
            continue;
        }
        let gate_edge = (0..open_n)
            .filter(|&i| gx::dist(poly[i], poly[i + 1]) > gap_w + 1.0)
            .min_by(|&i, &j| {
                let mi = gx::lerp(poly[i], poly[i + 1], 0.5);
                let mj = gx::lerp(poly[j], poly[j + 1], 0.5);
                let di = common::nearest_street(m, mi).map_or(f64::INFINITY, |x| x.1);
                let dj = common::nearest_street(m, mj).map_or(f64::INFINITY, |x| x.1);
                di.total_cmp(&dj)
            });
        let flush = |run: &mut Vec<P>, out: &mut Vec<Barrier>, idx: &mut SegIndex| {
            if run.len() >= 2 {
                let pts = geo::Simplify::simplify(&geo::LineString::new(run.clone()), 0.04).0;
                if pts.len() >= 2 && gx::length(&pts) >= d.min_length.max(1.5) {
                    let tag = m.barriers.len() + out.len();
                    idx.add_line(&pts, tag);
                    out.push(Barrier {
                        kind: "fence".into(),
                        form: form.into(),
                        material: "metal".into(),
                        line: pts.iter().map(|q| common::pt(*q)).collect(),
                        height,
                        gates: vec![],
                        holes: vec![],
                        lot: None,
                        inferred: false,
                        source: "fill".into(),
                        filled_by: "lot".into(),
                        ..Default::default()
                    });
                }
            }
            run.clear();
        };
        for i in 0..open_n {
            let (a, b) = (poly[i], poly[i + 1]);
            let len = gx::dist(a, b);
            if len < 0.8 {
                continue;
            }
            let spans: Vec<(f64, f64)> = if gate_edge == Some(i) {
                let g0 = (len - gap_w) * 0.5;
                vec![(0.0, g0), (g0 + gap_w, len)]
            } else {
                vec![(0.0, len)]
            };
            for (s0, s1) in spans {
                let seg_len = s1 - s0;
                if seg_len < 0.8 {
                    continue;
                }
                let steps = (seg_len / 0.5).ceil().max(1.0) as usize;
                let mut run = vec![];
                for k in 0..=steps {
                    let s = s0 + seg_len * k as f64 / steps as f64;
                    let p = gx::lerp(a, b, s / len);
                    let ok = in_b(p)
                        && !check.on_carriageway(p, 0.25)
                        && !check.in_building(p, 0.25)
                        && !water_rings.iter().any(|wr| common::inside(p, wr))
                        && bar_idx.near(p, 1.0).is_none();
                    if ok {
                        run.push(p);
                    } else {
                        flush(&mut run, &mut added, &mut bar_idx);
                    }
                }
                flush(&mut run, &mut added, &mut bar_idx);
            }
        }
    }
    if !added.is_empty() {
        c.ledger.infer("fill/lot: perimeter chain-link fences around pitches and industrial yards", added.len());
        c.map.barriers.extend(added);
    }
}

fn tie_ends(c: &mut Ctx) {
    const HOLD_M: f64 = 0.45;
    let mut total_snapped = 0usize;
    let mut total_dropped = 0usize;
    for _ in 0..3 {
        let m = &*c.map;
        let half = m.meta.half_size;
        let check = Check::new(m);
        let bld_rings: Vec<Vec<P>> = m.buildings.iter().map(common::outer).filter(|r| r.len() >= 4).collect();
        let lot_corners: Vec<P> = m.lots.iter().flat_map(|l| l.rings.first().into_iter().flat_map(|r| r.iter().map(|q| common::p(*q)))).collect();
        let mut corner_near = Near::new(4.0);
        for &q in &lot_corners {
            corner_near.add(q);
        }
        let res_lots: Vec<Vec<P>> = m.lots.iter().filter(|l| l.house.is_some() || l.land_use == "residential").filter_map(|l| l.rings.first().map(|r| line(r))).filter(|r| r.len() >= 4).collect();
        let drives: Vec<Vec<P>> = m.surfaces.iter().filter(|s| s.kind == "driveway").flat_map(|s| s.rings.iter().map(|r| line(r))).filter(|r| r.len() >= 4).collect();
        let walks: Vec<Vec<P>> = m.surfaces.iter().filter(|s| s.kind == "walk").flat_map(|s| s.rings.iter().map(|r| line(r))).filter(|r| r.len() >= 4).collect();
        let waters: Vec<Vec<P>> = m.water.iter().flat_map(|w| w.rings.iter().map(|r| line(r))).filter(|r| r.len() >= 4).collect();
        let mut st_idx = SegIndex::new();
        let st_outer: Vec<f64> = m
            .streets
            .iter()
            .enumerate()
            .map(|(i, s)| {
                if !s.context && s.line.len() >= 2 {
                    st_idx.add_line(&line(&s.line), i);
                }
                (s.half[0] + s.verge[0] + s.sidewalk[0]).max(s.half[1] + s.verge[1] + s.sidewalk[1])
            })
            .collect();
        let mut bar_idx = SegIndex::new();
        for (i, b) in m.barriers.iter().enumerate() {
            if b.line.len() >= 2 {
                bar_idx.add_line(&line(&b.line), i);
            }
        }
        let n_bar = m.barriers.len();
        let mut dropped = vec![false; n_bar];
        let mut updates: Vec<(usize, Vec<[f64; 2]>)> = vec![];
        for fi in 0..n_bar {
            let b = &m.barriers[fi];
            if b.line.len() < 2 {
                continue;
            }
            let mut pts = line(&b.line);
            let measured = b.filled_by.is_empty();
            let fence_near = |p: P, r: f64, dropped: &[bool]| -> bool {
                bar_idx.tags_near(p, r).into_iter().any(|ti| {
                    ti != fi
                        && !dropped[ti]
                        && (!measured || m.barriers[ti].filled_by.is_empty())
                        && gx::line_dist(p, &line(&m.barriers[ti].line)) < r
                })
            };
            let is_target = |p: P, dropped: &[bool]| -> bool {
                if half > 0.0 && (p.x.abs() > half - 1.0 || p.y.abs() > half - 1.0) {
                    return true;
                }
                if fence_near(p, HOLD_M, dropped) {
                    return true;
                }
                if check.in_building(p, HOLD_M) {
                    return true;
                }
                if st_idx.near(p, 16.0).is_some_and(|(_, dd, si)| dd < st_outer[si] + 0.8) {
                    return true;
                }
                if waters.iter().any(|w| common::inside(p, w) || gx::line_dist(p, w) < 0.8) {
                    return true;
                }
                corner_near.has_within(p, 0.9)
            };
            let is_anchored = |p: P, dropped: &[bool]| -> bool {
                is_target(p, dropped) || drives.iter().any(|dr| common::inside(p, dr) || gx::line_dist(p, dr) < 1.0)
            };
            let on_block = |q: P| -> bool {
                check.on_carriageway(q, 0.05)
                    || waters.iter().any(|w| common::inside(q, w))
                    || drives.iter().any(|dr| common::inside(q, dr) || gx::line_dist(q, dr) < 0.2)
                    || (!measured && walks.iter().any(|wk| common::inside(q, wk)))
            };
            let clear_ray = |p: P, target: P, dropped: &[bool]| -> bool {
                let dist = gx::dist(p, target);
                let steps = (dist / 0.25).ceil().max(1.0) as usize;
                (1..steps).all(|k| {
                    let q = gx::lerp(p, target, k as f64 / steps as f64);
                    !on_block(q) && !check.in_building(q, 0.0) && !fence_near(q, 0.2, dropped)
                })
            };
            let mut loose = 0usize;
            let mut changed = false;
            for back in [true, false] {
                if back {
                    pts.reverse();
                }
                let n = pts.len();
                let (p, q) = (pts[n - 1], pts[n - 2]);
                let u = gx::norm(gx::sub(p, q));
                if !is_anchored(p, &dropped) {
                    let reach = [(1.0, 0.0), (0.0, 1.0), (0.0, -1.0)]
                        .into_iter()
                        .filter_map(|(a, b_dir)| {
                            let dir = P { x: u.x * a - u.y * b_dir, y: u.y * a + u.x * b_dir };
                            let limit = if a > 0.0 { 10.0 } else { 4.5 };
                            let mut t = 0.25;
                            while t < limit {
                                let c0 = gx::add(p, gx::mul(dir, t));
                                if on_block(c0) {
                                    return None;
                                }
                                if is_target(c0, &dropped) {
                                    return Some((t + if a == 0.0 { 1.0 } else { 0.0 }, c0));
                                }
                                t += 0.25;
                            }
                            None
                        })
                        .min_by(|a, b| a.0.total_cmp(&b.0))
                        .or_else(|| {
                            let mut best: Option<(f64, P)> = None;
                            let mut consider = |c0: P, lim: f64| {
                                let dist = gx::dist(p, c0);
                                if dist > 0.05 && dist <= lim && best.is_none_or(|(bd, _)| dist < bd) && clear_ray(p, c0, &dropped) {
                                    best = Some((dist, c0));
                                }
                            };
                            for r in &bld_rings {
                                let (near_p, _, _) = gx::line_closest(p, r);
                                consider(near_p, 5.0);
                            }
                            for ti in bar_idx.tags_near(p, 5.0) {
                                if ti == fi || dropped[ti] || (measured && !m.barriers[ti].filled_by.is_empty()) {
                                    continue;
                                }
                                let bl = line(&m.barriers[ti].line);
                                let (near_p, _, _) = gx::line_closest(p, &bl);
                                consider(near_p, 5.0);
                            }
                            for ci in corner_near.within(p, 8.0) {
                                consider(corner_near.pts[ci], 8.0);
                            }
                            best
                        });
                    match reach {
                        Some((_, snap_pt)) => {
                            pts.push(snap_pt);
                            changed = true;
                            total_snapped += 1;
                        }
                        None => loose += 1,
                    }
                }
                if back {
                    pts.reverse();
                }
            }
            let mid = pts[pts.len() / 2];
            let in_res = res_lots.iter().any(|r| common::inside(mid, r));
            let len = gx::length(&pts);
            let stray = !measured && len < 14.0 && (loose == 2 && b.kind != "hedge" || !in_res && loose > 0);
            if stray {
                dropped[fi] = true;
                total_dropped += 1;
            } else if changed {
                updates.push((fi, pts.iter().map(|q| common::pt(*q)).collect()));
            }
        }
        for (fi, new_line) in updates {
            c.map.barriers[fi].line = new_line;
        }
        let before = c.map.barriers.len();
        if dropped.contains(&true) {
            let mut idx = 0usize;
            c.map.barriers.retain(|_| {
                let keep = !dropped[idx];
                idx += 1;
                keep
            });
        }
        if c.map.barriers.len() == before {
            break;
        }
    }
    if total_snapped > 0 {
        c.ledger.infer("fill/lot: dangling barrier ends snapped to buildings, fences, or corners", total_snapped);
    }
    if total_dropped > 0 {
        c.ledger.observe("fill/lot: stray unanchored filled fence stubs pruned", total_dropped);
    }
}

struct HoleRng(u64);

impl HoleRng {
    fn new(seed: u64) -> Self {
        HoleRng(if seed == 0 { 0x9E37_79B9_7F4A_7C15 } else { seed })
    }
    fn next_u64(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.0 = x;
        x
    }
    fn unit(&mut self) -> f64 {
        (self.next_u64() & 0xFFFF_FFFF) as f64 / 4_294_967_296.0
    }
    fn chance(&mut self, p: f64) -> bool {
        self.unit() < p
    }
    fn range(&mut self, lo: f64, hi: f64) -> f64 {
        lo + (hi - lo) * self.unit()
    }
}

fn rear_fence_prior(sigs: &crate::signals::EnvSignals, side: &str) -> (f64, &'static str, f64, crate::signals::Tier) {
    let base_rate: f64 = if side == "back" { 0.30 } else { 0.25 };
    let enclosure = sigs.fabric.frontage_enclosure.as_deref();
    let biome = sigs.fabric.climate_biome.as_deref();
    let walled = enclosure == Some("walled")
        || matches!(biome, Some("arid" | "mediterranean"))
        || matches!(sigs.fabric.wall_regime.as_deref(), Some("plaster" | "stone"));
    let hedged = enclosure == Some("hedged");
    let open_rear = enclosure == Some("open") && sigs.social_share.is_some_and(|s| s >= 0.45);
    let has_prior = enclosure.is_some()
        || biome.is_some()
        || sigs.fabric.era_regime.is_some()
        || sigs.social_share.is_some();
    let tier = if has_prior {
        crate::signals::Tier::FabricPrior
    } else {
        crate::signals::Tier::GlobalDefault
    };
    if open_rear {
        ((base_rate * 0.60).clamp(0.12, 0.20), "fence|chain_link|wire", 1.40, tier)
    } else if walled {
        let mat = if sigs.fabric.era_regime.as_deref() == Some("pre_1940") || sigs.fabric.wall_regime.as_deref() == Some("stone") {
            "wall|wall|stone"
        } else {
            "wall|wall|concrete"
        };
        ((base_rate + 0.18).min(0.52), mat, 1.85, tier)
    } else if hedged {
        ((base_rate + 0.12).min(0.45), "hedge|hedge|plant", 1.65, tier)
    } else {
        (if side == "back" { 0.55 } else { 0.35 }, "fence|panel|wood", 1.72, tier)
    }
}

fn barrier_hole_class(b: &Barrier) -> &'static str {
    if b.kind == "hedge" {
        return "hedge";
    }
    if b.form == "chain_link" || b.material == "chain_link" || b.material == "wire" {
        return "chain_link";
    }
    if matches!(b.material.as_str(), "brick" | "stone" | "concrete") || b.kind == "wall" {
        return "masonry";
    }
    if matches!(b.form.as_str(), "guard_rail" | "traffic_barrier" | "handrail") {
        return "none";
    }
    "panel"
}

fn fence_holes(c: &mut Ctx) {
    const KEEP_APART: f64 = 0.30;
    const HEDGEHOG_M: f64 = 0.13;
    const GARDEN_REACH: f64 = 1.5;
    let gardens: Vec<Vec<P>> = c
        .map
        .lots
        .iter()
        .filter(|l| l.house.is_some() || l.land_use == "residential")
        .filter_map(|l| l.rings.first().map(|r| line(r)))
        .filter(|r| r.len() >= 4)
        .collect();
    let seed = (c.map.meta.lat.to_bits().wrapping_mul(0x9E37_79B9_7F4A_7C15))
        ^ (c.map.meta.lon.to_bits().wrapping_mul(0xBF58_476D_1CE4_E5B9))
        ^ 0x401E_0000_FE9C;
    let mut rng = HoleRng::new(seed);
    let (mut holes_n, mut gaps_n, mut hh_n) = (0usize, 0usize, 0usize);
    for b in &mut c.map.barriers {
        let cls = barrier_hole_class(b);
        if cls == "none" || b.line.len() < 2 || b.height < 0.2 {
            continue;
        }
        let pts = line(&b.line);
        let mut taken: Vec<(f64, f64)> = b.gates.iter().map(|g| (g.from, g.to)).collect();
        for h in &b.holes {
            taken.push((h.at - h.width * 0.5, h.at + h.width * 0.5));
        }
        let max_top = (b.height - 0.01).max(0.05);
        let try_open = |taken: &mut Vec<(f64, f64)>, holes: &mut Vec<FenceHole>, s0: f64, width: f64, bottom: f64, top: f64, kind: &str| -> bool {
            let top = top.min(max_top);
            if top <= bottom || width <= 0.02 {
                return false;
            }
            if taken.iter().any(|&(a, e)| !(s0 + width + KEEP_APART < a || s0 - KEEP_APART > e)) {
                return false;
            }
            taken.push((s0, s0 + width));
            holes.push(FenceHole { at: s0 + width * 0.5, width, bottom, top, kind: kind.into() });
            true
        };
        let mut s_a = 0.0;
        for w in pts.windows(2) {
            let len = gx::dist(w[0], w[1]);
            let s_b = s_a + len;
            let mut had_gap = false;
            if len >= 4.0 && rng.chance(0.12) {
                let width = rng.range(0.08, 0.16);
                let s0 = rng.range(s_a + 0.6, s_b - 0.6 - width);
                let bottom = if rng.chance(0.5) { 0.0 } else { rng.range(0.05, 0.40) };
                let top = bottom + rng.range(0.12, 0.30);
                if try_open(&mut taken, &mut b.holes, s0, width, bottom, top, "hole") {
                    holes_n += 1;
                }
            }
            if len >= 2.0 {
                let specs: &[(f64, f64, f64, f64, f64)] = match cls {
                    "panel" => &[(0.75, 0.30, 1.40, 0.035, 0.08), (0.03, 0.12, 0.22, max_top, max_top)],
                    "chain_link" => &[(0.08, 0.30, 0.80, 0.10, 0.25)],
                    "hedge" => &[(0.35, 0.10, 0.40, 0.10, 0.30)],
                    "masonry" => &[(0.05, 0.06, 0.12, 0.06, 0.10)],
                    _ => &[],
                };
                for &(chance, w_lo, w_hi, h_lo, h_hi) in specs {
                    if !rng.chance(chance) {
                        continue;
                    }
                    let width = rng.range(w_lo, w_hi).min(len - 0.6);
                    if width > 0.02 {
                        let s0 = rng.range(s_a + 0.3, s_b - 0.3 - width);
                        let top = if h_hi > h_lo { rng.range(h_lo, h_hi) } else { h_lo };
                        if try_open(&mut taken, &mut b.holes, s0, width, 0.0, top, "gap") {
                            gaps_n += 1;
                            had_gap = true;
                        }
                    }
                }
            }
            if len >= 2.0 && !had_gap && rng.chance(0.16) {
                let mid = gx::lerp(w[0], w[1], 0.5);
                let across = gx::mul(gx::perp(gx::norm(gx::sub(w[1], w[0]))), GARDEN_REACH);
                let p_pos = gx::add(mid, across);
                let p_neg = gx::sub(mid, across);
                if gardens.iter().any(|g| common::inside(p_pos, g)) && gardens.iter().any(|g| common::inside(p_neg, g)) {
                    if try_open(&mut taken, &mut b.holes, (s_a + s_b - HEDGEHOG_M) * 0.5, HEDGEHOG_M, 0.0, HEDGEHOG_M, "hedgehog") {
                        hh_n += 1;
                    }
                }
            }
            s_a = s_b;
        }
        b.holes.sort_by(|x, y| x.at.total_cmp(&y.at));
    }
    if holes_n + gaps_n + hh_n > 0 {
        c.ledger.infer("fill/lot: worn fence holes and under-fence gaps", holes_n + gaps_n);
        c.ledger.infer("fill/lot: 13 cm garden-to-garden hedgehog highways", hh_n);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use map::ledger::Ledger;
    use map::schema::{Lot, Meta};

    #[test]
    fn fence_holes_generate_gaps_and_hedgehog_highways() {
        let lot_ring = |x0: f64, x1: f64| vec![[x0, 0.0], [x1, 0.0], [x1, 20.0], [x0, 20.0], [x0, 0.0]];
        let mut m = Map {
            meta: Meta { lat: 51.5, lon: -0.1, half_size: 80.0, ..Meta::default() },
            lots: vec![
                Lot { id: 0, rings: vec![lot_ring(0.0, 10.0)], land_use: "residential".into(), house: Some(1), ..Lot::default() },
                Lot { id: 1, rings: vec![lot_ring(10.0, 20.0)], land_use: "residential".into(), house: Some(2), ..Lot::default() },
            ],
            barriers: (0..40)
                .map(|i| Barrier {
                    kind: "wall".into(),
                    material: "brick".into(),
                    line: vec![[10.0, (i as f64) * 0.1 + 1.0], [10.0, (i as f64) * 0.1 + 15.0]],
                    height: 1.8,
                    ..Barrier::default()
                })
                .collect(),
            ..Map::default()
        };
        let mut ledger = Ledger::default();
        let mut ctx = Ctx { map: &mut m, area: None, ledger: &mut ledger, country: Some("GBR".into()) };
        fence_holes(&mut ctx);
        let hh: Vec<_> = m.barriers.iter().flat_map(|b| b.holes.iter()).filter(|h| h.kind == "hedgehog").collect();
        assert!(!hh.is_empty(), "expected 13 cm hedgehog highways between UK residential gardens");
        for h in hh {
            assert!((h.width - 0.13).abs() < 1e-6);
            assert!((h.top - 0.13).abs() < 1e-6);
            assert_eq!(h.bottom, 0.0);
        }
    }

    #[test]
    fn tie_ends_snaps_dangling_fence_to_building() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap().parent().unwrap();
        map::defs::init(root);
        let mut m = Map {
            meta: Meta { half_size: 40.0, ..Meta::default() },
            buildings: vec![map::schema::Building {
                id: 1,
                class: "house".into(),
                rings: vec![vec![[0.0, 0.0], [8.0, 0.0], [8.0, 8.0], [0.0, 8.0], [0.0, 0.0]]],
                ..Default::default()
            }],
            lots: vec![Lot {
                id: 0,
                rings: vec![vec![[-5.0, -5.0], [20.0, -5.0], [20.0, 20.0], [-5.0, 20.0], [-5.0, -5.0]]],
                land_use: "residential".into(),
                house: Some(1),
                ..Lot::default()
            }],
            barriers: vec![Barrier {
                kind: "fence".into(),
                material: "wood".into(),
                line: vec![[11.0, 4.0], [20.0, 4.0]],
                height: 1.8,
                filled_by: "lot".into(),
                ..Barrier::default()
            }],
            ..Map::default()
        };
        let mut ledger = Ledger::default();
        let mut ctx = Ctx { map: &mut m, area: None, ledger: &mut ledger, country: None };
        tie_ends(&mut ctx);
        assert_eq!(m.barriers.len(), 1);
        let first = m.barriers[0].line[0];
        assert!(first[0] <= 8.5, "expected dangling fence start to snap toward building wall x=8.0, got {:?}", first);
    }

    #[test]
    fn lot_fencing_honors_zero_observed_share_and_skips_visible_edges() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap().parent().unwrap();
        map::defs::init(root);
        let mut lots = vec![];
        let mut buildings = vec![];
        for i in 0..12 {
            let x = (i as f64) * 20.0 - 110.0;
            lots.push(Lot {
                id: i,
                rings: vec![vec![[x, 0.0], [x + 14.0, 0.0], [x + 14.0, 20.0], [x, 20.0], [x, 0.0]]],
                land_use: "residential".into(),
                house: Some(i + 1),
                buildings: vec![i],
                ..Default::default()
            });
            buildings.push(map::schema::Building {
                id: i + 1,
                class: "house".into(),
                rings: vec![vec![[x + 3.0, 4.0], [x + 11.0, 4.0], [x + 11.0, 12.0], [x + 3.0, 12.0], [x + 3.0, 4.0]]],
                ..Default::default()
            });
        }
        let mut m = Map {
            meta: Meta { half_size: 140.0, ..Meta::default() },
            buildings,
            lots,
            ..Default::default()
        };
        let mut ledger = Ledger::default();
        let d: Def = defs::load("fill/lot").unwrap();
        let mut ctx = Ctx { map: &mut m, area: None, ledger: &mut ledger, country: None };
        fences(&mut ctx, &d).unwrap();
        let added = m.barriers.iter().filter(|b| b.filled_by == "lot").count();
        assert_eq!(added, 0, "visible unfenced lots with 0% observed fences should not be fenced");
    }
}
