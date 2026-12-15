//! Barriers: fences, walls, hedges and retaining walls, only where a source shows one. Each
//! detector gives lines in its tier (`fusion.tiers`):
//! - mapped: barrier lines of any fact source, and barriers a source draws as polygons read as
//!   their centreline (`area`), with the colour, species and other words their source states;
//! - imagery: hedges along lot lines in the canopy height, hedges as narrow strips of hedge-high
//!   vegetation anywhere (`strips`), barrier marks a yard model draws on the imagery;
//! - lidar: fences along lot lines (`detect`), fence and hedge lines in the returns at fence height
//!   (`hough`), retaining walls where the ground steps (`steps`).
//!
//! The tiers are fused (`tiers`): a line seen again by a lower tier gives what it measured to the
//! line it repeats (an untagged mapped fence gets its lidar height) and is not drawn twice. A lidar
//! line whose own surface profile shows no barrier is dropped. Then each barrier's attributes are
//! fused (`own`): its source's words, its own lidar (height, foliage, see-through, plinth), the
//! imagery; a height nothing measured is the place's tagged median or the def's (inferred). A low
//! lidar barrier along a carriageway is a guard rail. Each barrier records the lot on either side.
//! No barrier is assumed.

use map::claims::matches;
use map::gx::{self, P};
use map::schema::{Barrier, BarrierBase};
use observe::world::World;
use anyhow::Result;
use geo::{Contains, Intersects};
use std::collections::BTreeMap;

pub(crate) mod def;
mod area;
mod detect;
mod hough;
mod own;
pub mod photos;
mod steps;
mod strips;
mod tiers;

use def::Def;

