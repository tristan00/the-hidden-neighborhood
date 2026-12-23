use super::{samples, Crowns};
use crate::anchor::lot::{front_of, house};
use crate::check::Check;
use crate::common::{self, line, outer, Cited, Quota};
use crate::Ctx;
use anyhow::Result;
use geo::{Area, Intersects};
use map::gx::{self, P};
use map::schema::{Map, Surface};
use serde::Deserialize;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Def {
    pub unseen_if_gap: Vec<String>,
    pub drive_kinds: Vec<String>,
    pub walk_kinds: Vec<String>,
    pub patio_kinds: Vec<String>,
    pub door_reach: f64,
    pub min_lots: usize,
    pub min_samples: usize,
    pub walk_width: Vec<Cited>,
    pub drive_width: Vec<Cited>,
    #[serde(default)]
    pub drive_share: Vec<Cited>,
    #[serde(default)]
    pub patio_share: Vec<Cited>,
    #[serde(default)]
    pub patio_area: Vec<Cited>,
}

fn kinds_near(m: &Map, kinds: &[String], q: P, r: f64) -> bool {
    let pt = geo::Point(q);
    m.surfaces.iter().filter(|s| kinds.contains(&s.kind)).any(|s| {
        let poly = gx::poly_of(&s.rings);
        poly.intersects(&pt) || s.rings.iter().any(|ring| gx::line_dist(q, &line(ring)) <= r)
    })
}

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

fn surface(kind: &str, ring: Vec<[f64; 2]>, lot: usize, lift: f64) -> Surface {
    Surface { kind: kind.into(), rings: vec![ring], lot: Some(lot), inferred: false, source: "fill".into(), lift, filled_by: "lot".into(), ..Default::default() }
}

