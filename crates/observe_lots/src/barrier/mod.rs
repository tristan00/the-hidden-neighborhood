//! Barriers: fences, walls and hedges, only where a source shows one. Mapped barrier lines (any
//! fact source) are drawn as mapped. Hedges are also seen in the canopy height: vegetation between
//! hedge and tree height running along a lot line. Fences are also seen in lidar as thin standing
//! lines off the carriageway, and along lot lines. No barrier is assumed.
//!
//! What each barrier is (kind), how it is built (form: picket, panel, chain-link, railing, wall,
//! railings on a plinth, hedge, ...), its material and height are fused per attribute: a source's
//! own words first (OSM barrier, fence_type, material, wall, height; a city layer's type text),
//! then the barrier's own lidar (height; foliage share of its returns: hedge; how much ground it
//! lets through: open or solid; a dense low band under sparse returns: a plinth under railings),
//! then the aerial imagery (vegetation along it: a hedge), then for height only the place's tagged
//! median or a default (inferred). A kind, form or material nothing states stays unknown and is
//! counted; there is no regional default.

use map::claims::matches;
use map::gx::{self, P};
use map::schema::{Barrier, BarrierBase};
use observe::world::World;
use anyhow::Result;
use geo::{Contains, Intersects};
use serde::Deserialize;
use std::collections::BTreeMap;

mod detect;
mod own;

