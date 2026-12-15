//! Street surfaces: carriageway, verge and sidewalk from the street zones; curbs along the
//! carriageway where the street class is curbed. A verge is planted unless the imagery shows it
//! paved: each piece (a block side between junctions) takes the surface most of its visible cells
//! show (cells under a crown do not vote).
//!
//! What sources state across the street is drawn into it: kerbside parking (a parking lane inside
//! the carriageway, bays at carriageway level beside it, mapped parking spaces), cycle tracks
//! beside the curb, and refuge islands at crossings that state one. A curb is lowered where a drive
//! meets it, where a mapped kerb says it is lowered or flush, and where a crossing states lowered
//! kerbs; at a crossing that states nothing, it is lowered when most crossings and kerbs here that
//! state their kerb say lowered (inferred, counted). A curb's height is the mapped kerb's own where
//! one states it, else the place's measured curb height. Verge, sidewalk and track behind a raised
//! curb stand on it (their `lift`); a curb ramp at each lowered curb and each drive apron stays at
//! the carriageway's level.
//!
//! A carriageway or sidewalk stating no surface takes the one the imagery shows, else the place's
//! usual one (`street_tone`); every street surface carries the colour the orthophoto measures.

use map::claims::matches;
use map::gx::{self, P};
use map::schema::Curb;
use observe::world::World;
use anyhow::Result;
use geo::{Contains, Intersects, MultiPolygon};

