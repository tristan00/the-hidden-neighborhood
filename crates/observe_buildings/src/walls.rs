//! Walls: the material of walls no source states, from the evidence nearest the building first, and
//! what is mapped on the walls (balconies).
//!
//! A building whose wall material is stated (its own source, or its parcel's record) keeps it. For
//! the others, in order:
//! 1. street photos: the majority of the facade observations (claims of `facade_kind`) within
//!    `photo_reach` of its walls, and their median colour where none is stated;
//! 2. an imagery or photo model's per-building claim (`model_kind`), only where the model, checked
//!    against this place's stated walls, beats always answering the class's commonest material;
//! 3. its attached group (footprints sharing a wall): the material most of the group's stated walls
//!    have, when more than half of them agree (a terrace is built of one material); where enough
//!    stated walls allow the check (each against the rest of its group), only if that beats the
//!    class's commonest material (a whole attached city block is not one terrace);
//! 4. its neighbours of the same class within `radius`: the material more than half of at least
//!    `min_votes` of them state, only where that vote, checked leaving each stated wall out in turn,
//!    beats the class's commonest material;
//! 5. else the class's commonest material as the building concept set it.
//! A structure frame a record states (masonry) rules out the materials it cannot carry (timber
//! siding, metal sheet) from every candidate. Every taken value is marked inferred with its reason.
//! Stated wall colours far from the others of their material (a modified z-score over the colour
//! distances, Iglewicz and Hoaglin) are reported, never changed.

use crate::door::on_wall;
use map::claims::{matches, Claim};
use map::gx::{self, P};
use map::layers::Element;
use observe::world::World;
use anyhow::Result;
use geo::{Area, BoundingRect, Centroid, Contains, Distance, Euclidean, Intersects};
use serde::Deserialize;
use std::collections::BTreeMap;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Frame {
    /// a frame matching this pattern ...
    frame: String,
    /// ... rules out these wall materials
    excludes: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Def {
    facade_kind: String,
    photo_reach: f64,
    model_kind: String,
    /// footprints this close (m) share a wall ...
    touch_m: f64,
    /// ... along at least this length (m)
    shared_min: f64,
    radius: f64,
    min_votes: usize,
    /// a model or a vote is checked on at least this many stated walls before it is used
    min_check: usize,
    frames: Vec<Frame>,
    /// modified z-score: the scale (0.6745: the normal quantile turning a MAD into a standard
    /// deviation) and the outlier cut
    mad_scale: f64,
    outlier_z: f64,
    /// stated colours of a material are checked when at least this many state one
    colour_min: usize,
    balcony_types: String,
    balcony_reach: f64,
    guard_height: f64,
}

/// the commonest value and its share
fn top(votes: &BTreeMap<String, usize>) -> Option<(String, f64)> {
    let n: usize = votes.values().sum();
    let (m, c) = votes.iter().max_by(|a, b| a.1.cmp(b.1).then(b.0.cmp(a.0)))?;
    (n > 0).then(|| (m.clone(), *c as f64 / n as f64))
}

/// the majority (more than half) of the votes, the excluded materials left out
fn majority(votes: &BTreeMap<String, usize>, excl: &str, min: usize) -> Option<String> {
    let v: BTreeMap<String, usize> = votes.iter().filter(|(m, _)| excl.is_empty() || !matches(Some(m), excl)).map(|(m, c)| (m.clone(), *c)).collect();
    let n: usize = v.values().sum();
    top(&v).filter(|(_, s)| n >= min && *s > 0.5).map(|(m, _)| m)
}

/// groups of footprints sharing a wall (union-find)
pub fn attached_groups(polys: &[geo::MultiPolygon], touch: f64, shared_min: f64) -> Vec<usize> {
    let mut parent: Vec<usize> = (0..polys.len()).collect();
    fn find(p: &mut Vec<usize>, i: usize) -> usize {
        let mut r = i;
        while p[r] != r {
            r = p[r];
        }
        let mut k = i;
        while p[k] != r {
            let n = p[k];
            p[k] = r;
            k = n;
        }
        r
    }
    let grown: Vec<geo::MultiPolygon> = polys.iter().map(|p| geo::Buffer::buffer(p, touch)).collect();
    let boxes: Vec<Option<geo::Rect>> = grown.iter().map(|g| g.bounding_rect()).collect();
    for i in 0..polys.len() {
        for j in i + 1..polys.len() {
            let (Some(a), Some(b)) = (boxes[i], boxes[j]) else { continue };
            if !a.intersects(&b) || !grown[i].intersects(&grown[j]) {
                continue;
            }
            // the overlap of the grown outlines is about 2 touch wide along a shared wall
            if gx::inter(&grown[i], &grown[j]).unsigned_area() >= 2.0 * touch * shared_min {
                let (ri, rj) = (find(&mut parent, i), find(&mut parent, j));
                parent[ri] = rj;
            }
        }
    }
    (0..polys.len()).map(|i| find(&mut parent, i)).collect()
}

/// claims of a kind on a building: points inside it or within `reach` of its walls, areas over its
/// centre
fn on_building<'a>(claims: &'a [Claim], poly: &geo::MultiPolygon, c: P, reach: f64) -> Vec<&'a Claim> {
    claims
        .iter()
        .filter(|k| match (k.point(), k.area()) {
            (Some(p), _) => Euclidean.distance(poly, &geo::Point(p)) <= reach,
            (None, Some(a)) => a.contains(&geo::Point(c)),
            _ => false,
        })
        .collect()
}

