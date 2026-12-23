use map::area::{ObservedCurb, ObservedSurface};
use map::claims::matches;
use map::gx::{self, P};
use observe::world::World;
use anyhow::Result;
use geo::{Intersects, MultiPolygon};

use serde::Deserialize;

#[derive(Deserialize)]
struct Def {
    carriage: String,
    verge: String,
    verge_paved: String,
    paved_cover: String,
    open_cover: String,
    sidewalk: String,
    shared_surface: String,
    min_curb: f64,
    kerb: KerbDef,
    crossing: CrossingDef,
    parking: ParkingDef,
    track: TrackDef,
    tone: crate::street_tone::Tone,
    areas: crate::street_areas::Areas,
}

#[derive(Deserialize)]
struct KerbDef {
    line_kind: String,
    kind_type: String,
    lowered: String,
    raised: String,
    height_valid: [f64; 2],
}

#[derive(Deserialize)]
struct CrossingDef {
    island_surface: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ParkingDef {
    lane: String,
    bay: String,
    lane_surface: String,
    bay_surface: String,
    space_kind: String,
    end_skip: f64,
}

#[derive(Deserialize)]
struct TrackDef {
    values: String,
    width_valid: [f64; 2],
    surface: String,
}

fn sub_line(l: &[P], s0: f64, s1: f64) -> Vec<P> {
    let mut out = vec![gx::along(l, s0).0];
    let mut acc = 0.0;
    for w in l.windows(2) {
        acc += gx::dist(w[0], w[1]);
        if acc > s0 && acc < s1 {
            out.push(w[1]);
        }
    }
    out.push(gx::along(l, s1).0);
    out
}

fn band(l: &[P], s: usize, a: f64, b: f64) -> MultiPolygon {
    if s == 0 {
        gx::strip(l, b, -a)
    } else {
        gx::strip(l, -a, b)
    }
}

fn kerb_state(v: Option<&str>, d: &KerbDef) -> Option<bool> {
    if matches(v, &d.lowered) {
        Some(true)
    } else if matches(v, &d.raised) {
        Some(false)
    } else {
        None
    }
}

fn push(w: &mut World, kind: &str, material: Option<String>, m: &MultiPolygon, lift: Option<f64>, source: &str, clip_blds: &gx::PolyBoxes) {
    let clipped = if m.0.is_empty() {
        gx::empty()
    } else {
        gx::clean(clip_blds.subtract_from(m.clone()))
    };
    if clipped.0.is_empty() {
        return;
    }
    w.area.surfaces.push(ObservedSurface {
        kind: kind.to_string(),
        rings: gx::rings_of(&clipped),
        lot: None,
        source: source.to_string(),
        lift,
        area_use: None,
        material,
        colour: None,
    });
}

pub fn run(w: &mut World) -> Result<()> {
    let d: Def = w.def("street_surface")?;
    let n0 = w.area.surfaces.len();
    let bridge_mask = gx::union_all(
        &w.net
            .edges
            .iter()
            .filter(|e| e.bridge && e.hw[0].is_some() && e.hw[1].is_some())
            .map(|e| gx::strip(&e.pts, e.hw[0].unwrap_or(0.0), e.hw[1].unwrap_or(0.0)))
            .collect::<Vec<_>>(),
    );
    let ground_blds = if w.bld.is_empty() {
        gx::empty()
    } else {
        let all_blds = gx::union_all(&w.bld.iter().map(|b| b.poly.clone()).collect::<Vec<_>>());
        if bridge_mask.0.is_empty() {
            all_blds
        } else {
            gx::minus(&all_blds, &bridge_mask)
        }
    };
    let bld_clip = gx::PolyBoxes::of(&ground_blds);
    let carriage = w.net.carriage.clone();
    let mut by_seen = 0;
    let mut by_kind: std::collections::BTreeMap<String, Vec<geo::MultiPolygon>> = Default::default();
    let mut unread: std::collections::BTreeSet<String> = Default::default();
    enum EdgeSurf {
        Skip,
        Unstated(String, MultiPolygon),
        Stated(String, MultiPolygon),
        DefaultCarriage,
        Unread(String),
    }
    let edge_res: Vec<EdgeSurf> = {
        use rayon::prelude::*;
        w.net
            .edges
            .par_iter()
            .map(|e| {
                let (Some(hw0), Some(hw1)) = (e.hw[0], e.hw[1]) else {
                    return EdgeSurf::Skip;
                };
                if e.shared {
                    return EdgeSurf::Skip;
                }
                let street = &w.area.streets[e.street];
                let Some(stated) = street.surface.as_deref() else {
                    let strip = gx::strip(&e.pts, hw0, hw1);
                    let piece = gx::inter(&strip, &gx::parts_near(&carriage, &strip));
                    let key = match street.name.as_deref() {
                        None => format!("#{}", e.street),
                        Some(nm) => format!("{}:{}", street.class, nm.to_lowercase()),
                    };
                    return EdgeSurf::Unstated(key, piece);
                };
                match map::surface::normalize_carriageway_surface(stated) {
                    Some(k) if k != d.carriage => {
                        let strip = gx::strip(&e.pts, hw0, hw1);
                        EdgeSurf::Stated(k.to_string(), gx::inter(&strip, &gx::parts_near(&carriage, &strip)))
                    }
                    Some(_) => EdgeSurf::DefaultCarriage,
                    None => EdgeSurf::Unread(stated.to_string()),
                }
            })
            .collect()
    };
    let mut unstated: std::collections::BTreeMap<String, Vec<MultiPolygon>> = Default::default();
    for res in edge_res {
        match res {
            EdgeSurf::Skip | EdgeSurf::DefaultCarriage => {}
            EdgeSurf::Unstated(key, piece) => {
                unstated.entry(key).or_default().push(piece);
            }
            EdgeSurf::Stated(k, piece) => {
                by_kind.entry(k).or_default().push(piece);
            }
            EdgeSurf::Unread(s) => {
                unread.insert(s);
            }
        }
    }
    let mut strict_tone = d.tone.clone();
    strict_tone.min_seen = strict_tone.min_seen.max(0.72);
    for (_, parts) in unstated {
        let count = parts.len();
        let merged = gx::union_all(&parts);
        if let Some(k) = crate::street_tone::seen_material(w, &strict_tone, &merged).and_then(|m| map::surface::normalize_carriageway_surface(&m)) {
            by_seen += count;
            if k != d.carriage {
                by_kind.entry(k.to_string()).or_default().push(merged);
            }
        }
    }
    w.ledger.observe("carriageways stating no surface, given the one the imagery shows", by_seen);
    if !unread.is_empty() {
        w.ledger.gap("street surfaces not in canonical surface normalizer (map::surface)", format!("{unread:?}"));
    }
    let mapped = crate::street_areas::area_surfaces(w, &d.areas, &carriage);
    w.ledger.observe("mapped carriageway areas drawn in their stated surface", mapped.len());
    for (k, m) in mapped {
        by_kind.entry(k).or_default().push(m);
    }
    let mut rest = carriage.clone();
    for (k, parts) in by_kind {
        let m = gx::union_all(&parts);
        w.ledger.observe(&format!("carriageway drawn as its stated surface: {k}"), parts.len());
        rest = gx::minus(&rest, &m);
        push(w, &k, Some(k.clone()), &m, Some(0.0), "street", &bld_clip);
    }
    push(w, &d.carriage, None, &rest, Some(0.0), "street", &bld_clip);
    let shared = w.net.shared.clone();
    let mut shared_by: std::collections::BTreeMap<Option<String>, Vec<MultiPolygon>> = Default::default();
    for e in w.net.edges.iter().filter(|e| e.shared) {
        let (Some(hw0), Some(hw1)) = (e.hw[0], e.hw[1]) else { continue };
        let k = w.area.streets[e.street].surface.as_deref().and_then(map::surface::normalize_surface).map(str::to_string);
        shared_by.entry(k).or_default().push(gx::strip(&e.pts, hw0, hw1));
    }
    let shared_default = map::surface::normalize_surface(&d.shared_surface).unwrap_or("paving").to_string();
    let mut shared_left = shared.clone();
    for (k, parts) in shared_by {
        let m = gx::inter(&gx::union_all(&parts), &shared_left);
        shared_left = gx::minus(&shared_left, &m);
        let kind = k.as_deref().unwrap_or(&shared_default);
        push(w, kind, k.clone(), &m, Some(0.0), "street", &bld_clip);
    }

    let (mut lanes, mut bays) = (vec![], vec![]);
    let (mut lane_n, mut bay_n, mut other_n) = (0, 0, 0);
    for e in &w.net.edges {
        let st = &w.area.streets[e.street];
        let total = gx::length(&e.pts);
        if total <= 2.0 * d.parking.end_skip {
            continue;
        }
        let l = sub_line(&e.pts, d.parking.end_skip, total - d.parking.end_skip);
        let in_lane = |s: usize| st.parking[s].as_ref().is_some_and(|p| matches(Some(&p.position), &d.parking.lane));
        for s in 0..2 {
            let Some(hw_s) = e.hw[s] else { continue };
            let Some(p) = &st.parking[s] else { continue };
            if p.depth <= 0.0 {
                continue;
            }
            if in_lane(s) {
                if hw_s > p.depth {
                    lanes.push(band(&l, s, hw_s - p.depth, hw_s));
                    lane_n += 1;
                }
            } else if matches(Some(&p.position), &d.parking.bay) {
                bays.push(band(&l, s, hw_s, hw_s + p.depth));
                bay_n += 1;
            } else {
                other_n += 1;
            }
        }
    }
    let lanes = gx::clean(gx::inter(&gx::union_all(&lanes), &carriage));
    let mut bays = gx::clean(gx::minus(&gx::inter(&gx::union_all(&bays), &w.net.outer), &carriage));
    w.ledger.observe("street sides with a stated parking lane drawn in the carriageway", lane_n);
    w.ledger.observe("street sides with stated parking bays beside the carriageway", bay_n);
    w.ledger.observe("street sides with stated parking on the sidewalk or shoulder", other_n);
    let spaces: Vec<MultiPolygon> = w.facts.get(&d.parking.space_kind).iter().filter_map(|c| c.area().cloned()).collect();
    let mut bay_add: Vec<MultiPolygon> = Vec::new();
    let mut on_street = 0;
    for sp in &spaces {
        if sp.intersects(&gx::parts_near(&carriage, sp)) || sp.intersects(&gx::parts_near(&bays, sp)) {
            bay_add.push(sp.clone());
            on_street += 1;
        }
    }
    if !bay_add.is_empty() {
        bay_add.push(bays);
        bays = gx::union_all(&bay_add);
    }
    w.ledger.observe("mapped parking spaces at the carriageway's edge", on_street);
    w.ledger.observe("mapped parking spaces", spaces.len());

    let (more, n_mapped) = crate::street_areas::islands(w, &d.areas);
    w.ledger.observe("traffic islands mapped as areas", n_mapped);
    let islands = gx::clean(gx::inter(&gx::union_all(&more), &w.bounds));

    let curbs: Vec<ObservedCurb> = w
        .facts
        .get(&d.kerb.line_kind)
        .iter()
        .filter(|c| matches(c.s("type"), &d.kerb.kind_type))
        .filter_map(|c| {
            let l = c.line()?;
            if l.len() < 2 || gx::length(l) < d.min_curb {
                return None;
            }
            Some(ObservedCurb {
                line: gx::line_of(l),
                height: c.f("kerb_height").filter(|h| *h >= d.kerb.height_valid[0] && *h <= d.kerb.height_valid[1]),
                lowered: kerb_state(c.s("kerb"), &d.kerb),
                source: c.source.clone(),
            })
        })
        .collect();
    w.ledger.observe("curb lines mapped directly", curbs.len());

    let mut tracks = vec![];
    let mut track_n = 0;
    for e in &w.net.edges {
        let st = &w.area.streets[e.street];
        for s in 0..2 {
            let (Some(hw_s), Some(tw)) = (e.hw[s], st.cycleway_width[s]) else { continue };
            if !matches(st.cycleway.get(s + 1).map(|x| x.as_str()), &d.track.values) {
                continue;
            }
            if tw >= d.track.width_valid[0] && tw <= d.track.width_valid[1] {
                tracks.push(band(&e.pts, s, hw_s, hw_s + tw));
                track_n += 1;
            }
        }
    }
    let street_level = gx::union_all(&[carriage.clone(), bays.clone()]);
    let tracks = gx::clean(gx::minus(&gx::inter(&gx::union_all(&tracks), &w.net.outer), &street_level));
    w.ledger.observe("street sides with a stated cycle track width", track_n);

    let (verge, walk) = rayon::join(
        || gx::clean(gx::minus(&gx::minus(&gx::minus(&gx::minus(&w.net.kerbside, &carriage), &shared), &bays), &tracks)),
        || gx::clean(gx::minus(&gx::minus(&gx::minus(&w.net.outer, &w.net.kerbside), &bays), &tracks)),
    );
    let mut walk_by: std::collections::BTreeMap<Option<String>, Vec<MultiPolygon>> = Default::default();
    let (mut w_stated, mut w_seen) = (0, 0);
    let sides: Vec<(usize, usize)> = w.net.edges.iter().enumerate().flat_map(|(ei, e)| (0..2).filter(move |&s| e.hw[s].is_some() && e.walk[s].is_some_and(|w| w > 0.0)).map(move |s| (ei, s))).collect();
    let cut: Vec<MultiPolygon> = {
        use rayon::prelude::*;
        let edges = &w.net.edges;
        sides.par_iter().map(|&(ei, s)| {
            let e = &edges[ei];
            let b = band(&e.pts, s, e.hw[s].unwrap_or(0.0) + e.verge[s].unwrap_or(0.0), e.outer(s));
            gx::inter(&b, &gx::parts_near(&walk, &b))
        }).collect()
    };
    let meets = |a: &geo::Rect, b: &geo::Rect| a.min().x <= b.max().x && b.min().x <= a.max().x && a.min().y <= b.max().y && b.min().y <= a.max().y;
    let mut taken: Vec<(geo::Rect, MultiPolygon)> = vec![];
    let mut side_pieces: Vec<(usize, MultiPolygon)> = vec![];
    for (&(ei, _), raw) in sides.iter().zip(cut) {
        let Some(bb) = geo::BoundingRect::bounding_rect(&raw) else { continue };
        let near: Vec<MultiPolygon> = taken.iter().filter(|(r, _)| meets(r, &bb)).map(|(_, m)| m.clone()).collect();
        let piece = if near.is_empty() { raw } else { gx::minus(&raw, &gx::union_all(&near)) };
        if piece.0.is_empty() {
            continue;
        }
        if let Some(r) = geo::BoundingRect::bounding_rect(&piece) {
            taken.push((r, piece.clone()));
        }
        side_pieces.push((ei, piece));
    }
    let distinct_concrete = crate::street_tone::has_distinct_concrete(w);
    let side_keys: Vec<(Option<String>, u8)> = {
        use rayon::prelude::*;
        side_pieces
            .par_iter()
            .map(|(ei, piece)| {
                let e = &w.net.edges[*ei];
                let stated = w.area.streets[e.street].attrs.get("sidewalk_surface").and_then(|v| map::surface::normalize_surface(v)).map(str::to_string);
                match stated {
                    Some(k) => (Some(k), 0),
                    None if distinct_concrete => match crate::street_tone::seen_material(w, &d.tone, piece).and_then(|m| map::surface::normalize_surface(&m)).map(str::to_string) {
                        Some(k) => (Some(k), 1),
                        None => (None, 2),
                    },
                    None => (None, 2),
                }
            })
            .collect()
    };
    for ((_, piece), (k, tag)) in side_pieces.into_iter().zip(side_keys) {
        if tag == 0 {
            w_stated += 1;
        } else if tag == 1 {
            w_seen += 1;
        }
        walk_by.entry(k).or_default().push(piece);
    }
    let walk_left = gx::minus(&walk, &gx::union_all(&taken.into_iter().map(|(_, m)| m).collect::<Vec<_>>()));
    if !walk_left.0.is_empty() {
        walk_by.entry(None).or_default().push(walk_left);
    }
    w.ledger.observe("sidewalk sides drawn in their stated surface", w_stated);
    w.ledger.observe("sidewalk sides drawn in the surface the imagery shows", w_seen);
    let verge_parts: Vec<(MultiPolygon, bool)> = {
        use rayon::prelude::*;
        verge
            .0
            .into_par_iter()
            .map(|part| {
                let part = geo::MultiPolygon::new(vec![part]);
                let seen = w.cover.as_ref().map(|c| c.shares(&part).0).unwrap_or_default();
                let share = |pat: &str| seen.iter().filter(|(k, _)| matches(Some(k), pat)).map(|(_, v)| v).sum::<f64>();
                let paved = share(&d.paved_cover);
                let open = share(&d.open_cover);
                let is_paved = paved >= 0.45 && paved > open * 2.0;
                (part, is_paved)
            })
            .collect()
    };
    let (mut planted, mut paved) = (vec![], vec![]);
    for (part, is_paved) in verge_parts {
        if is_paved {
            paved.push(part);
        } else {
            planted.push(part);
        }
    }
    w.ledger.observe("verge pieces the imagery shows paved", paved.len());
    push(w, &d.verge, None, &gx::union_all(&planted), None, "street", &bld_clip);
    push(w, &d.verge_paved, Some(d.verge_paved.clone()), &gx::union_all(&paved), None, "street", &bld_clip);
    for (mat, parts) in walk_by {
        let kind = mat.as_deref().unwrap_or(&d.sidewalk);
        push(w, kind, mat.clone(), &gx::clean(gx::union_all(&parts)), None, "street", &bld_clip);
    }
    push(w, &d.track.surface, Some(d.track.surface.clone()), &tracks, None, "street", &bld_clip);
    push(w, &d.parking.lane_surface, None, &lanes, Some(0.0), "street", &bld_clip);
    push(w, &d.parking.bay_surface, None, &gx::union_all(&[bays, gx::union_all(&spaces)]), Some(0.0), "street", &bld_clip);
    push(w, &d.crossing.island_surface, None, &islands, None, "street", &bld_clip);
    w.area.curbs = curbs;
    let cont = crate::street_areas::continuous(w, &d.areas);
    w.ledger.observe("continuous footways: mapped sidewalks carried across a side street's mouth", cont.0.len());
    push(w, &d.sidewalk, None, &cont, None, "street", &bld_clip);
    let _ = (&kerb_state, &w.paved, &w.cuts);
    let colours: Vec<Vec<u8>> = {
        use rayon::prelude::*;
        (n0..w.area.surfaces.len())
            .into_par_iter()
            .map(|i| {
                let m = gx::poly_of(&w.area.surfaces[i].rings);
                crate::street_tone::colour(w, &d.tone, &m)
            })
            .collect()
    };
    let mut coloured = 0;
    for (i, c) in (n0..w.area.surfaces.len()).zip(colours) {
        if c.len() >= 3 {
            w.area.surfaces[i].colour = Some([c[0], c[1], c[2]]);
            coloured += 1;
        }
    }
    w.ledger.observe("street surfaces given the colour the orthophoto measures", coloured);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use map::area::ObservedStreet;
    use map::claims::ByKind;
    use map::ledger::Ledger;
    use observe::world::{Edge, Place};

    #[test]
    fn shared_and_stated_raw_osm_surfaces_normalize_to_canonical_palette_kinds() {
        let root = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
        map::defs::init(&root);
        let mut w = World::new(Place { lat: 52.21, lon: 5.39, half: 40.0, label: "nl_0013".into() }, ByKind::default(), vec![], Ledger::default());
        let l0 = vec![P { x: -20.0, y: 0.0 }, P { x: 20.0, y: 0.0 }];
        let l1 = vec![P { x: -20.0, y: 12.0 }, P { x: 20.0, y: 12.0 }];
        w.area.streets.push(ObservedStreet { id: 0, class: "residential".into(), surface: Some("concrete:plates;gravel".into()), line: gx::line_of(&l0), ..Default::default() });
        w.area.streets.push(ObservedStreet { id: 1, class: "pedestrian".into(), surface: Some("compacted".into()), line: gx::line_of(&l1), ..Default::default() });
        w.net.edges.push(Edge { street: 0, pts: l0.clone(), hw: [Some(3.0), Some(3.0)], verge: [None, None], walk: [None, None], bridge: false, kerb_seen: [false, false], curbed: None, shared: false, walk_line: [None, None] });
        w.net.edges.push(Edge { street: 1, pts: l1.clone(), hw: [Some(2.5), Some(2.5)], verge: [None, None], walk: [None, None], bridge: false, kerb_seen: [false, false], curbed: None, shared: true, walk_line: [None, None] });
        w.net.carriage = gx::strip(&l0, 3.0, 3.0);
        w.net.shared = gx::strip(&l1, 2.5, 2.5);
        w.net.outer = gx::union_all(&[w.net.carriage.clone(), w.net.shared.clone()]);
        run(&mut w).unwrap();
        let pal = map::defs::raw("render/palette").unwrap();
        let order: Vec<&str> = pal["surface_order"].as_array().unwrap().iter().filter_map(|v| v.as_str()).collect();
        assert!(!w.area.surfaces.is_empty());
        for s in &w.area.surfaces {
            assert!(order.contains(&s.kind.as_str()), "unexpected surface kind {}", s.kind);
        }
        assert!(w.area.surfaces.iter().any(|s| s.kind == "concrete_road"));
        assert!(w.area.surfaces.iter().any(|s| s.kind == "gravel"));
    }
}
