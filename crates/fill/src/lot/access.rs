//! Access on lots the imagery could not see: drives from the street to the house, walks from the
//! door to the street, patios against the back wall, each at the share of seen lots that have one,
//! sized as the observed ones are. Observed doors, drives and walks are never moved.

use super::{samples, Crowns};
use crate::anchor::lot::{front, house};
use crate::check::Check;
use crate::common::{self, line, median, outer, Cited, Quota};
use crate::Ctx;
use anyhow::Result;
use geo::{Area, Intersects};
use map::gx::{self, P};
use map::schema::{Map, Surface};
use serde::Deserialize;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Def {
    /// observing gaps that leave every drive, walk or patio unseen
    pub unseen_if_gap: Vec<String>,
    pub drive_kinds: Vec<String>,
    pub walk_kinds: Vec<String>,
    pub patio_kinds: Vec<String>,
    /// a walk, drive or patio this close (m) to a door serves it
    pub door_reach: f64,
    /// fewer seen lots than this and a share is not measured
    pub min_lots: usize,
    /// fewer observed surfaces than this and their size is not measured
    pub min_samples: usize,
    pub walk_width: Vec<Cited>,
    pub drive_width: Vec<Cited>,
}

fn kinds_near(m: &Map, kinds: &[String], q: P, r: f64) -> bool {
    let pt = geo::Point(q);
    m.surfaces.iter().filter(|s| kinds.contains(&s.kind)).any(|s| {
        let poly = gx::poly_of(&s.rings);
        poly.intersects(&pt) || s.rings.iter().any(|ring| gx::line_dist(q, &line(ring)) <= r)
    })
}

/// widths of observed surfaces of these kinds: twice the area over the perimeter, a strip's width
/// whatever way it bends
fn widths(m: &Map, kinds: &[String]) -> Vec<f64> {
    m.surfaces
        .iter()
        .filter(|s| kinds.contains(&s.kind) && s.filled_by.is_empty())
        .filter_map(|s| {
            let poly = gx::poly_of(&s.rings);
            let per: f64 = s.rings.iter().map(|r| gx::length(&line(r))).sum();
            (per > 0.0).then(|| 2.0 * poly.unsigned_area() / per)
        })
        .collect()
}

fn areas(m: &Map, kinds: &[String]) -> Vec<f64> {
    m.surfaces.iter().filter(|s| kinds.contains(&s.kind) && s.filled_by.is_empty()).map(|s| gx::poly_of(&s.rings).unsigned_area()).collect()
}

fn lot_has(m: &Map, li: usize, kinds: &[String]) -> bool {
    let lp = gx::poly_of(&m.lots[li].rings);
    m.surfaces.iter().filter(|s| kinds.contains(&s.kind)).any(|s| s.lot == Some(li) || gx::poly_of(&s.rings).intersects(&lp))
}

fn surface(kind: &str, ring: Vec<[f64; 2]>, lot: usize) -> Surface {
    Surface { kind: kind.into(), rings: vec![ring], lot: Some(lot), inferred: false, source: "fill".into(), lift: 0.0, filled_by: "lot".into(), ..Default::default() }
}

