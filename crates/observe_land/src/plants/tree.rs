use map::claims::matches;
use map::gx::{self, P};
use map::land::Season;
use map::schema::Tree;
use observe::world::World;
use super::crowns::{self, Crown, CrownDef};
use super::trunk::{self, TrunkDef};
use super::tree_name::Flora;
use anyhow::Result;
use serde::Deserialize;
use std::collections::BTreeMap;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Def {
    canopy: String,
    canopy_band: String,
    crowns: CrownDef,
    trunk: TrunkDef,
    crown_per_height: f64,
    default_height: f64,
    leafoff_image: String,
    green_exg: f64,
    leafoff_share: f64,
    min_crowns_for_season: usize,
    crown_base_share: f64,
    crown_base_min: f64,
    trunk_slack: f64,
    wall_clear: f64,
    seen_radius: f64,
    small_min: f64,
    min_crowns: usize,
    form_min_named: usize,
    profile_levels: usize,
    habit_min: usize,
    rule_min: usize,
    row: RowDef,
    pit: PitDef,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RowDef {
    reach: f64,
    min_samples: usize,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PitDef {
    on: String,
    width_attr: String,
    length_attr: String,
    size: [f64; 2],
}

struct T {
    t: Tree,
    crown: Option<Crown>,
    pit: Option<[f64; 2]>,
}

fn blank(p: P, height: f64, source: &str) -> Tree {
    Tree {
        p: gx::round_pt(p),
        height,
        crown: 0.0,
        crown_base: 0.0,
        leaf: String::new(),
        species: String::new(),
        genus: String::new(),
        leaf_cycle: String::new(),
        trunk: 0.0,
        form: String::new(),
        form_from: String::new(),
        profile: vec![],
        source: source.into(),
        inferred: false,
        filled_by: String::new(),
    }
}

fn mapped(w: &mut World, d: &Def, flora: &Flora) -> Vec<T> {
    let mut trees = vec![];
    let (mut by_name, mut by_common, mut leaf_from_name, mut cycle_from_name, mut trunks) = (0, 0, 0, 0, 0);
    let mut unknown: BTreeMap<String, usize> = BTreeMap::new();
    for c in w.facts.get("tree").to_vec() {
        let outline = c.area().and_then(|a| geo::Centroid::centroid(a).map(|q| (q.0, geo::Area::unsigned_area(a))));
        let Some(p) = c.point().or(outline.map(|o| o.0)) else { continue };
        if !w.in_bounds(p) {
            continue;
        }
        let n = flora.name(c.s("species").unwrap_or(""), c.s("genus").unwrap_or(""), c.s("common").unwrap_or(""), c.s("cultivar").unwrap_or(""));
        let any_name = ["species", "genus", "common"].iter().find_map(|k| c.s(k));
        if !n.genus.is_empty() {
            by_name += 1;
            by_common += n.from_common as usize;
        } else if let Some(name) = any_name {
            *unknown.entry(name.to_string()).or_default() += 1;
        }
        let stated = |k: &str| c.s(k).filter(|v| ["broadleaved", "needleleaved", "deciduous", "evergreen"].contains(v)).map(String::from);
        let s = trunk::read(&c, &d.trunk);
        for x in &s.conflicts {
            w.ledger.conflicts.push(format!("tree from {} at ({:.1}, {:.1}): {x}", c.source, p.x, p.y));
        }
        trunks += s.trunk.is_some() as usize;
        let mut t = blank(p, s.height.unwrap_or(d.default_height), &c.source);
        t.inferred = s.height.is_none();
        t.crown = c.f("crown").or(outline.map(|o| 2.0 * (o.1 / std::f64::consts::PI).sqrt())).unwrap_or(0.0);
        t.leaf = stated("leaf_type").unwrap_or_else(|| {
            leaf_from_name += !n.leaf.is_empty() as usize;
            n.leaf.clone()
        });
        t.leaf_cycle = stated("leaf_cycle").unwrap_or_else(|| {
            cycle_from_name += !n.cycle.is_empty() as usize;
            n.cycle.clone()
        });
        t.trunk = s.trunk.unwrap_or(0.0);
        (t.species, t.genus, t.form, t.form_from) = (n.species, n.genus, n.form, n.form_from);
        let pit = c.f(&d.pit.width_attr).zip(c.f(&d.pit.length_attr)).map(|(a, b)| [a, b]);
        trees.push(T { t, crown: None, pit });
    }
    w.ledger.observe("mapped trees whose genus is known from their name", by_name);
    w.ledger.observe("mapped trees whose genus is known from a common name", by_common);
    w.ledger.observe("tree leaf types from the genus or species", leaf_from_name);
    w.ledger.observe("tree leaf cycles from the genus or species", cycle_from_name);
    w.ledger.observe("tree trunk diameters from a stated circumference or diameter", trunks);
    if !unknown.is_empty() {
        let mut u: Vec<(String, usize)> = unknown.into_iter().collect();
        u.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
        let n: usize = u.iter().map(|x| x.1).sum();
        let list: Vec<String> = map::ledger::examples(u.iter()).into_iter().map(|(k, v)| format!("{k} ({v})")).collect();
        w.ledger.gap("tree names with no genus in defs/flora.toml", format!("{n} trees: {}", list.join(", ")));
    }
    trees
}

pub fn run(w: &mut World) -> Result<()> {
    let d: Def = w.def("tree")?;
    let flora = Flora::load()?;
    let mut trees = mapped(w, &d, &flora);
    let blds = gx::union_all(&w.bld.iter().map(|b| b.poly.clone()).collect::<Vec<_>>());
    let mut edge = gx::SegIndex::new();
    for poly in &w.net.carriage.0 {
        edge.add_line(&poly.exterior().0, 0);
        for h in poly.interiors() {
            edge.add_line(&h.0, 0);
        }
    }
    let carriage = w.net.carriage.clone();
    let carriage_boxes = gx::PolyBoxes::of(&carriage);
    let bld_boxes = gx::PolyBoxes::of(&blds);
    let mut bld_edges = gx::SegIndex::new();
    bld_edges.add_mp(&blds, 0);
    let off_blds = |q: P| !bld_boxes.contains_pt(q) && bld_edges.near(q, d.wall_clear).is_none();
    let on_road_shoulder = |q: P| carriage_boxes.contains_pt(q) || edge.near(q, d.trunk_slack).is_some();
    let admissible_canopy = |p: P| {
        let r = gx::round_pt(p);
        let q = P { x: r[0], y: r[1] };
        off_blds(q) && !on_road_shoulder(q)
    };
    let mut misplaced = 0;
    trees.retain_mut(|t| {
        let q = P { x: t.t.p[0], y: t.t.p[1] };
        if !off_blds(q) {
            w.ledger.conflicts.push(format!("tree from {} at ({:.1}, {:.1}) left out: its trunk would stand in a building", t.t.source, t.t.p[0], t.t.p[1]));
            misplaced += 1;
            return false;
        }
        if carriage_boxes.contains_pt(q) {
            if let Some((eq, dist, _)) = edge.near(q, d.trunk_slack) {
                if dist <= d.trunk_slack {
                    let out_dir = gx::norm(gx::sub(eq, q));
                    let nudged = gx::add(eq, gx::mul(out_dir, d.trunk_slack + 0.15));
                    if admissible_canopy(nudged) {
                        t.t.p = gx::round_pt(nudged);
                        return true;
                    }
                }
            }
            w.ledger.conflicts.push(format!("tree from {} at ({:.1}, {:.1}) left out: its trunk would stand in a carriageway", t.t.source, t.t.p[0], t.t.p[1]));
            misplaced += 1;
            return false;
        }
        true
    });
    w.ledger.observe("mapped trees left out: trunk in a building or a carriageway", misplaced);
    let mapped_n = trees.len();
    let mut from_canopy = 0;
    if let Some(r) = w.raster(&d.canopy).cloned() {
        let band = r.band(&d.canopy_band).ok_or_else(|| anyhow::anyhow!("{} has no band {}", d.canopy, d.canopy_band))?;
        let found = crowns::find(&r, band, &d.crowns, w);
        let mut leaned = 0;
        for c in found {
            if bld_boxes.contains_pt(c.p) {
                continue;
            }
            let p = if admissible_canopy(c.p) {
                c.p
            } else {
                match edge.near(c.p, (c.crown / 2.0).max(d.trunk_slack)) {
                    Some((q, _, _)) => {
                        let out_dir = if carriage_boxes.contains_pt(c.p) {
                            gx::norm(gx::sub(q, c.p))
                        } else {
                            gx::norm(gx::sub(c.p, q))
                        };
                        let at = gx::add(q, gx::mul(out_dir, d.trunk_slack + 0.15));
                        if !admissible_canopy(at) {
                            continue;
                        }
                        leaned += 1;
                        at
                    }
                    None => continue,
                }
            };
            if let Some(t) = trees.iter_mut().filter(|t| t.crown.is_none() && t.t.source != "canopy").find(|t| gx::dist(P { x: t.t.p[0], y: t.t.p[1] }, p) <= c.crown / 2.0) {
                if t.t.inferred {
                    t.t.height = c.height;
                    t.t.inferred = false;
                }
                if t.t.crown == 0.0 {
                    t.t.crown = c.crown;
                }
                t.crown = Some(c);
                continue;
            }
            let mut t = blank(p, c.height, "canopy");
            t.crown = c.crown;
            trees.push(T { t, crown: Some(c), pit: None });
            from_canopy += 1;
        }
        w.ledger.infer("tree trunks set beside the road under crowns over it", leaned);
        seen_sizes(w, &d, &r, band, &mut trees);
    } else {
        w.ledger.gap("trees from canopy height", format!("no {} raster here", d.canopy));
    }
    rows(w, &d, &flora, &mut trees);
    sizes(w, &d, &mut trees);
    leaf_off(w, &d, &mut trees);
    let mut out: Vec<Tree> = trees.iter().map(|t| t.t.clone()).collect();
    let by_profile = super::habit::forms_from_profiles(w, &mut out, d.rule_min);
    w.ledger.observe("tree forms from the measured crown profile (a rule the place's named trees teach)", by_profile);
    super::forms::fill(w, &flora, d.form_min_named, &mut out);
    pits(w, &d, &out, &trees);
    w.ledger.observe("trees from a tree source", mapped_n);
    w.ledger.observe("trees from crowns in the canopy height", from_canopy);
    w.map.trees = out;
    Ok(())
}

fn seen_sizes(w: &mut World, d: &Def, r: &map::raster::Raster, band: usize, trees: &mut Vec<T>) {
    let pm = r.pixel_m();
    let k = (d.seen_radius / pm).ceil() as i64;
    let (mut gone, mut small) = (0, 0);
    let mut kept = vec![];
    for mut t in std::mem::take(trees) {
        if t.t.source == "canopy" || !t.t.inferred {
            kept.push(t);
            continue;
        }
        let (fx, fy) = r.px(P { x: t.t.p[0], y: t.t.p[1] });
        let mut top: Option<f64> = None;
        for dy in -k..=k {
            for dx in -k..=k {
                let (x, y) = (fx as i64 + dx, fy as i64 + dy);
                if x >= 0 && y >= 0 && (x as usize) < r.w && (y as usize) < r.h && ((dx * dx + dy * dy) as f64).sqrt() * pm <= d.seen_radius {
                    let v = r.get(band, x as usize, y as usize) as f64;
                    top = Some(top.map_or(v, |m: f64| m.max(v)));
                }
            }
        }
        match top {
            Some(v) if v >= d.small_min => {
                t.t.height = v;
                t.t.inferred = false;
                small += 1;
                kept.push(t);
            }
            Some(_) if !w.canopy_sees_small_trees => kept.push(t),
            Some(v) => {
                w.ledger.conflicts.push(format!("tree from {} ({}) at ({:.1}, {:.1}) left out: the canopy there is {:.1} m", t.t.source, t.t.species, t.t.p[0], t.t.p[1], v));
                gone += 1;
            }
            None => kept.push(t),
        }
    }
    *trees = kept;
    w.ledger.observe("mapped trees sized by the canopy around them", small);
    w.ledger.observe("mapped trees left out: no canopy where they are mapped", gone);
}

fn rows(w: &mut World, d: &Def, flora: &Flora, trees: &mut Vec<T>) {
    let rows: Vec<(Vec<P>, String, String)> = w.facts.get("tree_row").iter().filter_map(|c| Some((c.line()?.clone(), c.s("species").unwrap_or("").to_string(), c.s("leaf_type").unwrap_or("").to_string()))).collect();
    if rows.is_empty() {
        return;
    }
    let pts: Vec<P> = w.facts.get("tree").iter().filter_map(|c| c.point()).collect();
    let mut nn: Vec<f64> = pts.iter().enumerate().filter_map(|(i, p)| pts.iter().enumerate().filter(|(k, _)| *k != i).map(|(_, q)| gx::dist(*p, *q)).filter(|x| *x > 0.0).min_by(|a, b| a.total_cmp(b))).collect();
    let spacing = (nn.len() >= d.row.min_samples).then(|| super::median(&mut nn)).flatten();
    let (mut named, mut filled) = (0, 0);
    for (line, species, leaf) in &rows {
        let n = flora.name(species, "", "", "");
        for t in trees.iter_mut().filter(|t| t.t.genus.is_empty() && t.t.species.is_empty()) {
            if gx::line_dist(P { x: t.t.p[0], y: t.t.p[1] }, line) <= d.row.reach {
                (t.t.species, t.t.genus) = (n.species.clone(), n.genus.clone());
                if t.t.form.is_empty() {
                    (t.t.form, t.t.form_from) = (n.form.clone(), n.form_from.clone());
                }
                if t.t.leaf.is_empty() {
                    t.t.leaf = if leaf.is_empty() { n.leaf.clone() } else { leaf.clone() };
                }
                if t.t.leaf_cycle.is_empty() {
                    t.t.leaf_cycle = n.cycle.clone();
                }
                named += 1;
            }
        }
        let (true, Some(s)) = (!w.canopy_sees_small_trees, spacing) else { continue };
        let len = gx::length(line);
        let k = (len / s).floor() as usize;
        for i in 0..=k {
            let (p, _) = gx::along(line, i as f64 * s);
            if !w.in_bounds(p) || trees.iter().any(|t| gx::dist(P { x: t.t.p[0], y: t.t.p[1] }, p) < s / 2.0) {
                continue;
            }
            let mut t = blank(p, d.default_height, "tree_row");
            t.inferred = true;
            (t.species, t.genus, t.form, t.form_from, t.leaf_cycle) = (n.species.clone(), n.genus.clone(), n.form.clone(), n.form_from.clone(), n.cycle.clone());
            t.leaf = if leaf.is_empty() { n.leaf.clone() } else { leaf.clone() };
            trees.push(T { t, crown: None, pit: None });
            filled += 1;
        }
    }
    w.ledger.observe("trees along mapped tree rows given the row's species", named);
    w.ledger.infer("trees placed along mapped tree rows at the place's measured spacing (the canopy cannot see young trees)", filled);
    if spacing.is_none() && !w.canopy_sees_small_trees {
        w.ledger.gap("tree rows filled", format!("fewer than {} mapped trees to measure their spacing", d.row.min_samples));
    }
}

fn sizes(w: &mut World, d: &Def, trees: &mut [T]) {
    for t in trees.iter_mut() {
        if let Some(b) = t.crown.as_ref().and_then(|c| c.base).filter(|b| *b < t.t.height) {
            t.t.crown_base = b;
        }
    }
    let measured: Vec<bool> = trees.iter().map(|t| t.crown.is_some()).collect();
    let based: Vec<bool> = trees.iter().map(|t| t.crown.as_ref().is_some_and(|c| c.base.is_some()) && t.t.crown_base > 0.0).collect();
    let recs: Vec<Tree> = trees.iter().map(|t| t.t.clone()).collect();
    let mut ratios: Vec<f64> = recs.iter().zip(&measured).filter(|(t, m)| **m && t.height > 0.0).map(|(t, _)| t.crown / t.height).collect();
    let n = ratios.len();
    let ratio = if n >= d.min_crowns { super::median(&mut ratios).unwrap() } else { d.crown_per_height };
    w.ledger.param("tree.crown_per_height", serde_json::json!(ratio), n >= d.min_crowns, n);
    let crowns = super::habit::genus_habits(&recs, &measured, d.habit_min);
    let bases = super::habit::genus_habits(&recs, &based, d.habit_min);
    if !crowns.is_empty() {
        let v: BTreeMap<&String, serde_json::Value> = crowns.iter().map(|(g, (c, _, k))| (g, serde_json::json!({"crown_per_height": c, "trees": k, "base_per_height": bases.get(g).map(|b| b.1)}))).collect();
        w.ledger.param("tree.genus_habits", serde_json::json!(v), true, crowns.values().map(|x| x.2).sum());
    }
    let (mut by_genus, mut base_genus, mut based_n) = (0, 0, 0);
    for t in trees.iter_mut() {
        if t.t.crown == 0.0 {
            t.t.crown = match crowns.get(&t.t.genus) {
                Some((c, _, _)) => {
                    by_genus += 1;
                    c * t.t.height
                }
                None => ratio * t.t.height,
            };
        }
        if t.t.crown_base > 0.0 {
            based_n += 1;
        } else if let Some((_, b, _)) = bases.get(&t.t.genus) {
            t.t.crown_base = (b * t.t.height).min(t.t.height);
            base_genus += 1;
        } else {
            t.t.crown_base = (d.crown_base_share * t.t.height).max(d.crown_base_min).min(t.t.height);
        }
        if let Some(c) = &t.crown {
            t.t.profile = super::habit::profile(&c.cells, c.cell_m, t.t.crown_base, t.t.height, d.profile_levels).iter().map(|r| gx::round_pt(P { x: *r, y: 0.0 })[0]).collect();
        }
    }
    w.ledger.observe("tree crown bases from the lowest returns where pulses reach the ground", based_n);
    w.ledger.infer("tree crowns sized by their genus's habit measured at the place", by_genus);
    w.ledger.infer("tree crown bases from their genus's habit measured at the place", base_genus);
    w.ledger.observe("tree crown profiles measured in the canopy", trees.iter().filter(|t| !t.t.profile.is_empty()).count());
}

fn leaf_off(w: &mut World, d: &Def, trees: &mut [T]) {
    let Some(img) = w.raster(&d.leafoff_image) else { return };
    let (Some(ri), Some(gi), Some(bi)) = (img.band("red"), img.band("green"), img.band("blue")) else { return };
    let exg = |p: P| -> Option<f64> {
        let (r, g, b) = (img.at(ri, p)? as f64, img.at(gi, p)? as f64, img.at(bi, p)? as f64);
        (r + g + b > 0.0).then(|| (2.0 * g - r - b) / (r + g + b))
    };
    let green: Vec<Option<bool>> = trees.iter().map(|t| exg(P { x: t.t.p[0], y: t.t.p[1] }).map(|e| e > d.green_exg)).collect();
    let seen: Vec<bool> = green.iter().flatten().copied().collect();
    let share = seen.iter().filter(|g| **g).count() as f64 / seen.len().max(1) as f64;
    let judged = seen.len() >= d.min_crowns_for_season;
    let leafoff = judged && share < d.leafoff_share;
    w.ledger.param("tree.orthophoto_green_crown_share", serde_json::json!(share), true, seen.len());
    if judged {
        let s = w.map.season.get_or_insert_with(Season::default);
        s.imagery_leaf = if leafoff { "off" } else { "on" }.into();
    }
    if !leafoff {
        w.ledger.gap("tree leaf types from imagery", "the orthophoto is not leaf-off");
        return;
    }
    let (mut cycles, mut bare) = (0, 0);
    for (t, g) in trees.iter_mut().zip(green) {
        let Some(g) = g else { continue };
        if t.t.leaf_cycle.is_empty() {
            t.t.leaf_cycle = if g { "evergreen".into() } else { "deciduous".into() };
            cycles += 1;
        }
        if t.t.leaf.is_empty() && !g {
            t.t.leaf = "broadleaved".into();
            bare += 1;
        }
    }
    w.ledger.observe("tree leaf cycles from the leaf-off orthophoto", cycles);
    w.ledger.observe("tree leaf types from the leaf-off orthophoto (bare crowns: broadleaved)", bare);
}

fn pits(w: &mut World, d: &Def, out: &[Tree], trees: &[T]) {
    use geo::{BoundingRect, Contains, Intersects};
    let walks: Vec<(geo::MultiPolygon, geo::Rect)> = w.map.surfaces.iter().filter(|s| matches(Some(&s.kind), &d.pit.on)).map(|s| gx::poly_of(&s.rings)).filter_map(|m| Some((m.clone(), m.bounding_rect()?))).collect();
    if walks.is_empty() {
        return;
    }
    let mut edge = gx::SegIndex::new();
    for poly in &w.net.carriage.0 {
        edge.add_line(&poly.exterior().0, 0);
    }
    let (mut stated, mut inferred) = (0, 0);
    let mut beds = vec![];
    for (t, x) in out.iter().zip(trees) {
        let p = P { x: t.p[0], y: t.p[1] };
        let pt = geo::Point(p);
        if !walks.iter().any(|(m, b)| b.intersects(&pt) && m.contains(&pt)) {
            continue;
        }
        let [wd, ln] = x.pit.unwrap_or(d.pit.size);
        let along = edge
            .near(p, 20.0)
            .or_else(|| edge.near(p, 80.0))
            .or_else(|| edge.near(p, 2.0 * w.half))
            .map(|(q, _, _)| gx::perp(gx::norm(gx::sub(q, p))))
            .filter(|v| gx::len(*v) > 0.0)
            .unwrap_or(P { x: 1.0, y: 0.0 });
        let across = gx::perp(along);
        let (a, c) = (gx::mul(along, ln / 2.0), gx::mul(across, wd / 2.0));
        let ring = vec![gx::sub(gx::sub(p, a), c), gx::sub(gx::add(p, a), c), gx::add(gx::add(p, a), c), gx::add(gx::sub(p, a), c), gx::sub(gx::sub(p, a), c)];
        let rect = gx::mp(gx::poly(ring));
        let near: Vec<geo::MultiPolygon> = rect.bounding_rect().map(|r| walks.iter().filter(|(_, b)| b.intersects(&r)).map(|(m, _)| m.clone()).collect()).unwrap_or_default();
        let bed = gx::inter(&rect, &gx::union_all(&near));
        if bed.0.is_empty() {
            continue;
        }
        if x.pit.is_some() {
            stated += 1;
        } else {
            inferred += 1;
        }
        beds.push((bed, x.pit.is_none()));
    }
    for (bed, inf) in beds {
        w.surface("tree_pit", &bed, None, inf, "tree");
    }
    w.ledger.observe("tree pits of a stated size under trunks on walks", stated);
    w.ledger.infer("tree pits of the default size under trunks on walks", inferred);
}
