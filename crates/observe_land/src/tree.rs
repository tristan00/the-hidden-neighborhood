//! Trees: mapped trees first (with their species, height, crown where stated), then crowns found in
//! the canopy-height raster: local maxima at least a tree tall, apart by at least a crown radius,
//! each crown grown from its top over cells above a share of its height; canopy that no crown
//! covers then gets further trees (woods, merging crowns), marked as placed. A crown with a mapped tree
//! in it is that tree (it gives the mapped tree its measured height and crown). Leaf type: stated,
//! else from the imagery when the orthophoto is leaf-off (a green crown in leaf-off imagery is
//! evergreen), else unknown.
//! Names: a tree's genus and species from its botanical or common name (tree_name.rs,
//! defs/flora.toml) give its leaf type, leaf cycle and crown form where no tag states them. A
//! leaf-off orthophoto gives the leaf cycle (green: evergreen; bare: deciduous and broadleaved).
//! Trees still without a form take the commonest form of the named trees around that share their
//! observed leaf cycle and type (else of the GBIF records of tree genera around), marked inferred.

use map::gx::{self, P};
use map::schema::Tree;
use map::raster::Raster;
use observe::world::World;
use super::tree_name::Flora;
use anyhow::Result;
use serde::Deserialize;
use std::collections::BTreeMap;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Def {
    canopy: String,
    canopy_band: String,
    min_height: f64,
    /// a crown's edge: cells above this share of its top's height
    crown_share: f64,
    /// tops closer than this (m) are one crown; also the search window for a local maximum
    min_spacing: f64,
    max_crown: f64,
    /// tops are at least this share of their height apart (and at least min_spacing)
    spacing_per_height: f64,
    /// tops and crowns are found on the canopy averaged over a disc of this radius (m)
    smooth: f64,
    /// crown diameter of a mapped tree with no stated or measured crown, as a share of its height
    crown_per_height: f64,
    default_height: f64,
    /// the orthophoto read for leaf type
    leafoff_image: String,
    /// greenness (2g - r - b) / (r + g + b) above which a crown is green in the orthophoto
    green_exg: f64,
    /// the orthophoto is leaf-off when fewer than this share of crowns are green in it
    leafoff_share: f64,
    min_crowns_for_season: usize,
    /// raster and band of each cell's lowest return over the ground (a crown's base is its median)
    #[serde(default)]
    base: Option<(String, String)>,
    /// crowns not measured start at this share of the tree's height (and no lower than crown_base_min)
    crown_base_share: f64,
    crown_base_min: f64,
    /// crowns narrower than this (m) are not trees (poles, posts)
    min_crown: f64,
    /// a trunk may stand this far (m) inside a carriageway's edge (the kerb strip, position error)
    trunk_slack: f64,
    /// a trunk stands at least this far (m) from a wall
    wall_clear: f64,
    /// a mapped tree no crown took is as tall as the highest canopy within this radius (m) ...
    seen_radius: f64,
    /// ... and is left out when that is below this
    small_min: f64,
    /// crowns needed to measure crown per height here
    min_crowns: usize,
    /// named trees needed (of a kind of crown) before their commonest form and leaf type fill the
    /// trees of that kind that have no name
    form_min_named: usize,
    /// a stated trunk circumference (m) outside this range is not one
    circumference_valid: [f64; 2],
}


/// a float that orders (heights are finite)
fn ordered(v: f64) -> i64 {
    (v * 1000.0) as i64
}

