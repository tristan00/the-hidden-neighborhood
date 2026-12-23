use map::area::{ObservedPath, ObservedTree};
use map::gx::{self, P};
use map::land::Season;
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
    t: ObservedTree,
    crown: Option<Crown>,
}

fn blank(p: P, height: Option<f64>, source: &str) -> ObservedTree {
    ObservedTree {
        p: gx::round_pt(p),
        height,
        source: source.into(),
        ..Default::default()
    }
}

fn opt(s: String) -> Option<String> {
    (!s.is_empty()).then_some(s)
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
        let mut t = blank(p, s.height, &c.source);
        if s.height.is_some() {
            t.attr_sources.insert("height".into(), c.source.clone());
        }
        t.crown = c.f("crown").or(outline.map(|o| 2.0 * (o.1 / std::f64::consts::PI).sqrt()));
        if t.crown.is_some() {
            t.attr_sources.insert("crown".into(), c.source.clone());
        }
        if let Some(lf) = stated("leaf_type") {
            t.leaf = Some(lf);
            t.attr_sources.insert("leaf".into(), c.source.clone());
        } else if !n.leaf.is_empty() {
            t.leaf = Some(n.leaf);
            t.attr_sources.insert("leaf".into(), "flora".into());
            leaf_from_name += 1;
        }
        if let Some(lc) = stated("leaf_cycle") {
            t.leaf_cycle = Some(lc);
            t.attr_sources.insert("leaf_cycle".into(), c.source.clone());
        } else if !n.cycle.is_empty() {
            t.leaf_cycle = Some(n.cycle);
            t.attr_sources.insert("leaf_cycle".into(), "flora".into());
            cycle_from_name += 1;
        }
        t.trunk = s.trunk;
        if s.trunk.is_some() {
            t.attr_sources.insert("trunk".into(), c.source.clone());
        }
        t.species = opt(n.species);
        t.genus = opt(n.genus);
        t.form = opt(n.form);
        if let Some(ff) = opt(n.form_from) {
            t.attr_sources.insert("form".into(), ff);
        }
        if let Some((pw, pl)) = c.f(&d.pit.width_attr).zip(c.f(&d.pit.length_attr)) {
            t.attr_sources.insert("pit".into(), format!("{pw:.2}x{pl:.2}"));
        }
        trees.push(T { t, crown: None });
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
    let _ = (&d.crown_per_height, d.default_height, d.crown_base_share, d.crown_base_min, d.trunk_slack, d.wall_clear, d.min_crowns, d.form_min_named, d.habit_min, d.rule_min, d.row.min_samples, &d.pit.on, d.pit.size);
    let flora = Flora::load()?;
    let mut trees = mapped(w, &d, &flora);
    let blds = gx::union_all(&w.bld.iter().map(|b| b.poly.clone()).collect::<Vec<_>>());
    let bld_boxes = gx::PolyBoxes::of(&blds);
    let carriage_boxes = gx::PolyBoxes::of(&w.net.carriage);
    let water = gx::union_all(
        &w.area
            .water
            .iter()
            .map(|wb| gx::poly_of(&wb.rings))
            .chain(w.area.surfaces.iter().filter(|s| s.kind == "water").map(|s| gx::poly_of(&s.rings)))
            .collect::<Vec<_>>(),
    );
    let water_boxes = gx::PolyBoxes::of(&water);
    let mut misplaced = 0;
    trees.retain(|t| {
        let q = P { x: t.t.p[0], y: t.t.p[1] };
        if bld_boxes.contains_pt(q) || carriage_boxes.contains_pt(q) || water_boxes.contains_pt(q) {
            w.ledger.conflicts.push(format!("tree from {} at ({:.1}, {:.1}) left out: inside building, carriageway or water", t.t.source, t.t.p[0], t.t.p[1]));
            misplaced += 1;
            return false;
        }
        true
    });
    w.ledger.observe("mapped trees left out: inside building, carriageway or water", misplaced);
    let mapped_n = trees.len();
    let mut from_canopy = 0;
    if let Some(r) = w.raster(&d.canopy).cloned() {
        let band = r.band(&d.canopy_band).ok_or_else(|| anyhow::anyhow!("{} has no band {}", d.canopy, d.canopy_band))?;
        let found = crowns::find(&r, band, &d.crowns, w);
        for c in found {
            if bld_boxes.contains_pt(c.p) || carriage_boxes.contains_pt(c.p) || water_boxes.contains_pt(c.p) {
                continue;
            }
            if let Some(t) = trees.iter_mut().filter(|t| t.crown.is_none() && t.t.source != "canopy").find(|t| gx::dist(P { x: t.t.p[0], y: t.t.p[1] }, c.p) <= c.crown / 2.0) {
                if t.t.height.is_none() {
                    t.t.height = Some(c.height);
                    t.t.attr_sources.insert("height".into(), d.canopy.clone());
                }
                if t.t.crown.is_none() {
                    t.t.crown = Some(c.crown);
                    t.t.attr_sources.insert("crown".into(), d.canopy.clone());
                }
                t.crown = Some(c);
                continue;
            }
            let mut t = blank(c.p, Some(c.height), "canopy");
            t.crown = Some(c.crown);
            t.attr_sources.insert("height".into(), d.canopy.clone());
            t.attr_sources.insert("crown".into(), d.canopy.clone());
            trees.push(T { t, crown: Some(c) });
            from_canopy += 1;
        }
        seen_sizes(w, &d, &r, band, &mut trees);
    } else {
        w.ledger.gap("trees from canopy height", format!("no {} raster here", d.canopy));
    }
    row_names(w, &d, &flora, &mut trees);
    let lidar_prof = w.raster("lidar").and_then(|l| {
        let bands: Vec<usize> = ["prof0", "prof1", "prof2", "prof3", "prof4", "prof5", "prof6"]
            .iter()
            .filter_map(|name| l.band(name))
            .collect();
        (bands.len() == 7).then(|| (l.clone(), bands))
    });
    let lidar_base = w.raster("lidar").and_then(|l| Some((l.clone(), l.band("low")?, l.band("ground")?)));
    let mut lidar_bases_added = 0usize;
    for t in &mut trees {
        if let Some(c) = &t.crown {
            if let Some(b) = c.base.filter(|&b| t.t.height.is_some_and(|h| b < h)) {
                t.t.crown_base = Some(b);
                t.t.attr_sources.insert("crown_base".into(), d.canopy.clone());
            }
            let base = t.t.crown_base.unwrap_or(0.0);
            if let Some(top) = t.t.height {
                if top > base {
                    t.t.profile = super::habit::profile(&c.cells, c.cell_m, base, top, d.profile_levels)
                        .iter()
                        .map(|r| gx::round_pt(P { x: *r, y: 0.0 })[0])
                        .collect();
                }
            }
        }
        if t.t.crown_base.is_none() {
            if let (Some((lr, lb, gb)), Some(top)) = (&lidar_base, t.t.height) {
                let rad = (t.t.crown.unwrap_or(top * 0.4) * 0.5).clamp(1.0, 4.0);
                let pm = lr.pixel_m();
                let k = (rad / pm).ceil() as i64;
                let p0 = P { x: t.t.p[0], y: t.t.p[1] };
                let mut samples = vec![];
                for dy in -k..=k {
                    for dx in -k..=k {
                        if ((dx * dx + dy * dy) as f64).sqrt() * pm > rad {
                            continue;
                        }
                        let q = P { x: p0.x + dx as f64 * pm, y: p0.y + dy as f64 * pm };
                        if lr.at(*gb, q).is_some_and(|g| g > 0.0) {
                            if let Some(lv) = lr.at(*lb, q).map(|v| v as f64).filter(|&v| v >= 0.5 && v < top) {
                                samples.push(lv);
                            }
                        }
                    }
                }
                if samples.len() >= 3 {
                    if let Some(med) = map::median(&mut samples) {
                        t.t.crown_base = Some(med);
                        t.t.attr_sources.insert("crown_base".into(), "lidar".into());
                        lidar_bases_added += 1;
                    }
                }
            }
        }
        if t.t.profile.is_empty() {
            if let Some((lr, pb)) = &lidar_prof {
                let p = P { x: t.t.p[0], y: t.t.p[1] };
                let vals: Vec<f64> = pb.iter().filter_map(|&b| lr.at(b, p).filter(|v| v.is_finite()).map(|v| v as f64)).collect();
                if vals.len() == 7 && vals.iter().any(|&v| v > 0.0) {
                    t.t.profile = vals;
                    t.t.attr_sources.insert("profile".into(), "lidar".into());
                }
            }
        }
    }
    w.ledger.observe("tree crown bases sampled directly from lidar around mapped trees", lidar_bases_added);
    leaf_off(w, &d, &mut trees);
    apply_flair_and_photos(w, &mut trees);
    let ortho_leaf = calibrate_leaf_from_ortho(w, &mut trees);
    w.ledger.observe("tree leaf types inferred from site-calibrated ortho greenness", ortho_leaf);
    let mut forms_geom = 0usize;
    for t in &mut trees {
        if t.t.form.is_none() && t.t.attr_sources.get("profile").map(String::as_str) == Some("lidar") {
            if let Some((form, src)) = form_from_geometry(&t.t) {
                t.t.form = Some(form.into());
                t.t.attr_sources.insert("form".into(), src.into());
                forms_geom += 1;
            }
        }
    }
    w.ledger.observe("tree forms classified from lidar vertical profile", forms_geom);
    let out: Vec<ObservedTree> = trees
        .into_iter()
        .map(|mut item| {
            item.t.foliage_habit = derive_foliage_habit(&item.t);
            item.t
        })
        .collect();
    w.ledger.observe("trees from a tree source", mapped_n);
    w.ledger.observe("trees from crowns in the canopy height", from_canopy);
    w.ledger.observe("tree crown bases from the lowest returns where pulses reach the ground", out.iter().filter(|t| t.crown_base.is_some()).count());
    w.ledger.observe("tree crown profiles measured in the canopy", out.iter().filter(|t| !t.profile.is_empty()).count());
    w.area.trees = out;
    Ok(())
}

