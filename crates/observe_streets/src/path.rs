//! Public paths, steps and pitches: what a source maps for walking and play outside the streets and
//! the lots. Footpaths (park paths, footway links, the parts of separately mapped sidewalk lines
//! that leave the street's band at corners and plazas) are drawn as strips: the width a path
//! states, else the width of the footway area it runs in, else the median this place's paths of its
//! class state; the surface it states, else the one this place's paths of its class most often
//! state. Parts inside lots (walks are the lot's), buildings, street bands and mapped areas are not
//! drawn again. Steps are kept as steps: the count stated, else the rise the terrain shows over a
//! cited riser height; handrails where a mapped handrail runs along them, else where a building
//! code requires them (inferred). A sports pitch whose sport is stated gets that sport's lines,
//! scaled from its rulebook to the pitch's own outline (inferred: paint is not read), and its
//! goals or hoops at the short ends unless a source maps them.

use map::claims::{matches, Claim};
use map::gx::{self, P};
use map::schema::{Barrier, Marking, Prop, Steps};
use observe::world::World;
use anyhow::Result;
use geo::{Area, Contains, Length};
use serde::Deserialize;
use std::collections::BTreeMap;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Def {
    kind: String,
    /// separately mapped sidewalk lines (their parts beyond the street's band are paths)
    sidewalk_kind: String,
    /// classes drawn, and the class meaning steps
    classes: String,
    steps_class: String,
    /// width by class (measured: the place's median stated width), and the bounds a stated width is read in
    width: BTreeMap<String, f64>,
    width_valid: [f64; 2],
    /// the place's most common stated surface by class
    usual: BTreeMap<String, String>,
    /// stated surface -> drawn surface kind (first match); `default` when nothing matches
    surface: Vec<(String, String)>,
    default_surface: String,
    /// footway areas: claim kind, class pattern, and the most width (m) read from one
    area_kind: String,
    area_class: String,
    area_max: f64,
    /// a path is inside an area when this share of its length is
    area_share: f64,
    /// parts beyond the street band by this slack (m) count; pieces shorter than `min_len` are dropped
    slack: f64,
    min_len: f64,
    sample: f64,
    steps: StepsDef,
    pitch: Pitch,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct StepsDef {
    riser: f64,
    going: f64,
    riser_valid: [f64; 2],
    /// mapped handrails (claim kind and type) within this (m) of a side count
    rail_kind: String,
    rail_type: String,
    reach: f64,
    /// a stair rising more than this (m) needs a handrail on each side wider than `both_width`, else one
    rail_rise: f64,
    both_width: f64,
    rail_height: f64,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Pitch {
    kind: String,
    type_pat: String,
    /// sport -> its rulebook's field (length, width), lines and equipment
    sport: BTreeMap<String, Sport>,
    line_width: f64,
    /// props a source maps (kinds) within the pitch: no equipment is added
    mapped: Vec<String>,
    /// circle outlines: sides
    sides: usize,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Sport {
    size: [f64; 2],
    /// half-way line, centre circle radius (0: none), end areas (depth, width; 0: none), end arcs radius
    halfway: bool,
    circle: f64,
    box_: [f64; 2],
    arc: f64,
    /// prop at each short end (empty: none), its height
    equipment: String,
    height: f64,
}

pub fn run(w: &mut World) -> Result<()> {
    let d: Def = w.def("path")?;
    let mut claims: Vec<Claim> = w.facts.get(&d.kind).iter().filter(|c| matches(c.s("class"), &d.classes)).cloned().collect();
    let have: std::collections::BTreeSet<String> = claims.iter().map(|c| c.fid.clone()).collect();
    claims.extend(w.facts.get(&d.sidewalk_kind).iter().filter(|c| !have.contains(&c.fid)).cloned());
    // keep keep-out obstacles as individual bbox-indexed polygons so each path strip only unions
    // the few obstacles whose AABB intersects it instead of differencing against one global union
    let band = if claims.is_empty() { gx::empty() } else { geo::Buffer::buffer(&w.net.outer, d.slack) };
    let mut obstacles: Vec<(geo::Rect, &geo::Polygon)> = Vec::new();
    if !claims.is_empty() {
        for mp in w.bld.iter().map(|b| &b.poly).chain(w.lots.iter().map(|l| &l.poly)).chain([&band, &w.mapped]) {
            for p in &mp.0 {
                if let Some(bb) = geo::BoundingRect::bounding_rect(p) {
                    obstacles.push((bb, p));
                }
            }
        }
    }
    let areas: Vec<(geo::MultiPolygon, Option<geo::Rect>)> = w
        .facts
        .get(&d.area_kind)
        .iter()
        .filter(|c| matches(c.s("class"), &d.area_class))
        .filter_map(|c| {
            let a = c.area()?;
            Some((a.clone(), geo::BoundingRect::bounding_rect(a)))
        })
        .collect();
    let kind_of = |s: &str| d.surface.iter().find(|(p, _)| matches(Some(s), p)).map(|(_, k)| k.clone());
    let (mut drawn, mut by_usual, mut from_area, mut width_median) = (0, 0, 0, 0);
    let mut steps_out: Vec<Steps> = vec![];
    let mut rails: Vec<Barrier> = vec![];
    let rail_lines: Vec<Vec<P>> = w.facts.get(&d.steps.rail_kind).iter().filter(|c| matches(c.s("type"), &d.steps.rail_type)).filter_map(|c| c.line().cloned()).collect();
    struct PathWork {
        step_data: Option<(usize, Vec<P>, f64)>,
        surface: Option<(String, geo::MultiPolygon, bool, String)>,
        from_area: usize,
        width_median: usize,
        by_usual: usize,
    }
    let work: Vec<Option<PathWork>> = {
        use rayon::prelude::*;
        claims
            .par_iter()
            .enumerate()
            .map(|(ci, c)| {
                let l = c.line()?;
                if l.len() < 2 || !l.iter().any(|p| w.in_bounds(*p)) {
                    return None;
                }
                let class = c.s("class").unwrap_or(&d.sidewalk_kind).to_string();
                let is_steps = matches(Some(&class), &d.steps_class);
                let len = gx::length(l);
                let n = (len / d.sample).ceil().max(1.0) as usize;
                let pts: Vec<P> = (0..=n).map(|k| gx::along(l, len * k as f64 / n as f64).0).collect();
                let pbb = pts.iter().fold([f64::MAX, f64::MAX, f64::MIN, f64::MIN], |b, p| [b[0].min(p.x), b[1].min(p.y), b[2].max(p.x), b[3].max(p.y)]);
                let area = areas.iter().find_map(|(a, bb)| {
                    let r = (*bb)?;
                    if r.max().x < pbb[0] || r.min().x > pbb[2] || r.max().y < pbb[1] || r.min().y > pbb[3] {
                        return None;
                    }
                    let hits = pts.iter().filter(|p| p.x >= r.min().x && p.x <= r.max().x && p.y >= r.min().y && p.y <= r.max().y && a.contains(&geo::Point(**p))).count();
                    (hits as f64 >= d.area_share * pts.len() as f64).then_some(a)
                });
                let stated = c.f("width").filter(|x| *x >= d.width_valid[0] && *x <= d.width_valid[1]);
                let (mut l_fa, mut l_wm, mut l_bu) = (0, 0, 0);
                let (width, w_inferred) = match (stated, area) {
                    (Some(x), _) => (x, false),
                    (None, Some(a)) => {
                        l_fa = 1;
                        let per: f64 = a.0.iter().map(|p| geo::Euclidean.length(p.exterior())).sum();
                        ((2.0 * a.unsigned_area() / per.max(d.sample)).min(d.area_max), false)
                    }
                    _ => {
                        l_wm = 1;
                        (d.width.get(&class).or_else(|| d.width.get("default")).copied().unwrap_or(d.width_valid[0]), true)
                    }
                };
                let step_data = is_steps.then(|| (ci, l.clone(), width));
                let stated_s = c.s("surface").and_then(kind_of);
                let (kind, s_inferred) = match stated_s {
                    Some(k) => (k, false),
                    None => {
                        l_bu = 1;
                        (d.usual.get(&class).and_then(|u| kind_of(u)).unwrap_or_else(|| d.default_surface.clone()), true)
                    }
                };
                let strip = gx::strip(l, width / 2.0, width / 2.0);
                let near_polys: Vec<geo::MultiPolygon> = match geo::BoundingRect::bounding_rect(&strip) {
                    Some(sb) => obstacles
                        .iter()
                        .filter(|(ob, _)| ob.min().x <= sb.max().x && ob.max().x >= sb.min().x && ob.min().y <= sb.max().y && ob.max().y >= sb.min().y)
                        .map(|(_, p)| geo::MultiPolygon(vec![(*p).clone()]))
                        .collect(),
                    None => vec![],
                };
                let part = if near_polys.is_empty() {
                    gx::clean(strip)
                } else {
                    let near_out = gx::union_all(&near_polys);
                    gx::clean(gx::minus(&strip, &near_out))
                };
                let part = geo::MultiPolygon(part.0.into_iter().filter(|p| p.unsigned_area() >= d.min_len * width).collect());
                let surface = (!part.0.is_empty()).then(|| (kind, part, w_inferred || s_inferred, c.source.clone()));
                Some(PathWork { step_data, surface, from_area: l_fa, width_median: l_wm, by_usual: l_bu })
            })
            .collect()
    };
    for pw in work.into_iter().flatten() {
        from_area += pw.from_area;
        width_median += pw.width_median;
        by_usual += pw.by_usual;
        if let Some((ci, l, width)) = pw.step_data {
            steps_out.push(steps_of(w, &d.steps, &claims[ci], &l, width, &rail_lines, &mut rails));
        }
        if let Some((kind, part, inf, src)) = pw.surface {
            w.surface(&kind, &part, None, inf, &src);
            drawn += 1;
        }
    }
    let (n_steps, n_rails) = (steps_out.len(), rails.len());
    w.map.steps = steps_out;
    w.map.barriers.extend(rails);
    w.ledger.observe("public paths drawn outside the streets and lots", drawn);
    w.ledger.observe("path widths read from the footway area they run in", from_area);
    w.ledger.infer("path widths from the place's median of their class", width_median);
    w.ledger.infer("path surfaces from the place's usual surface of their class", by_usual);
    w.ledger.observe("steps", n_steps);
    w.ledger.infer("handrails along steps (mapped ones kept, inferred ones where a code requires)", n_rails);
    pitches(w, &d.pitch);
    Ok(())
}

/// one flight: count stated, else from the terrain's rise; handrails mapped beside it, else by code
fn steps_of(w: &mut World, d: &StepsDef, c: &Claim, l: &[P], width: f64, rail_lines: &[Vec<P>], rails: &mut Vec<Barrier>) -> Steps {
    let mut inferred = vec![];
    let going_count = (gx::length(l) / d.going).round().max(1.0);
    let rise = w.map.terrain.as_ref().map(|t| t.at(gx::round_pt(l[l.len() - 1])) - t.at(gx::round_pt(l[0])));
    // going up: the line drawn upward
    let (line, rise) = match rise {
        Some(r) if r < 0.0 => (l.iter().rev().copied().collect::<Vec<P>>(), Some(-r)),
        r => (l.to_vec(), r),
    };
    let (count, riser) = match (c.f("step_count"), rise) {
        (Some(k), Some(r)) if k >= 1.0 && (d.riser_valid[0]..=d.riser_valid[1]).contains(&(r / k)) => (k, r / k),
        (Some(k), _) if k >= 1.0 => {
            inferred.push("riser".to_string());
            (k, d.riser)
        }
        (_, Some(r)) if r / d.riser >= 1.0 => {
            let k = (r / d.riser).round();
            inferred.push("count".to_string());
            (k, r / k)
        }
        _ => {
            inferred.push("count".to_string());
            inferred.push("riser".to_string());
            (going_count, d.riser)
        }
    };
    // handrails: a mapped one along a side, else by code
    let mut handrail = [false; 2];
    for (s, sg) in [(0, 1.0), (1, -1.0)] {
        let side: Vec<P> = line.windows(2).flat_map(|p| {
            let n = gx::mul(gx::perp(gx::norm(gx::sub(p[1], p[0]))), sg * width / 2.0);
            [gx::add(p[0], n), gx::add(p[1], n)]
        }).collect();
        handrail[s] = rail_lines.iter().any(|r| side.iter().any(|q| gx::line_dist(*q, r) <= d.reach));
    }
    let stated = c.s("handrail").map(|v| v != "no");
    if !handrail.iter().any(|x| *x) && (stated == Some(true) || (stated.is_none() && count * riser > d.rail_rise)) {
        handrail = if width > d.both_width { [true, true] } else { [false, true] };
        inferred.push("handrail".to_string());
        for (s, sg) in [(0, 1.0), (1, -1.0)] {
            if !handrail[s] {
                continue;
            }
            let side: Vec<P> = line.iter().enumerate().map(|(i, p)| {
                let t = if i + 1 < line.len() { gx::sub(line[i + 1], *p) } else { gx::sub(*p, line[i - 1]) };
                gx::add(*p, gx::mul(gx::perp(gx::norm(t)), sg * width / 2.0))
            }).collect();
            rails.push(Barrier { kind: "handrail".into(), material: "unknown".into(), line: gx::line_of(&side), height: d.rail_height, gates: vec![], lot: None, inferred: true, source: c.source.clone(), form: "handrail".into(), base: None, thickness: None, see_through: None, attr_src: BTreeMap::new(), filled_by: String::new(), ..Default::default() });
        }
    }
    Steps { line: gx::line_of(&line), width, count: count as u32, riser, handrail, source: c.source.clone(), inferred }
}

/// lines and equipment of pitches whose sport is stated
fn pitches(w: &mut World, d: &Pitch) {
    let (mut lined, mut equipped, mut unknown) = (0, 0, BTreeMap::<String, usize>::new());
    let claims: Vec<Claim> = w.facts.get(&d.kind).iter().filter(|c| matches(c.s("type"), &d.type_pat)).cloned().collect();
    for c in claims {
        let Some(a) = c.area() else { continue };
        let Some((ctr, axis, hl, hw)) = gx::obb(a) else { continue };
        if !w.in_bounds(ctr) {
            continue;
        }
        let sport_s = c.s("sport").unwrap_or("").to_string();
        let Some(sp) = sport_s.split(';').find_map(|s| d.sport.get(s)) else {
            if !sport_s.is_empty() {
                *unknown.entry(sport_s).or_default() += 1;
            }
            continue;
        };
        // the rulebook's field scaled to the outline (a smaller court keeps its proportions)
        let k = (hl * 2.0 / sp.size[0]).min(hw * 2.0 / sp.size[1]).min(1.0);
        let (l2, w2) = (sp.size[0] * k / 2.0, sp.size[1] * k / 2.0);
        let across = gx::perp(axis);
        let at = |u: f64, v: f64| gx::add(gx::add(ctr, gx::mul(axis, u)), gx::mul(across, v));
        let mut attrs = BTreeMap::new();
        attrs.insert("sport".to_string(), sport_s.clone());
        let mut lines: Vec<Vec<P>> = vec![vec![at(-l2, -w2), at(l2, -w2), at(l2, w2), at(-l2, w2), at(-l2, -w2)]];
        if sp.halfway {
            lines.push(vec![at(0.0, -w2), at(0.0, w2)]);
        }
        let ring = |cu: f64, r: f64, from: f64, to: f64| -> Vec<P> {
            (0..=d.sides).map(|i| {
                let t = from + (to - from) * i as f64 / d.sides as f64;
                at(cu + r * t.cos(), r * t.sin())
            }).collect()
        };
        use std::f64::consts::{FRAC_PI_2, PI, TAU};
        if sp.circle > 0.0 {
            lines.push(ring(0.0, sp.circle * k, 0.0, TAU));
        }
        for sg in [-1.0, 1.0] {
            let end = sg * l2;
            if sp.box_[0] > 0.0 {
                let (bd, bw) = (sp.box_[0] * k * -sg, sp.box_[1] * k / 2.0);
                lines.push(vec![at(end, -bw), at(end + bd, -bw), at(end + bd, bw), at(end, bw)]);
            }
            if sp.arc > 0.0 {
                let (from, to) = if sg < 0.0 { (-FRAC_PI_2, FRAC_PI_2) } else { (FRAC_PI_2, PI + FRAC_PI_2) };
                lines.push(ring(end, sp.arc * k, from, to));
            }
        }
        for l in lines {
            w.map.markings.push(Marking { kind: "pitch_line".into(), line: gx::line_of(&l), width: d.line_width, dash: [0.0, 0.0], color: "white".into(), inferred: true, filled_by: String::new(), attrs: attrs.clone() });
        }
        lined += 1;
        // equipment at the short ends unless a source maps some inside
        if sp.equipment.is_empty() || w.map.props.iter().any(|o| d.mapped.contains(&o.kind) && a.contains(&geo::Point(P { x: o.p[0], y: o.p[1] }))) {
            continue;
        }
        for sg in [-1.0, 1.0] {
            let p = at(sg * l2, 0.0);
            let face = gx::mul(axis, -sg);
            let mut pa = BTreeMap::new();
            pa.insert("sport".to_string(), sport_s.clone());
            w.map.props.push(Prop { kind: sp.equipment.clone(), p: gx::round_pt(p), height: sp.height, yaw: face.x.atan2(face.y), text: String::new(), source: c.source.clone(), inferred: true, attrs: pa, filled_by: String::new() });
        }
        equipped += 1;
    }
    w.ledger.infer("pitches lined from their stated sport's rulebook, scaled to the outline", lined);
    w.ledger.infer("pitches given their sport's goals or hoops at the short ends", equipped);
    if !unknown.is_empty() {
        w.ledger.gap("pitch lines", format!("sports with no rulebook field in path.pitch.sport: {unknown:?}"));
    }
}