use detect::{lidar_lines, lot_line_fences};
use own::{fuse, stated};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Kind {
    height: f64,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Hedge {
    canopy: String,
    band: String,
    vegetation_class: String,
    height: [f64; 2],
    /// a lot-line point has a hedge when such vegetation is this close
    reach: f64,
    /// no vegetation of tree height within this distance (a crown's tapering edge is not a hedge)
    clear: f64,
    sample: f64,
    min_len: f64,
}

/// each barrier's own lidar, measured across its line at samples along it
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Measure {
    raster: String,
    height_band: String,
    ground_band: String,
    mid_band: String,
    veg_band: String,
    profile: Vec<String>,
    profile_edges: Vec<f64>,
    sample: f64,
    reach: f64,
    stand: f64,
    top: f64,
    min_seen: f64,
    side: f64,
    veg_min: f64,
    open_min: f64,
    solid_max: f64,
    plinth_gap: f64,
    plinth_max: f64,
    upper: [f64; 2],
    max_thickness: f64,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Imagery {
    classes: Vec<String>,
    hedge_min: f64,
}

/// barriers seen in a lidar raster: thin lines of cells standing between fence heights over the
/// ground (thin: gone after an opening by one cell, which keeps cars, shrubs and roofs), long and
/// mostly straight, away from buildings and from mapped barriers
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Lidar {
    raster: String,
    band: String,
    /// band counting returns at fence height, and the count a cell needs
    mid_band: String,
    mid_min: f64,
    /// a cell over `roof_height` with a vegetation share under `veg_min` is roof; fence cells
    /// within `roof_gap` of a roof are its walls
    veg_band: String,
    veg_min: f64,
    roof_height: f64,
    roof_gap: f64,
    /// fence heights: the line's height is its cells' median surface height, capped at the top
    height: [f64; 2],
    /// a line traced end to end must make this length (m) ...
    min_len: f64,
    /// ... and its cells spread over it no wider than this on average (m; a blob's rim is wider)
    max_width: f64,
    /// lines this close to a building footprint (its rim) or to a mapped barrier are left out
    building_gap: f64,
    mapped_gap: f64,
    /// simplification tolerance of the traced line (m)
    simplify: f64,
}

/// fences along lot lines, seen in the lidar: returns at fence height along a lot line more often
/// than in the yards beside it. Each sample along a lot line is a hit when a return at fence height
/// (not under a crown) lies within `reach` across the line; the yards' rate is the same test `probe`
/// metres to either side, pooled over the place. A run of a lot line is a fence when its hits beat
/// that rate by `z` standard deviations over at least `min_len`.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct LotLidar {
    raster: String,
    mid_band: String,
    veg_band: String,
    veg_min: f64,
    height_band: String,
    height: [f64; 2],
    reach: f64,
    probe: f64,
    sample: f64,
    z: f64,
    min_len: f64,
    building_gap: f64,
    min_hits: f64,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Def {
    lidar: Lidar,
    lot_lidar: LotLidar,
    own_lidar: Measure,
    imagery: Imagery,
    kind: BTreeMap<String, Kind>,
    /// barrier types that may cross a carriageway (gates, bollards across a drive)
    on_road: String,
    /// pieces shorter than this (m) left after cutting at the carriageway are dropped
    clip_min: f64,
    /// barrier types drawn (others, like kerbs, belong to other concepts)
    types: String,
    /// the kind of a mapped barrier whose source states none
    untyped: String,
    /// a material or form nothing states
    unknown: String,
    lot_probe: f64,
    hedge: Hedge,
    height_valid: [f64; 2],
    form_words: Vec<(String, Vec<String>)>,
    form_attrs: Vec<String>,
    material_words: Vec<(String, Vec<String>)>,
    material_attrs: Vec<String>,
    form_material: BTreeMap<String, String>,
    kind_form: BTreeMap<String, String>,
    form_kind: BTreeMap<String, String>,
    wall_kinds: String,
    open_forms: String,
    plinth_height: f64,
}

/// a barrier while its attributes are fused: the map record (kind, form, material and base as far
/// as its source states them) and its height when its source or detector gave one
struct Draft {
    b: Barrier,
    height: Option<f64>,
}

fn draft(kind: &str, unknown: &str, line: &[P], lot: Option<usize>, source: &str) -> Barrier {
    Barrier {
        kind: kind.into(),
        material: unknown.into(),
        line: gx::line_of(line),
        height: 0.0,
        gates: vec![],
        lot,
        inferred: false,
        source: source.into(),
        form: unknown.into(),
        base: None,
        thickness: None,
        see_through: None,
        attr_src: BTreeMap::new(),
        filled_by: String::new(),
    }
}

/// tallies for the ledger
#[derive(Default)]
struct Tally {
    from: BTreeMap<String, usize>,
    conflicts: Vec<String>,
}

impl Tally {
    fn got(&mut self, b: &mut Barrier, attr: &str, src: &str, how: &str) {
        b.attr_src.insert(attr.into(), src.into());
        *self.from.entry(format!("barrier {attr} from {how}")).or_default() += 1;
    }
}

pub fn run(w: &mut World) -> Result<()> {
    let d: Def = w.def("barrier")?;
    for k in [&d.untyped].into_iter().chain(d.form_kind.values()).chain(d.kind_form.keys()) {
        anyhow::ensure!(d.kind.contains_key(k), "defs/concepts/barrier.toml: kind {k} has no [kind] height");
    }
    let mut out: Vec<Draft> = vec![];
    let lot_of = |w: &World, l: &[P]| -> Option<usize> {
        let m = gx::along(l, gx::length(l) / 2.0).0;
        // a barrier on a lot line belongs to the lot it bounds most: the one on its left at the middle
        let (_, t) = gx::along(l, gx::length(l) / 2.0);
        let probe = gx::add(m, gx::mul(gx::perp(t), d.lot_probe));
        w.lots.iter().position(|lot| lot.poly.contains(&geo::Point(probe))).or_else(|| w.lots.iter().position(|lot| lot.poly.contains(&geo::Point(gx::sub(m, gx::mul(gx::perp(t), d.lot_probe))))))
    };
    let (mut clipped, mut untyped) = (0, 0);
    for c in w.facts.get("barrier") {
        let Some(l) = c.line() else { continue };
        let ty = c.s("type").map(|t| t.to_lowercase());
        if ty.as_ref().is_some_and(|t| !matches(Some(t), &d.types)) || !geo::LineString::new(l.clone()).intersects(&w.bounds) {
            continue;
        }
        untyped += usize::from(ty.is_none());
        let kind = ty.clone().unwrap_or_else(|| d.untyped.clone());
        let height = c.f("height").filter(|h| *h >= d.height_valid[0] && *h <= d.height_valid[1]);
        let form = stated(c, &d.form_attrs, &d.form_words);
        let material = stated(c, &d.material_attrs, &d.material_words);
        // a wall a source also gives an open form: that form on a plinth of the wall's material
        let plinth = ty.is_some() && matches(Some(&kind), &d.wall_kinds) && form.as_ref().is_some_and(|(f, _)| matches(Some(f), &d.open_forms));
        // a mapped barrier never runs in the carriageway (gates across a drive aside): where the two
        // disagree beyond what the walls already narrowed, the road keeps its lanes
        let line = geo::LineString::new(l.clone());
        let pieces: Vec<Vec<P>> = if matches(Some(&kind), &d.on_road) || !w.net.carriage.intersects(&line) {
            vec![l.clone()]
        } else {
            let outside = geo::BooleanOps::clip(&w.net.carriage, &geo::MultiLineString::new(vec![line]), true);
            // the clip returns pieces segment by segment: rejoin those that meet
            let mut joined: Vec<Vec<P>> = vec![];
            for q in outside.0 {
                let q = q.0;
                match joined.last_mut() {
                    Some(last) if gx::dist(*last.last().unwrap(), q[0]) < gx::gd().eps_len => last.extend_from_slice(&q[1..]),
                    _ => joined.push(q),
                }
            }
            if joined.iter().map(|q| gx::length(q)).sum::<f64>() + d.clip_min < gx::length(l) {
                clipped += 1;
                w.ledger.conflicts.push(format!("{} from {} runs into the carriageway near ({:.0}, {:.0}): the part inside left out", kind, c.source, l[0].x, l[0].y));
            }
            joined.into_iter().filter(|q| q.len() >= 2 && gx::length(q) >= d.clip_min).collect()
        };
        for l in &pieces {
            let mut b = draft(&kind, &d.unknown, l, lot_of(w, l), &c.source);
            if ty.is_some() {
                b.attr_src.insert("kind".into(), c.source.clone());
            }
            if height.is_some() {
                b.attr_src.insert("height".into(), c.source.clone());
            }
            if let Some((f, _)) = &form {
                b.form = f.to_string();
                b.attr_src.insert("form".into(), c.source.clone());
            }
            if let Some((m, _)) = &material {
                if plinth {
                    b.base = Some(BarrierBase { height: f64::NAN, material: m.to_string() });
                } else {
                    b.material = m.to_string();
                    b.attr_src.insert("material".into(), c.source.clone());
                }
            }
            if plinth {
                let m = b.base.as_ref().map_or(d.unknown.clone(), |x| x.material.clone());
                b.base = Some(BarrierBase { height: f64::NAN, material: m });
                b.attr_src.insert("base".into(), c.source.clone());
            }
            out.push(Draft { b, height });
        }
    }
    w.ledger.observe("mapped barriers cut where they run into the carriageway", clipped);
    w.ledger.observe("mapped barrier lines whose source states no type", untyped);
    let mapped = out.len();
    let lines_of = |out: &[Draft]| -> Vec<Vec<P>> { out.iter().map(|dr| dr.b.line.iter().map(|q| P { x: q[0], y: q[1] }).collect()).collect() };
    // hedges along lot lines seen in the canopy height
    let mut hedges = 0;
    let canopy = w.raster(&d.hedge.canopy).cloned();
    if let (Some(r), Some(cov)) = (canopy, w.cover.clone()) {
        let band = r.band(&d.hedge.band).unwrap_or(0);
        let mapped_lines = lines_of(&out);
        let near_mapped = |p: P| mapped_lines.iter().any(|l| gx::line_dist(p, l) < d.hedge.reach);
        let hedge_at = |p: P| -> bool {
            let ok = |q: P| r.at(band, q).is_some_and(|h| (h as f64) >= d.hedge.height[0] && (h as f64) < d.hedge.height[1]) && cov.at(q).is_some_and(|c| c == d.hedge.vegetation_class || c == "tree");
            let k = (d.hedge.reach / r.pixel_m()).ceil() as i64;
            let found = (-k..=k).any(|dy| (-k..=k).any(|dx| ok(P { x: p.x + dx as f64 * r.pixel_m(), y: p.y + dy as f64 * r.pixel_m() })));
            // not the tapering edge of a tree crown: nothing of tree height close by
            let c = (d.hedge.clear / r.pixel_m()).ceil() as i64;
            found && !(-c..=c).any(|dy| (-c..=c).any(|dx| (dx * dx + dy * dy) as f64 * r.pixel_m().powi(2) <= d.hedge.clear.powi(2) && r.at(band, P { x: p.x + dx as f64 * r.pixel_m(), y: p.y + dy as f64 * r.pixel_m() }).is_some_and(|h| (h as f64) >= d.hedge.height[1])))
        };
        let mut done: Vec<(P, P)> = vec![];
        for li in 0..w.lots.len() {
            for poly in &w.lots[li].poly.0 {
                let ring = &poly.exterior().0;
                let mut cur: Vec<P> = vec![];
                let mut runs: Vec<Vec<P>> = vec![];
                for s in ring.windows(2) {
                    // each shared lot line once
                    if done.iter().any(|(a, b)| gx::dist(*a, s[1]) < gx::gd().eps_len.sqrt() && gx::dist(*b, s[0]) < gx::gd().eps_len.sqrt()) {
                        if cur.len() >= 2 {
                            runs.push(std::mem::take(&mut cur));
                        }
                        cur.clear();
                        continue;
                    }
                    done.push((s[0], s[1]));
                    let n = (gx::dist(s[0], s[1]) / d.hedge.sample).ceil().max(1.0) as usize;
                    for k in 0..n {
                        let (a, b) = (gx::lerp(s[0], s[1], k as f64 / n as f64), gx::lerp(s[0], s[1], (k + 1) as f64 / n as f64));
                        let m = gx::lerp(a, b, 0.5);
                        // vegetation over the carriageway is a crown over the road, not a hedge
                        if w.in_bounds(m) && hedge_at(m) && !near_mapped(m) && !w.net.carriage.contains(&geo::Point(m)) {
                            if cur.is_empty() {
                                cur.push(a);
                            }
                            cur.push(b);
                        } else if cur.len() >= 2 {
                            runs.push(std::mem::take(&mut cur));
                        } else {
                            cur.clear();
                        }
                    }
                }
                if cur.len() >= 2 {
                    runs.push(cur);
                }
                for run in runs.into_iter().filter(|r| gx::length(r) >= d.hedge.min_len) {
                    let h = run.iter().filter_map(|p| r.at(band, *p)).map(|x| x as f64).filter(|x| *x >= d.hedge.height[0]).fold(0.0, f64::max);
                    let mut b = draft("hedge", &d.unknown, &run, Some(li), &d.hedge.canopy);
                    b.attr_src.insert("kind".into(), d.hedge.canopy.clone());
                    if h > 0.0 {
                        b.attr_src.insert("height".into(), d.hedge.canopy.clone());
                    }
                    out.push(Draft { b, height: (h > 0.0).then_some(h) });
                    hedges += 1;
                }
            }
        }
    } else {
        w.ledger.gap("hedges from canopy height", "no canopy raster or aerial cover here");
    }
    // barriers seen in the lidar, where nothing mapped stands: along lot lines, then anywhere. What
    // they are (hedge, open or solid fence, railings on a plinth) is read from their own lidar below
    let blds = gx::union_all(&w.bld.iter().map(|b| b.poly.clone()).collect::<Vec<_>>());
    let taken = lines_of(&out);
    match lot_line_fences(w, &d.lot_lidar, &blds, &taken) {
        Some((lines, rate, samples)) => {
            let n = lines.len();
            for (line, h) in lines {
                let mid = gx::along(&line, gx::length(&line) / 2.0).0;
                let lot = w.lots.iter().position(|l| l.poly.contains(&geo::Point(mid)));
                let mut b = draft(&d.untyped, &d.unknown, &line, lot, &d.lot_lidar.raster);
                if h > 0.0 {
                    b.attr_src.insert("height".into(), d.lot_lidar.raster.clone());
                }
                out.push(Draft { b, height: (h > 0.0).then_some(h) });
            }
            w.ledger.observe("fences along lot lines seen in the lidar", n);
            w.ledger.param("barrier.lot_lidar.yard_rate", serde_json::json!(rate), true, samples);
        }
        None => w.ledger.gap("fences along lot lines from lidar", format!("no {} raster with bands {}, {}, {} here", d.lot_lidar.raster, d.lot_lidar.mid_band, d.lot_lidar.veg_band, d.lot_lidar.height_band)),
    }
    match lidar_lines(w, &d.lidar, &blds) {
        Some(lines) => {
            let before = lines_of(&out);
            let mut n = 0;
            for (line, h) in lines {
                let mid = gx::along(&line, gx::length(&line) / 2.0).0;
                if before.iter().any(|l| gx::line_dist(mid, l) < d.lidar.mapped_gap) {
                    continue;
                }
                let lot = w.lots.iter().position(|l| l.poly.contains(&geo::Point(mid)));
                let mut b = draft(&d.untyped, &d.unknown, &line, lot, &d.lidar.raster);
                b.attr_src.insert("height".into(), d.lidar.raster.clone());
                out.push(Draft { b, height: Some(h) });
                n += 1;
            }
            w.ledger.observe("fences seen in the lidar (thin standing lines)", n);
        }
        None => w.ledger.gap("fences from lidar", format!("no {} raster with band {} here", d.lidar.raster, d.lidar.band)),
    }
    w.ledger.observe("barriers from a mapped line", mapped);
    w.ledger.observe("hedges along lot lines seen in the canopy height", hedges);
    // every barrier's attributes, fused
    if w.raster(&d.own_lidar.raster).is_none_or(|r| r.band(&d.own_lidar.ground_band).is_none() || d.own_lidar.profile.iter().any(|b| r.band(b).is_none())) {
        w.ledger.gap("barrier form and height from each barrier's own lidar", format!("no {} raster with bands {}, {}, {} here", d.own_lidar.raster, d.own_lidar.ground_band, d.own_lidar.veg_band, d.own_lidar.profile.join(", ")));
    }
    if w.cover.is_none() {
        w.ledger.gap("hedges from imagery along barriers", "no aerial cover here");
    }
    let mut t = Tally::default();
    for dr in out.iter_mut() {
        fuse(w, &d, dr, &mut t);
    }
    let out: Vec<Barrier> = out.into_iter().map(|dr| dr.b).collect();
    for (k, n) in t.from {
        w.ledger.observe(&k, n);
    }
    w.ledger.infer("barrier heights from the place's median or the def (no source, not seen in the lidar)", out.iter().filter(|b| b.attr_src.get("height").is_some_and(|s| s == "place_median" || s == "default")).count());
    w.ledger.infer("plinth heights from the def (a source states the plinth, the lidar did not measure it)", out.iter().filter(|b| b.attr_src.get("base_height").is_some_and(|s| s == "default")).count());
    w.ledger.conflicts.extend(t.conflicts);
    let mut forms: BTreeMap<String, usize> = BTreeMap::new();
    for b in &out {
        *forms.entry(format!("barriers by form: {}{}", b.form, if b.base.is_some() { " on a plinth" } else { "" })).or_default() += 1;
    }
    for (k, n) in forms {
        w.ledger.observe(&k, n);
    }
    for (what, n) in [("kind", out.iter().filter(|b| b.kind == d.untyped).count()), ("form", out.iter().filter(|b| b.form == d.unknown).count()), ("material", out.iter().filter(|b| b.material == d.unknown).count())] {
        if n > 0 {
            w.ledger.gap(&format!("barrier {what}"), format!("{n} of {} barriers: no source states it and nothing measured tells it (left unknown)", out.len()));
        }
    }
    for (i, b) in out.iter().enumerate() {
        if let Some(l) = b.lot {
            w.lots[l].rec.barriers.push(i);
        }
    }
    w.map.barriers = out;
    Ok(())
}