fn apply_flair_and_photos(w: &mut World, trees: &mut [T]) {
    if let Some(r) = w.raster("land_cover_flair") {
        let mut cls_hits = 0usize;
        if let Some(band) = r.band("class") {
            let classes = flair_classes();
            let pm = r.pixel_m();
            for t in trees.iter_mut() {
                if t.t.leaf.is_some() && t.t.leaf_cycle.is_some() {
                    continue;
                }
                let rad = (t.t.crown.unwrap_or(3.0) * 0.4).clamp(pm, 3.0);
                let k = (rad / pm).ceil() as i64;
                let (mut conif, mut decid) = (0usize, 0usize);
                for dy in -k..=k {
                    for dx in -k..=k {
                        if ((dx * dx + dy * dy) as f64).sqrt() * pm > rad {
                            continue;
                        }
                        let q = P { x: t.t.p[0] + dx as f64 * pm, y: t.t.p[1] + dy as f64 * pm };
                        let Some(v) = r.at(band, q) else { continue };
                        match classes.get(v.round() as usize).map(String::as_str) {
                            Some("coniferous") => conif += 1,
                            Some("deciduous") => decid += 1,
                            _ => {}
                        }
                    }
                }
                if conif == 0 && decid == 0 {
                    continue;
                }
                let (leaf, cycle) = if conif > decid {
                    ("needleleaved", "evergreen")
                } else {
                    ("broadleaved", "deciduous")
                };
                if t.t.leaf.is_none() {
                    t.t.leaf = Some(leaf.into());
                    t.t.attr_sources.insert("leaf".into(), "land_cover_flair".into());
                    cls_hits += 1;
                }
                if t.t.leaf_cycle.is_none() {
                    t.t.leaf_cycle = Some(cycle.into());
                    t.t.attr_sources.insert("leaf_cycle".into(), "land_cover_flair".into());
                }
            }
        }
        w.ledger.observe("tree foliage habits from FLAIR coniferous/deciduous classes", cls_hits);
    }
    #[derive(serde::Deserialize)]
    struct TPDef {
        kind: String,
        attr: String,
        min_photos: usize,
        classes: BTreeMap<String, TPEntry>,
    }
    #[derive(serde::Deserialize)]
    struct TPEntry {
        leaf: String,
        cycle: String,
        form: String,
    }
    if let Ok(tp) = map::defs::load::<TPDef>("concepts/tree_photos") {
        let photos: Vec<&map::claims::Claim> = w
            .evidence
            .get(&tp.kind)
            .iter()
            .chain(w.facts.get(&tp.kind))
            .filter(|c| c.attrs.get(&tp.attr).and_then(|v| v.as_object()).is_some())
            .collect();
        if photos.len() >= tp.min_photos {
            let mut totals: BTreeMap<String, f64> = BTreeMap::new();
            for p in &photos {
                if let Some(obj) = p.attrs.get(&tp.attr).and_then(|v| v.as_object()) {
                    for (k, v) in obj {
                        if let Some(val) = v.as_f64() {
                            *totals.entry(k.clone()).or_default() += val;
                        }
                    }
                }
            }
            let sum: f64 = totals.values().sum();
            if let Some((dom, sc)) = totals.into_iter().max_by(|a, b| a.1.total_cmp(&b.1)) {
                if sum > 0.0 && sc / sum >= 0.45 {
                    if let Some(entry) = tp.classes.get(&dom) {
                        for t in trees.iter_mut() {
                            if t.t.leaf.is_none() && !entry.leaf.is_empty() {
                                t.t.leaf = Some(entry.leaf.clone());
                                t.t.attr_sources.insert("leaf".into(), tp.kind.clone());
                            }
                            if t.t.leaf_cycle.is_none() && !entry.cycle.is_empty() {
                                t.t.leaf_cycle = Some(entry.cycle.clone());
                                t.t.attr_sources.insert("leaf_cycle".into(), tp.kind.clone());
                            }
                            if t.t.form.is_none() && !entry.form.is_empty() {
                                t.t.form = Some(entry.form.clone());
                                t.t.attr_sources.insert("form".into(), tp.kind.clone());
                            }
                        }
                        w.ledger.observe("street photos voting on dominant tree foliage habit", photos.len());
                    }
                }
            }
        }
    }
}