pub fn run(w: &mut World) -> Result<()> {
    let d: Def = w.def("walls")?;
    balconies(w, &d)?;
    let n = w.bld.len();
    let guessed = |b: &observe::world::Bld| b.b.inferred.iter().any(|x| x == "wall_material");
    let stated: Vec<Option<String>> = w.bld.iter().map(|b| (!guessed(b) && b.b.wall_material != "unknown").then(|| b.b.wall_material.clone())).collect();
    let centre: Vec<P> = w.bld.iter().map(|b| b.poly.centroid().map(|p| p.0).unwrap_or(P { x: 0.0, y: 0.0 })).collect();
    let class: Vec<String> = w.bld.iter().map(|b| b.b.class.clone()).collect();
    let excl: Vec<String> = w
        .bld
        .iter()
        .map(|b| {
            let f = b.b.record.get("frame").cloned().or_else(|| b.claim.s("frame").map(String::from));
            f.map(|f| d.frames.iter().filter(|r| matches(Some(&f), &r.frame)).map(|r| r.excludes.clone()).collect::<Vec<_>>().join("|")).unwrap_or_default()
        })
        .collect();
    // the class's commonest stated material, with one building's own wall left out
    let mut by_class: BTreeMap<String, BTreeMap<String, usize>> = BTreeMap::new();
    for i in 0..n {
        if let Some(m) = &stated[i] {
            *by_class.entry(class[i].clone()).or_default().entry(m.clone()).or_default() += 1;
        }
    }
    let base_without = |i: usize| -> Option<String> {
        let mut v = by_class.get(&class[i]).cloned().unwrap_or_default();
        if let Some(m) = &stated[i] {
            if let Some(c) = v.get_mut(m) {
                *c -= 1;
            }
        }
        top(&v).map(|(m, _)| m)
    };
    let vote = |i: usize| -> Option<String> {
        let mut v: BTreeMap<String, usize> = BTreeMap::new();
        for j in 0..n {
            if j != i && class[j] == class[i] && gx::dist(centre[i], centre[j]) <= d.radius {
                if let Some(m) = &stated[j] {
                    *v.entry(m.clone()).or_default() += 1;
                }
            }
        }
        majority(&v, &excl[i], d.min_votes)
    };
    // the neighbour vote checked on the stated walls, each left out in turn, against the class's
    // commonest material
    let (mut checked, mut vote_ok, mut base_ok) = (0usize, 0usize, 0usize);
    for i in (0..n).filter(|&i| stated[i].is_some()) {
        if let Some(p) = vote(i) {
            checked += 1;
            vote_ok += (Some(&p) == stated[i].as_ref()) as usize;
            base_ok += (base_without(i).as_ref() == stated[i].as_ref()) as usize;
        }
    }
    let use_vote = checked >= d.min_check && vote_ok > base_ok;
    if checked > 0 {
        w.ledger.param("walls.neighbour_vote.accuracy", serde_json::json!(vote_ok as f64 / checked as f64), true, checked);
        w.ledger.param("walls.neighbour_vote.class_mode_accuracy", serde_json::json!(base_ok as f64 / checked as f64), true, checked);
    }
    // the model, checked the same way
    let model: Vec<Claim> = w.facts.get(&d.model_kind).iter().filter(|c| c.s("wall_material").is_some()).cloned().collect();
    let model_of: Vec<Option<String>> = (0..n).map(|i| on_building(&model, &w.bld[i].poly, centre[i], 0.0).first().and_then(|c| c.s("wall_material")).map(|s| s.to_lowercase())).collect();
    let (mut m_checked, mut m_ok, mut m_base) = (0usize, 0usize, 0usize);
    for i in (0..n).filter(|&i| stated[i].is_some() && model_of[i].is_some()) {
        m_checked += 1;
        m_ok += (model_of[i] == stated[i]) as usize;
        m_base += (base_without(i) == stated[i]) as usize;
    }
    let use_model = m_checked >= d.min_check && m_ok > m_base;
    if m_checked > 0 {
        w.ledger.param("walls.model.accuracy", serde_json::json!(m_ok as f64 / m_checked as f64), true, m_checked);
        w.ledger.param("walls.model.class_mode_accuracy", serde_json::json!(m_base as f64 / m_checked as f64), true, m_checked);
    }
    // attached groups and their stated walls
    let polys: Vec<geo::MultiPolygon> = w.bld.iter().map(|b| b.poly.clone()).collect();
    let group = attached_groups(&polys, d.touch_m, d.shared_min);
    let mut group_votes: BTreeMap<usize, BTreeMap<String, usize>> = BTreeMap::new();
    for i in 0..n {
        if let Some(m) = &stated[i] {
            *group_votes.entry(group[i]).or_default().entry(m.clone()).or_default() += 1;
        }
    }
    // the group's walls checked the same way: each stated wall against the rest of its group's
    let (mut g_checked, mut g_ok, mut g_base) = (0usize, 0usize, 0usize);
    for i in (0..n).filter(|&i| stated[i].is_some()) {
        let mut v = group_votes.get(&group[i]).cloned().unwrap_or_default();
        if let Some(c) = stated[i].as_ref().and_then(|m| v.get_mut(m)) {
            *c -= 1;
        }
        if let Some(p) = majority(&v, &excl[i], 1) {
            g_checked += 1;
            g_ok += (Some(&p) == stated[i].as_ref()) as usize;
            g_base += (base_without(i).as_ref() == stated[i].as_ref()) as usize;
        }
    }
    let use_group = g_checked >= d.min_check && g_ok > g_base;
    if g_checked > 0 {
        w.ledger.param("walls.attached_group.accuracy", serde_json::json!(g_ok as f64 / g_checked as f64), true, g_checked);
        w.ledger.param("walls.attached_group.class_mode_accuracy", serde_json::json!(g_base as f64 / g_checked as f64), true, g_checked);
    }
    let facades: Vec<Claim> = w.facts.get(&d.facade_kind).to_vec();
    let mut counts: BTreeMap<&str, usize> = BTreeMap::new();
    let mut ruled_out = 0;
    for i in 0..n {
        if stated[i].is_some() || !guessed(&w.bld[i]) {
            continue;
        }
        let ex = excl[i].as_str();
        let ok = |m: &str| ex.is_empty() || !matches(Some(m), ex);
        // 1. street photos
        let seen = on_building(&facades, &w.bld[i].poly, centre[i], d.photo_reach);
        let mut pv: BTreeMap<String, usize> = BTreeMap::new();
        for c in &seen {
            if let Some(m) = c.s("wall_material") {
                *pv.entry(m.to_lowercase()).or_default() += 1;
            }
        }
        let b = &mut w.bld[i].b;
        if b.wall_colour.is_empty() {
            let mut cs: Vec<[u8; 3]> = seen.iter().filter_map(|c| c.s("colour").and_then(map::colour::parse)).collect();
            if !cs.is_empty() {
                let med = |k: usize, cs: &mut Vec<[u8; 3]>| {
                    cs.sort_by_key(|c| c[k]);
                    cs[cs.len() / 2][k]
                };
                b.wall_colour = vec![med(0, &mut cs), med(1, &mut cs), med(2, &mut cs)];
                b.inferred.push("wall_colour: street photos".into());
                *counts.entry("wall colours from street photos").or_default() += 1;
            }
        }
        let group_m = group_votes.get(&group[i]).filter(|_| use_group || g_checked < d.min_check).and_then(|v| majority(v, ex, 1));
        let (m, why) = if let Some(m) = majority(&pv, ex, 1) {
            (m, "street photos")
        } else if let Some(m) = model_of[i].clone().filter(|m| use_model && ok(m)) {
            (m, "imagery model")
        } else if let Some(m) = group_m {
            (m, "attached group")
        } else if let Some(m) = use_vote.then(|| vote(i)).flatten() {
            (m, "neighbours")
        } else {
            if !ok(&b.wall_material) {
                b.wall_material = "unknown".into();
                ruled_out += 1;
            }
            continue;
        };
        b.wall_material = m;
        b.inferred.push(format!("wall_material: {why}"));
        *counts.entry(why).or_default() += 1;
    }
    for (why, k) in counts {
        w.ledger.infer(&format!("building wall materials from {why}"), k);
    }
    w.ledger.infer("building wall materials ruled out by the recorded frame (left unknown)", ruled_out);
    w.ledger.observe("buildings in attached groups of two or more", (0..n).filter(|&i| group.iter().filter(|g| **g == group[i]).count() > 1).count());
    if facades.is_empty() {
        w.ledger.gap("wall materials and colours seen in street photos", format!("no {} source in the tree (a street-photo facade model, with builder photos from areas and dates apart from the verification photos)", d.facade_kind));
    }
    if model.is_empty() {
        w.ledger.gap("wall materials from an imagery model", format!("no {} source in the tree", d.model_kind));
    } else if !use_model {
        w.ledger.gap("wall materials from an imagery model", format!("not used: right on {m_ok} of {m_checked} stated walls, the class's commonest material on {m_base}"));
    }
    colour_outliers(w, &d);
    Ok(())
}