/// local maxima of the canopy over the map, with their crowns grown on the raster grid
fn crowns(r: &Raster, band: usize, base: Option<(&Raster, usize)>, d: &Def, w: &World) -> Vec<(P, f64, f64, Option<f64>)> {
    let pm = r.pixel_m();
    let rad = (d.min_spacing / pm).round().max(1.0) as i64;
    let (nx, ny) = (r.w as i64, r.h as i64);
    let raw = |x: i64, y: i64| if x < 0 || y < 0 || x >= nx || y >= ny { 0.0 } else { r.get(band, x as usize, y as usize) as f64 };
    // tops and crowns are found on the canopy smoothed by a disc of `smooth` metres (a single
    // crown's surface is rough at fine cells); heights are the unsmoothed highest in each crown
    let sr = (d.smooth / pm).round() as i64;
    let mut sm = vec![0.0f64; (nx * ny) as usize];
    for y in 0..ny {
        for x in 0..nx {
            if raw(x, y) <= 0.0 {
                continue;
            }
            let (mut t, mut c) = (0.0, 0.0);
            for dy in -sr..=sr {
                for dx in -sr..=sr {
                    if dx * dx + dy * dy <= sr * sr {
                        t += raw(x + dx, y + dy);
                        c += 1.0;
                    }
                }
            }
            sm[(y * nx + x) as usize] = t / c;
        }
    }
    let h = |x: i64, y: i64| if x < 0 || y < 0 || x >= nx || y >= ny { 0.0 } else { sm[(y * nx + x) as usize] };
    let canopy = |x: i64, y: i64| raw(x, y) >= d.min_height;
    // tops: local maxima of the smoothed canopy, at least min_spacing apart, among cells no crown
    // owns yet; crowns flood downhill from them (highest cells first) over canopy above
    // crown_share of their top and within max_crown; canopy left over seeds further crowns, until
    // every canopy cell has its crown.
    let maxr = (d.max_crown / 2.0 / pm).ceil() as i64;
    let mut owner = vec![usize::MAX; (nx * ny) as usize];
    let mut tops: Vec<(i64, i64, f64)> = vec![];
    let free = |x: i64, y: i64, owner: &Vec<usize>| x >= 0 && y >= 0 && x < nx && y < ny && owner[(y * nx + x) as usize] == usize::MAX && canopy(x, y);
    loop {
        let mut new: Vec<(i64, i64, f64)> = vec![];
        for y in 0..ny {
            for x in 0..nx {
                if !free(x, y, &owner) {
                    continue;
                }
                let v = h(x, y);
                // a top is the highest within a radius growing with its height (a tall tree's
                // crown is wide and has several bumps)
                let rad = rad.max((d.spacing_per_height * v / pm).round() as i64);
                let mut is_max = true;
                'n: for dy in -rad..=rad {
                    for dx in -rad..=rad {
                        if (dx, dy) == (0, 0) || dx * dx + dy * dy > rad * rad || !free(x + dx, y + dy, &owner) {
                            continue;
                        }
                        let u = h(x + dx, y + dy);
                        // ties: the first in scan order wins
                        if u > v || (u == v && (dy < 0 || (dy == 0 && dx < 0))) {
                            is_max = false;
                            break 'n;
                        }
                    }
                }
                if is_max {
                    new.push((x, y, v));
                }
            }
        }
        if new.is_empty() {
            break;
        }
        let first = tops.len();
        let mut heap = std::collections::BinaryHeap::new();
        for (i, &(x, y, v)) in new.iter().enumerate() {
            owner[(y * nx + x) as usize] = first + i;
            heap.push((ordered(v), first + i, x, y));
        }
        tops.extend(new);
        while let Some((_, ti, x, y)) = heap.pop() {
            let (tx, ty, tv) = tops[ti];
            for (dx, dy) in [(1, 0), (-1, 0), (0, 1), (0, -1)] {
                let (u, v) = (x + dx, y + dy);
                if !free(u, v, &owner) || (u - tx).pow(2) + (v - ty).pow(2) > maxr * maxr || h(u, v) < d.crown_share * tv {
                    continue;
                }
                owner[(v * nx + u) as usize] = ti;
                heap.push((ordered(h(u, v)), ti, u, v));
            }
        }
    }
    // crown base: the median over each crown of each cell's lowest return above the ground
    let base = base.filter(|(b, _)| b.w == r.w && b.h == r.h);
    let mut cells: Vec<Vec<(i64, i64)>> = vec![vec![]; tops.len()];
    for (k, &o) in owner.iter().enumerate() {
        if o != usize::MAX {
            cells[o].push((k as i64 % nx, k as i64 / nx));
        }
    }
    let mut out = vec![];
    for (ti, cs) in cells.iter().enumerate() {
        if cs.is_empty() {
            continue;
        }
        let b = base.and_then(|(b, bi)| {
            let mut l: Vec<f32> = cs.iter().map(|&(x, y)| b.data[bi].get((y * nx + x) as usize)).filter(|v| *v > 0.0).collect();
            l.sort_by(|a, b| a.total_cmp(b));
            (!l.is_empty()).then(|| l[l.len() / 2] as f64)
        });
        // a crown is round: a region n times longer than wide is n crowns along its long axis
        let n = cs.len() as f64;
        let (mx, my) = (cs.iter().map(|c| c.0 as f64).sum::<f64>() / n, cs.iter().map(|c| c.1 as f64).sum::<f64>() / n);
        let (mut sxx, mut syy, mut sxy) = (0.0, 0.0, 0.0);
        for &(x, y) in cs {
            let (dx, dy) = (x as f64 - mx, y as f64 - my);
            sxx += dx * dx;
            syy += dy * dy;
            sxy += dx * dy;
        }
        let ang = 0.5 * (2.0 * sxy).atan2(sxx - syy);
        let (ax, ay) = (ang.cos(), ang.sin());
        let along = |c: &(i64, i64)| (c.0 as f64 - mx) * ax + (c.1 as f64 - my) * ay;
        let across = |c: &(i64, i64)| -(c.0 as f64 - mx) * ay + (c.1 as f64 - my) * ax;
        let span = |f: &dyn Fn(&(i64, i64)) -> f64| {
            let v: Vec<f64> = cs.iter().map(f).collect();
            (v.iter().cloned().fold(f64::INFINITY, f64::min), v.iter().cloned().fold(f64::NEG_INFINITY, f64::max))
        };
        let (a0, a1) = span(&along);
        let (c0, c1) = span(&across);
        let (len, wid) = (a1 - a0 + 1.0, c1 - c0 + 1.0);
        let parts = (len / wid).round().max(1.0) as usize;
        let step = len / parts as f64;
        for i in 0..parts {
            let lo = a0 - 0.5 + i as f64 * step;
            let mine: Vec<&(i64, i64)> = cs.iter().filter(|c| {
                let t = along(c);
                t >= lo && (t < lo + step || i + 1 == parts)
            }).collect();
            if mine.is_empty() {
                continue;
            }
            // the trunk: a whole crown's at its top, a part's under its highest cell
            let hi = mine.iter().max_by(|p, q| raw(p.0, p.1).total_cmp(&raw(q.0, q.1)).then((q.1, q.0).cmp(&(p.1, p.0)))).unwrap();
            let at = if parts == 1 { (tops[ti].0, tops[ti].1) } else { **hi };
            let crown = 2.0 * ((mine.len() as f64 * pm * pm) / std::f64::consts::PI).sqrt();
            out.push((r.at_px(at.0 as f64, at.1 as f64), raw(hi.0, hi.1), crown.min(d.max_crown), b));
        }
    }
    out.into_iter()
        .filter(|(_, _, c, _)| *c >= d.min_crown)
        .filter(|(p, _, _, _)| w.in_bounds(*p))
        .collect()
}