fn flair_classes() -> Vec<String> {
    #[derive(serde::Deserialize)]
    struct L {
        layer: Vec<Lay>,
    }
    #[derive(serde::Deserialize)]
    struct Lay {
        name: String,
        #[serde(default)]
        classes: Vec<String>,
    }
    map::defs::load::<L>("concepts/aerial_cover")
        .ok()
        .and_then(|l| l.layer.into_iter().find(|x| x.name == "flair"))
        .map(|x| x.classes)
        .unwrap_or_default()
}

fn form_from_geometry(t: &ObservedTree) -> Option<(&'static str, &'static str)> {
    if t.attr_sources.get("profile").map(String::as_str) != Some("lidar") {
        return None;
    }
    let h = t.height.filter(|&x| x.is_finite() && x > 0.0)?;
    let c = t.crown.filter(|&x| x.is_finite() && x > 0.0)?;
    let ratio = c / h;
    let base = t.crown_base.filter(|&b| b.is_finite() && b >= 0.0 && b < h);
    let depth = base.map(|b| h - b).unwrap_or(h * 0.7);
    let depth_ratio = c / depth.max(1.0);
    let taper = if t.profile.len() >= 3 {
        let mid = t.profile.len() / 2;
        let low_avg = t.profile[..mid].iter().sum::<f64>() / mid.max(1) as f64;
        let hi_avg = t.profile[mid..].iter().sum::<f64>() / (t.profile.len() - mid).max(1) as f64;
        (low_avg > 0.0).then(|| hi_avg / low_avg)
    } else {
        None
    };
    let src = "lidar";
    let form = if t.leaf.as_deref() == Some("needleleaved") {
        if ratio < 0.35 {
            "columnar"
        } else if taper.is_some_and(|tp| tp < 0.72) || ratio <= 0.70 {
            "conical"
        } else {
            "spreading"
        }
    } else if ratio < 0.36 {
        "columnar"
    } else if ratio > 0.90 || depth_ratio > 1.35 {
        "spreading"
    } else if taper.is_some_and(|tp| tp < 0.65) && ratio <= 0.65 {
        "conical"
    } else if taper.is_some_and(|tp| tp > 1.15) && base.is_some_and(|b| b / h >= 0.30) {
        "vase"
    } else {
        "round"
    };
    Some((form, src))
}

