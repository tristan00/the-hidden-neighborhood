//! Driveways: only where a source shows one. A mapped driveway line gives a drive along it; the
//! imagery gives one where pavement at least a drive wide reaches the lot's frontage, its outline a
//! fitted rectangle where the pavement fills one, else as traced (LOT85). A lot with neither has no
//! drive. Where a drive meets the street and the imagery shows pavement across the land between, an
//! apron crosses it and the curb there is lowered. Pavement that reaches no street but meets another
//! lot's drive is a drive reached through that drive's curb cut (a shared forecourt, LOT92); other
//! pavement with no way out is a pad. What a drive is made of is observed (LOT83): the mapped line's
//! surface tag, else the aerial cover of its visible cells, else the place's commonest observed drive
//! material (inferred).

use map::claims::matches;
use map::grid::Mask;
use map::gx::{self, P};
use observe::world::World;
use anyhow::Result;
use geo::{Intersects, MultiPolygon};
use serde::Deserialize;
use std::collections::BTreeMap;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Def {
    paved: Vec<String>,
    /// pavement narrower than this is not a drive (it may be a walk)
    min_width: f64,
    min_area: f64,
    /// pavement this close to the frontage reaches it
    touch: f64,
    /// a mapped driveway line: road claims matching all of these
    line_when: BTreeMap<String, String>,
    line_width: f64,
    smooth: f64,
    /// an apron is drawn when this share of the land between drive and carriageway is paved
    apron_share: f64,
    /// surface of pavement on a lot that has no way onto the street
    pad_surface: String,
    /// how far from the lot the carriageway may be
    max_reach: f64,
    /// cover classes that hide the ground (crowns): a seen drive continues under them straight to
    /// the frontage, at most `max_hidden` m
    hidden: Vec<String>,
    max_hidden: f64,
    /// a frontage run is split where it turns by more than this (degrees)
    bend_deg: f64,
    /// the surface kind of a drive and its apron
    surface: String,
    /// a mapped line's surface tag -> material
    tag_material: BTreeMap<String, String>,
    /// the aerial cover's class -> material
    cover_material: BTreeMap<String, String>,
    /// a material is the drive's when this share of its seen cells are of it
    material_share: f64,
    /// a traced drive or pad is replaced by its oriented rectangle when it fills this share of it
    rect_fill: f64,
}

/// the material of a drive: the share of its visible cells per cover class, mapped by the def
fn cover_material(d: &Def, cov: &observe::cover::Cover, poly: &MultiPolygon) -> Option<String> {
    let (sh, n) = cov.shares(poly);
    if n == 0 {
        return None;
    }
    let mut by: BTreeMap<&str, f64> = BTreeMap::new();
    for (class, share) in &sh {
        if let Some(m) = d.cover_material.get(class) {
            *by.entry(m.as_str()).or_default() += share;
        }
    }
    let total: f64 = by.values().sum();
    by.into_iter().max_by(|a, b| a.1.total_cmp(&b.1).then(b.0.cmp(a.0))).filter(|(_, s)| total > 0.0 && *s / total >= d.material_share).map(|(m, _)| m.to_string())
}

/// the outline fitted: its oriented rectangle (within the lot, off the buildings) where it fills it
fn fitted(d: &Def, poly: &MultiPolygon, within: &MultiPolygon) -> (MultiPolygon, bool) {
    let Some((c, u, hl, hw)) = gx::obb(poly) else { return (poly.clone(), false) };
    let box_area = (2.0 * hl) * (2.0 * hw);
    if box_area <= 0.0 || geo::Area::unsigned_area(poly) / box_area < d.rect_fill {
        return (poly.clone(), false);
    }
    let v = gx::perp(u);
    let q = |a: f64, b: f64| gx::add(c, gx::add(gx::mul(u, a * hl), gx::mul(v, b * hw)));
    let rect = gx::mp(gx::poly(vec![q(-1.0, -1.0), q(1.0, -1.0), q(1.0, 1.0), q(-1.0, 1.0), q(-1.0, -1.0)]));
    (gx::clean(gx::inter(&rect, within)), true)
}

/// set the material of the surface just drawn (if one was)
fn set_material(w: &mut World, before: usize, m: &Option<String>) {
    if let Some(m) = m {
        for s in w.map.surfaces[before..].iter_mut() {
            s.material = m.clone();
        }
    }
}

