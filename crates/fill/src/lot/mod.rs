//! Lot: what the sources could not see on lots. Lot edges hidden from the observing sources (under
//! tree crowns, or everywhere when no lidar looked for fences) get fences at the place's measured
//! share of fenced edges by side (front, side, back), in the measured mix of kinds, forms and
//! heights; filled fences get gates at the measured rate and every fenced-in lot one way out;
//! `access` adds drives, walks and patios. Values in `defs/fill/lot.toml`.

mod access;

use crate::check::Check;
use crate::common::{self, line, median, Cited, Dist, Near, Quota};
use crate::Ctx;
use anyhow::Result;
use map::defs;
use map::gx::{self, SegIndex, P};
use map::schema::{Barrier, Gate, Map};
use serde::Deserialize;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Def {
    /// samples along a lot edge this far apart (m)
    pub sample: f64,
    /// a barrier within this distance (m) of a sample runs on the edge
    pub reach: f64,
    /// observing gaps that leave every lot edge unseen (the fence detectors did not run)
    pub unseen_if_gap: Vec<String>,
    /// fewer observed edges of a side than this and the share is not measured (nothing is filled)
    pub min_edges: usize,
    /// fewer observed gates than this and the gate rate and width are not measured
    pub min_gates: usize,
    /// gate width (m) when too few gates are observed
    pub gate_width: Vec<Cited>,
    /// a filled fence shorter than this (m) is left out
    pub min_length: f64,
    /// lots of these uses (regex-free: exact values, `*` for any) get fences
    pub uses: Vec<String>,
    pub access: access::Def,
}

/// a sample is hidden from above when it lies under a tree's crown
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
    /// whether most of a line lies under crowns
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
    gates(c, &d);
    let mut check = Check::new(c.map);
    access::run(c, &d, &mut check)?;
    open_crossings(c, &d);
    Ok(())
}

struct Edge {
    lot: usize,
    line: Vec<P>,
    side: &'static str,
    /// observed barriers on it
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
        if !d.uses.iter().any(|u| u == "*" || *u == l.land_use) || l.house.is_none() {
            continue;
        }
        let Some(r) = l.rings.first().map(|r| line(r)) else { continue };
        let front = crate::anchor::lot::front(l).map(|x| x.1);
        let ccw = r.windows(2).map(|w| gx::cross(w[0], w[1])).sum::<f64>() > 0.0;
        for w in r.windows(2) {
            // an edge two lots share is one fence
            let key = if (w[0].x, w[0].y) < (w[1].x, w[1].y) { format!("{:?}{:?}", w[0], w[1]) } else { format!("{:?}{:?}", w[1], w[0]) };
            if !seen_keys.insert(key) || gx::dist(w[0], w[1]) < d.min_length {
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
            out.push(Edge { lot: li, line: vec![w[0], w[1]], side: side_of(n, front), on, hidden });
        }
    }
    out
}

fn fences(c: &mut Ctx, d: &Def) -> Result<()> {
    let es = edges(c, d);
    // measured on the edges the sources could see
    let mut share: BTreeMap<&str, (f64, f64, usize)> = BTreeMap::new();
    let mut mix: BTreeMap<&str, Dist> = BTreeMap::new();
    let mut heights: BTreeMap<String, Vec<f64>> = BTreeMap::new();
    for e in es.iter().filter(|e| !e.hidden) {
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
    let mut q: BTreeMap<&str, Quota> = BTreeMap::new();
    let (mut added, mut refused) = (0, 0);
    for side in ["front", "side", "back"] {
        let Some(&(fenced, total, n)) = share.get(side) else { continue };
        let measured = (total > 0.0).then(|| fenced / total);
        let Some(rate) = common::measured_or(c, &format!("fill/lot fences/{side}/share"), measured, n, d.min_edges, &[]) else {
            c.ledger.gap(&format!("fill/lot fences on {side} edges"), format!("{n} seen edges (fewer than {})", d.min_edges));
            continue;
        };
        let Some(dist) = mix.get_mut(side) else { continue };
        for e in es.iter().filter(|e| e.hidden && e.on.is_empty() && e.side == side) {
            if !q.entry(side).or_default().yes(rate) {
                continue;
            }
            let Some(key) = dist.draw() else { continue };
            if check.line_fault(&e.line, 0.0, d.sample).is_some()
                || e.line.windows(2).any(|w| aprons.iter().any(|&(a, b, _)| gx::seg_cross(w[0], w[1], a, b).is_some()))
            {
                refused += 1;
                continue;
            }
            let parts: Vec<&str> = key.split('|').collect();
            let height = median(heights.get(&key).cloned().unwrap_or_default()).unwrap_or(0.0);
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
            c.map.lots[e.lot].barriers.push(c.map.barriers.len() - 1);
            added += 1;
        }
    }
    c.ledger.infer("fill/lot: fences on lot edges hidden from the sources (measured share and mix by side)", added);
    c.ledger.observe("fill/lot: fences refused by check (a building or carriageway on the edge)", refused);
    Ok(())
}

/// gates on filled fences at the observed rate per length, and one on every lot fenced all round
fn gates(c: &mut Ctx, d: &Def) {
    let m = &*c.map;
    let fenced: Vec<&Barrier> = m.barriers.iter().filter(|b| b.filled_by.is_empty() && matches!(b.kind.as_str(), "fence" | "wall" | "hedge")).collect();
    let length: f64 = fenced.iter().map(|b| gx::length(&line(&b.line))).sum();
    // gates people walk through: vehicle gates are the drives' (lot access), not a fence's
    let observed: Vec<f64> = fenced.iter().flat_map(|b| b.gates.iter().filter(|g| g.filled_by.is_empty() && !g.vehicle).map(|g| g.to - g.from)).collect();
    let n = observed.len();
    let per = (n > 0).then(|| length / n as f64);
    let spacing = common::measured_or(c, "fill/lot gates/spacing", per, n, d.min_gates, &[]);
    let width = common::measured_or(c, "fill/lot gates/width", median(observed), n, d.min_gates, &d.gate_width);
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
    // a lot whose edges are all fenced, with no gate, gets one on its longest filled front or side fence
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
        // fenced all round: the barriers cover the ring (overlaps aside)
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

/// 5.2 m garage access aprons `(door_pt, outer_pt, width)` across all buildings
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

/// open any barrier (observed or filled) where a garage apron, driveway, or front walk crosses it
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