fn calibrate_leaf_from_ortho(w: &World, trees: &mut [T]) -> usize {
    let Some(img) = w.raster("ortho") else { return 0 };
    let (Some(ri), Some(gi), Some(bi)) = (img.band("red"), img.band("green"), img.band("blue")) else { return 0 };
    let exg_of = |t: &ObservedTree| -> Option<f64> {
        let pm = img.pixel_m();
        let rad = (t.crown.unwrap_or(2.0) * 0.3).clamp(pm, 2.5);
        let k = (rad / pm).floor() as i64;
        let mut vals = vec![];
        for dy in -k..=k {
            for dx in -k..=k {
                if ((dx * dx + dy * dy) as f64).sqrt() * pm > rad {
                    continue;
                }
                let q = P { x: t.p[0] + dx as f64 * pm, y: t.p[1] + dy as f64 * pm };
                let (Some(r), Some(g), Some(b)) = (img.at(ri, q), img.at(gi, q), img.at(bi, q)) else { continue };
                let (rf, gf, bf) = (r as f64, g as f64, b as f64);
                let s = rf + gf + bf;
                if s > 30.0 {
                    vals.push((2.0 * gf - rf - bf) / s);
                }
            }
        }
        map::median(&mut vals)
    };
    let mut broad = vec![];
    let mut needle = vec![];
    let vals: Vec<Option<f64>> = trees.iter().map(|t| exg_of(&t.t)).collect();
    for (t, v) in trees.iter().zip(&vals) {
        let Some(e) = *v else { continue };
        match t.t.leaf.as_deref() {
            Some("broadleaved") => broad.push(e),
            Some("needleleaved") => needle.push(e),
            _ => {}
        }
    }
    if broad.len() < 5 || needle.len() < 5 {
        return 0;
    }
    let Some((cut, err)) = super::split(&broad, &needle) else { return 0 };
    if err > 0.30 {
        return 0;
    }
    let mut added = 0usize;
    for (t, v) in trees.iter_mut().zip(vals) {
        if t.t.leaf.is_some() {
            continue;
        }
        let Some(e) = v else { continue };
        t.t.leaf = Some(if e >= cut { "broadleaved" } else { "needleleaved" }.into());
        t.t.attr_sources.insert("leaf".into(), "ortho".into());
        added += 1;
    }
    added
}