pub fn run(c: &mut Ctx, d: &super::Def, check: &mut Check) -> Result<()> {
    let a = &d.access;
    let unseen = a.unseen_if_gap.iter().any(|g| c.ledger.gaps.contains_key(g));
    let crowns = Crowns::new(c.map);
    let lots: Vec<usize> = (0..c.map.lots.len()).filter(|&i| house(c.map, &c.map.lots[i]).is_some() && front_of(c.map, &c.map.lots[i]).is_some()).collect();
    let hidden = |m: &Map, li: usize, back: bool| -> bool {
        if unseen {
            return true;
        }
        let l = &m.lots[li];
        let (mid, dir) = front_of(m, l).expect("lots with a front");
        let h = outer(&m.buildings[house(m, l).expect("lots with a house")]);
        let (w, _, _) = gx::line_closest(mid, &h);
        let probe = if back { gx::sub(common::centroid(&h), gx::mul(dir, gx::dist(w, common::centroid(&h)) * 2.0)) } else { mid };
        crowns.hides_line(&[w, probe], d.sample)
    };
    let mut walk_widths = widths(c.map, &a.walk_kinds);
    let mut drive_widths = widths(c.map, &a.drive_kinds);
    let mut patio_areas = areas(c.map, &a.patio_kinds);
    let walk_w = common::measured_or(c, "fill/lot walks/width", map::median(&mut walk_widths), walk_widths.len(), a.min_samples, &a.walk_width);
    let drive_w = common::measured_or(c, "fill/lot drives/width", map::median(&mut drive_widths), drive_widths.len(), a.min_samples, &a.drive_width);
    let patio_a = common::measured_or(c, "fill/lot patios/area", map::median(&mut patio_areas), patio_areas.len(), a.min_samples, &a.patio_area);
    let share = |c: &mut Ctx, what: &str, has: &dyn Fn(&Map, usize) -> bool, back: bool, defs: &[Cited]| -> Option<f64> {
        let seen: Vec<usize> = lots.iter().copied().filter(|&li| !hidden(c.map, li, back)).collect();
        let n = seen.len();
        let k = seen.iter().filter(|&&li| has(c.map, li)).count();
        common::measured_or(c, &format!("fill/lot {what}/share"), (n > 0).then(|| k as f64 / n as f64), n, a.min_lots, defs)
    };
    let sigs = crate::signals::EnvSignals::from_ctx(c);
    let drive_share = share(c, "drives", &|m, li| m.lots[li].driveway || lot_has(m, li, &a.drive_kinds), false, &a.drive_share).map(|v| {
        let seen_drives = lots.iter().filter(|&&li| !hidden(c.map, li, false)).count();
        if seen_drives >= a.min_lots {
            v
        } else {
            let vac_mul = sigs.vacancy_share.map(|x| (1.0 - x * 0.30).clamp(0.55, 1.0)).unwrap_or(1.0);
            (v * sigs.car_density_scale() * vac_mul).clamp(0.12, 0.95)
        }
    });
    let door_served = |m: &Map, li: usize| -> bool {
        let b = &m.buildings[house(m, &m.lots[li]).expect("house")];
        b.doors.iter().any(|dr| kinds_near(m, &[a.walk_kinds.clone(), a.drive_kinds.clone(), a.patio_kinds.clone()].concat(), common::p(dr.p), a.door_reach))
    };
    let walk_share = share(c, "walks", &door_served, false, &[]);
    let patio_share = share(c, "patios", &|m, li| lot_has(m, li, &a.patio_kinds), true, &a.patio_share).map(|v| {
        let seen_patios = lots.iter().filter(|&&li| !hidden(c.map, li, true)).count();
        if seen_patios >= a.min_lots {
            v
        } else {
            let biome_shift = match sigs.fabric.climate_biome.as_deref() {
                Some("mediterranean" | "arid") => 0.12,
                Some("polar") => -0.10,
                _ => 0.0,
            };
            ((v + biome_shift) * (0.85 + 0.15 * sigs.family_prop_scale())).clamp(0.10, 0.90)
        }
    });
    crate::signals::record_provenance(
        c.ledger,
        "lot_access",
        "drive_patio_share",
        if sigs.cars_per_household.is_some() || sigs.fabric.climate_biome.is_some() {
            crate::signals::Tier::SiteObservedDist
        } else {
            crate::signals::Tier::GlobalDefault
        },
        lots.len(),
    );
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
    let (raised_verge, verge_lift) = {
        let mut parts = vec![];
        let mut lift = 0.0f64;
        for s in &c.map.surfaces {
            if s.lift > 0.0 && matches!(s.kind.as_str(), "grass" | "verge") {
                parts.push(gx::poly_of(&s.rings));
                lift = lift.max(s.lift);
            }
        }
        (gx::union_all(&parts), lift)
    };
    let max_apron = c.map.streets.iter().filter(|s| !s.context).flat_map(|s| [s.verge[0] + s.sidewalk[0], s.verge[1] + s.sidewalk[1]]).fold(0.0f64, f64::max) + c.map.streets.iter().filter(|s| !s.context).flat_map(|s| s.half).fold(0.0f64, f64::max) + a.door_reach;
    let (mut q_drive, mut q_walk, mut q_patio) = (Quota::default(), Quota::default(), Quota::default());
    let (mut drives, mut walks, mut patios, mut refused) = (0, 0, 0, 0);
    for &li in &lots {
        let l = c.map.lots[li].clone();
        let l = &l;
        let hi = house(c.map, l).expect("house");
        let (mid, dir) = front_of(c.map, l).expect("front");
        let h = outer(&c.map.buildings[hi]);
        let lot_ring = line(&l.rings[0]);
        if let (Some(s), Some(w)) = (drive_share, drive_w) {
            if (hidden(c.map, li, false) || s >= 0.5) && !(l.driveway || lot_has(c.map, li, &a.drive_kinds)) && q_drive.yes(s) {
                let fl = l.frontage.iter().max_by(|a, b| gx::length(&line(a)).total_cmp(&gx::length(&line(b)))).map(|f| line(f)).unwrap_or_default();
                let side_depth = h.iter().map(|q| gx::dot(gx::sub(mid, *q), dir)).fold(0.0f64, f64::max).min(14.0);
                let front_depth = (h.iter().map(|q| gx::dot(gx::sub(mid, *q), dir)).fold(f64::INFINITY, f64::min) - 0.5).clamp(0.0, 12.0);
                let len = gx::length(&fl);
                let mut done = false;
                let house_poly = gx::poly_of(&c.map.buildings[hi].rings);
                let lot_poly = gx::poly_of(&l.rings);
                let garage_pts: Vec<P> = c.map.buildings[hi]
                    .doors
                    .iter()
                    .filter(|dr| dr.kind == "garage")
                    .map(|dr| common::p(dr.p))
                    .chain(c.map.buildings[hi].openings.iter().filter(|o| o.kind == "garage_door").filter_map(|o| {
                        let r = c.map.buildings[hi].rings.get(o.ring)?;
                        let pts = line(r);
                        let (a, b) = (*pts.get(o.edge)?, *pts.get((o.edge + 1) % pts.len().max(1))?);
                        let l = gx::dist(a, b);
                        Some(if l > 0.0 { gx::lerp(a, b, (o.along / l).clamp(0.0, 1.0)) } else { a })
                    }))
                    .collect();
                let n_cand = (len / w).floor() as usize;
                let mut ks: Vec<usize> = (0..n_cand).collect();
                if !garage_pts.is_empty() {
                    ks.sort_by(|&ka, &kb| {
                        let pa = gx::along(&fl, w * (ka as f64 + 0.5)).0;
                        let pb = gx::along(&fl, w * (kb as f64 + 0.5)).0;
                        let da = garage_pts.iter().map(|&gp| gx::dist(pa, gp)).fold(f64::INFINITY, f64::min);
                        let db = garage_pts.iter().map(|&gp| gx::dist(pb, gp)).fold(f64::INFINITY, f64::min);
                        da.total_cmp(&db)
                    });
                }
                let depths = if !garage_pts.is_empty() { [front_depth, side_depth] } else { [side_depth, front_depth] };
                for depth_try in depths {
                    if done || depth_try < 3.6 {
                        continue;
                    }
                    for &k in &ks {
                        let (at, _) = gx::along(&fl, w * (k as f64 + 0.5));
                        let target_depth = garage_pts
                            .iter()
                            .map(|&gp| gx::dot(gx::sub(at, gp), dir))
                            .filter(|&d| d >= 3.2 && d <= 16.0)
                            .min_by(f64::total_cmp)
                            .unwrap_or(depth_try);
                        let end = gx::sub(at, gx::mul(dir, target_depth));
                        let strip = [gx::sub(at, gx::mul(dir, w * 0.45)), end];
                        let Some((reach, _)) = carriage_edge.ray(at, dir, max_apron) else { continue };
                        let kerb_pt = gx::add(at, gx::mul(dir, reach));
                        let apron_clear = samples(&[at, kerb_pt], d.sample).into_iter().all(|q| !check.in_building(q, w * 0.4));
                        if apron_clear
                            && check.line_fault(&strip, w * 0.42, d.sample).is_none()
                            && samples(&[at, end], d.sample).iter().all(|q| common::inside(*q, &lot_ring) || gx::line_dist(*q, &lot_ring) < w)
                        {
                            let drive_ring = common::rect(gx::lerp(at, end, 0.5), dir, w, target_depth);
                            let drive_poly = gx::minus(&gx::minus(&gx::inter(&gx::poly_of(&vec![drive_ring]), &lot_poly), &sidewalks), &house_poly);
                            let drive_poly = gx::minus(&drive_poly, &carriage);
                            if geo::Area::unsigned_area(&drive_poly) < w * 3.5 {
                                continue;
                            }
                            common::subtract_soft_surfaces(c.map, &drive_poly);
                            for r in gx::rings_of(&drive_poly) {
                                c.map.surfaces.push(surface(&a.drive_kinds[0], r, li, 0.0));
                            }
                            check.add_path(&drive_poly, false);
                            if reach > gx::gd().eps_len {
                                let apron_ring = common::rect(gx::lerp(at, kerb_pt, 0.5), dir, w, reach);
                                let apron_poly = gx::minus(&gx::minus(&gx::poly_of(&vec![apron_ring]), &sidewalks), &carriage);
                                common::subtract_soft_surfaces(c.map, &apron_poly);
                                for r in gx::rings_of(&apron_poly) {
                                    c.map.surfaces.push(Surface { kind: a.drive_kinds[0].clone(), rings: vec![r], lot: None, inferred: false, source: "fill".into(), lift: 0.0, filled_by: "lot".into(), ..Default::default() });
                                }
                            }
                            c.map.lots[li].driveway = true;
                            c.map.lots[li].filled.push("driveway".into());
                            drives += 1;
                            done = true;
                            break;
                        }
                    }
                }
                if !done {
                    refused += 1;
                }
            }
        }
        let m = &*c.map;
        if let Some(w) = walk_w {
            let need_walk = !door_served(m, li) && (hidden(m, li, false) || walk_share.map_or(true, |s| q_walk.yes(s.max(0.85))));
            if need_walk {
                if let Some(dr) = m.buildings[hi].doors.iter().find(|dr| dr.kind != "garage").or_else(|| m.buildings[hi].doors.first()) {
                    let (dp, dd) = (common::p(dr.p), common::p(dr.dir));
                    let fl = l.frontage.iter().flat_map(|f| line(f)).collect::<Vec<_>>();
                    let street_target = if fl.len() >= 2 { gx::line_closest(dp, &fl).0 } else { mid };
                    let drive_target = m
                        .surfaces
                        .iter()
                        .filter(|s| a.drive_kinds.contains(&s.kind) && s.lot == Some(li))
                        .flat_map(|s| s.rings.iter())
                        .map(|r| gx::line_closest(dp, &line(r)).0)
                        .min_by(|x, y| gx::dist(dp, *x).total_cmp(&gx::dist(dp, *y)));
                    let target = match drive_target {
                        Some(dt) if gx::dist(dp, dt) < gx::dist(dp, street_target) => dt,
                        _ => street_target,
                    };
                    let clear_start = gx::add(dp, gx::mul(dd, w * 0.55 + 0.15));
                    let bend = gx::add(clear_start, gx::mul(dd, gx::dot(gx::sub(target, clear_start), dd).max(0.0)));
                    let check_path = if gx::dist(bend, clear_start) > w && gx::dist(bend, target) > w { vec![clear_start, bend, target] } else { vec![clear_start, target] };
                    let draw_path = if gx::dist(bend, clear_start) > w && gx::dist(bend, target) > w { vec![dp, bend, target] } else { vec![dp, target] };
                    if gx::dist(dp, target) > 0.6 && check.line_fault(&check_path[..], w * 0.4, d.sample).is_none() {
                        let house_poly = gx::poly_of(&m.buildings[hi].rings);
                        let poly = gx::minus(&gx::minus(&gx::minus(&gx::strip(&draw_path, w * 0.5, w * 0.5), &house_poly), &sidewalks), &carriage);
                        let on_verge = if verge_lift > 0.0 { gx::clean(gx::inter(&poly, &raised_verge)) } else { gx::empty() };
                        let on_lot = if verge_lift > 0.0 { gx::clean(gx::minus(&poly, &raised_verge)) } else { poly.clone() };
                        common::subtract_soft_surfaces(c.map, &poly);
                        for ring in gx::rings_of(&on_lot) {
                            c.map.surfaces.push(surface(&a.walk_kinds[0], ring, li, 0.0));
                        }
                        for ring in gx::rings_of(&on_verge) {
                            c.map.surfaces.push(surface(&a.walk_kinds[0], ring, li, verge_lift));
                        }
                        check.add_path(&poly, false);
                        walks += 1;
                    } else {
                        refused += 1;
                    }
                }
            }
        }
        let m = &*c.map;
        if let (Some(s), Some(area)) = (patio_share, patio_a) {
            if hidden(m, li, true) && !lot_has(m, li, &a.patio_kinds) && q_patio.yes(s) {
                let side = area.sqrt();
                let back = crate::common::ring_walk(&h, f64::MAX, 0.0).into_iter().min_by(|x, y| gx::dot(x.1, dir).total_cmp(&gx::dot(y.1, dir)));
                if let Some((_, n, edge, _)) = back {
                    let wall_mid = gx::lerp(h[edge], h[edge + 1], 0.5);
                    let centre = gx::add(wall_mid, gx::mul(n, side * 0.5 + crate::check::def().margin + gx::gd().eps_len));
                    if check.fault(centre, side * 0.5).is_none() && common::inside(centre, &lot_ring) {
                        let lot_poly = gx::poly_of(&l.rings);
                        let house_poly = gx::poly_of(&m.buildings[hi].rings);
                        let patio_poly = gx::minus(&gx::minus(&gx::minus(&gx::inter(&gx::poly_of(&vec![common::rect(centre, n, side, side)]), &lot_poly), &sidewalks), &carriage), &house_poly);
                        if geo::Area::unsigned_area(&patio_poly) >= area * 0.4 {
                            check.take(centre, side * 0.5);
                            common::subtract_soft_surfaces(c.map, &patio_poly);
                            for ring in gx::rings_of(&patio_poly) {
                                c.map.surfaces.push(surface(&a.patio_kinds[0], ring, li, 0.0));
                            }
                            patios += 1;
                        } else {
                            refused += 1;
                        }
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
    alley_aprons(c, a, check, &carriage, &sidewalks, drive_w.unwrap_or(3.0));
    commercial_forecourts(c, check, &carriage, &sidewalks);
    Ok(())
}

fn alley_aprons(c: &mut Ctx, a: &Def, check: &mut Check, carriage: &geo::MultiPolygon, sidewalks: &geo::MultiPolygon, apron_w: f64) {
    let mut alleys = gx::SegIndex::new();
    for (si, s) in c.map.streets.iter().enumerate() {
        if s.class == "service" && !s.bridge && !s.context && s.line.len() >= 2 {
            alleys.add_line(&line(&s.line), si);
        }
    }
    let max_h = c.map.streets.iter().filter(|s| s.class == "service").flat_map(|s| s.half).fold(0.0f64, f64::max);
    let mut added = 0usize;
    for li in 0..c.map.lots.len() {
        let l = c.map.lots[li].clone();
        let Some(hi) = house(c.map, &l) else { continue };
        let Some((front_mid, front_dir)) = front_of(c.map, &l) else { continue };
        let b = &c.map.buildings[hi];
        let mut rear_pts: Vec<P> = b
            .doors
            .iter()
            .filter(|dr| dr.kind == "garage" || gx::dot(common::p(dr.dir), front_dir) < -0.2)
            .map(|dr| common::p(dr.p))
            .collect();
        if rear_pts.is_empty() {
            if l.driveway || lot_has(c.map, li, &a.drive_kinds) {
                continue;
            }
            let hr = outer(b);
            if let Some(back_p) = hr.iter().max_by(|x, y| gx::dot(gx::sub(front_mid, **x), front_dir).total_cmp(&gx::dot(gx::sub(front_mid, **y), front_dir))) {
                rear_pts.push(*back_p);
            }
        }
        let house_poly = gx::poly_of(&b.rings);
        for rp in rear_pts {
            let Some((hit, _, si)) = alleys.near(rp, 15.0 + max_h) else { continue };
            let v = gx::sub(hit, rp);
            let d_hit = gx::len(v);
            if d_hit < 0.8 {
                continue;
            }
            let ax = gx::mul(v, 1.0 / d_hit);
            if gx::dot(ax, front_dir) > 0.2 {
                continue;
            }
            let edge_d = (d_hit - c.map.streets[si].half[0].max(c.map.streets[si].half[1])).max(0.0);
            if edge_d > 15.0 || edge_d < 0.8 {
                continue;
            }
            let kerb_p = gx::add(rp, gx::mul(ax, edge_d));
            let strip_pt = [gx::add(rp, gx::mul(ax, 0.5)), kerb_p];
            if check.line_fault(&strip_pt, apron_w * 0.35, 0.75).is_some() {
                continue;
            }
            let rect_ring = common::rect(gx::lerp(rp, kerb_p, 0.5), ax, apron_w, edge_d);
            let poly = gx::minus(&gx::minus(&gx::poly_of(&vec![rect_ring]), &house_poly), &sidewalks);
            let poly = gx::minus(&poly, &carriage);
            if poly.unsigned_area() < apron_w * 0.8 {
                continue;
            }
            common::subtract_soft_surfaces(c.map, &poly);
            for ring in gx::rings_of(&poly) {
                c.map.surfaces.push(Surface { kind: "apron".into(), rings: vec![ring], lot: Some(li), inferred: false, source: "fill".into(), lift: 0.0, area_use: "alley_apron".into(), filled_by: "lot".into(), ..Default::default() });
            }
            check.add_path(&poly, false);
            added += 1;
            break;
        }
    }
    if added > 0 {
        c.ledger.infer("fill/lot: rear alley aprons connecting rear access to service alleys", added);
    }
}

fn commercial_forecourts(c: &mut Ctx, check: &mut Check, carriage: &geo::MultiPolygon, sidewalks: &geo::MultiPolygon) {
    let mut street_idx = gx::SegIndex::new();
    for (si, s) in c.map.streets.iter().enumerate() {
        if !s.bridge && !s.context && s.lanes > 0 && s.line.len() >= 2 {
            street_idx.add_line(&line(&s.line), si);
        }
    }
    let max_reach = 8.5 + c.map.streets.iter().filter(|s| !s.context).flat_map(|s| [s.half[0] + s.verge[0] + s.sidewalk[0], s.half[1] + s.verge[1] + s.sidewalk[1]]).fold(0.0f64, f64::max);
    let mut added = 0usize;
    for bi in 0..c.map.buildings.len() {
        let b = &c.map.buildings[bi];
        let comm = b.shop || !b.business.is_empty() || matches!(b.class.as_str(), "commercial" | "retail" | "supermarket");
        if !comm || b.rings.is_empty() {
            continue;
        }
        let lot_idx = c.map.lots.iter().position(|l| l.buildings.contains(&bi));
        let outer_ring = outer(b);
        if outer_ring.len() < 4 {
            continue;
        }
        let house_poly = gx::poly_of(&b.rings);
        let ccw = outer_ring.windows(2).map(|w| gx::cross(w[0], w[1])).sum::<f64>() > 0.0;
        for w in outer_ring.windows(2) {
            let (p0, p1) = (w[0], w[1]);
            let elen = gx::dist(p0, p1);
            if elen < 2.5 {
                continue;
            }
            let u = gx::norm(gx::sub(p1, p0));
            let out = if ccw { gx::mul(gx::perp(u), -1.0) } else { gx::perp(u) };
            let mid = gx::lerp(p0, p1, 0.5);
            let Some((hit, _, si)) = street_idx.near(mid, max_reach) else { continue };
            let to_st = gx::sub(hit, mid);
            let d_st = gx::len(to_st);
            if d_st <= 1e-4 || gx::dot(gx::mul(to_st, 1.0 / d_st), out) < 0.7 {
                continue;
            }
            let st = &c.map.streets[si];
            let side = if gx::cross(gx::sub(p1, p0), gx::sub(mid, hit)) > 0.0 { 0 } else { 1 };
            let setback = d_st - st.half[side].max(st.half[0]);
            if setback < 0.4 || setback > 8.0 {
                continue;
            }
            let sweep_c = gx::add(mid, gx::mul(out, setback * 0.5));
            if check.on_barrier(sweep_c, 0.2) || check.in_water(sweep_c, 0.2) {
                continue;
            }
            let sweep_ring = common::rect(sweep_c, out, elen, setback);
            let poly = gx::minus(&gx::minus(&gx::minus(&gx::poly_of(&vec![sweep_ring]), &house_poly), sidewalks), carriage);
            let poly = if let Some(li) = lot_idx {
                let lp = gx::poly_of(&c.map.lots[li].rings);
                let in_lot = gx::inter(&poly, &lp);
                if in_lot.unsigned_area() >= 1.5 { in_lot } else { poly }
            } else {
                poly
            };
            if poly.unsigned_area() < 1.5 {
                continue;
            }
            common::subtract_soft_surfaces(c.map, &poly);
            for ring in gx::rings_of(&poly) {
                c.map.surfaces.push(Surface { kind: "paving".into(), rings: vec![ring], lot: lot_idx, inferred: false, source: "fill".into(), lift: 0.0, area_use: "forecourt".into(), filled_by: "lot".into(), ..Default::default() });
            }
            added += 1;
        }
    }
    if added > 0 {
        c.ledger.infer("fill/lot: commercial kerb-to-wall forecourt paving sweeps", added);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::check::Check;
    use map::ledger::Ledger;
    use map::schema::{Building, Door, Lot, Meta, Street};

    #[test]
    fn hard_surfaces_cut_underlying_lawn_and_verge_and_match_lift() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap().parent().unwrap();
        map::defs::init(root);
        let mut m = Map {
            meta: Meta { half_size: 40.0, curb_height: 0.15, ..Meta::default() },
            streets: vec![Street {
                line: vec![[-20.0, -5.0], [20.0, -5.0]],
                lanes: 2,
                half: [3.0, 3.0],
                verge: [2.0, 2.0],
                sidewalk: [1.5, 1.5],
                ..Default::default()
            }],
            buildings: vec![Building {
                id: 1,
                class: "house".into(),
                rings: vec![vec![[-4.0, 6.0], [4.0, 6.0], [4.0, 14.0], [-4.0, 14.0], [-4.0, 6.0]]],
                doors: vec![Door { p: [0.0, 6.0], dir: [0.0, -1.0], width: 0.9, height: 2.0, kind: "front".into(), inferred: false, filled_by: String::new() }],
                ..Default::default()
            }],
            lots: vec![Lot {
                id: 0,
                rings: vec![vec![[-10.0, 0.0], [10.0, 0.0], [10.0, 25.0], [-10.0, 25.0], [-10.0, 0.0]]],
                land_use: "residential".into(),
                house: Some(1),
                buildings: vec![0],
                frontage: vec![vec![[-10.0, 0.0], [10.0, 0.0]]],
                ..Default::default()
            }],
            surfaces: vec![
                Surface {
                    kind: "lawn".into(),
                    rings: vec![vec![[-10.0, 0.0], [10.0, 0.0], [10.0, 25.0], [-10.0, 25.0], [-10.0, 0.0]]],
                    lot: Some(0),
                    lift: 0.0,
                    ..Default::default()
                },
                Surface {
                    kind: "grass".into(),
                    rings: vec![vec![[-20.0, -2.0], [20.0, -2.0], [20.0, 2.0], [-20.0, 2.0], [-20.0, -2.0]]],
                    lift: 0.15,
                    ..Default::default()
                },
            ],
            ..Default::default()
        };
        let mut ledger = Ledger::default();
        ledger.gap("no aerial", "test");
        let d: super::super::Def = map::defs::load("fill/lot").unwrap();
        let mut check = Check::new(&m);
        let mut ctx = Ctx { map: &mut m, area: None, ledger: &mut ledger, country: Some("USA".into()) };
        run(&mut ctx, &d, &mut check).expect("access run succeeds");
        let hard = gx::union_all(&m.surfaces.iter().filter(|s| common::is_hard_surface(&s.kind)).map(|s| gx::poly_of(&s.rings)).collect::<Vec<_>>());
        assert!(geo::Area::unsigned_area(&hard) > 1.0, "expected generated driveway/walk/patio");
        let soft = gx::union_all(&m.surfaces.iter().filter(|s| matches!(s.kind.as_str(), "lawn" | "grass" | "verge")).map(|s| gx::poly_of(&s.rings)).collect::<Vec<_>>());
        let overlap = geo::Area::unsigned_area(&gx::inter(&hard, &soft));
        assert!(overlap < 1e-2, "hard surfaces should be cut from underlying lawn/verge, got overlap {overlap}");
        let raised_walk = m.surfaces.iter().any(|s| s.kind == "walk" && (s.lift - 0.15).abs() < 1e-6);
        assert!(raised_walk, "expected front walk crossing raised verge to inherit 0.15 lift");
    }
}