pub fn run(w: &mut World) -> Result<()> {
    let d: Def = w.def("drive")?;
    if w.cover.is_none() {
        w.ledger.gap("driveways from imagery", "no aerial cover here");
        return Ok(());
    }
    let paved_classes: Vec<&str> = d.paved.iter().map(String::as_str).collect();
    let lines: Vec<(Vec<P>, Option<String>)> = w.facts.get("road").iter().filter(|c| d.line_when.iter().all(|(k, p)| matches(c.s(k), p))).filter_map(|c| Some((c.line()?.clone(), c.s("surface").and_then(|t| d.tag_material.get(&t.to_lowercase()).cloned())))).collect();
    let (blds, walk_zone) = rayon::join(
        || gx::union_all(&w.bld.iter().map(|b| b.poly.clone()).collect::<Vec<_>>()),
        || {
            gx::minus(
                &gx::union_all(
                    &w.net
                        .edges
                        .iter()
                        .filter(|e| !e.bridge)
                        .flat_map(|e| {
                            (0..2).filter(|&s| e.walk[s] > 0.0).map(move |s| {
                                let from = e.hw[s] + e.verge[s];
                                let to = from + e.walk[s];
                                if s == 0 { gx::strip(&e.pts, to, -from) } else { gx::strip(&e.pts, -from, to) }
                            })
                        })
                        .collect::<Vec<_>>(),
                ),
                &w.net.carriage,
            )
        },
    );
    let blds_idx = gx::PolyBoxes::of(&blds);
    let walk_idx = gx::PolyBoxes::of(&walk_zone);
    let lots_idx = gx::PolyBoxes::from_iter(w.lots.iter().flat_map(|l| l.poly.0.iter()));
    let mapped_idx = gx::PolyBoxes::of(&w.mapped);
    let carriage_idx = gx::PolyBoxes::of(&w.net.carriage);
    let mut carriage_edge = gx::SegIndex::new();
    carriage_edge.add_mp(&w.net.carriage, 0);
    let hidden_classes: Vec<&str> = d.hidden.iter().map(String::as_str).collect();
    let (mut from_line, mut from_air, mut aprons, mut bridged, mut under, mut pads, mut rects) = (0, 0, 0, 0, 0, 0, 0);
    let mut cuts: Vec<MultiPolygon> = vec![];
    // pavement with no way out of its lot: (lot, outline, material); a drive's surfaces with no
    // observed material: (first surface, past the last)
    let mut no_way: Vec<(usize, MultiPolygon, Option<String>)> = vec![];
    let mut unknown_material: Vec<(usize, usize)> = vec![];
    let mut materials: BTreeMap<String, usize> = BTreeMap::new();
    let (mut by_tag, mut by_cover) = (0, 0);
    struct LotDrive {
        li: usize,
        src: &'static str,
        poly: MultiPolygon,
        material: Option<String>,
        links: Vec<(Option<(MultiPolygon, bool)>, MultiPolygon)>,
        bridged: usize,
        rects: usize,
        by_tag: usize,
        by_cover: usize,
    }
    let lot_results: Vec<Option<LotDrive>> = {
        use rayon::prelude::*;
        let cov = w.cover.as_ref().unwrap();
        (0..w.lots.len())
            .into_par_iter()
            .map(|li| {
                if w.lots[li].front.is_empty() {
                    return None;
                }
                let lot_poly = &w.lots[li].poly;
                let near_blds = blds_idx.near(lot_poly);
                let near_walk = walk_idx.near(lot_poly);
                let within = gx::minus(&gx::minus(lot_poly, &near_blds), &near_walk);
                let win = cov.mask(&paved_classes, lot_poly, d.touch + d.min_width);
                let inside = Mask::of(&win, &gx::minus(&within, &mapped_idx.near(lot_poly)));
                let paved = win.and(&inside);
                let mut drive = Mask::like(&win);
                let mut src = "";
                let mut bridged = 0usize;
                if paved.v.iter().any(|&x| x) {
                    let mut front = Mask::like(&win);
                    for (a, b) in &w.lots[li].front {
                        front.fill(&gx::strip(&[*a, *b], d.touch, d.touch), true);
                    }
                    // cells a drive may run on toward its frontage: hidden under crowns, or pavement too thin to be a drive alone
                    let hidden = cov.mask(&hidden_classes, lot_poly, d.touch + d.min_width).and(&inside).or(&paved);
                    for part in paved.open(d.min_width / 2.0).parts() {
                        if (part.len() as f64 * win.cell * win.cell) < d.min_area {
                            continue;
                        }
                        let mut mine = Mask::from_cells(&win, &part);
                        let added = under_crowns(&mut mine, &hidden, &w.lots[li].front, d.touch, d.max_hidden);
                        if mine.v.iter().zip(&front.v).any(|(a, b)| *a && *b) {
                            for (k, on) in mine.v.iter().enumerate() {
                                drive.v[k] |= *on;
                            }
                            src = "imagery";
                            bridged += added as usize;
                        }
                    }
                }
                let mut poly = drive.polys(d.smooth);
                let mut rects = 0usize;
                if !poly.0.is_empty() {
                    let (p, rect) = fitted(&d, &poly, &within);
                    rects += usize::from(rect);
                    poly = p;
                }
                let mine: Vec<&(Vec<P>, Option<String>)> = lines.iter().filter(|l| geo::LineString::new(l.0.to_vec()).intersects(lot_poly)).collect();
                let mut material = None;
                let mut by_tag = 0usize;
                if !mine.is_empty() {
                    poly = gx::union_all(&[poly, gx::union_all(&mine.iter().map(|l| gx::strip(&l.0, d.line_width / 2.0, d.line_width / 2.0)).collect::<Vec<_>>())]);
                    src = "mapped line";
                    material = mine.iter().find_map(|l| l.1.clone());
                    by_tag += usize::from(material.is_some());
                }
                let poly = gx::clean(gx::inter(&poly, &within));
                let mut by_cover = 0usize;
                if material.is_none() {
                    material = cover_material(&d, cov, &poly);
                    by_cover += usize::from(material.is_some());
                }
                if poly.0.is_empty() {
                    return Some(LotDrive { li, src, poly, material, links: vec![], bridged, rects, by_tag, by_cover });
                }
                // a drive is connected: it meets the curb or the sidewalk, or an apron crosses to it
                let mut links: Vec<(Option<(MultiPolygon, bool)>, MultiPolygon)> = vec![];
                // apron across the verge where the drive meets the frontage
                // each straight piece of a frontage run (a corner lot's run bends round the corner)
                let runs: Vec<Vec<P>> = w.lots[li].rec.frontage.iter().flat_map(|r| straight_pieces(&r.iter().map(|q| P { x: q[0], y: q[1] }).collect::<Vec<_>>(), d.bend_deg)).collect();
                for run in runs {
                    let contact = gx::inter(&gx::strip(&run, d.touch, d.touch), &poly);
                    if contact.0.is_empty() {
                        continue;
                    }
                    // the contact's extent along the frontage run
                    let ss: Vec<f64> = contact.0.iter().flat_map(|p| p.exterior().0.iter().map(|q| gx::line_closest(*q, &run).1)).collect();
                    let (s0, s1) = (ss.iter().cloned().fold(f64::MAX, f64::min), ss.iter().cloned().fold(f64::MIN, f64::max));
                    if s1 - s0 < d.min_width {
                        continue;
                    }
                    let (p0, p1) = (gx::along(&run, s0).0, gx::along(&run, s1).0);
                    let t = gx::norm(gx::sub(p1, p0));
                    let n = gx::perp(t);
                    // the street side is the side away from the lot
                    let probe = gx::add(gx::lerp(p0, p1, 0.5), gx::mul(n, d.touch));
                    let out = if lot_poly.intersects(&geo::Point(probe)) { gx::mul(n, -1.0) } else { n };
                    // the land crossed on the way to the carriageway (right-of-way lawn, verge; not the sidewalk)
                    let mid = gx::lerp(p0, p1, 0.5);
                    let Some((reach, _)) = carriage_edge.ray(mid, out, d.max_reach) else { continue };
                    let band = gx::mp(gx::poly(vec![p0, p1, gx::add(p1, gx::mul(out, reach)), gx::add(p0, gx::mul(out, reach)), p0]));
                    let mut across = gx::inter(&band, &w.bounds);
                    for blk in [lots_idx.near(&band), carriage_idx.near(&band), walk_idx.near(&band), blds_idx.near(&band)] {
                        if !blk.0.is_empty() && !across.0.is_empty() {
                            across = gx::minus(&across, &blk);
                        }
                    }
                    let across = gx::clean(across);
                    let grown = geo::Buffer::buffer(&band, d.touch);
                    let cut = gx::inter(&grown, &carriage_idx.near(&grown));
                    if across.0.is_empty() {
                        // the drive meets the sidewalk or the curb directly
                        links.push((None, cut));
                        continue;
                    }
                    // the share of the land seen: cells under crowns are neither paved nor not; a drive that
                    // reaches its frontage with the land beyond all hidden continues across it
                    let wa = cov.mask(&paved_classes, &across, 0.0);
                    let am = Mask::of(&wa, &across);
                    let hid = am.and(&cov.mask(&hidden_classes, &across, 0.0)).count();
                    let visible = am.count().saturating_sub(hid);
                    let share = if visible == 0 { 1.0 } else { wa.and(&am).count() as f64 / visible as f64 };
                    if share >= d.apron_share {
                        links.push((Some((across, visible == 0)), cut));
                    }
                }
                Some(LotDrive { li, src, poly, material, links, bridged, rects, by_tag, by_cover })
            })
            .collect()
    };
    for res in lot_results.into_iter().flatten() {
        bridged += res.bridged;
        rects += res.rects;
        by_tag += res.by_tag;
        by_cover += res.by_cover;
        if res.poly.0.is_empty() {
            continue;
        }
        let li = res.li;
        // pavement with no way onto the street: a forecourt behind another drive, or a pad
        if res.links.is_empty() && res.src != "mapped line" {
            no_way.push((li, res.poly, res.material));
            continue;
        }
        match res.src {
            "mapped line" => from_line += 1,
            _ => from_air += 1,
        }
        let lot = &mut w.lots[li];
        lot.rec.driveway = true;
        lot.drive = Some(res.poly.clone());
        let surf = d.surface.clone();
        let first = w.map.surfaces.len();
        w.surface(&surf, &res.poly, Some(li), false, res.src);
        for (apron, cut) in res.links {
            if let Some((across, hidden)) = apron {
                if hidden {
                    under += 1;
                }
                w.surface(&surf, &across, None, hidden, if hidden { "under tree crowns" } else { "imagery" });
                w.paved.push(across);
                aprons += 1;
            }
            cuts.push(cut);
        }
        match &res.material {
            Some(m) => *materials.entry(m.clone()).or_default() += 1,
            None => unknown_material.push((first, w.map.surfaces.len())),
        }
        set_material(w, first, &res.material);
    }
    // pavement reaching another lot's drive is a drive through that drive's curb cut
    let drives: Vec<(usize, MultiPolygon)> = w.lots.iter().enumerate().filter_map(|(i, l)| Some((i, l.drive.clone()?))).collect();
    let mut forecourt = 0;
    for (li, poly, material) in no_way {
        let grown = geo::Buffer::buffer(&poly, d.touch);
        let first = w.map.surfaces.len();
        if drives.iter().any(|(o, dr)| *o != li && dr.intersects(&grown)) {
            let lot = &mut w.lots[li];
            lot.rec.driveway = true;
            lot.drive = Some(poly.clone());
            lot.flag("drive_through_forecourt");
            w.surface(&d.surface, &poly, Some(li), false, "imagery");
            forecourt += 1;
            match &material {
                Some(m) => *materials.entry(m.clone()).or_default() += 1,
                None => unknown_material.push((first, w.map.surfaces.len())),
            }
        } else {
            let (poly, rect) = fitted(&d, &poly, &poly.clone());
            rects += usize::from(rect);
            w.surface(&d.pad_surface, &poly, Some(li), false, "imagery");
            pads += 1;
        }
        set_material(w, first, &material);
    }
    w.ledger.observe("drives ending on a forecourt reached through another lot's drive", forecourt);
    w.ledger.observe("drive and pad outlines fitted as rectangles (the pavement fills one)", rects);
    w.ledger.observe("drive materials from a mapped line's surface tag", by_tag);
    w.ledger.observe("drive materials from the aerial cover of the drive's cells", by_cover);
    // drives nothing showed the material of: the place's commonest observed drive material (inferred)
    let mode = materials.iter().max_by(|a, b| a.1.cmp(b.1).then(b.0.cmp(a.0))).map(|(m, _)| m.clone());
    match mode {
        Some(m) => {
            for (a, b) in &unknown_material {
                for s in w.map.surfaces[*a..*b].iter_mut() {
                    s.material = m.clone();
                    s.inferred = true;
                }
            }
            w.ledger.infer("drive materials from the place's commonest observed drive material", unknown_material.len());
        }
        None if !unknown_material.is_empty() => w.ledger.gap("drive material", format!("{} drives: no tag, no cover class and no observed drive here to take it from", unknown_material.len())),
        None => {}
    }
    w.ledger.observe("paved pads with no way onto the street (not drives)", pads);
    w.cuts.extend(cuts);
    w.ledger.observe("driveways from a mapped driveway line", from_line);
    w.ledger.observe("driveways from pavement in the imagery", from_air);
    w.ledger.observe("drive aprons across the verge seen in the imagery", aprons);
    w.ledger.infer("drive pieces continued under tree crowns or along thin pavement to the frontage", bridged);
    w.ledger.infer("drive aprons across a verge hidden under tree crowns", under);
    Ok(())
}