fn derive_foliage_habit(t: &ObservedTree) -> Option<String> {
    if t.form.as_deref() == Some("palm") {
        return Some("palm".into());
    }
    match (t.leaf.as_deref(), t.leaf_cycle.as_deref()) {
        (Some("needleleaved"), Some("evergreen")) => Some("evergreen_needleleaf".into()),
        (Some("needleleaved"), Some("deciduous")) => Some("deciduous_needleleaf".into()),
        (Some("broadleaved"), Some("evergreen")) => Some("evergreen_broadleaf".into()),
        (Some("broadleaved"), Some("deciduous")) => Some("deciduous_broadleaf".into()),
        (Some("needleleaved"), _) => Some("conifer".into()),
        (Some("broadleaved"), _) => Some("broadleaf".into()),
        (_, Some("evergreen")) => Some("evergreen".into()),
        (_, Some("deciduous")) => Some("deciduous".into()),
        _ => None,
    }
}

fn seen_sizes(w: &mut World, d: &Def, r: &map::raster::Raster, band: usize, trees: &mut Vec<T>) {
    let pm = r.pixel_m();
    let k = (d.seen_radius / pm).ceil() as i64;
    let (mut gone, mut small) = (0, 0);
    let mut kept = vec![];
    for mut t in std::mem::take(trees) {
        if t.t.source == "canopy" || t.t.height.is_some() {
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
                t.t.height = Some(v);
                t.t.attr_sources.insert("height".into(), d.canopy.clone());
                small += 1;
                kept.push(t);
            }
            Some(_) if !w.canopy_sees_small_trees || t.t.source == "osm" || t.t.source.starts_with("trees") || t.t.source.starts_with("tree_") => kept.push(t),
            Some(v) => {
                w.ledger.conflicts.push(format!("tree from {} ({:?}) at ({:.1}, {:.1}) left out: the canopy there is {:.1} m", t.t.source, t.t.species, t.t.p[0], t.t.p[1], v));
                gone += 1;
            }
            None => kept.push(t),
        }
    }
    *trees = kept;
    w.ledger.observe("mapped trees sized by the canopy around them", small);
    w.ledger.observe("mapped trees left out: no canopy where they are mapped", gone);
}

