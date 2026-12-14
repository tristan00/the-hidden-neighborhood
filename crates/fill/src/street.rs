//! Street: the layout nothing observed. Paint runs on under the crowns that hide it from the
//! imagery (on streets seen painted elsewhere, or at the place's measured share of painted streets
//! of the class), in the style the place's observed paint has; kerbside parking where no source
//! states it, at the share measured on streets of the same class and width that state it; kerb
//! ramps at corners at the measured share of corners with a lowered kerb; stall lines in parking
//! bays; guard rails where nothing could see them. Values in `defs/fill/street.toml`.

use crate::anchor::{self, Args};
use crate::check::Check;
use crate::common::{self, line, median, Cited, Dist, Quota};
use crate::lot::Crowns;
use crate::Ctx;
use anyhow::Result;
use map::defs;
use map::gx::{self, P};
use map::schema::{Barrier, Curb, Marking, SideParking};
use serde::Deserialize;
use std::collections::BTreeMap;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Def {
    /// samples along a street this far apart (m)
    sample: f64,
    /// observing gaps that leave all paint unseen
    paint_unseen_if_gap: Vec<String>,
    /// the marking kinds that run along a street: "centre" on the centre line, "edge" in from each
    /// carriageway edge by the observed lines' median set-in
    lines: BTreeMap<String, String>,
    /// fewer seen streets of a class than this and its share is not measured
    min_streets: usize,
    /// kerbside parking: carriageway width bins (m) the shares are measured in
    parking_bins: Vec<f64>,
    min_parking: usize,
    /// kerb ramps: a lowered kerb within this distance (m) of a corner is its ramp
    ramp_reach: f64,
    min_corners: usize,
    /// share of walked corners with ramps when too few are observed
    ramp_share: Vec<Cited>,
    /// a ramp's length along the kerb (m) when too few lowered kerbs are observed
    ramp_length: Vec<Cited>,
    /// parking bays: surface kinds, and the stall width (m)
    bay_kinds: Vec<String>,
    stall_width: Vec<Cited>,
    stall_line_width: Vec<Cited>,
    /// road barriers by street class
    barrier: Vec<RoadBarrier>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RoadBarrier {
    classes: Vec<String>,
    kind: String,
    form: String,
    material: String,
    height: Vec<Cited>,
    /// out from the carriageway edge (m)
    offset: f64,
    only_if_gap: Vec<String>,
}

pub fn run(c: &mut Ctx) -> Result<()> {
    let d: Def = defs::load("fill/street")?;
    paint(c, &d);
    parking(c, &d);
    ramps(c, &d)?;
    stalls(c, &d);
    barriers(c, &d);
    Ok(())
}

/// points evenly along a line, about `step` apart, with the line's direction there
fn walk(l: &[P], step: f64) -> Vec<(P, P)> {
    let len = gx::length(l);
    let n = (len / step.max(gx::gd().eps_len)).ceil().max(1.0) as usize;
    (0..=n).map(|k| gx::along(l, len * k as f64 / n as f64)).collect()
}

/// for each street, which samples the imagery could not see
fn hidden_samples(c: &Ctx, d: &Def) -> Vec<Vec<(P, P, bool)>> {
    let unseen = d.paint_unseen_if_gap.iter().any(|g| c.ledger.gaps.contains_key(g));
    let crowns = Crowns::new(c.map);
    c.map
        .streets
        .iter()
        .map(|s| {
            let l = line(&s.line);
            walk(&l, d.sample).into_iter().map(|(q, u)| (q, u, unseen || crowns.hides(q))).collect()
        })
        .collect()
}

fn paint(c: &mut Ctx, d: &Def) {
    let hidden = hidden_samples(c, d);
    // observed paint by street and kind, and its style
    let mut on: BTreeMap<(usize, String), usize> = BTreeMap::new();
    let mut style: BTreeMap<String, Dist> = BTreeMap::new();
    let mut setin: BTreeMap<String, Vec<f64>> = BTreeMap::new();
    let mut idx = gx::SegIndex::new();
    for (i, s) in c.map.streets.iter().enumerate() {
        idx.add_line(&line(&s.line), i);
    }
    for mk in c.map.markings.iter().filter(|mk| mk.filled_by.is_empty() && d.lines.contains_key(&mk.kind)) {
        let Some(mid) = mk.line.get(mk.line.len() / 2) else { continue };
        let q = common::p(*mid);
        let reach = c.map.streets.iter().map(|s| s.half[0].max(s.half[1])).fold(0.0, f64::max);
        if let Some((foot, dd, si)) = idx.near(q, reach) {
            *on.entry((si, mk.kind.clone())).or_default() += 1;
            let l = line(&c.map.streets[si].line);
            let (_, _, k) = gx::line_closest(foot, &l);
            let side = if gx::cross(gx::sub(l[k + 1], l[k]), gx::sub(q, l[k])) > 0.0 { 0 } else { 1 };
            setin.entry(mk.kind.clone()).or_default().push(c.map.streets[si].half[side] - dd);
            style.entry(mk.kind.clone()).or_default().add(&format!("{}|{}|{}|{}", mk.width, mk.dash[0], mk.dash[1], mk.color));
        }
    }
    let mut q: BTreeMap<(String, String), Quota> = BTreeMap::new();
    let mut added = 0;
    for (kind, at) in &d.lines {
        let Some(st) = style.get_mut(kind) else {
            c.ledger.gap(&format!("fill/street {kind} paint"), "no observed paint of the kind gives its style");
            continue;
        };
        // the share of fully seen streets of each class carrying the kind
        let mut share: BTreeMap<String, (usize, usize)> = BTreeMap::new();
        for (i, s) in c.map.streets.iter().enumerate() {
            if hidden[i].iter().all(|x| !x.2) {
                let e = share.entry(s.class.clone()).or_default();
                e.1 += 1;
                e.0 += usize::from(on.contains_key(&(i, kind.clone())));
            }
        }
        let style_key = st.draw().unwrap_or_default();
        let parts: Vec<f64> = style_key.split('|').take(3).filter_map(|x| x.parse().ok()).collect();
        let colour = style_key.split('|').nth(3).unwrap_or("").to_string();
        for i in 0..c.map.streets.len() {
            let runs: Vec<Vec<(P, P)>> = hidden[i].split(|x| !x.2).filter(|r| r.len() >= 2).map(|r| r.iter().map(|x| (x.0, x.1)).collect()).collect();
            if runs.is_empty() {
                continue;
            }
            let s = &c.map.streets[i];
            let painted = on.contains_key(&(i, kind.clone())) || {
                let (k, n) = share.get(&s.class).copied().unwrap_or((0, 0));
                n >= d.min_streets && q.entry((kind.clone(), s.class.clone())).or_default().yes(k as f64 / n as f64)
            };
            if !painted || (kind == "centre" && s.oneway) {
                continue;
            }
            let offs: Vec<(f64, usize)> = if at == "centre" {
                vec![(0.0, 0)]
            } else {
                let si = median(setin.get(kind).cloned().unwrap_or_default()).unwrap_or(0.0).max(0.0);
                [0, 1].iter().map(|&side| (s.half[side] - si, side)).collect()
            };
            for run in &runs {
                for &(off, side) in &offs {
                    let pts: Vec<[f64; 2]> = run.iter().map(|(q, u)| {
                        let n = if side == 0 { gx::perp(*u) } else { gx::mul(gx::perp(*u), -1.0) };
                        common::pt(gx::add(*q, gx::mul(n, off)))
                    }).collect();
                    c.map.markings.push(Marking { kind: kind.clone(), line: pts, width: parts.first().copied().unwrap_or(0.0), dash: [parts.get(1).copied().unwrap_or(0.0), parts.get(2).copied().unwrap_or(0.0)], color: colour.clone(), inferred: false, filled_by: "street".into(), attrs: Default::default() });
                    added += 1;
                }
            }
        }
    }
    c.ledger.infer("fill/street: paint under crowns that hid it from the imagery (observed style)", added);
}

fn parking(c: &mut Ctx, d: &Def) {
    let bin = |w: f64| d.parking_bins.iter().filter(|e| w >= **e).count();
    let mut seen: BTreeMap<(String, usize), Dist> = BTreeMap::new();
    let mut by_key: BTreeMap<String, SideParking> = BTreeMap::new();
    for s in &c.map.streets {
        let b = bin(s.half[0] + s.half[1]);
        for p in s.parking.iter().filter(|p| !p.position.is_empty()) {
            let key = format!("{}|{}|{}", p.position, p.orientation, p.depth);
            seen.entry((s.class.clone(), b)).or_default().add(&key);
            by_key.insert(key, p.clone());
        }
    }
    let n: usize = seen.values().map(Dist::n).sum();
    if n < d.min_parking {
        c.ledger.gap("fill/street parking", format!("{n} street sides state their parking (fewer than {})", d.min_parking));
        return;
    }
    c.ledger.param("fill/street parking/stated_sides", serde_json::json!(n), true, n);
    let mut added = 0;
    for s in c.map.streets.iter_mut() {
        let b = bin(s.half[0] + s.half[1]);
        let Some(dist) = seen.get_mut(&(s.class.clone(), b)).filter(|x| x.n() >= d.min_parking) else { continue };
        let mut any = false;
        for side in 0..2 {
            if s.parking[side].position.is_empty() {
                if let Some(p) = dist.draw().and_then(|k| by_key.get(&k).cloned()) {
                    s.parking[side] = p;
                    any = true;
                    added += 1;
                }
            }
        }
        if any {
            s.filled.push("parking".into());
        }
    }
    c.ledger.infer("fill/street: kerbside parking drawn from streets of the class and width that state it", added);
}

fn ramps(c: &mut Ctx, d: &Def) -> Result<()> {
    let opt = toml::Table::new();
    let corners = anchor::sites(c.map, &Args { name: "corner", step: 0.0, offset: 0.0, opt: &opt })?;
    let corners: Vec<_> = corners.list.into_iter().filter(|s| s.tags.get("walk").is_some_and(|w| w == "yes")).collect();
    let lowered: Vec<(Vec<P>, f64)> = c.map.curbs.iter().filter(|k| k.lowered && k.filled_by.is_empty()).map(|k| (line(&k.line), gx::length(&line(&k.line)))).collect();
    let has = |q: P| lowered.iter().any(|(l, _)| gx::line_dist(q, l) <= d.ramp_reach);
    let n = corners.len();
    let k = corners.iter().filter(|s| has(s.p)).count();
    let share = common::measured_or(c, "fill/street ramps/share", (n > 0).then(|| k as f64 / n as f64), n, d.min_corners, &d.ramp_share);
    // a ramp's length from the lowered kerbs at corners (the others are drive crossings)
    let at_corner: Vec<f64> = lowered.iter().filter(|(l, _)| corners.iter().any(|s| gx::line_dist(s.p, l) <= d.ramp_reach)).map(|x| x.1).collect();
    let len = common::measured_or(c, "fill/street ramps/length", median(at_corner.clone()), at_corner.len(), d.min_corners, &d.ramp_length);
    let (Some(share), Some(len)) = (share, len) else {
        c.ledger.gap("fill/street kerb ramps", "no measured or cited share and length");
        return Ok(());
    };
    let free = n - k;
    let rate = if free > 0 { ((share * n as f64 - k as f64) / free as f64).clamp(0.0, 1.0) } else { 0.0 };
    let mut q = Quota::default();
    let mut added = 0;
    for s in corners.iter().filter(|s| !has(s.p)) {
        if !q.yes(rate) {
            continue;
        }
        let along = gx::mul(gx::perp(s.dir), len * 0.5);
        c.map.curbs.push(Curb { line: vec![common::pt(gx::sub(s.p, along)), common::pt(gx::add(s.p, along))], height: 0.0, lowered: true, inferred: false, filled_by: "street".into() });
        added += 1;
    }
    c.ledger.infer("fill/street: kerb ramps at walked corners (share of corners with a lowered kerb)", added);
    Ok(())
}

fn stalls(c: &mut Ctx, d: &Def) {
    let (Some(w), Some(lw)) = (common::cited(c, &d.stall_width).and_then(|x| common::num(&x.value)), common::cited(c, &d.stall_line_width).and_then(|x| common::num(&x.value))) else {
        c.ledger.gap("fill/street parking stalls", "no stall width whose source covers the place");
        return;
    };
    let painted: Vec<P> = c.map.markings.iter().filter(|m| m.kind == "parking").filter_map(|m| m.line.first().map(|q| common::p(*q))).collect();
    let mut added = 0;
    let bays: Vec<(P, P, f64, f64)> = c.map.surfaces.iter().filter(|s| d.bay_kinds.contains(&s.kind)).filter(|s| !painted.iter().any(|q| s.rings.first().is_some_and(|r| common::inside(*q, &line(r))))).filter_map(|s| gx::obb(&gx::poly_of(&s.rings))).collect();
    for (ctr, u, hl, hw) in bays {
        // stalls stand across the bay's long side, their lines from one long side in
        let n = (hl * 2.0 / w).floor() as usize;
        let v = gx::perp(u);
        for k in 0..=n {
            let a = gx::add(ctr, gx::mul(u, -hl + k as f64 * w));
            c.map.markings.push(Marking { kind: "parking".into(), line: vec![common::pt(gx::sub(a, gx::mul(v, hw))), common::pt(gx::add(a, gx::mul(v, hw)))], width: lw, dash: [0.0, 0.0], color: String::new(), inferred: false, filled_by: "street".into(), attrs: Default::default() });
            added += 1;
        }
    }
    c.ledger.infer("fill/street: stall lines in parking bays with no paint read", added);
}

fn barriers(c: &mut Ctx, d: &Def) {
    let check = Check::new(c.map);
    let mut added = 0;
    for rb in &d.barrier {
        if let Some(g) = rb.only_if_gap.iter().find(|g| !c.ledger.gaps.contains_key(*g)) {
            c.ledger.observe(&format!("fill/street {}: not filled, the sources could see them ({g} ran)", rb.kind), 1);
            continue;
        }
        let Some(h) = common::cited(c, &rb.height).and_then(|x| common::num(&x.value)) else { continue };
        for i in 0..c.map.streets.len() {
            let s = &c.map.streets[i];
            if !rb.classes.contains(&s.class) {
                continue;
            }
            let l = line(&s.line);
            for side in [0, 1] {
                let off = s.half[side] + rb.offset;
                let pts: Vec<P> = walk(&l, d.sample).into_iter().map(|(q, u)| {
                    let n = if side == 0 { gx::perp(u) } else { gx::mul(gx::perp(u), -1.0) };
                    gx::add(q, gx::mul(n, off))
                }).collect();
                if pts.len() < 2 || check.line_fault(&pts, 0.0, d.sample).is_some_and(|f| f == crate::check::Fault::Building) {
                    continue;
                }
                c.map.barriers.push(Barrier { kind: rb.kind.clone(), material: rb.material.clone(), line: pts.iter().map(|q| common::pt(*q)).collect(), height: h, gates: vec![], lot: None, inferred: false, source: "fill".into(), form: rb.form.clone(), base: None, thickness: None, see_through: None, attr_src: Default::default(), filled_by: "street".into(), ..Default::default() });
                added += 1;
            }
        }
    }
    c.ledger.infer("fill/street: road barriers where nothing could see them", added);
}

#[cfg(test)]
mod tests {
    use super::*;
    use map::ledger::Ledger;
    use map::schema::{Map, Street};

    fn street(i: usize, class: &str, stated: bool) -> Street {
        let y = i as f64 * 30.0;
        let p = SideParking { position: "lane".into(), orientation: "parallel".into(), depth: 2.0 };
        Street { id: i, class: class.into(), line: vec![[0.0, y], [100.0, y]], half: [4.0, 4.0], parking: if stated { [p.clone(), p] } else { Default::default() }, ..Default::default() }
    }

    #[test]
    fn street_parking_is_drawn_from_streets_of_the_class_and_width_that_state_it() {
        map::defs::init(&map::defs::test_root());
        let mut m = Map::default();
        // six residential streets state parking lanes on both sides, two do not; services state none
        for i in 0..6 {
            m.streets.push(street(i, "residential", true));
        }
        m.streets.push(street(6, "residential", false));
        m.streets.push(street(7, "residential", false));
        m.streets.push(street(8, "service", false));
        let d: Def = defs::load("fill/street").unwrap();
        let mut l = Ledger::default();
        let mut c = Ctx { map: &mut m, ledger: &mut l, country: None };
        parking(&mut c, &d);
        for i in [6, 7] {
            assert!(m.streets[i].parking.iter().all(|p| p.position == "lane" && p.depth == 2.0), "street {i}");
            assert_eq!(m.streets[i].filled, vec!["parking".to_string()]);
        }
        assert!(m.streets[8].parking.iter().all(|p| p.position.is_empty()), "no stated parking of the class");
        assert!(m.streets[0].filled.is_empty(), "stated parking stays");
    }
}