/// a barrier while its attributes are fused: the map record (kind, form, material and base as far
/// as its source states them), its height when its source or detector gave one, its tier, and what
/// its surface profile shows
pub(crate) struct Draft {
    pub b: Barrier,
    pub height: Option<f64>,
    pub tier: usize,
    pub prof: Option<(&'static str, f64)>,
}

impl Draft {
    fn new(b: Barrier, height: Option<f64>, tier: usize) -> Self {
        Draft { b, height, tier, prof: None }
    }
}

fn draft(kind: &str, unknown: &str, line: &[P], source: &str) -> Barrier {
    Barrier { kind: kind.into(), material: unknown.into(), line: gx::line_of(line), source: source.into(), form: unknown.into(), ..Default::default() }
}

/// tallies for the ledger
#[derive(Default)]
pub(crate) struct Tally {
    from: BTreeMap<String, usize>,
    conflicts: Vec<String>,
}

impl Tally {
    fn got(&mut self, b: &mut Barrier, attr: &str, src: &str, how: &str) {
        b.attr_src.insert(attr.into(), src.into());
        *self.from.entry(format!("barrier {attr} from {how}")).or_default() += 1;
    }
}

fn tier(d: &Def, name: &str) -> Result<usize> {
    d.fusion.tiers.iter().position(|t| t == name).ok_or_else(|| anyhow::anyhow!("defs/concepts/barrier.toml: no tier {name} in fusion.tiers"))
}

fn pts(b: &Barrier) -> Vec<P> {
    b.line.iter().map(|q| P { x: q[0], y: q[1] }).collect()
}

/// the lot to each side of a line at its middle: (left, right)
fn sides(w: &World, l: &[P], probe: f64) -> (Option<usize>, Option<usize>) {
    let (m, t) = gx::along(l, gx::length(l) / 2.0);
    let at = |s: f64| {
        let q = gx::add(m, gx::mul(gx::perp(t), s * probe));
        w.lots.iter().position(|lot| lot.poly.contains(&geo::Point(q)))
    };
    (at(1.0), at(-1.0))
}

/// mapped barriers: lines as drawn (cut where they run into the carriageway), polygons as their
/// centrelines
fn mapped(w: &mut World, d: &Def, t0: usize) -> Vec<Draft> {
    let mut out = vec![];
    let (mut clipped, mut untyped, mut areas, mut bad) = (0, 0, 0, vec![]);
    for c in w.facts.get("barrier").to_vec() {
        let ty = c.s("type").map(|t| t.to_lowercase());
        if ty.as_ref().is_some_and(|t| !matches(Some(t), &d.types)) {
            continue;
        }
        let (l, thickness): (Vec<P>, Option<f64>) = match (c.line(), c.area()) {
            (Some(l), _) => (l.clone(), None),
            (None, Some(a)) if a.intersects(&w.bounds) => match area::centreline(&d.areas, a, d.own_lidar.max_thickness) {
                Ok(Some((l, th))) => {
                    areas += 1;
                    (l, Some(th))
                }
                Ok(None) => continue,
                Err(e) => {
                    bad.push(format!("{} {}: {e}", c.source, c.fid));
                    continue;
                }
            },
            _ => continue,
        };
        if !geo::LineString::new(l.clone()).intersects(&w.bounds) {
            continue;
        }
        untyped += usize::from(ty.is_none());
        let kind = ty.clone().unwrap_or_else(|| d.untyped.clone());
        let height = c.f("height").filter(|h| *h >= d.height_valid[0] && *h <= d.height_valid[1]);
        let form = own::stated(&c, &d.form_attrs, &d.form_words);
        let material = own::stated(&c, &d.material_attrs, &d.material_words);
        let colour = c.s("colour").and_then(map::colour::parse).map(|x| x.to_vec()).unwrap_or_default();
        // a wall a source also gives an open form: that form on a plinth of the wall's material
        let plinth = ty.is_some() && matches(Some(&kind), &d.wall_kinds) && form.as_ref().is_some_and(|(f, _)| matches(Some(f), &d.open_forms));
        // a mapped barrier never runs in the carriageway (gates across a drive aside)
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
            if joined.iter().map(|q| gx::length(q)).sum::<f64>() + d.clip_min < gx::length(&l) {
                clipped += 1;
                w.ledger.conflicts.push(format!("{} from {} runs into the carriageway near ({:.0}, {:.0}): the part inside left out", kind, c.source, l[0].x, l[0].y));
            }
            joined.into_iter().filter(|q| q.len() >= 2 && gx::length(q) >= d.clip_min).collect()
        };
        for l in &pieces {
            let mut b = draft(&kind, &d.unknown, l, &c.source);
            b.thickness = thickness;
            if ty.is_some() {
                // a type the barrier model gave (sources::trained `type:inferred`) is inferred
                let by_model = c.attrs.get("type:inferred").and_then(|v| v.as_str());
                b.attr_src.insert("kind".into(), by_model.map(String::from).unwrap_or_else(|| c.source.clone()));
                b.inferred |= by_model.is_some();
            }
            if height.is_some() {
                b.attr_src.insert("height".into(), c.source.clone());
            }
            if !colour.is_empty() {
                b.colour = colour.clone();
                b.attr_src.insert("colour".into(), c.source.clone());
            }
            for a in &d.keep_attrs {
                if let Some(v) = c.s(a) {
                    b.attrs.insert(a.clone(), v.to_string());
                }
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
            out.push(Draft::new(b, height, t0));
        }
    }
    w.ledger.observe("mapped barriers cut where they run into the carriageway", clipped);
    w.ledger.observe("mapped barrier lines whose source states no type", untyped);
    w.ledger.observe("barriers a source draws as polygons, read as their centreline", areas);
    for e in bad {
        w.ledger.conflicts.push(e);
    }
    out
}

pub fn run(w: &mut World) -> Result<()> {
    let d: Def = w.def("barrier")?;
    for k in [&d.untyped, &d.retaining_kind, &d.guard_rail.kind].into_iter().chain(d.form_kind.values()).chain(d.kind_form.keys()) {
        anyhow::ensure!(d.kind.contains_key(k), "defs/concepts/barrier.toml: kind {k} has no [kind] height");
    }
    let (t_map, t_img, t_lid) = (tier(&d, "mapped")?, tier(&d, "imagery")?, tier(&d, "lidar")?);
    let mut out: Vec<Draft> = mapped(w, &d, t_map);
    let n_mapped = out.len();
    let taken: Vec<Vec<P>> = out.iter().map(|dr| pts(&dr.b)).collect();
    let blds = gx::union_all(&w.bld.iter().map(|b| b.poly.clone()).collect::<Vec<_>>());
    let walls: Vec<Vec<P>> = w.bld.iter().flat_map(|b| b.poly.0.iter().map(|p| p.exterior().0.clone())).collect();
    // run the five independent read-only detectors in parallel, then assemble in deterministic tier order
    let ((lot_hedges, strip_hedges), ((lot_fences, hough_res), step_res)) = rayon::join(
        || {
            rayon::join(
                || strips::along_lots(w, &d.hedge, &taken),
                || {
                    let keep_out = gx::union_all(&[blds.clone(), w.net.carriage.clone()]);
                    strips::strips(w, &d.strip, &keep_out)
                },
            )
        },
        || {
            rayon::join(
                || {
                    rayon::join(
                        || detect::lot_line_fences(w, &d.lot_lidar, &blds, &[]),
                        || {
                            let near_bld = lookup(w, d.mask_cell, &gx::union_all(&[geo::Buffer::buffer(&blds, d.lines.building_gap), w.net.carriage.clone()]));
                            hough::lidar_lines(w, &d.lines, &near_bld, &walls)
                        },
                    )
                },
                || {
                    let step_block = lookup(w, d.mask_cell, &geo::Buffer::buffer(&blds, d.steps.building_gap));
                    steps::retaining_walls(w, &d.steps, &step_block)
                },
            )
        },
    );
    // imagery: hedges along lot lines, hedge strips anywhere, a yard model's marks
    match lot_hedges {
        Some(v) => {
            w.ledger.observe("hedges along lot lines seen in the canopy height", v.len());
            for (line, h, _) in v {
                let mut b = draft("hedge", &d.unknown, &line, &d.hedge.canopy);
                b.attr_src.insert("kind".into(), d.hedge.canopy.clone());
                if h > 0.0 {
                    b.attr_src.insert("height".into(), d.hedge.canopy.clone());
                }
                out.push(Draft::new(b, (h > 0.0).then_some(h), t_img));
            }
        }
        None => w.ledger.gap("hedges from canopy height", "no canopy raster or aerial cover here"),
    }
    match strip_hedges {
        Some(v) => {
            w.ledger.observe("hedges from narrow strips of hedge-high vegetation", v.len());
            for (line, h, _) in v {
                let src = d.strip.canopy.iter().map(|(r, _)| r.as_str()).find(|r| w.raster(r).is_some()).unwrap_or_default().to_string();
                let mut b = draft("hedge", &d.unknown, &line, "aerial_cover");
                b.attr_src.insert("kind".into(), "aerial_cover".into());
                b.attr_src.insert("height".into(), src);
                out.push(Draft::new(b, (h > 0.0).then_some(h), t_img));
            }
        }
        None => w.ledger.gap("hedges from vegetation strips", "no surface height raster (defs/concepts/barrier.toml strip.canopy) or no aerial cover here"),
    }
    // lidar: fences along lot lines, fence and hedge lines anywhere, ground steps
    match lot_fences {
        Some((lines, rate, samples)) => {
            w.ledger.observe("fences along lot lines seen in the lidar", lines.len());
            w.ledger.param("barrier.lot_lidar.yard_rate", serde_json::json!(rate), true, samples);
            for (line, h) in lines {
                let mut b = draft(&d.untyped, &d.unknown, &line, &d.lot_lidar.raster);
                if h > 0.0 {
                    b.attr_src.insert("height".into(), d.lot_lidar.raster.clone());
                }
                out.push(Draft::new(b, (h > 0.0).then_some(h), t_lid));
            }
        }
        None => w.ledger.gap("fences along lot lines from lidar", format!("no {} raster with bands {}, {}, {} here", d.lot_lidar.raster, d.lot_lidar.mid_band, d.lot_lidar.veg_band, d.lot_lidar.height_band)),
    }
    // the Hough lines are found anywhere: each is checked against its own surface profile below
    let hough_from = out.len();
    match hough_res {
        Some(segs) => {
            let (nf, nh) = (segs.iter().filter(|s| !s.hedge).count(), segs.iter().filter(|s| s.hedge).count());
            w.ledger.observe("fence lines found in the lidar's returns at fence height", nf);
            w.ledger.observe("hedge lines found in the lidar's returns at fence height", nh);
            for s in segs {
                let kind = if s.hedge { "hedge" } else { d.untyped.as_str() };
                let mut b = draft(kind, &d.unknown, &[s.a, s.b], &d.lines.raster);
                b.attr_src.insert("height".into(), d.lines.raster.clone());
                if s.hedge {
                    b.attr_src.insert("kind".into(), d.lines.raster.clone());
                }
                out.push(Draft::new(b, Some(s.height), t_lid));
            }
        }
        None => w.ledger.gap("fences from lidar", format!("no {} raster with bands {}, {}, {}, {}, {} here", d.lines.raster, d.lines.mid_band, d.lines.height_band, d.lines.veg_band, d.lines.multi_band, d.lines.density_band)),
    }
    let hough_to = out.len();
    match step_res {
        Ok(v) => {
            w.ledger.observe("retaining walls where the lidar's ground steps", v.len());
            for s in v {
                let mut b = draft(&d.retaining_kind, &d.unknown, &s.line, &d.steps.raster);
                b.attr_src.insert("kind".into(), d.steps.raster.clone());
                b.attr_src.insert("height".into(), d.steps.raster.clone());
                b.attrs.insert("high_side".into(), if s.high_left { "left" } else { "right" }.into());
                out.push(Draft::new(b, Some(s.height), t_lid));
            }
        }
        Err(e) => w.ledger.gap("retaining walls from the lidar's ground", e),
    }
    // each line's own surface profile (its form where nothing else tells it); a Hough line with no
    // ridge there is no barrier (the lot-line detector has its own test against the yard rate)
    let mut no_ridge = 0;
    {
        use rayon::prelude::*;
        out.par_iter_mut().for_each(|dr| {
            dr.prof = own::profile(w, &d.profile, &pts(&dr.b));
        });
    }
    let mut k = 0;
    out.retain(|dr| {
        let hough = (hough_from..hough_to).contains(&k);
        k += 1;
        let keep = !hough || dr.prof.is_none_or(|p| p.0 != "none");
        no_ridge += usize::from(!keep);
        keep
    });
    w.ledger.observe("lidar Hough lines dropped: their surface profile shows no barrier", no_ridge);
    let n_all = out.len();
    let (out, given, dropped) = tiers::fuse(out, &d.fusion, &d.unknown, &d.untyped);
    for (a, n) in given {
        w.ledger.observe(&format!("barrier {a} given by the same barrier seen in a lower tier"), n);
    }
    w.ledger.observe("barrier lines left out as seen again along a barrier already drawn", dropped);
    w.ledger.observe("barrier lines from every detector before fusion", n_all);
    w.ledger.observe("barriers from a mapped line or polygon", n_mapped);
    // every barrier's attributes, fused
    if w.raster(&d.own_lidar.raster).is_none_or(|r| r.band(&d.own_lidar.ground_band).is_none() || d.own_lidar.profile.iter().any(|b| r.band(b).is_none())) {
        w.ledger.gap("barrier form and height from each barrier's own lidar", format!("no {} raster with bands {}, {}, {} here", d.own_lidar.raster, d.own_lidar.ground_band, d.own_lidar.veg_band, d.own_lidar.profile.join(", ")));
    }
    if w.cover.is_none() {
        w.ledger.gap("hedges from imagery along barriers", "no aerial cover here");
    }
    let mut t = Tally::default();
    let mut out = out;
    for dr in out.iter_mut() {
        own::attributes(w, &d, dr, &mut t);
    }
    let rails = guard_rails(w, &d, &mut out, t_lid);
    w.ledger.observe("guard rails: low lidar barriers along a carriageway", rails);
    let mut out: Vec<Barrier> = out.into_iter().map(|dr| dr.b).collect();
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
    // the lots either side: the barrier's own (left at its middle, else right) and its neighbour
    let mut shared = 0;
    for (i, b) in out.iter_mut().enumerate() {
        let (l, r) = sides(w, &pts(b), d.lot_probe);
        b.lot = l.or(r);
        b.neighbour = r.filter(|_| l.is_some()).filter(|x| Some(*x) != l);
        for x in [b.lot, b.neighbour].into_iter().flatten() {
            w.lots[x].rec.barriers.push(i);
        }
        shared += usize::from(b.neighbour.is_some());
    }
    w.ledger.observe("barriers between two lots (both recorded)", shared);
    w.map.barriers = out;
    Ok(())
}

/// lidar barriers low enough to be guard rails and running along a carriageway's edge (STR212):
/// typed guard rail; the count
/// a test of points against an area, rasterised once over the map (a point-in-polygon test per
/// raster cell against every building is too slow)
fn lookup(w: &World, cell: f64, m: &geo::MultiPolygon) -> impl Fn(P) -> bool + Sync {
    let n = (2.0 * w.half / cell).ceil() as usize;
    let mut k = map::grid::Mask::empty(n, n, -w.half, -w.half, cell);
    k.fill(m, true);
    move |p: P| {
        let (i, j) = (((p.x - k.x0) / k.cell).floor(), ((p.y - k.y0) / k.cell).floor());
        i >= 0.0 && j >= 0.0 && (i as usize) < k.nx && (j as usize) < k.ny && k.v[j as usize * k.nx + i as usize]
    }
}

fn guard_rails(w: &World, d: &Def, out: &mut [Draft], t_lid: usize) -> usize {
    let g = &d.guard_rail;
    let mut idx = gx::SegIndex::new();
    let mut dirs = vec![];
    for p in &w.net.carriage.0 {
        for s in p.exterior().0.windows(2) {
            idx.add(s[0], s[1], dirs.len());
            dirs.push(gx::norm(gx::sub(s[1], s[0])));
        }
    }
    let mut n = 0;
    for dr in out.iter_mut().filter(|dr| dr.tier == t_lid && dr.b.kind != d.retaining_kind) {
        if !(dr.b.height >= g.height[0] && dr.b.height <= g.height[1]) {
            continue;
        }
        let l = pts(&dr.b);
        let ss = own::samples(&l, d.own_lidar.sample);
        let along = ss.iter().filter(|(p, nrm)| idx.near(*p, g.reach).is_some_and(|(_, _, k)| gx::dot(gx::perp(*nrm), dirs[k]).abs() >= g.cos)).count();
        if !ss.is_empty() && along as f64 >= g.share * ss.len() as f64 {
            dr.b.kind = g.kind.clone();
            dr.b.form = g.kind.clone();
            let src = dr.b.source.clone();
            dr.b.attr_src.insert("kind".into(), src);
            if let Some(m) = d.form_material.get(&g.kind) {
                dr.b.material = m.clone();
            }
            n += 1;
        }
    }
    n
}