fn row_names(w: &mut World, d: &Def, flora: &Flora, trees: &mut [T]) {
    let mut named = 0;
    for c in w.facts.get("tree_row").to_vec() {
        let Some(line) = c.line() else { continue };
        let species = c.s("species").unwrap_or("").to_string();
        let leaf = c.s("leaf_type").unwrap_or("").to_string();
        w.area.paths.push(ObservedPath {
            class: "tree_row".into(),
            line: gx::line_of(line),
            width: None,
            surface: Some(species.clone()),
            step_count: None,
            steps: false,
            source: (!leaf.is_empty()).then_some(leaf.clone()).unwrap_or_else(|| c.source.clone()),
        });
        let n = flora.name(&species, "", "", "");
        for t in trees.iter_mut().filter(|t| t.t.genus.is_none() && t.t.species.is_none()) {
            if gx::line_dist(P { x: t.t.p[0], y: t.t.p[1] }, line) <= d.row.reach {
                t.t.species = opt(n.species.clone());
                t.t.genus = opt(n.genus.clone());
                if t.t.form.is_none() && !n.form.is_empty() {
                    t.t.form = Some(n.form.clone());
                    t.t.attr_sources.insert("form".into(), n.form_from.clone());
                }
                if t.t.leaf.is_none() {
                    t.t.leaf = if !leaf.is_empty() {
                        t.t.attr_sources.insert("leaf".into(), "tree_row".into());
                        Some(leaf.clone())
                    } else {
                        opt(n.leaf.clone())
                    };
                }
                if t.t.leaf_cycle.is_none() {
                    t.t.leaf_cycle = opt(n.cycle.clone());
                }
                named += 1;
            }
        }
    }
    w.ledger.observe("trees along mapped tree rows given the row's species", named);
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
        let s = w.area.season.get_or_insert_with(Season::default);
        s.imagery_leaf = if leafoff { "off" } else { "on" }.into();
    }
    if !leafoff {
        w.ledger.gap("tree leaf types from imagery", "the orthophoto is not leaf-off");
        return;
    }
    let (mut cycles, mut bare) = (0, 0);
    for (t, g) in trees.iter_mut().zip(green) {
        let Some(g) = g else { continue };
        if t.t.leaf_cycle.is_none() {
            t.t.leaf_cycle = Some(if g { "evergreen" } else { "deciduous" }.into());
            t.t.attr_sources.insert("leaf_cycle".into(), d.leafoff_image.clone());
            cycles += 1;
        }
        if t.t.leaf.is_none() && !g {
            t.t.leaf = Some("broadleaved".into());
            t.t.attr_sources.insert("leaf".into(), d.leafoff_image.clone());
            bare += 1;
        }
    }
    w.ledger.observe("tree leaf cycles from the leaf-off orthophoto", cycles);
    w.ledger.observe("tree leaf types from the leaf-off orthophoto (bare crowns: broadleaved)", bare);
}