/// a seen drive continued straight toward each frontage segment through cells hidden under crowns
/// (or thin pavement): a walk from the drive across the segment's normal that reaches the segment's
/// line, and crosses only drive and such cells (or the strip along the line) within `max` m, adds the
/// cells it crossed. True if any added.
fn under_crowns(drive: &mut Mask, hidden: &Mask, front: &[(P, P)], touch: f64, max: f64) -> bool {
    let cell = drive.cell;
    let at = |p: P| -> Option<usize> {
        let (i, j) = ((p.x - drive.x0) / cell, (p.y - drive.y0) / cell);
        (i >= 0.0 && j >= 0.0 && (i as usize) < drive.nx && (j as usize) < drive.ny).then(|| j as usize * drive.nx + i as usize)
    };
    let centre = |k: usize| P { x: drive.x0 + (k % drive.nx) as f64 * cell + cell / 2.0, y: drive.y0 + (k / drive.nx) as f64 * cell + cell / 2.0 };
    let start: Vec<usize> = (0..drive.v.len()).filter(|&k| drive.v[k]).collect();
    let mut add: Vec<usize> = vec![];
    let mut crossed: Vec<usize> = vec![];
    for &(a, b) in front {
        let len = gx::dist(a, b);
        if len <= 0.0 {
            continue;
        }
        let u = gx::mul(gx::sub(b, a), 1.0 / len);
        for &k in &start {
            let c = centre(k);
            let t = gx::dot(gx::sub(c, a), u);
            if t < 0.0 || t > len {
                continue;
            }
            // toward the segment's line
            let foot = gx::add(a, gx::mul(u, t));
            let off = gx::dist(c, foot);
            if off > max || off <= 0.0 {
                continue;
            }
            let dir = gx::mul(gx::sub(foot, c), 1.0 / off);
            // interior pixels whose immediate step toward the frontage is still inside `drive`
            // share the exact same downstream ray as that closer neighbor
            if off > cell && t > cell && t < len - cell {
                if let Some(q1) = at(gx::add(c, gx::mul(dir, cell))) {
                    if drive.v[q1] {
                        continue;
                    }
                }
            }
            crossed.clear();
            // up to the frontage line itself; the strip along it counts as reached ground
            let mut s = cell;
            loop {
                if s >= off {
                    add.extend_from_slice(&crossed);
                    break;
                }
                let Some(q) = at(gx::add(c, gx::mul(dir, s))) else { break };
                let in_strip = off - s <= touch;
                if (hidden.v[q] || in_strip) && !drive.v[q] {
                    crossed.push(q);
                } else if !drive.v[q] {
                    break;
                }
                s += cell;
            }
        }
    }
    for &q in &add {
        drive.v[q] = true;
    }
    !add.is_empty()
}

/// a polyline cut where its direction turns by more than `bend` degrees from its piece's start
fn straight_pieces(l: &[P], bend: f64) -> Vec<Vec<P>> {
    let cos = bend.to_radians().cos();
    let mut out = vec![];
    let mut cur: Vec<P> = vec![];
    let mut dir: Option<P> = None;
    for w in l.windows(2) {
        let d = gx::norm(gx::sub(w[1], w[0]));
        if cur.is_empty() {
            cur.push(w[0]);
        }
        if let Some(d0) = dir {
            if gx::dot(d0, d) < cos {
                out.push(std::mem::take(&mut cur));
                cur.push(w[0]);
                dir = None;
            }
        }
        if dir.is_none() {
            dir = Some(d);
        }
        cur.push(w[1]);
    }
    if cur.len() > 1 {
        out.push(cur);
    }
    out
}