use serde::Deserialize;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Def {
    carriage: String,
    carriage_by_surface: Vec<(String, String)>,
    verge: String,
    /// a verge the imagery shows paved: its surface, and the cover classes that are paving and
    /// that are open ground
    verge_paved: String,
    paved_cover: String,
    open_cover: String,
    sidewalk: String,
    /// a street with no traffic lanes: the surface its whole width has where it states none (the
    /// place's most common stated surface of such streets), read through `carriage_by_surface`
    shared_surface: String,
    /// curb pieces shorter than this are dropped
    min_curb: f64,
    /// a curb point is attributed to the nearest edge within this distance
    curb_reach: f64,
    /// a curb segment this close to a cut is lowered
    cut_reach: f64,
    /// the carriageway's outline is judged in pieces this long (m)
    curb_step: f64,
    /// a lowered curb's upstand (m) where no kerb:height states it
    lowered_height: f64,
    /// horizontal run per unit rise of a curb ramp
    ramp_run: f64,
    kerb: KerbDef,
    crossing: CrossingDef,
    parking: ParkingDef,
    track: TrackDef,
    tone: crate::street_tone::Tone,
    areas: crate::street_areas::Areas,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct KerbDef {
    /// mapped kerb nodes: claim kind and type; kerb lines: claim kind and type
    node_kind: String,
    line_kind: String,
    kind_type: String,
    /// kerb tag values meaning lowered (to the carriageway) and raised
    lowered: String,
    raised: String,
    /// a kerb line's stated height or kind applies to curb pieces this close (m)
    reach: f64,
    height_valid: [f64; 2],
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CrossingDef {
    kind: String,
    line_kind: String,
    /// a crossing's width (m) across which its kerbs are lowered
    width: f64,
    /// how far beyond the carriageway's edge (m) a crossing point's strip reaches for its kerbs
    reach: f64,
    /// crossings stating nothing get lowered kerbs when at least this share of the stated kerbs
    /// here are lowered, from at least `min_samples` stated
    infer_share: f64,
    min_samples: usize,
    /// crossing:island values meaning a refuge island
    island: String,
    island_length: f64,
    island_width: f64,
    /// the carriageway left beside an island must be at least this wide on each side (m)
    island_pass: f64,
    island_surface: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ParkingDef {
    /// stated positions inside the carriageway, and in bays beside it
    lane: String,
    bay: String,
    lane_surface: String,
    bay_surface: String,
    /// mapped parking spaces: claim kind
    space_kind: String,
    /// parking stops this far (m) from an edge's ends (junctions)
    end_skip: f64,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct TrackDef {
    /// cycleway values meaning a track beside the carriageway
    values: String,
    width: f64,
    width_valid: [f64; 2],
    surface: String,
}

/// the part of a polyline between s0 and s1 along it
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

/// a band beside a polyline from `a` to `b` out on side s (0 left, 1 right)
fn band(l: &[P], s: usize, a: f64, b: f64) -> MultiPolygon {
    if s == 0 {
        gx::strip(l, b, -a)
    } else {
        gx::strip(l, -a, b)
    }
}

/// the kerb tag: Some(true) lowered, Some(false) raised, None unstated
fn kerb_state(v: Option<&str>, d: &KerbDef) -> Option<bool> {
    if matches(v, &d.lowered) {
        Some(true)
    } else if matches(v, &d.raised) {
        Some(false)
    } else {
        None
    }
}

fn push(w: &mut World, kind: &str, m: &MultiPolygon, lift: f64, inferred: bool, source: &str) {
    let n = w.map.surfaces.len();
    w.surface(kind, m, None, inferred, source);
    if w.map.surfaces.len() > n {
        w.map.surfaces.last_mut().unwrap().lift = lift;
    }
}

pub fn run(w: &mut World) -> Result<()> {
    let d: Def = w.def("street_surface")?;
    let n0 = w.map.surfaces.len();
    let carriage = w.net.carriage.clone();
    let kind_of = |s: &str| d.carriage_by_surface.iter().find(|(p, _)| matches(Some(s), p)).map(|(_, k)| k.clone());
    // the place's usual carriageway where nothing states or shows one
    let usual = kind_of(&d.tone.usual_carriage).unwrap_or_else(|| d.carriage.clone());
    let (mut by_seen, mut by_usual) = (0, 0);
    let curb_h = w.map.meta.curb_height;
    // a street stating its surface has its own carriageway drawn in it (junctions keep `carriage`)
    let mut by_kind: std::collections::BTreeMap<String, Vec<geo::MultiPolygon>> = Default::default();
    let mut unread: std::collections::BTreeSet<String> = Default::default();
    enum EdgeSurf {
        Skip,
        Seen(String, MultiPolygon),
        Usual(String, MultiPolygon),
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
                if e.shared {
                    return EdgeSurf::Skip;
                }
                let stated = w.map.streets.get(e.street).map(|s| s.surface.as_str()).unwrap_or("");
                if stated.is_empty() {
                    if w.cover.is_none() && usual == d.carriage {
                        return EdgeSurf::Usual(usual.clone(), gx::empty());
                    }
                    let strip = gx::strip(&e.pts, e.hw[0], e.hw[1]);
                    let piece = gx::inter(&strip, &gx::parts_near(&carriage, &strip));
                    match crate::street_tone::seen_material(w, &d.tone, &piece).and_then(|m| kind_of(&m)) {
                        Some(k) => EdgeSurf::Seen(k, piece),
                        None => EdgeSurf::Usual(usual.clone(), piece),
                    }
                } else {
                    match d.carriage_by_surface.iter().find(|(p, _)| matches(Some(stated), p)) {
                        Some((_, k)) if *k != d.carriage => {
                            let strip = gx::strip(&e.pts, e.hw[0], e.hw[1]);
                            EdgeSurf::Stated(k.clone(), gx::inter(&strip, &gx::parts_near(&carriage, &strip)))
                        }
                        Some(_) => EdgeSurf::DefaultCarriage,
                        None => EdgeSurf::Unread(stated.to_string()),
                    }
                }
            })
            .collect()
    };
    for res in edge_res {
        match res {
            EdgeSurf::Skip | EdgeSurf::DefaultCarriage => {}
            EdgeSurf::Seen(k, piece) => {
                by_seen += 1;
                if k != d.carriage {
                    by_kind.entry(k).or_default().push(piece);
                }
            }
            EdgeSurf::Usual(k, piece) => {
                by_usual += 1;
                if k != d.carriage {
                    by_kind.entry(k).or_default().push(piece);
                }
            }
            EdgeSurf::Stated(k, piece) => {
                by_kind.entry(k).or_default().push(piece);
            }
            EdgeSurf::Unread(s) => {
                unread.insert(s);
            }
        }
    }
    w.ledger.observe("carriageways stating no surface, given the one the imagery shows", by_seen);
    w.ledger.infer("carriageways stating no surface and unseen, given the place's usual one", by_usual);
    if !unread.is_empty() {
        w.ledger.gap("street surfaces no pattern names (street_surface.carriage_by_surface)", format!("{unread:?}"));
    }
    // mapped carriageway areas stating a surface
    let mapped = crate::street_areas::area_surfaces(w, &d.areas, &carriage, &kind_of);
    w.ledger.observe("mapped carriageway areas drawn in their stated surface", mapped.len());
    for (k, m) in mapped {
        by_kind.entry(k).or_default().push(m);
    }
    let mut rest = carriage.clone();
    for (k, parts) in by_kind {
        let m = gx::union_all(&parts);
        w.ledger.observe(&format!("carriageway drawn as its stated surface: {k}"), parts.len());
        rest = gx::minus(&rest, &m);
        w.surface(&k, &m, None, false, "street");
    }
    w.surface(&d.carriage, &rest, None, false, "street");
    // streets with no traffic lanes: walking surface wall to wall, as stated, else the place's usual
    let shared = w.net.shared.clone();
    let mut shared_by: std::collections::BTreeMap<(String, bool), Vec<MultiPolygon>> = Default::default();
    for e in w.net.edges.iter().filter(|e| e.shared) {
        let stated = &w.map.streets[e.street].surface;
        let (k, inferred) = match kind_of(stated) {
            Some(k) => (k, false),
            None => (kind_of(&d.shared_surface).unwrap_or_else(|| d.shared_surface.clone()), true),
        };
        shared_by.entry((k, inferred)).or_default().push(gx::strip(&e.pts, e.hw[0], e.hw[1]));
    }
    let mut shared_left = shared.clone();
    let mut shared_inferred = 0;
    for ((k, inferred), parts) in shared_by {
        let m = gx::inter(&gx::union_all(&parts), &shared_left);
        shared_left = gx::minus(&shared_left, &m);
        if inferred {
            shared_inferred += parts.len();
        }
        w.surface(&k, &m, None, inferred, "street");
    }
    w.ledger.infer("pedestrian and shared street pieces given the place's usual surface (none stated)", shared_inferred);

    // kerbside parking a street states: a lane inside the carriageway, bays beside it
    let (mut lanes, mut bays) = (vec![], vec![]);
    let (mut lane_n, mut bay_n, mut too_narrow, mut other_n) = (0, 0, 0, 0);
    for e in &w.net.edges {
        let st = &w.map.streets[e.street];
        let total = gx::length(&e.pts);
        if total <= 2.0 * d.parking.end_skip {
            continue;
        }
        let l = sub_line(&e.pts, d.parking.end_skip, total - d.parking.end_skip);
        let in_lane = |s: usize| matches(Some(&st.parking[s].position), &d.parking.lane);
        let taken: f64 = (0..2).filter(|&s| in_lane(s)).map(|s| st.parking[s].depth).sum();
        for s in 0..2 {
            let p = &st.parking[s];
            if p.depth <= 0.0 {
                continue;
            }
            if in_lane(s) {
                // the travel lanes keep their narrowest width
                if e.hw[0] + e.hw[1] - taken < 2.0 * e.floor_hw {
                    too_narrow += 1;
                    continue;
                }
                lanes.push(band(&l, s, e.hw[s] - p.depth, e.hw[s]));
                lane_n += 1;
            } else if matches(Some(&p.position), &d.parking.bay) {
                bays.push(band(&l, s, e.hw[s], e.hw[s] + p.depth));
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
    w.ledger.observe("street sides with stated parking on the sidewalk or shoulder (cars stand on it; nothing drawn)", other_n);
    if too_narrow > 0 {
        w.ledger.gap("parking lanes", format!("{too_narrow} street sides state a parking lane the carriageway is too narrow for beside its lanes (not drawn)"));
    }
    // mapped parking spaces: drawn where they are; those meeting the carriageway are at its level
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
    let street_level = gx::union_all(&[carriage.clone(), bays.clone()]);

    // crossings and mapped kerbs
    let edge_idx = {
        let mut idx = gx::SegIndex::new();
        for (ei, e) in w.net.edges.iter().enumerate() {
            idx.add_line(&e.pts, ei);
        }
        idx
    };
    struct Cross {
        strip: MultiPolygon,
        kerb: Option<bool>,
        island: bool,
        at: Option<(P, usize)>,
    }
    let mut crossings: Vec<Cross> = vec![];
    let (mut stated_low, mut stated_raised) = (0usize, 0usize);
    for c in w.facts.get(&d.crossing.kind) {
        let Some(p) = c.point() else { continue };
        let kerb = kerb_state(c.s("kerb"), &d.kerb);
        match kerb {
            Some(true) => stated_low += 1,
            Some(false) => stated_raised += 1,
            None => {}
        }
        let Some((q, _, ei)) = edge_idx.near(p, d.curb_reach) else { continue };
        let e = &w.net.edges[ei];
        let (q, _, si) = gx::line_closest(q, &e.pts);
        let t = gx::norm(gx::sub(e.pts[si + 1], e.pts[si]));
        let n = gx::perp(t);
        let a = gx::add(p, gx::mul(n, e.hw[0] + d.crossing.reach));
        let b = gx::sub(p, gx::mul(n, e.hw[1] + d.crossing.reach));
        crossings.push(Cross { strip: gx::strip(&[a, b], d.crossing.width / 2.0, d.crossing.width / 2.0), kerb, island: matches(c.s("island"), &d.crossing.island), at: Some((q, ei)) });
    }
    for c in w.facts.get(&d.crossing.line_kind) {
        let Some(l) = c.line() else { continue };
        let ls = geo::LineString::new(l.clone());
        let lbb = geo::BoundingRect::bounding_rect(&ls);
        if !lbb.is_some_and(|r| carriage.0.iter().any(|p| geo::BoundingRect::bounding_rect(p).is_some_and(|pr| pr.intersects(&r)) && ls.intersects(p))) {
            continue;
        }
        let kerb = kerb_state(c.s("kerb"), &d.kerb);
        match kerb {
            Some(true) => stated_low += 1,
            Some(false) => stated_raised += 1,
            None => {}
        }
        // where the crossing line meets a street's centreline: an island stands there
        let mut at = None;
        'find: for (ei, e) in w.net.edges.iter().enumerate() {
            for s in e.pts.windows(2) {
                for m in l.windows(2) {
                    if let Some((u, _)) = gx::seg_cross(s[0], s[1], m[0], m[1]) {
                        at = Some((gx::lerp(s[0], s[1], u), ei));
                        break 'find;
                    }
                }
            }
        }
        crossings.push(Cross { strip: gx::strip(l, d.crossing.width / 2.0, d.crossing.width / 2.0), kerb, island: matches(c.s("island"), &d.crossing.island), at });
    }
    // mapped kerb nodes: lowered or raised where they stand
    let mut kerb_nodes: Vec<(P, bool, Option<f64>)> = vec![];
    for c in w.facts.get(&d.kerb.node_kind) {
        if !matches(c.s("type"), &d.kerb.kind_type) {
            continue;
        }
        let (Some(p), Some(k)) = (c.point(), kerb_state(c.s("kerb"), &d.kerb)) else { continue };
        if k {
            stated_low += 1;
        } else {
            stated_raised += 1;
        }
        let h = c.f("kerb_height").filter(|h| *h >= d.kerb.height_valid[0] && *h <= d.kerb.height_valid[1]);
        kerb_nodes.push((p, k, h));
    }
    let stated = stated_low + stated_raised;
    let share = if stated > 0 { stated_low as f64 / stated as f64 } else { 0.0 };
    let infer = stated >= d.crossing.min_samples && share >= d.crossing.infer_share;
    w.ledger.param("street_surface.crossing.lowered_share", serde_json::json!(share), stated >= d.crossing.min_samples, stated);
    // lowered places: (area, stated height, inferred)
    let mut drops: Vec<(MultiPolygon, Option<f64>, bool)> = w.cuts.iter().map(|c| (geo::Buffer::buffer(c, d.cut_reach), None, false)).collect();
    let mut raised_at: Vec<MultiPolygon> = vec![];
    for (p, low, h) in &kerb_nodes {
        let disc = geo::Buffer::buffer(&geo::Point(*p), d.crossing.width / 2.0);
        if *low {
            drops.push((disc, *h, false));
        } else {
            raised_at.push(disc);
        }
    }
    let (mut cross_low, mut cross_inferred, mut cross_raised) = (0, 0, 0);
    for c in &crossings {
        let node_says = kerb_nodes.iter().any(|(p, _, _)| c.strip.contains(&geo::Point(*p)));
        match c.kerb {
            Some(true) => {
                drops.push((c.strip.clone(), None, false));
                cross_low += 1;
            }
            Some(false) => {
                raised_at.push(c.strip.clone());
                cross_raised += 1;
            }
            // the kerb nodes at its ends say (drawn above), or the place's share does
            None if node_says => {}
            None if infer => {
                drops.push((c.strip.clone(), None, true));
                cross_inferred += 1;
            }
            None => {}
        }
    }
    w.ledger.observe("crossings stating lowered kerbs", cross_low);
    w.ledger.observe("crossings stating raised kerbs", cross_raised);
    w.ledger.observe("kerb nodes stating lowered or flush kerbs", kerb_nodes.iter().filter(|k| k.1).count());
    w.ledger.infer("crossings given lowered kerbs (most stated kerbs here are lowered)", cross_inferred);
    let raised_at = gx::union_all(&raised_at);

    // refuge islands where a crossing states one: in the middle of a two-way carriageway
    let mut islands: Vec<MultiPolygon> = vec![];
    let (mut island_oneway, mut island_narrow) = (0, 0);
    for c in crossings.iter().filter(|c| c.island) {
        let Some((q, ei)) = c.at else { continue };
        let e = &w.net.edges[ei];
        if w.map.streets[e.street].oneway {
            // one carriageway of a divided road or a one-way street: the island lies beside it
            island_oneway += 1;
            continue;
        }
        if e.hw[0].min(e.hw[1]) - d.crossing.island_width / 2.0 < d.crossing.island_pass {
            island_narrow += 1;
            continue;
        }
        let (_, along, _) = gx::line_closest(q, &e.pts);
        let (_, t) = gx::along(&e.pts, along);
        let a = gx::sub(q, gx::mul(t, d.crossing.island_length / 2.0));
        let b = gx::add(q, gx::mul(t, d.crossing.island_length / 2.0));
        let rect = gx::strip(&[a, b], d.crossing.island_width / 2.0, d.crossing.island_width / 2.0);
        // the crossing runs through it at the carriageway's level
        islands.push(gx::minus(&rect, &c.strip));
    }
    let islands = gx::clean(gx::inter(&gx::union_all(&islands), &carriage));
    w.ledger.infer("refuge islands where a crossing states one (size inferred)", islands.0.len());
    let (more, n_mapped, n_medians) = crate::street_areas::islands(w, &d.areas);
    w.ledger.observe("traffic islands mapped as areas", n_mapped);
    w.ledger.observe("medians between the carriageways of divided roads", n_medians);
    let islands = gx::clean(gx::union_all(&[islands, gx::inter(&gx::union_all(&more), &w.net.outer)]));
    if island_oneway + island_narrow > 0 {
        w.ledger.gap("crossing islands", format!("{island_oneway} on one-way carriageways (the island lies beside them), {island_narrow} on carriageways too narrow to pass it: not drawn"));
    }

    // curbs: the outline of the carriageway's level (carriageway, bays; islands stand out of it)
    // where its nearest edge is of a curbed class, judged piece by piece
    let kerb_lines: Vec<(Vec<P>, Option<bool>, Option<f64>)> = w
        .facts
        .get(&d.kerb.line_kind)
        .iter()
        .filter(|c| matches(c.s("type"), &d.kerb.kind_type))
        .filter_map(|c| Some((c.line()?.clone(), kerb_state(c.s("kerb"), &d.kerb), c.f("kerb_height").filter(|h| *h >= d.kerb.height_valid[0] && *h <= d.kerb.height_valid[1]))))
        .collect();
    let kerb_idx = {
        let mut idx = gx::SegIndex::new();
        for (i, k) in kerb_lines.iter().enumerate() {
            idx.add_line(&k.0, i);
        }
        idx
    };
    let level = gx::minus(&street_level, &islands);
    let clip = gx::inter(&level, &w.bounds);
    // (lowered, height, lowering inferred, height stated by a mapped kerb)
    type State = (bool, f64, bool, bool);
    let eps_sq = gx::gd().eps_len.sqrt();
    let islands_bb = geo::BoundingRect::bounding_rect(&islands);
    let island_polys: Vec<(Option<geo::Rect>, &geo::Polygon)> = islands.0.iter().map(|p| (geo::BoundingRect::bounding_rect(p), p)).collect();
    let raised_bb = geo::BoundingRect::bounding_rect(&raised_at);
    let drop_bbs: Vec<Option<geo::Rect>> = drops.iter().map(|x| geo::BoundingRect::bounding_rect(&x.0)).collect();
    let in_bb = |bb: Option<geo::Rect>, p: P, pad: f64| bb.is_some_and(|r| p.x >= r.min().x - pad && p.x <= r.max().x + pad && p.y >= r.min().y - pad && p.y <= r.max().y + pad);
    use rayon::prelude::*;
    let rings: Vec<&geo::LineString> = clip.0.iter().flat_map(|p| std::iter::once(p.exterior()).chain(p.interiors())).collect();
    let per_ring: Vec<(Vec<Curb>, usize, usize, usize)> = rings
        .par_iter()
        .map(|ring| {
            use geo::{Distance, Euclidean};
            let (mut curbs, mut from_line, mut low_n, mut low_inferred) = (vec![], 0, 0, 0);
            let mut pts: Vec<P> = vec![];
            for s in ring.0.windows(2) {
                let n = (gx::dist(s[0], s[1]) / d.curb_step).ceil().max(1.0) as usize;
                for k in 0..n {
                    pts.push(gx::lerp(s[0], s[1], k as f64 / n as f64));
                }
            }
            if let Some(l) = ring.0.last() {
                pts.push(*l);
            }
            let mut cur: Vec<P> = vec![];
            let mut cur_st: State = (false, 0.0, false, false);
            let mut flush = |cur: &mut Vec<P>, st: State, curbs: &mut Vec<Curb>| {
                if cur.len() >= 2 && gx::length(cur) >= d.min_curb {
                    curbs.push(Curb { line: gx::line_of(cur), height: st.1, lowered: st.0, inferred: st.2, filled_by: String::new() });
                    from_line += st.3 as usize;
                    low_n += st.0 as usize;
                    low_inferred += (st.0 && st.2) as usize;
                }
                cur.clear();
            };
            for s in pts.windows(2) {
                let m = gx::lerp(s[0], s[1], 0.5);
                let mp = geo::Point(m);
                // the map edge is not a curb
                let on_edge = (m.x.abs() - w.half).abs() < eps_sq || (m.y.abs() - w.half).abs() < eps_sq;
                let near_island = in_bb(islands_bb, m, eps_sq) && island_polys.iter().any(|(bb, p)| in_bb(*bb, m, eps_sq) && Euclidean.distance(&mp, *p) <= eps_sq);
                let curbed = !on_edge && (near_island || edge_idx.near(m, d.curb_reach).is_some_and(|(_, _, ei)| w.net.edges[ei].curbed));
                if !curbed {
                    flush(&mut cur, cur_st, &mut curbs);
                    continue;
                }
                // a mapped kerb line here says what it is
                let line = kerb_idx.near(m, d.kerb.reach).map(|(_, _, i)| &kerb_lines[i]);
                let stated_raised = line.is_some_and(|k| k.1 == Some(false)) || (in_bb(raised_bb, m, 0.0) && raised_at.contains(&mp));
                let drop = drops.iter().zip(&drop_bbs).filter(|(x, bb)| in_bb(**bb, m, 0.0) && x.0.contains(&mp)).map(|(x, _)| x).min_by_key(|x| x.2);
                let st: State = match (line.and_then(|k| k.1), drop) {
                    (Some(true), _) => (true, line.and_then(|k| k.2).unwrap_or(d.lowered_height), false, line.and_then(|k| k.2).is_some()),
                    (_, Some(x)) if !(x.2 && stated_raised) && !(line.is_some_and(|k| k.1 == Some(false))) => (true, x.1.unwrap_or(d.lowered_height), x.2, false),
                    _ => (false, line.and_then(|k| k.2).unwrap_or(curb_h), false, line.and_then(|k| k.2).is_some()),
                };
                if cur.is_empty() || st == cur_st {
                    if cur.is_empty() {
                        cur.push(s[0]);
                        cur_st = st;
                    }
                    cur.push(s[1]);
                } else {
                    flush(&mut cur, cur_st, &mut curbs);
                    cur.push(s[0]);
                    cur.push(s[1]);
                    cur_st = st;
                }
            }
            flush(&mut cur, cur_st, &mut curbs);
            (curbs, from_line, low_n, low_inferred)
        })
        .collect();
    let (mut curbs, mut from_line, mut low_n, mut low_inferred) = (vec![], 0, 0, 0);
    for (cs, fl, ln, li) in per_ring {
        curbs.extend(cs);
        from_line += fl;
        low_n += ln;
        low_inferred += li;
    }
    w.ledger.observe("curb pieces along curbed streets", curbs.len());
    w.ledger.observe("curb pieces lowered", low_n);
    w.ledger.infer("curb pieces lowered at crossings that state no kerb", low_inferred);
    w.ledger.observe("curb pieces whose height or kind a mapped kerb line states", from_line);

    // cycle tracks a street states beside its curb
    let (mut tracks, mut track_n, mut track_w_inferred) = (vec![], 0, 0);
    for e in &w.net.edges {
        let st = &w.map.streets[e.street];
        for s in 0..2 {
            if !matches(st.cycleway.get(s + 1).map(|x| x.as_str()), &d.track.values) {
                continue;
            }
            let stated = st.cycleway_width[s];
            let tw = if stated >= d.track.width_valid[0] && stated <= d.track.width_valid[1] {
                stated
            } else {
                track_w_inferred += 1;
                d.track.width
            };
            tracks.push(band(&e.pts, s, e.hw[s], e.hw[s] + tw));
            track_n += 1;
        }
    }
    let tracks = gx::clean(gx::minus(&gx::inter(&gx::union_all(&tracks), &w.net.outer), &street_level));
    w.ledger.observe("street sides with a stated cycle track beside the curb", track_n);
    w.ledger.infer("cycle tracks given the standard width (none stated)", track_w_inferred);

    // what stands on the curb: verge, sidewalk and track behind curbed carriageway, less the ramps
    // at lowered curbs and the drive aprons
    let (curbed_band, open_band): (Vec<MultiPolygon>, Vec<MultiPolygon>) = {
        let (mut a, mut b) = (vec![], vec![]);
        for e in &w.net.edges {
            let m = gx::strip(&e.pts, e.outer(0), e.outer(1));
            if e.curbed {
                a.push(m);
            } else {
                b.push(m);
            }
        }
        (a, b)
    };
    let ((open_only, ramps_u), paved_u) = rayon::join(
        || {
            rayon::join(
                || {
                    let (ou, cu) = rayon::join(|| gx::union_all(&open_band), || gx::union_all(&curbed_band));
                    gx::minus(&ou, &cu)
                },
                || {
                    let ramps: Vec<MultiPolygon> = curbs
                        .iter()
                        .filter(|c| c.lowered)
                        .map(|c| {
                            let l: Vec<P> = c.line.iter().map(|p| P { x: p[0], y: p[1] }).collect();
                            gx::strip(&l, (curb_h - c.height).max(0.0) * d.ramp_run, (curb_h - c.height).max(0.0) * d.ramp_run)
                        })
                        .collect();
                    gx::union_all(&ramps)
                },
            )
        },
        || gx::union_all(&w.paved),
    );
    let flat = gx::union_all(&[ramps_u, paved_u, open_only, street_level.clone(), shared.clone()]);
    let raised = gx::minus(&w.net.outer, &flat);
    let lift = |m: &MultiPolygon| (gx::clean(gx::inter(m, &raised)), gx::clean(gx::minus(m, &raised)));

    let (verge, walk) = rayon::join(
        || gx::clean(gx::minus(&gx::minus(&gx::minus(&gx::minus(&w.net.kerbside, &carriage), &shared), &bays), &tracks)),
        || gx::clean(gx::minus(&gx::minus(&gx::minus(&w.net.outer, &w.net.kerbside), &bays), &tracks)),
    );
    // each edge side's sidewalk: its stated surface, else what the imagery shows, else the usual
    let usual_walk = kind_of(&d.tone.usual_sidewalk).unwrap_or_else(|| d.sidewalk.clone());
    let mut walk_by: std::collections::BTreeMap<(String, bool), Vec<MultiPolygon>> = Default::default();
    let (mut w_stated, mut w_seen, mut w_usual) = (0, 0, 0);
    // each side takes the walk inside its band that no earlier side took: its band's walk (cut side
    // by side at once) less the earlier pieces near it (an earlier piece lies in its own band, so
    // only pieces whose boxes meet this band's can overlap it)
    let sides: Vec<(usize, usize)> = w.net.edges.iter().enumerate().flat_map(|(ei, e)| (0..2).filter(move |&s| e.walk[s] > 0.0).map(move |s| (ei, s))).collect();
    let cut: Vec<MultiPolygon> = {
        use rayon::prelude::*;
        let edges = &w.net.edges;
        sides.par_iter().map(|&(ei, s)| {
            let e = &edges[ei];
            let b = band(&e.pts, s, e.hw[s] + e.verge[s], e.outer(s));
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
    let side_keys: Vec<(String, bool, u8)> = {
        use rayon::prelude::*;
        side_pieces
            .par_iter()
            .map(|(ei, piece)| {
                let e = &w.net.edges[*ei];
                let stated = w.map.streets[e.street].attrs.get("sidewalk_surface").and_then(|v| kind_of(v));
                match stated {
                    Some(k) => (k, false, 0),
                    None => match crate::street_tone::seen_material(w, &d.tone, piece).and_then(|m| kind_of(&m)) {
                        Some(k) => (k, false, 1),
                        None => (usual_walk.clone(), true, 2),
                    },
                }
            })
            .collect()
    };
    for ((_, piece), (k, inf, tag)) in side_pieces.into_iter().zip(side_keys) {
        match tag {
            0 => w_stated += 1,
            1 => w_seen += 1,
            _ => w_usual += 1,
        }
        walk_by.entry((k, inf)).or_default().push(piece);
    }
    let walk_left = gx::minus(&walk, &gx::union_all(&taken.into_iter().map(|(_, m)| m).collect::<Vec<_>>()));
    walk_by.entry((usual_walk.clone(), true)).or_default().push(walk_left);
    w.ledger.observe("sidewalk sides drawn in their stated surface", w_stated);
    w.ledger.observe("sidewalk sides drawn in the surface the imagery shows", w_seen);
    w.ledger.infer("sidewalk sides given the place's usual sidewalk surface", w_usual);
    let verge_parts: Vec<(MultiPolygon, bool)> = {
        use rayon::prelude::*;
        verge
            .0
            .into_par_iter()
            .map(|part| {
                let part = geo::MultiPolygon::new(vec![part]);
                let seen = w.cover.as_ref().map(|c| c.shares(&part).0).unwrap_or_default();
                let share = |pat: &str| seen.iter().filter(|(k, _)| matches(Some(k), pat)).map(|(_, v)| v).sum::<f64>();
                let is_paved = share(&d.paved_cover) > share(&d.open_cover);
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
    let mut raised_area = 0.0;
    let mut raw_layers: Vec<(String, Vec<MultiPolygon>, bool, bool)> = vec![
        (d.verge.clone(), planted, false, false),
        (d.verge_paved.clone(), paved, false, false),
    ];
    raw_layers.extend(walk_by.into_iter().map(|((k, inf), v)| (k, v, inf, true)));
    raw_layers.push((d.track.surface.clone(), vec![tracks], false, false));
    let lifted: Vec<(String, MultiPolygon, MultiPolygon, bool)> = {
        use rayon::prelude::*;
        raw_layers
            .into_par_iter()
            .map(|(kind, parts, inferred, clean)| {
                let m = if parts.len() == 1 && !clean {
                    parts.into_iter().next().unwrap()
                } else {
                    let u = gx::union_all(&parts);
                    if clean { gx::clean(u) } else { u }
                };
                let (up, down) = lift(&m);
                (kind, up, down, inferred)
            })
            .collect()
    };
    for (kind, up, down, inferred) in lifted {
        raised_area += geo::Area::unsigned_area(&up);
        push(w, &kind, &up, curb_h, inferred, "street");
        push(w, &kind, &down, 0.0, inferred, "street");
    }
    w.ledger.observe("square metres of verge, sidewalk and track standing on a raised curb", raised_area.round() as usize);
    push(w, &d.parking.lane_surface, &lanes, 0.0, false, "street");
    push(w, &d.parking.bay_surface, &gx::union_all(&[bays, gx::union_all(&spaces)]), 0.0, false, "street");
    push(w, &d.crossing.island_surface, &islands, curb_h, true, "street");
    w.map.curbs = curbs;
    // sidewalks carried across side streets, and shopfront paving to the wall
    let cont = crate::street_areas::continuous(w, &d.areas);
    w.ledger.observe("continuous footways: mapped sidewalks carried across a side street's mouth", cont.0.len());
    push(w, &usual_walk, &cont, curb_h, false, "street");
    let shop = crate::street_areas::shopfront(w, &d.areas);
    w.ledger.infer("shopfront paving between the sidewalk and the wall (imagery paved or hidden)", shop.0.len());
    push(w, &usual_walk, &shop, 0.0, true, "street");
    // the colour each street surface shows in the orthophoto
    let colours: Vec<Vec<u8>> = {
        use rayon::prelude::*;
        (n0..w.map.surfaces.len())
            .into_par_iter()
            .map(|i| {
                let m = gx::poly_of(&w.map.surfaces[i].rings);
                crate::street_tone::colour(w, &d.tone, &m)
            })
            .collect()
    };
    let mut coloured = 0;
    for (i, c) in (n0..w.map.surfaces.len()).zip(colours) {
        coloured += !c.is_empty() as usize;
        w.map.surfaces[i].colour = c;
    }
    w.ledger.observe("street surfaces given the colour the orthophoto measures", coloured);
    Ok(())
}