#[cfg(test)]
mod tests {
    use super::*;
    use map::area::ObservedBuilding;
    use map::claims::{ByKind, Claim, Geom};
    use map::ledger::Ledger;
    use observe::world::{Bld, Place};

    fn test_world() -> World {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap().parent().unwrap();
        map::defs::init(root);
        let bld_poly = gx::mp(gx::rect_poly(0.0, 0.0, 10.0, 10.0));
        let bld_claim = Claim {
            kind: "building".into(),
            source: "test".into(),
            unit: String::new(),
            fid: "b1".into(),
            priority: 1,
            attrs_only: false,
            geom: Geom::Area(bld_poly.clone()),
            attrs: Default::default(),
        };
        let claims = vec![
            Claim {
                kind: "tree".into(),
                source: "test".into(),
                unit: String::new(),
                fid: "in_bld".into(),
                priority: 1,
                attrs_only: false,
                geom: Geom::Point(P { x: 5.0, y: 5.0 }),
                attrs: Default::default(),
            },
            Claim {
                kind: "tree".into(),
                source: "test".into(),
                unit: String::new(),
                fid: "unmeasured".into(),
                priority: 1,
                attrs_only: false,
                geom: Geom::Point(P { x: 15.0, y: 5.0 }),
                attrs: Default::default(),
            },
            Claim {
                kind: "tree_row".into(),
                source: "test".into(),
                unit: String::new(),
                fid: "row1".into(),
                priority: 1,
                attrs_only: false,
                geom: Geom::Line(vec![P { x: 14.0, y: 0.0 }, P { x: 16.0, y: 10.0 }]),
                attrs: serde_json::from_value(serde_json::json!({ "leaf_type": "broadleaved" })).unwrap(),
            },
        ];
        let mut w = World::new(Place { lat: 0.0, lon: 0.0, half: 45.0, label: "test".into() }, ByKind::new(claims), vec![], Ledger::default());
        w.bld.push(Bld {
            b: ObservedBuilding { id: 1, rings: gx::rings_of(&bld_poly), ..Default::default() },
            poly: bld_poly,
            claim: bld_claim,
        });
        w
    }

    #[test]
    fn stage1_trees_preserve_options_and_drop_building_overlaps() {
        let mut w = test_world();
        run(&mut w).expect("tree run succeeds");
        assert_eq!(w.area.trees.len(), 1);
        let t = &w.area.trees[0];
        assert!(t.height.is_none());
        assert!(t.crown.is_none());
        assert_eq!(t.leaf.as_deref(), Some("broadleaved"));
        assert!(w.area.paths.iter().any(|p| p.class == "tree_row"));
    }

    #[test]
    fn seen_sizes_keeps_authoritative_street_trees_with_zero_canopy() {
        let mut w = test_world();
        w.canopy_sees_small_trees = true;
        let d: Def = w.def("tree").unwrap();
        let canopy = map::raster::Raster {
            source: "canopy".into(),
            bands: vec!["height".into()],
            w: 10,
            h: 10,
            data: vec![map::raster::Band::F32(vec![0.0; 100])],
            merc: [-20.0, -20.0, 20.0, 20.0],
            proj: map::proj::Proj::new(0.0, 0.0),
            shift: P { x: 0.0, y: 0.0 },
        };
        let t_au = blank(P { x: 2.0, y: 2.0 }, None, "trees_au_vic_melbourne");
        let t_osm = blank(P { x: -2.0, y: 2.0 }, None, "osm");
        let t_other = blank(P { x: 0.0, y: -2.0 }, None, "model");
        let mut list = vec![
            T { t: t_au, crown: None },
            T { t: t_osm, crown: None },
            T { t: t_other, crown: None },
        ];
        seen_sizes(&mut w, &d, &canopy, 0, &mut list);
        let sources: Vec<&str> = list.iter().map(|t| t.t.source.as_str()).collect();
        assert_eq!(sources, vec!["trees_au_vic_melbourne", "osm"]);
    }

