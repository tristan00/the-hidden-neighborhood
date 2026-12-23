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
    min_width: f64,
    min_area: f64,
    touch: f64,
    line_when: BTreeMap<String, String>,
    line_width: f64,
    smooth: f64,
    apron_share: f64,
    pad_surface: String,
    max_reach: f64,
    hidden: Vec<String>,
    max_hidden: f64,
    bend_deg: f64,
    surface: String,
    cover_material: BTreeMap<String, String>,
    material_share: f64,
    rect_fill: f64,
}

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

fn set_material(w: &mut World, before: usize, m: &Option<String>) {
    if let Some(m) = m {
        for s in w.area.surfaces[before..].iter_mut() {
            s.material = Some(m.clone());
        }
    }
}

pub fn run(w: &mut World) -> Result<()> {
    let d: Def = w.def("drive")?;
    let paved_classes: Vec<&str> = d.paved.iter().map(String::as_str).collect();
    let lines: Vec<(Vec<P>, Option<String>)> = w.facts.get("road").iter().filter(|c| d.line_when.iter().all(|(k, p)| matches(c.s(k), p))).filter_map(|c| Some((c.line()?.clone(), c.s("surface").and_then(map::surface::normalize_surface).map(str::to_string)))).collect();
    if w.cover.is_none() {
        w.ledger.gap("driveways from imagery", "no aerial cover here");
    } else if w.cover.as_ref().is_some_and(|c| !c.has_any(&paved_classes)) {
        w.ledger.gap("driveways from imagery", "no paved cover classified in aerial cover here");
    }
    if w.cover.is_none() && lines.is_empty() {
        return Ok(());
    }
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
                            (0..2).filter_map(move |s| {
                                let wk = e.walk[s].filter(|&v| v > 0.0)?;
                                let from = e.hw[s].unwrap_or(0.0) + e.verge[s].unwrap_or(0.0);
                                let to = from + wk;
                                Some(if s == 0 { gx::strip(&e.pts, to, -from) } else { gx::strip(&e.pts, -from, to) })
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
    let lots_idx = gx::PolyBoxes::from_iter(w.lots.iter().filter(|l| !l.rec.buildings.is_empty()).flat_map(|l| l.poly.0.iter()));
    let mapped_idx = gx::PolyBoxes::of(&w.mapped);
    let carriage_idx = gx::PolyBoxes::of(&w.net.carriage);
    let mut carriage_edge = gx::SegIndex::new();
    carriage_edge.add_mp(&w.net.carriage, 0);
    let hidden_classes: Vec<&str> = d.hidden.iter().map(String::as_str).collect();
    let (mut from_line, mut from_air, mut aprons, mut bridged, mut pads, mut rects) = (0, 0, 0, 0, 0, 0);
    let mut cuts: Vec<MultiPolygon> = vec![];
    let mut no_way: Vec<(usize, MultiPolygon, Option<String>)> = vec![];
    let mut unknown_material = 0usize;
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
        let cov = w.cover.as_ref();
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
                let mut poly = gx::empty();
                let mut src = "";
                let mut bridged = 0usize;
                let mut rects = 0usize;
                if let Some(cov) = cov {
                    let win = cov.mask(&paved_classes, lot_poly, d.touch + d.min_width);
                    let inside = Mask::of(&win, &gx::minus(&within, &mapped_idx.near(lot_poly)));
                    let paved = win.and(&inside);
                    let mut drive = Mask::like(&win);
                    if paved.v.iter().any(|&x| x) {
                        let mut front = Mask::like(&win);
                        for (a, b) in &w.lots[li].front {
                            front.fill(&gx::strip(&[*a, *b], d.touch, d.touch), true);
                        }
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
                    poly = drive.polys(d.smooth);
                    if !poly.0.is_empty() {
                        let (p, rect) = fitted(&d, &poly, &within);
                        rects += usize::from(rect);
                        poly = p;
                    }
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
                    material = cov.and_then(|c| cover_material(&d, c, &poly));
                    by_cover += usize::from(material.is_some());
                }
                if poly.0.is_empty() {
                    return Some(LotDrive { li, src, poly, material, links: vec![], bridged, rects, by_tag, by_cover });
                }
                let mut links: Vec<(Option<(MultiPolygon, bool)>, MultiPolygon)> = vec![];
                let runs: Vec<Vec<P>> = w.lots[li].rec.frontage.iter().flat_map(|r| straight_pieces(&r.iter().map(|q| P { x: q[0], y: q[1] }).collect::<Vec<_>>(), d.bend_deg)).collect();
                for run in runs {
                    let contact = gx::inter(&gx::strip(&run, d.touch, d.touch), &poly);
                    if contact.0.is_empty() {
                        continue;
                    }
                    let ss: Vec<f64> = contact.0.iter().flat_map(|p| p.exterior().0.iter().map(|q| gx::line_closest(*q, &run).1)).collect();
                    let (s0, s1) = (ss.iter().cloned().fold(f64::MAX, f64::min), ss.iter().cloned().fold(f64::MIN, f64::max));
                    if s1 - s0 < d.min_width {
                        continue;
                    }
                    let (p0, p1) = (gx::along(&run, s0).0, gx::along(&run, s1).0);
                    let t = gx::norm(gx::sub(p1, p0));
                    let n = gx::perp(t);
                    let probe = gx::add(gx::lerp(p0, p1, 0.5), gx::mul(n, d.touch));
                    let out = if lot_poly.intersects(&geo::Point(probe)) { gx::mul(n, -1.0) } else { n };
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
                        links.push((None, cut));
                        continue;
                    }
                    if src == "mapped line" {
                        links.push((Some((across, false)), cut));
                    } else if let Some(cov) = cov {
                        let wa = cov.mask(&paved_classes, &across, 0.0);
                        let am = Mask::of(&wa, &across);
                        let hid = am.and(&cov.mask(&hidden_classes, &across, 0.0)).count();
                        let visible = am.count().saturating_sub(hid);
                        if visible > 0 && (wa.and(&am).count() as f64 / visible as f64) >= d.apron_share {
                            links.push((Some((across, false)), cut));
                        }
                    } else {
                        links.push((Some((across, false)), cut));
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
        if res.links.is_empty() && res.src != "mapped line" {
            no_way.push((li, res.poly, res.material));
            continue;
        }
        match res.src {
            "mapped line" => from_line += 1,
            _ => from_air += 1,
        }
        let lot = &mut w.lots[li];
        lot.drive = Some(res.poly.clone());
        let surf = d.surface.clone();
        let first = w.area.surfaces.len();
        w.surface(&surf, &res.poly, Some(li), res.src);
        for (apron, cut) in res.links {
            if let Some((across, _)) = apron {
                w.surface(&surf, &across, None, "imagery");
                w.paved.push(across);
                aprons += 1;
            }
            cuts.push(cut);
        }
        if res.material.is_none() {
            unknown_material += 1;
        }
        set_material(w, first, &res.material);
    }
    let drives: Vec<(usize, MultiPolygon)> = w.lots.iter().enumerate().filter_map(|(i, l)| Some((i, l.drive.clone()?))).collect();
    let mut forecourt = 0;
    for (li, poly, material) in no_way {
        let grown = geo::Buffer::buffer(&poly, d.touch);
        let first = w.area.surfaces.len();
        if drives.iter().any(|(o, dr)| *o != li && dr.intersects(&grown)) {
            let lot = &mut w.lots[li];
            lot.drive = Some(poly.clone());
            lot.flag("drive_through_forecourt");
            w.surface(&d.surface, &poly, Some(li), "imagery");
            forecourt += 1;
            if material.is_none() {
                unknown_material += 1;
            }
        } else {
            let (poly, rect) = fitted(&d, &poly, &poly.clone());
            rects += usize::from(rect);
            w.surface(&d.pad_surface, &poly, Some(li), "imagery");
            pads += 1;
        }
        set_material(w, first, &material);
    }
    w.ledger.observe("drives ending on a forecourt reached through another lot's drive", forecourt);
    w.ledger.observe("drive and pad outlines fitted as rectangles (the pavement fills one)", rects);
    w.ledger.observe("drive materials from a mapped line's surface tag", by_tag);
    w.ledger.observe("drive materials from the aerial cover of the drive's cells", by_cover);
    if unknown_material > 0 {
        w.ledger.gap("drive material", format!("{unknown_material} drives: no tag and no cover class (left unobserved)"));
    }
    w.ledger.observe("paved pads with no way onto the street (not drives)", pads);
    w.cuts.extend(cuts);
    w.ledger.observe("driveways from a mapped driveway line", from_line);
    w.ledger.observe("driveways from pavement in the imagery", from_air);
    w.ledger.observe("drive aprons across the verge seen in the imagery", aprons);
    w.ledger.observe("drive pieces bridged along thin pavement to the frontage", bridged);
    Ok(())
}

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
            let foot = gx::add(a, gx::mul(u, t));
            let off = gx::dist(c, foot);
            if off > max || off <= 0.0 {
                continue;
            }
            let dir = gx::mul(gx::sub(foot, c), 1.0 / off);
            if off > cell && t > cell && t < len - cell {
                if let Some(q1) = at(gx::add(c, gx::mul(dir, cell))) {
                    if drive.v[q1] {
                        continue;
                    }
                }
            }
            crossed.clear();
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

#[cfg(test)]
mod tests {
    #[test]
    fn canonical_surface_handles_raw_osm_surface_strings_for_drives() {
        assert_eq!(map::surface::normalize_surface("concrete:plates;gravel"), Some("concrete"));
        assert_eq!(map::surface::normalize_surface("pebblestone"), Some("gravel"));
        assert_eq!(map::surface::normalize_surface("compacted"), Some("gravel"));
        assert_eq!(map::surface::normalize_surface("paving_stones:30"), Some("paving"));
        assert_eq!(map::surface::normalize_surface("dirt"), Some("bare"));
    }
}