pub fn run(w: &mut World) -> Result<()> {
    let d: Def = w.def("tree")?;
    let flora = Flora::load()?;
    let mut trees: Vec<Tree> = vec![];
    // what the names gave, for the ledger
    let (mut by_name, mut by_common, mut leaf_from_name, mut cycle_from_name, mut trunks) = (0, 0, 0, 0, 0);
    let mut unknown: BTreeMap<String, usize> = BTreeMap::new();
    for c in w.facts.get("tree") {
        let Some(p) = c.point() else { continue };
        if !w.in_bounds(p) {
            continue;
        }
        let height = c.f("height");
        let crown = c.f("crown");
        let mut inferred = false;
        let n = flora.name(c.s("species").unwrap_or(""), c.s("genus").unwrap_or(""), c.s("common").unwrap_or(""), c.s("cultivar").unwrap_or(""));
        let any_name = ["species", "genus", "common"].iter().find_map(|k| c.s(k));
        if !n.genus.is_empty() {
            by_name += 1;
            by_common += n.from_common as usize;
        } else if let Some(name) = any_name {
            *unknown.entry(name.to_string()).or_default() += 1;
        }
        // stated leaf type and cycle first; the name's botany where they are not stated
        let stated = |k: &str| c.s(k).filter(|v| ["broadleaved", "needleleaved", "deciduous", "evergreen"].contains(v)).map(String::from);
        let leaf = stated("leaf_type").unwrap_or_else(|| {
            leaf_from_name += !n.leaf.is_empty() as usize;
            n.leaf.clone()
        });
        let leaf_cycle = stated("leaf_cycle").unwrap_or_else(|| {
            cycle_from_name += !n.cycle.is_empty() as usize;
            n.cycle.clone()
        });
        // a trunk's circumference (m, at breast height: OSM Key:circumference)
        let trunk = match c.f("circumference") {
            Some(v) if v >= d.circumference_valid[0] && v <= d.circumference_valid[1] => {
                trunks += 1;
                v / std::f64::consts::PI
            }
            Some(v) => {
                w.ledger.conflicts.push(format!("tree from {} at ({:.1}, {:.1}): stated circumference {v} m is not a trunk's; not used", c.source, p.x, p.y));
                0.0
            }
            None => 0.0,
        };
        trees.push(Tree {
            p: gx::round_pt(p),
            height: height.unwrap_or_else(|| {
                inferred = true;
                d.default_height
            }),
            crown: crown.unwrap_or(0.0),
            crown_base: 0.0,
            leaf,
            species: n.species,
            genus: n.genus,
            leaf_cycle,
            trunk,
            form: n.form,
            form_from: n.form_from,
            source: c.source.clone(),
            inferred,
            filled_by: String::new(),
        });
    }
    w.ledger.observe("mapped trees whose genus is known from their name", by_name);
    w.ledger.observe("mapped trees whose genus is known from a common name", by_common);
    w.ledger.observe("tree leaf types from the genus or species", leaf_from_name);
    w.ledger.observe("tree leaf cycles from the genus or species", cycle_from_name);
    w.ledger.observe("tree trunk diameters from a stated circumference", trunks);
    if !unknown.is_empty() {
        let mut u: Vec<(String, usize)> = unknown.into_iter().collect();
        u.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
        let n: usize = u.iter().map(|x| x.1).sum();
        let list: Vec<String> = u.iter().take(12).map(|(k, v)| format!("{k} ({v})")).collect();
        w.ledger.gap("tree names with no genus in defs/flora.toml", format!("{n} trees: {}", list.join(", ")));
    }
    let blds = gx::union_all(&w.bld.iter().map(|b| b.poly.clone()).collect::<Vec<_>>());
    // a trunk cannot stand in a building or deep in a carriageway: a mapped tree there is misplaced
    // (footprints and carriageways are seen whole in imagery; a tree point is placed by hand)
    // deep in the carriageway: inside it and farther than the slack from its edge (measured, not by
    // shrinking the polygon: a negative buffer of the whole network loses parts)
    let mut edge = gx::SegIndex::new();
    for poly in &w.net.carriage.0 {
        edge.add_line(&poly.exterior().0, 0);
        for h in poly.interiors() {
            edge.add_line(&h.0, 0);
        }
    }
    let carriage = &w.net.carriage;
    let deep_at = |q: P| geo::Contains::contains(carriage, &geo::Point(q)) && edge.near(q, d.trunk_slack).is_none();
    // a trunk has girth: it stands clear of walls; tested where it will be written (rounded)
    let walls = geo::Buffer::buffer(&blds, d.wall_clear);
    let admissible = |p: P| {
        let r = gx::round_pt(p);
        let q = geo::Point(P { x: r[0], y: r[1] });
        !geo::Contains::contains(&walls, &q) && !deep_at(q.0)
    };
    let mut misplaced = 0;
    trees.retain(|t| {
        let p = P { x: t.p[0], y: t.p[1] };
        let ok = admissible(p);
        if !ok {
            w.ledger.conflicts.push(format!("tree from {} at ({:.1}, {:.1}) left out: its trunk would stand in a building or a carriageway", t.source, p.x, p.y));
            misplaced += 1;
        }
        ok
    });
    w.ledger.observe("mapped trees left out: trunk in a building or a carriageway", misplaced);
    let mapped = trees.len();
    let mut from_canopy = 0;
    let mut crown_ratio = d.crown_per_height;
    if let Some(r) = w.raster(&d.canopy).cloned() {
        let r = &r;
        let band = r.band(&d.canopy_band).ok_or_else(|| anyhow::anyhow!("{} has no band {}", d.canopy, d.canopy_band))?;
        let base = d.base.as_ref().and_then(|(rs, b)| w.raster(rs).and_then(|x| x.band(b).map(|i| (x, i))));
        let found = crowns(r, band, base, &d, w);
        let mut leaned = 0;
        for (p, h, crown, cb) in found {
            if geo::Contains::contains(&blds, &geo::Point(p)) {
                continue;
            }
            // a crown over the road stands on a trunk beside it: the nearest admissible point under the crown
            let p = if admissible(p) {
                p
            } else {
                match edge.near(p, (crown / 2.0 - d.trunk_slack).max(0.0)) {
                    Some((q, _, _)) => {
                        // step past the carriageway's edge, onto the kerb strip
                        let dir = gx::norm(gx::sub(q, p));
                        let at = gx::add(q, gx::mul(dir, d.trunk_slack));
                        if !admissible(at) {
                            continue;
                        }
                        leaned += 1;
                        at
                    }
                    None => continue,
                }
            };
            // a mapped tree inside this crown is this tree
            if let Some(t) = trees.iter_mut().filter(|t| t.source != "canopy").find(|t| gx::dist(P { x: t.p[0], y: t.p[1] }, p) <= crown / 2.0) {
                if t.inferred {
                    t.height = h;
                    t.inferred = false;
                }
                if t.crown == 0.0 {
                    t.crown = crown;
                }
                continue;
            }
            trees.push(Tree {
                p: gx::round_pt(p),
                height: h,
                crown,
                crown_base: cb.filter(|b| *b < h).unwrap_or(0.0),
                leaf: String::new(),
                species: String::new(),
                genus: String::new(),
                leaf_cycle: String::new(),
                trunk: 0.0,
                form: String::new(),
                form_from: String::new(),
                source: "canopy".into(),
                inferred: false,
                filled_by: String::new(),
            });
            from_canopy += 1;
        }
        w.ledger.infer("tree trunks set beside the road under crowns over it", leaned);
        // crowns per height, measured here, size mapped trees no crown was found for
        let mut ratios: Vec<f64> = trees.iter().filter(|t| t.source == "canopy" && t.height > 0.0).map(|t| t.crown / t.height).collect();
        ratios.sort_by(|a, b| a.total_cmp(b));
        let ratio = if ratios.len() >= d.min_crowns { ratios[ratios.len() / 2] } else { d.crown_per_height };
        w.ledger.param("tree.crown_per_height", serde_json::json!(ratio), ratios.len() >= d.min_crowns, ratios.len());
        crown_ratio = ratio;
        // mapped trees no crown took: the canopy around them says how tall they stand, and a
        // canopy showing nothing there means the tree is gone or misplaced
        let hb = band;
        let pm = r.pixel_m();
        let k = (d.seen_radius / pm).ceil() as i64;
        let mut kept = vec![];
        let (mut gone, mut small) = (0, 0);
        for mut t in std::mem::take(&mut trees) {
            if t.source == "canopy" || !t.inferred {
                kept.push(t);
                continue;
            }
            let (fx, fy) = r.px(P { x: t.p[0], y: t.p[1] });
            let mut top: Option<f64> = None;
            for dy in -k..=k {
                for dx in -k..=k {
                    let (x, y) = (fx as i64 + dx, fy as i64 + dy);
                    if x >= 0 && y >= 0 && (x as usize) < r.w && (y as usize) < r.h && ((dx * dx + dy * dy) as f64).sqrt() * pm <= d.seen_radius {
                        let v = r.get(hb, x as usize, y as usize) as f64;
                        top = Some(top.map_or(v, |m: f64| m.max(v)));
                    }
                }
            }
            match top {
                Some(v) if v >= d.small_min => {
                    t.height = v;
                    t.inferred = false;
                    small += 1;
                    kept.push(t);
                }
                // only a canopy that sees young trees can say a mapped tree is not there
                Some(_) if !w.canopy_sees_small_trees => {
                    kept.push(t);
                }
                Some(v) => {
                    w.ledger.conflicts.push(format!("tree from {} ({}) at ({:.1}, {:.1}) left out: the canopy there is {:.1} m", t.source, t.species, t.p[0], t.p[1], v));
                    gone += 1;
                }
                None => kept.push(t),
            }
        }
        trees = kept;
        w.ledger.observe("mapped trees sized by the canopy around them", small);
        w.ledger.observe("mapped trees left out: no canopy where they are mapped", gone);
    } else {
        w.ledger.gap("trees from canopy height", format!("no {} raster here", d.canopy));
    }
    let mut based = 0;
    for t in trees.iter_mut() {
        if t.crown == 0.0 {
            t.crown = crown_ratio * t.height;
        }
        if t.crown_base <= 0.0 {
            t.crown_base = (d.crown_base_share * t.height).max(d.crown_base_min).min(t.height);
        } else {
            based += 1;
        }
    }
    w.ledger.observe("tree crown bases from the lowest returns under the crown", based);
    // leaf type from a leaf-off orthophoto
    if let Some(img) = w.raster(&d.leafoff_image) {
        let (ri, gi, bi) = (img.band("red"), img.band("green"), img.band("blue"));
        if let (Some(ri), Some(gi), Some(bi)) = (ri, gi, bi) {
            let exg = |p: P| -> Option<f64> {
                let (r, g, b) = (img.at(ri, p)? as f64, img.at(gi, p)? as f64, img.at(bi, p)? as f64);
                (r + g + b > 0.0).then(|| (2.0 * g - r - b) / (r + g + b))
            };
            let green: Vec<Option<bool>> = trees.iter().map(|t| exg(P { x: t.p[0], y: t.p[1] }).map(|e| e > d.green_exg)).collect();
            let seen: Vec<bool> = green.iter().flatten().copied().collect();
            let share = seen.iter().filter(|g| **g).count() as f64 / seen.len().max(1) as f64;
            let leafoff = seen.len() >= d.min_crowns_for_season && share < d.leafoff_share;
            w.ledger.param("tree.orthophoto_green_crown_share", serde_json::json!(share), true, seen.len());
            if leafoff {
                // a crown green in leaf-off imagery keeps its leaves: evergreen; a bare one is
                // deciduous and (deciduous conifers aside) broadleaved. Green does not tell needles
                // from broad evergreen leaves (live oaks, olives, hollies): that stays unknown here
                let (mut cycles, mut bare) = (0, 0);
                for (t, g) in trees.iter_mut().zip(green) {
                    let Some(g) = g else { continue };
                    if t.leaf_cycle.is_empty() {
                        t.leaf_cycle = if g { "evergreen".into() } else { "deciduous".into() };
                        cycles += 1;
                    }
                    if t.leaf.is_empty() && !g {
                        t.leaf = "broadleaved".into();
                        bare += 1;
                    }
                }
                w.ledger.observe("tree leaf cycles from the leaf-off orthophoto", cycles);
                w.ledger.observe("tree leaf types from the leaf-off orthophoto (bare crowns: broadleaved)", bare);
            } else {
                w.ledger.gap("tree leaf types from imagery", "the orthophoto is not leaf-off");
            }
        }
    }
    fill_forms(w, &flora, &d, &mut trees);
    w.ledger.observe("trees from a tree source", mapped);
    w.ledger.observe("trees from crowns in the canopy height", from_canopy);
    w.map.trees = trees;
    Ok(())
}