    #[test]
    fn flora_forms_for_eucalyptus_and_tilia() {
        let root = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
        map::defs::init(&root);
        let flora = Flora::load().unwrap();
        let euc = flora.name("Eucalyptus globulus", "", "", "");
        assert_eq!(euc.form, "eucalyptus");
        let til = flora.name("Tilia cordata", "", "", "");
        assert_eq!(til.form, "round");
    }

    #[test]
    fn geometry_form_requires_lidar_profile_and_classifies_conical_columnar_spreading_round() {
        let mk = |h: f64, c: f64, b: Option<f64>, leaf: Option<&str>, prof: Vec<f64>, lidar: bool| {
            let mut attr_sources = BTreeMap::new();
            if lidar {
                attr_sources.insert("profile".into(), "lidar".into());
            }
            ObservedTree {
                height: Some(h),
                crown: Some(c),
                crown_base: b,
                leaf: leaf.map(String::from),
                profile: prof,
                attr_sources,
                ..Default::default()
            }
        };
        assert_eq!(form_from_geometry(&mk(12.0, 5.0, Some(2.0), Some("needleleaved"), vec![3.0, 2.5, 1.8, 0.8], false)), None);
        assert_eq!(form_from_geometry(&mk(12.0, 5.0, Some(2.0), Some("needleleaved"), vec![3.0, 2.5, 1.8, 0.8], true)), Some(("conical", "lidar")));
        assert_eq!(form_from_geometry(&mk(14.0, 4.0, Some(2.0), Some("broadleaved"), vec![], true)), Some(("columnar", "lidar")));
        assert_eq!(form_from_geometry(&mk(10.0, 11.0, Some(3.0), Some("broadleaved"), vec![], true)), Some(("spreading", "lidar")));
        assert_eq!(form_from_geometry(&mk(10.0, 6.5, Some(3.0), Some("broadleaved"), vec![2.5, 3.2, 3.0, 2.2], true)), Some(("round", "lidar")));
    }

    #[test]
    fn lidar_crown_base_and_flair_crown_disk_fill_tree_attrs() {
        let mut w = test_world();
        let (mx, my) = map::proj::merc(0.0, 0.0);
        let (rw, rh) = (40usize, 40usize);
        let mut low = vec![3.2f32; rw * rh];
        let ground = vec![1.0f32; rw * rh];
        low[0] = 0.0;
        let flair = vec![5.0f32; rw * rh];
        let mk = |src: &str, bands: Vec<&str>, data: Vec<Vec<f32>>| map::raster::Raster {
            source: src.into(),
            bands: bands.into_iter().map(String::from).collect(),
            w: rw,
            h: rh,
            data: data.into_iter().map(map::raster::Band::F32).collect(),
            merc: [mx - 20.0, my - 20.0, mx + 20.0, my + 20.0],
            proj: map::proj::Proj::new(0.0, 0.0),
            shift: P { x: 0.0, y: 0.0 },
        };
        w.rasters.push(mk("lidar", vec!["low", "ground"], vec![low, ground]));
        w.rasters.push(mk("land_cover_flair", vec!["class"], vec![flair]));
        w.area.trees.clear();
        let t_claim = Claim {
            kind: "tree".into(),
            source: "trees_test".into(),
            unit: String::new(),
            fid: "t1".into(),
            priority: 1,
            attrs_only: false,
            geom: Geom::Point(P { x: -5.0, y: -5.0 }),
            attrs: serde_json::from_value(serde_json::json!({ "height": 11.0, "crown": 5.5 })).unwrap(),
        };
        w.facts = ByKind::new(vec![t_claim]);
        run(&mut w).unwrap();
        assert_eq!(w.area.trees.len(), 1);
        let t = &w.area.trees[0];
        assert!((t.crown_base.unwrap() - 3.2).abs() < 1e-4);
        assert_eq!(t.leaf.as_deref(), Some("needleleaved"));
        assert_eq!(t.leaf_cycle.as_deref(), Some("evergreen"));
        assert_eq!(t.form, None);
    }
}