pub fn run(c: &mut Ctx, d: &super::Def, check: &mut Check) -> Result<()> {
    let a = &d.access;
    let unseen = a.unseen_if_gap.iter().any(|g| c.ledger.gaps.contains_key(g));
    let crowns = Crowns::new(c.map);
    let lots: Vec<usize> = (0..c.map.lots.len()).filter(|&i| house(c.map, &c.map.lots[i]).is_some() && front(&c.map.lots[i]).is_some()).collect();
    // a lot's front (or back) is hidden when the imagery did not look or crowns cover it
    let hidden = |m: &Map, li: usize, back: bool| -> bool {
        if unseen {
            return true;
        }
        let l = &m.lots[li];
        let (mid, dir) = front(l).expect("lots with a front");
        let h = outer(&m.buildings[house(m, l).expect("lots with a house")]);
        let (w, _, _) = gx::line_closest(mid, &h);
        let probe = if back { gx::sub(common::centroid(&h), gx::mul(dir, gx::dist(w, common::centroid(&h)) * 2.0)) } else { mid };
        crowns.hides_line(&[w, probe], d.sample)
    };
    let walk_w = common::measured_or(c, "fill/lot walks/width", median(widths(c.map, &a.walk_kinds)), widths(c.map, &a.walk_kinds).len(), a.min_samples, &a.walk_width);
    let drive_w = common::measured_or(c, "fill/lot drives/width", median(widths(c.map, &a.drive_kinds)), widths(c.map, &a.drive_kinds).len(), a.min_samples, &a.drive_width);
    let patio_a = common::measured_or(c, "fill/lot patios/area", median(areas(c.map, &a.patio_kinds)), areas(c.map, &a.patio_kinds).len(), a.min_samples, &[]);
    // shares on the seen lots
    let share = |c: &mut Ctx, what: &str, has: &dyn Fn(&Map, usize) -> bool, back: bool| -> Option<f64> {
        let seen: Vec<usize> = lots.iter().copied().filter(|&li| !hidden(c.map, li, back)).collect();
        let n = seen.len();
        let k = seen.iter().filter(|&&li| has(c.map, li)).count();
        common::measured_or(c, &format!("fill/lot {what}/share"), (n > 0).then(|| k as f64 / n as f64), n, a.min_lots, &[])
    };
    let drive_share = share(c, "drives", &|m, li| m.lots[li].driveway || lot_has(m, li, &a.drive_kinds), false);
    let door_served = |m: &Map, li: usize| -> bool {
        let b = &m.buildings[house(m, &m.lots[li]).expect("house")];
        b.doors.iter().any(|dr| kinds_near(m, &[a.walk_kinds.clone(), a.drive_kinds.clone(), a.patio_kinds.clone()].concat(), common::p(dr.p), a.door_reach))
    };
    let walk_share = share(c, "walks", &door_served, false);
    let patio_share = share(c, "patios", &|m, li| lot_has(m, li, &a.patio_kinds), true);
    let carriage = gx::union_all(
        &c.map
            .streets
            .iter()
            .filter(|s| !s.bridge && !s.context && s.lanes > 0)
            .map(|s| gx::strip(&line(&s.line), s.half[0], s.half[1]))
            .collect::<Vec<_>>(),
    );
    let mut carriage_edge = gx::SegIndex::new();
    carriage_edge.add_mp(&carriage, 0);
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
    let max_apron = c.map.streets.iter().filter(|s| !s.context).flat_map(|s| [s.verge[0] + s.sidewalk[0], s.verge[1] + s.sidewalk[1]]).fold(0.0f64, f64::max) + c.map.streets.iter().filter(|s| !s.context).flat_map(|s| s.half).fold(0.0f64, f64::max) + a.door_reach;
    let (mut q_drive, mut q_walk, mut q_patio) = (Quota::default(), Quota::default(), Quota::default());
    let (mut drives, mut walks, mut patios, mut refused) = (0, 0, 0, 0);
    for &li in &lots {
        let l = c.map.lots[li].clone();
        let l = &l;
        let hi = house(c.map, l).expect("house");
        let (mid, dir) = front(l).expect("front");
        let h = outer(&c.map.buildings[hi]);
        let lot_ring = line(&l.rings[0]);
        // drive: from the frontage straight in to the house's front, beside the house, with an
        // apron crossing any verge to the carriageway (leaving sidewalks whole)
        if let (Some(s), Some(w)) = (drive_share, drive_w) {
            if hidden(c.map, li, false) && !(l.driveway || lot_has(c.map, li, &a.drive_kinds)) && q_drive.yes(s) {
                let fl = l.frontage.iter().max_by(|a, b| gx::length(&line(a)).total_cmp(&gx::length(&line(b)))).map(|f| line(f)).unwrap_or_default();
                let depth = h.iter().map(|q| gx::dot(gx::sub(mid, *q), dir)).fold(0.0, f64::max);
                let len = gx::length(&fl);
                let mut done = false;
                for k in 0..((len / w).floor() as usize) {
                    let (at, _) = gx::along(&fl, w * (k as f64 + 0.5));
                    let end = gx::sub(at, gx::mul(dir, depth));
                    let strip = [at, end];
                    let Some((reach, _)) = carriage_edge.ray(at, dir, max_apron) else { continue };
                    let kerb_pt = gx::add(at, gx::mul(dir, reach));
                    if check.line_fault(&strip, w * 0.5, d.sample).is_none()
                        && check.line_fault(&[at, kerb_pt], w * 0.5, d.sample).is_none()
                        && samples(&strip, d.sample).iter().all(|q| common::inside(*q, &lot_ring) || gx::line_dist(*q, &lot_ring) < w)
                    {
                        let drive_ring = common::rect(gx::lerp(at, end, 0.5), dir, w, depth);
                        let drive_poly = gx::minus(&gx::poly_of(&vec![drive_ring]), &sidewalks);
                        for r in gx::rings_of(&drive_poly) {
                            c.map.surfaces.push(surface(&a.drive_kinds[0], r, li));
                        }
                        if reach > gx::gd().eps_len {
                            let apron_ring = common::rect(gx::lerp(at, kerb_pt, 0.5), dir, w, reach);
                            let apron_poly = gx::minus(&gx::minus(&gx::poly_of(&vec![apron_ring]), &sidewalks), &carriage);
                            for r in gx::rings_of(&apron_poly) {
                                c.map.surfaces.push(Surface { kind: a.drive_kinds[0].clone(), rings: vec![r], lot: None, inferred: false, source: "fill".into(), lift: 0.0, filled_by: "lot".into(), ..Default::default() });
                            }
                        }
                        c.map.lots[li].filled.push("driveway".into());
                        drives += 1;
                        done = true;
                        break;
                    }
                }
                if !done {
                    refused += 1;
                }
            }
        }
        let m = &*c.map;
        // walk: from the door out and along to the frontage
        if let (Some(s), Some(w)) = (walk_share, walk_w) {
            if hidden(m, li, false) && !door_served(m, li) && q_walk.yes(s) {
                if let Some(dr) = m.buildings[hi].doors.first() {
                    let (dp, dd) = (common::p(dr.p), common::p(dr.dir));
                    let fl = l.frontage.iter().flat_map(|f| line(f)).collect::<Vec<_>>();
                    let target = if fl.len() >= 2 { gx::line_closest(dp, &fl).0 } else { mid };
                    let start = gx::add(dp, gx::mul(dd, w * 0.5));
                    let bend = gx::add(start, gx::mul(dd, gx::dot(gx::sub(target, start), dd).max(0.0)));
                    let path = if gx::dist(bend, start) > w && gx::dist(bend, target) > w { vec![start, bend, target] } else { vec![start, target] };
                    if check.line_fault(&path[..], w * 0.5, d.sample).is_none() {
                        let poly = gx::strip(&path, w * 0.5, w * 0.5);
                        for ring in gx::rings_of(&poly) {
                            c.map.surfaces.push(surface(&a.walk_kinds[0], ring, li));
                        }
                        walks += 1;
                    } else {
                        refused += 1;
                    }
                }
            }
        }
        let m = &*c.map;
        // patio: against the middle of the back wall
        if let (Some(s), Some(area)) = (patio_share, patio_a) {
            if hidden(m, li, true) && !lot_has(m, li, &a.patio_kinds) && q_patio.yes(s) {
                let side = area.sqrt();
                let back = crate::common::ring_walk(&h, f64::MAX, 0.0).into_iter().min_by(|x, y| gx::dot(x.1, dir).total_cmp(&gx::dot(y.1, dir)));
                if let Some((_, n, edge, _)) = back {
                    let wall_mid = gx::lerp(h[edge], h[edge + 1], 0.5);
                    // touching the wall, not in it
                    let centre = gx::add(wall_mid, gx::mul(n, side * 0.5 + crate::check::def().margin + gx::gd().eps_len));
                    if check.fault(centre, side * 0.5).is_none() && common::inside(centre, &lot_ring) {
                        check.take(centre, side * 0.5);
                        c.map.surfaces.push(surface(&a.patio_kinds[0], common::rect(centre, n, side, side), li));
                        patios += 1;
                    } else {
                        refused += 1;
                    }
                }
            }
        }
    }
    c.ledger.infer("fill/lot: drives on lots whose front the imagery could not see (measured share)", drives);
    c.ledger.infer("fill/lot: walks from the door to the street where the imagery could not see (measured share)", walks);
    c.ledger.infer("fill/lot: patios against the back wall where the imagery could not see (measured share)", patios);
    c.ledger.observe("fill/lot: drives, walks or patios refused by check", refused);
    Ok(())
}