/// Trees with no name take the commonest form (and, when theirs is not known, leaf type: the form and
/// leaf type of one kind of tree, taken together) of the named trees around that share what is
/// observed of them (leaf cycle, leaf type): the place's own named trees and those of the evidence
/// square (OSM trees with a species or genus, city inventories); where those are too few, the GBIF
/// occurrence records of tree genera around (each genus with its form and leaf from defs/flora.toml).
/// Marked: form_from "local" or "gbif", counted as inferred.
fn fill_forms(w: &mut World, flora: &Flora, d: &Def, trees: &mut [Tree]) {
    // (leaf, cycle, form, weight)
    type Pool = Vec<(String, String, String, f64)>;
    let mut seen = std::collections::BTreeSet::new();
    let mut named: Pool = vec![];
    for c in w.facts.get("tree").iter().chain(w.evidence.get("tree").iter()) {
        if !seen.insert(c.fid.clone()) {
            continue;
        }
        let n = flora.name(c.s("species").unwrap_or(""), c.s("genus").unwrap_or(""), c.s("common").unwrap_or(""), c.s("cultivar").unwrap_or(""));
        if n.form.is_empty() {
            continue;
        }
        let stated = |k: &str, v: &str| c.s(k).map(String::from).unwrap_or_else(|| v.to_string());
        named.push((stated("leaf_type", &n.leaf), stated("leaf_cycle", &n.cycle), n.form, 1.0));
    }
    let mut records: Pool = vec![];
    for c in w.evidence.get("plant_records") {
        let n = flora.name("", c.s("genus").unwrap_or(""), "", "");
        if let (false, Some(r)) = (n.form.is_empty(), c.f("records")) {
            records.push((n.leaf, n.cycle, n.form, r));
        }
    }
    let total = |p: &Pool| p.iter().map(|x| x.3).sum::<f64>();
    // the forms each pool holds (weighted), for the ledger
    let shares = |p: &Pool| {
        let mut c: BTreeMap<String, f64> = BTreeMap::new();
        for x in p {
            let q = |s: &str| if s.is_empty() { "?".to_string() } else { s.to_string() };
            *c.entry(format!("{} {} {}", x.2, q(&x.0), q(&x.1))).or_default() += x.3;
        }
        serde_json::json!(c)
    };
    w.ledger.param("tree.named_forms_around", shares(&named), !named.is_empty(), named.len());
    w.ledger.param("tree.gbif_forms_around", shares(&records), !records.is_empty(), records.len());
    w.ledger.param("tree.named_trees_for_forms", serde_json::json!(named.len()), named.len() >= d.form_min_named, named.len());
    w.ledger.param("tree.gbif_records_for_forms", serde_json::json!(total(&records)), total(&records) >= d.form_min_named as f64, records.len());
    // the weighted commonest (form, leaf) of a pool's trees like (leaf, cycle); None when too few
    let pick = |pool: &Pool, leaf: &str, cycle: &str| -> Option<(String, String)> {
        let like: Vec<&(String, String, String, f64)> = pool.iter().filter(|x| (leaf.is_empty() || x.0 == leaf) && (cycle.is_empty() || x.1 == cycle)).collect();
        if like.iter().map(|x| x.3).sum::<f64>() < d.form_min_named as f64 {
            return None;
        }
        let mut c: BTreeMap<(&str, &str), f64> = BTreeMap::new();
        for x in like {
            *c.entry((x.2.as_str(), if leaf.is_empty() { x.0.as_str() } else { leaf })).or_default() += x.3;
        }
        c.into_iter().max_by(|a, b| a.1.total_cmp(&b.1).then(b.0.cmp(&a.0))).map(|((f, l), _)| (f.to_string(), l.to_string()))
    };
    let mut memo: BTreeMap<(String, String), Option<(String, String, &str)>> = BTreeMap::new();
    let (mut forms, mut leaves, mut short) = (0, 0, 0);
    let mut by_kind: BTreeMap<String, usize> = BTreeMap::new();
    for t in trees.iter_mut().filter(|t| t.form.is_empty()) {
        let key = (t.leaf.clone(), t.leaf_cycle.clone());
        let got = memo.entry(key.clone()).or_insert_with(|| {
            pick(&named, &key.0, &key.1).map(|(f, l)| (f, l, "local")).or_else(|| pick(&records, &key.0, &key.1).map(|(f, l)| (f, l, "gbif")))
        }).clone();
        let Some((form, leaf, from)) = got else {
            short += 1;
            continue;
        };
        let q = |s: &str| if s.is_empty() { "?".to_string() } else { s.to_string() };
        *by_kind.entry(format!("{}/{} -> {form} {leaf} ({from})", q(&key.0), q(&key.1))).or_default() += 1;
        t.form = form;
        t.form_from = from.into();
        forms += 1;
        if t.leaf.is_empty() && !leaf.is_empty() {
            t.leaf = leaf;
            leaves += 1;
        }
    }
    w.ledger.infer("tree forms: the commonest of the named trees (else GBIF records) around with the same observed leaf cycle and type", forms);
    w.ledger.infer("tree leaf types: with the form, the commonest of the named trees (else GBIF records) around", leaves);
    if !by_kind.is_empty() {
        w.ledger.param("tree.local_forms", serde_json::json!(by_kind), true, named.len());
    }
    if short > 0 {
        w.ledger.gap("tree forms of unnamed trees", format!("{short} trees: fewer than {} named trees or GBIF records around share their observed leaf cycle and type", d.form_min_named));
    }
}