/// stated wall colours far from the others of their material: reported, never changed
fn colour_outliers(w: &mut World, d: &Def) {
    let mut by: BTreeMap<String, Vec<(usize, [f64; 3])>> = BTreeMap::new();
    for (i, b) in w.bld.iter().enumerate() {
        if let [r, g, bl] = b.b.wall_colour[..] {
            if !b.b.inferred.iter().any(|x| x.starts_with("wall_colour")) {
                by.entry(b.b.wall_material.clone()).or_default().push((i, [r as f64, g as f64, bl as f64]));
            }
        }
    }
    let med = |mut v: Vec<f64>| {
        v.sort_by(|a, b| a.total_cmp(b));
        v[v.len() / 2]
    };
    let mut out: Vec<String> = vec![];
    for (m, v) in by.iter().filter(|(_, v)| v.len() >= d.colour_min) {
        let c: Vec<f64> = (0..3).map(|k| med(v.iter().map(|x| x.1[k]).collect())).collect();
        let dist: Vec<f64> = v.iter().map(|x| ((x.1[0] - c[0]).powi(2) + (x.1[1] - c[1]).powi(2) + (x.1[2] - c[2]).powi(2)).sqrt()).collect();
        let md = med(dist.clone());
        let mad = med(dist.iter().map(|x| (x - md).abs()).collect());
        if mad <= 0.0 {
            continue;
        }
        for (k, x) in dist.iter().enumerate() {
            if d.mad_scale * (x - md) / mad > d.outlier_z {
                out.push(format!("{} ({m}: {:?})", w.bld[v[k].0].claim.key(), w.bld[v[k].0].b.wall_colour));
            }
        }
    }
    if !out.is_empty() {
        w.ledger.gap("stated wall colours far from the others of their material (kept as stated)", format!("{} buildings: {:?}", out.len(), map::ledger::examples(out.iter())));
    }
}

/// mapped balconies (building parts typed balcony) as elements on the wall they hang from; taken
/// out of the parts so they are not drawn as volumes
fn balconies(w: &mut World, d: &Def) -> Result<()> {
    let bd: crate::building::Def = w.def("building")?;
    let Some(parts) = w.facts.0.get_mut("building_part") else { return Ok(()) };
    let (balc, rest): (Vec<Claim>, Vec<Claim>) = std::mem::take(parts).into_iter().partition(|c| matches(c.s("type"), &d.balcony_types));
    *parts = rest;
    let (mut placed, mut unplaced, mut z_guess) = (0, 0, 0);
    for c in balc {
        let Some(a) = c.area() else { continue };
        let Some(ctr) = a.centroid().map(|p| p.0) else { continue };
        let holder = (0..w.bld.len()).map(|i| (i, Euclidean.distance(&w.bld[i].poly, a))).filter(|(_, dd)| *dd <= d.balcony_reach).min_by(|x, y| x.1.total_cmp(&y.1)).map(|(i, _)| i);
        let Some(i) = holder else {
            unplaced += 1;
            continue;
        };
        let Some((q, nrm, _)) = on_wall(&w.bld[i].poly, ctr) else { continue };
        let t = gx::perp(nrm);
        let vs: Vec<P> = a.0.iter().flat_map(|p| p.exterior().0.iter().copied()).collect();
        let along: Vec<f64> = vs.iter().map(|v| gx::dot(gx::sub(*v, q), t)).collect();
        let out: Vec<f64> = vs.iter().map(|v| gx::dot(gx::sub(*v, q), nrm)).collect();
        let (s0, s1) = (along.iter().cloned().fold(f64::INFINITY, f64::min), along.iter().cloned().fold(f64::NEG_INFINITY, f64::max));
        let depth = out.iter().cloned().fold(f64::NEG_INFINITY, f64::max).max(-out.iter().cloned().fold(f64::INFINITY, f64::min));
        let k = bd.class.get(&w.bld[i].b.class).unwrap_or(&bd.class["other"]);
        let mut attrs = BTreeMap::new();
        let z = match (c.f("min_height"), c.f("min_level")) {
            (Some(h), _) => h,
            (None, Some(l)) => k.plinth + l * k.floor_height,
            (None, None) => {
                z_guess += 1;
                attrs.insert("inferred".into(), "z: the first storey above the ground".into());
                k.plinth + k.floor_height
            }
        };
        let h = c.f("height").map(|top| top - z).filter(|h| *h > 0.0).unwrap_or(d.guard_height);
        let mid = gx::add(q, gx::mul(t, (s0 + s1) / 2.0));
        w.bld[i].b.elements.push(Element { kind: "balcony".into(), p: gx::round_pt(mid), dir: [nrm.x, nrm.y], z, size: [s1 - s0, depth, h], attrs, source: c.key(), ..Default::default() });
        placed += 1;
    }
    w.ledger.observe("balconies mapped on a building's wall", placed);
    w.ledger.infer("balcony floor heights (no level stated: the first storey)", z_guess);
    if unplaced > 0 {
        w.ledger.gap("mapped balconies with no building within reach (not drawn)", format!("{unplaced} balconies"));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use crate::tests_util::{rect, world};
    use serde_json::json;

    /// a terrace of four: two state brick, two state nothing (they take the group's brick); a
    /// detached house beside them states nothing and keeps its class value; a balcony part becomes
    /// an element on the wall it hangs from, not a part
    #[test]
    fn a_terrace_shares_its_recorded_wall() {
        let mut w = world(vec![
            rect("building", "t1", 0.0, 0.0, 6.0, 10.0, &[("type", json!("house")), ("wall_material", json!("brick"))]),
            rect("building", "t2", 6.0, 0.0, 12.0, 10.0, &[("type", json!("house"))]),
            rect("building", "t3", 12.0, 0.0, 18.0, 10.0, &[("type", json!("house")), ("wall_material", json!("brick"))]),
            rect("building", "t4", 18.0, 0.0, 24.0, 10.0, &[("type", json!("house"))]),
            rect("building", "lone", 40.0, 0.0, 50.0, 10.0, &[("type", json!("house"))]),
            rect("building_part", "bal", 41.0, -1.2, 44.0, 0.0, &[("building:part", json!("balcony")), ("type", json!("balcony")), ("min_level", json!(1))]),
        ]);
        for c in ["building", "record", "walls", "building_part"] {
            crate::run(c, &mut w).unwrap().unwrap();
        }
        let by = |fid: &str| w.bld.iter().find(|b| b.claim.fid == fid).unwrap().b.clone();
        assert_eq!(by("t2").wall_material, "brick");
        assert!(by("t4").inferred.iter().any(|x| x == "wall_material: attached group"));
        assert_eq!(by("lone").wall_material, "unknown");
        let lone = by("lone");
        assert!(lone.parts.is_empty());
        assert_eq!(lone.elements.len(), 1);
        let e = &lone.elements[0];
        assert_eq!(e.kind, "balcony");
        assert!((e.size[0] - 3.0).abs() < 1e-6 && (e.size[1] - 1.2).abs() < 1e-6, "{:?}", e.size);
        assert!((e.dir[1] + 1.0).abs() < 1e-6, "{:?}", e.dir);
    }

    #[test]
    fn a_masonry_frame_rules_out_siding() {
        let v: std::collections::BTreeMap<String, usize> = [("siding".to_string(), 5), ("brick".to_string(), 1)].into();
        assert_eq!(super::majority(&v, "siding|wood|metal", 1).as_deref(), Some("brick"));
        assert_eq!(super::majority(&v, "", 1).as_deref(), Some("siding"));
    }
}
