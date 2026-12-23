use map::area::ObservedBarrier;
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
mod steps;
mod strips;
mod tiers;

use def::Def;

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

#[derive(Default)]
pub(crate) struct Tally {
    from: BTreeMap<String, usize>,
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

fn sides(w: &World, l: &[P], probe: f64) -> (Option<usize>, Option<usize>) {
    let (m, t) = gx::along(l, gx::length(l) / 2.0);
    let at = |s: f64| {
        let q = gx::add(m, gx::mul(gx::perp(t), s * probe));
        w.lots.iter().position(|lot| lot.poly.contains(&geo::Point(q)))
    };
    (at(1.0), at(-1.0))
}

fn street_blocks(w: &World) -> geo::MultiPolygon {
    let strips: Vec<geo::MultiPolygon> = w
        .facts
        .get("path")
        .iter()
        .filter(|c| !["bridge", "tunnel", "indoor"].iter().any(|k| c.s(k).is_some_and(|v| !v.eq_ignore_ascii_case("no"))))
        .filter_map(|c| c.line().map(|l| gx::strip(l, 0.9, 0.9)))
        .collect();
    let mut parts = vec![w.net.carriage.clone()];
    parts.extend(strips);
    gx::union_all(&parts)
}

fn mapped(w: &mut World, d: &Def, t0: usize, blds: &geo::MultiPolygon) -> Vec<Draft> {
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
        let plinth = ty.is_some() && matches(Some(&kind), &d.wall_kinds) && form.as_ref().is_some_and(|(f, _)| matches(Some(f), &d.open_forms));
        let line = geo::LineString::new(l.clone());
        let road_blocker = &w.net.carriage;
        let blocker = if blds.0.is_empty() {
            road_blocker.clone()
        } else if road_blocker.0.is_empty() {
            blds.clone()
        } else {
            gx::union_all(&[road_blocker.clone(), blds.clone()])
        };
        let pieces: Vec<Vec<P>> = if (matches(Some(&kind), &d.on_road) && !blds.intersects(&line)) || !blocker.intersects(&line) {
            vec![l.clone()]
        } else {
            let cut_mask = if matches(Some(&kind), &d.on_road) { blds } else { &blocker };
            let outside = geo::BooleanOps::clip(cut_mask, &geo::MultiLineString::new(vec![line]), true);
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
                let what = if matches(Some(&kind), &d.on_road) || (blds.intersects(&geo::LineString::new(l.clone())) && !road_blocker.intersects(&geo::LineString::new(l.clone()))) { "a building footprint" } else { "the carriageway or a building" };
                w.ledger.conflicts.push(format!("{} from {} runs into {} near ({:.0}, {:.0}): the part inside left out", kind, c.source, what, l[0].x, l[0].y));
            }
            joined.into_iter().filter(|q| q.len() >= 2 && gx::length(q) >= d.clip_min).collect()
        };
        for l in &pieces {
            let mut b = draft(&kind, &d.unknown, l, &c.source);
            b.thickness = thickness;
            if ty.is_some() {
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
    let sw = map::street::StreetWidths::load()?;
    for k in [&d.untyped, &d.retaining_kind, &d.guard_rail.kind].into_iter().chain(d.form_kind.values()).chain(d.kind_form.keys()) {
        anyhow::ensure!(d.kind.contains_key(k), "defs/concepts/barrier.toml: kind {k} has no [kind] height");
    }
    let (t_map, t_img, t_lid) = (tier(&d, "mapped")?, tier(&d, "imagery")?, tier(&d, "lidar")?);
    let bp: def::BarrierPhotos = map::defs::load("concepts/barrier_photos")?;
    let block_walls = street_blocks(w);
    let blds = gx::union_all(&w.bld.iter().map(|b| b.poly.clone()).collect::<Vec<_>>());
    let mut out: Vec<Draft> = mapped(w, &d, t_map, &blds);
    let n_mapped = out.len();
    let taken: Vec<Vec<P>> = out.iter().map(|dr| pts(&dr.b)).collect();
    let water = gx::union_all(&w.area.water.iter().map(|wa| gx::poly_of(&wa.rings)).collect::<Vec<_>>());
    let drives = gx::union_all(&w.lots.iter().filter_map(|l| l.drive.clone()).chain(w.paved.iter().cloned()).collect::<Vec<_>>());
    let blocked = gx::union_all(&[w.net.outer.clone(), drives, water.clone()]);
    let keep_out = gx::union_all(&[blds.clone(), blocked.clone()]);
    let walls: Vec<Vec<P>> = w.bld.iter().flat_map(|b| b.poly.0.iter().map(|p| p.exterior().0.clone())).collect();
    let ((lot_hedges, strip_hedges), ((lot_fences, hough_res), step_res)) = rayon::join(
        || {
            rayon::join(
                || strips::along_lots(w, &d.hedge, &taken, &blocked),
                || strips::strips(w, &d.strip, &keep_out),
            )
        },
        || {
            rayon::join(
                || {
                    rayon::join(
                        || detect::lot_line_fences(w, &d.lot_lidar, &sw, &blds, &blocked),
                        || {
                            let near_bld = lookup(w, d.mask_cell, &gx::union_all(&[geo::Buffer::buffer(&blds, d.lines.building_gap), blocked.clone()]));
                            hough::lidar_lines(w, &d.lines, &near_bld, &walls)
                        },
                    )
                },
                || {
                    let step_block = lookup(w, d.mask_cell, &gx::union_all(&[geo::Buffer::buffer(&blds, d.steps.building_gap), w.net.outer.clone(), block_walls.clone(), water.clone()]));
                    steps::retaining_walls(w, &d.steps, &step_block)
                },
            )
        },
    );
    match lot_hedges {
        Some(v) => {
            w.ledger.observe("hedges along lot lines seen in the canopy height", v.len());
            for (line, h) in v {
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
            for (line, h) in v {
                let src = d.strip.canopy.iter().map(|(r, _)| r.as_str()).find(|r| w.raster(r).is_some()).unwrap_or_default().to_string();
                let mut b = draft("hedge", &d.unknown, &line, "aerial_cover");
                b.attr_src.insert("kind".into(), "aerial_cover".into());
                b.attr_src.insert("height".into(), src);
                out.push(Draft::new(b, (h > 0.0).then_some(h), t_img));
            }
        }
        None => w.ledger.gap("hedges from vegetation strips", "no surface height raster (defs/concepts/barrier.toml strip.canopy) or no aerial cover here"),
    }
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
    if w.raster(&d.lot_lidar.raster).is_none() {
        let photo_fronts = detect::frontage_from_photos(w, &bp, &keep_out, d.lot_lidar.min_len);
        w.ledger.observe("frontage barriers evidenced by street photos", photo_fronts.len());
        for (line, kind, src, col) in photo_fronts {
            let mut b = draft(&kind, &d.unknown, &line, &src);
            b.attr_src.insert("kind".into(), src.clone());
            if col.len() == 3 {
                b.colour = col;
                b.attr_src.insert("colour".into(), src);
            }
            out.push(Draft::new(b, None, t_lid));
        }
    }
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
    if w.raster(&d.own_lidar.raster).is_none_or(|r| r.band(&d.own_lidar.ground_band).is_none() || d.own_lidar.profile.iter().any(|b| r.band(b).is_none())) {
        w.ledger.gap("barrier form and height from each barrier's own lidar", format!("no {} raster with bands {}, {}, {} here", d.own_lidar.raster, d.own_lidar.ground_band, d.own_lidar.veg_band, d.own_lidar.profile.join(", ")));
    }
    if w.cover.is_none() {
        w.ledger.gap("hedges from imagery along barriers", "no aerial cover here");
    }
    let mut t = Tally::default();
    let mut out = out;
    let bld_boxes = gx::PolyBoxes::of(&blds);
    for dr in out.iter_mut() {
        own::attributes(w, &d, dr, &mut t);
        if dr.b.colour.is_empty() {
            let line = pts(&dr.b);
            let is_hedge = dr.b.kind == "hedge" || dr.b.form == "hedge";
            if let Some((src, col)) = own::photo_colour(w, &bp, &line, &dr.b.kind) {
                dr.b.colour = col;
                t.got(&mut dr.b, "colour", &src, "street photos");
            } else if is_hedge {
                if let Some(col) = own::hedge_ortho_colour(w, &bld_boxes, &line, d.own_lidar.sample) {
                    dr.b.colour = col;
                    t.got(&mut dr.b, "colour", "ortho", "ortho");
                }
            }
        }
    }
    let rails = guard_rails(w, &d, &sw, &mut out, t_lid, &blds, &water);
    w.ledger.observe("guard rails: low lidar barriers along a carriageway", rails);
    let out: Vec<Barrier> = out.into_iter().map(|dr| dr.b).collect();
    for (k, n) in t.from {
        w.ledger.observe(&k, n);
    }
    for (what, n) in [("kind", out.iter().filter(|b| b.kind == d.untyped).count()), ("form", out.iter().filter(|b| b.form == d.unknown).count()), ("material", out.iter().filter(|b| b.material == d.unknown).count()), ("colour", out.iter().filter(|b| b.colour.len() != 3).count()), ("height", out.iter().filter(|b| !b.height.is_finite()).count())] {
        if n > 0 {
            w.ledger.gap(&format!("barrier {what}"), format!("{n} of {} barriers: no source states it and nothing measured tells it (left unknown)", out.len()));
        }
    }
    let mut shared = 0;
    let mut obs: Vec<ObservedBarrier> = Vec::with_capacity(out.len());
    for b in out {
        let (l, r) = sides(w, &pts(&b), d.lot_probe);
        if r.filter(|_| l.is_some()).filter(|x| Some(*x) != l).is_some() {
            shared += 1;
        }
        let colour = (b.colour.len() == 3).then(|| [b.colour[0], b.colour[1], b.colour[2]]);
        obs.push(ObservedBarrier {
            kind: b.kind,
            material: (b.material != d.unknown).then_some(b.material),
            line: b.line,
            height: b.height.is_finite().then_some(b.height),
            gates: vec![],
            holes: b.holes,
            lot: l.or(r),
            source: b.source,
            form: (b.form != d.unknown).then_some(b.form),
            base: b.base,
            thickness: b.thickness,
            see_through: b.see_through,
            colour,
            attr_sources: b.attr_src,
            attrs: b.attrs,
        });
    }
    w.ledger.observe("barriers between two lots (both observed)", shared);
    w.area.barriers = obs;
    Ok(())
}

fn lookup(w: &World, cell: f64, m: &geo::MultiPolygon) -> impl Fn(P) -> bool + Sync {
    let n = (2.0 * w.half / cell).ceil() as usize;
    let mut k = map::grid::Mask::empty(n, n, -w.half, -w.half, cell);
    k.fill(m, true);
    move |p: P| {
        let (i, j) = (((p.x - k.x0) / k.cell).floor(), ((p.y - k.y0) / k.cell).floor());
        i >= 0.0 && j >= 0.0 && (i as usize) < k.nx && (j as usize) < k.ny && k.v[j as usize * k.nx + i as usize]
    }
}

fn ground_at(w: &World, lidar: Option<(&map::raster::Raster, usize)>, p: P) -> Option<f64> {
    let datum = w.area.terrain.as_ref().map(|t| t.datum).unwrap_or(0.0);
    if let Some((r, b)) = lidar {
        if let Some(v) = r.at(b, p).filter(|v| v.is_finite()) {
            return Some(v as f64 - datum);
        }
    }
    w.area.terrain.as_ref().and_then(|t| t.at([p.x, p.y]))
}

fn guard_rails(w: &World, d: &Def, sw: &map::street::StreetWidths, out: &mut Vec<Draft>, t_lid: usize, blds: &geo::MultiPolygon, water: &geo::MultiPolygon) -> usize {
    let g = &d.guard_rail;
    let edge_hw = |e: &observe::world::Edge, side: usize| -> f64 {
        e.hw[side].or(e.hw[1 - side]).unwrap_or_else(|| {
            let st = &w.area.streets[e.street];
            sw.half_and_verge(&st.class, None, st.lanes.map(|l| l as f64)).0
        })
    };
    let arterial = gx::union_all(
        &w.net
            .edges
            .iter()
            .filter(|e| matches!(w.area.streets[e.street].class.as_str(), "motorway" | "trunk" | "primary" | "secondary" | "tertiary" | "unclassified" | "motorway_link" | "trunk_link" | "primary_link" | "secondary_link"))
            .map(|e| gx::strip(&e.pts, edge_hw(e, 0), edge_hw(e, 1)))
            .collect::<Vec<_>>(),
    );
    let mut n = 0;
    if !arterial.0.is_empty() {
        let mut idx = gx::SegIndex::new();
        let mut dirs = vec![];
        for p in &arterial.0 {
            for s in p.exterior().0.windows(2) {
                idx.add(s[0], s[1], dirs.len());
                dirs.push(gx::norm(gx::sub(s[1], s[0])));
            }
        }
        for dr in out.iter_mut().filter(|dr| dr.tier == t_lid && dr.b.kind != d.retaining_kind && dr.b.kind != "hedge") {
            if !(dr.b.height >= g.height[0] && dr.b.height <= g.height[1]) {
                continue;
            }
            if dr.b.thickness.is_some_and(|t| t > g.max_width + 0.15) {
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
    }
    let Some(lr) = w.raster(&d.own_lidar.raster) else {
        return n;
    };
    let Some(hb) = lr.band(&d.own_lidar.height_band) else {
        return n;
    };
    let ground_r = lr.band("dtm").map(|b| (lr, b));
    let veg_b = if w.lidar_veg_trusted { lr.band(&d.own_lidar.veg_band) } else { None };
    let pm = lr.pixel_m();
    let max_w = g.max_width + pm.min(0.25);
    let mut existing = gx::SegIndex::new();
    for (bi, dr) in out.iter().enumerate() {
        existing.add_line(&pts(&dr.b), bi);
    }
    let bld_boxes = gx::PolyBoxes::of(blds);
    let water_boxes = gx::PolyBoxes::of(water);
    let mut added: Vec<Draft> = vec![];
    for e in &w.net.edges {
        let cls = w.area.streets[e.street].class.as_str();
        let high_road = matches!(cls, "motorway" | "trunk" | "primary" | "secondary" | "motorway_link" | "trunk_link" | "primary_link" | "secondary_link");
        if !high_road || e.pts.len() < 2 {
            continue;
        }
        let len = gx::length(&e.pts);
        if len < g.min_len {
            continue;
        }
        let k_samples = (len / g.sample).ceil().max(1.0) as usize;
        for side in 0..2 {
            let hw_s = edge_hw(e, side);
            let sgn = if side == 0 { 1.0 } else { -1.0 };
            let mut run: Vec<(P, f64, f64)> = vec![];
            let mut risk_n = 0usize;
            let mut strip_n = 0usize;
            let flush = |run: &mut Vec<(P, f64, f64)>, risk_n: &mut usize, strip_n: &mut usize, added: &mut Vec<Draft>, existing: &mut gx::SegIndex, count: &mut usize| {
                if run.len() >= 2 && *risk_n > 0 && (*strip_n as f64 / *risk_n as f64) >= g.strip_share {
                    let line: Vec<P> = run.iter().map(|x| x.0).collect();
                    if gx::length(&line) >= g.min_len {
                        let mut hs: Vec<f64> = run.iter().map(|x| x.1).collect();
                        let mut ws: Vec<f64> = run.iter().map(|x| x.2).collect();
                        hs.sort_by(f64::total_cmp);
                        ws.sort_by(f64::total_cmp);
                        let h = hs[hs.len() / 2];
                        let w_th = ws[ws.len() / 2];
                        let simp = observe::trace::simplify(&line, g.sample * 0.5);
                        if simp.len() >= 2 && gx::length(&simp) >= g.min_len {
                            let mut b = draft(&g.kind, &d.unknown, &simp, &d.own_lidar.raster);
                            b.form = g.kind.clone();
                            b.height = h;
                            b.thickness = Some(w_th);
                            b.attr_src.insert("kind".into(), d.own_lidar.raster.clone());
                            b.attr_src.insert("height".into(), d.own_lidar.raster.clone());
                            if let Some(m) = d.form_material.get(&g.kind) {
                                b.material = m.clone();
                            }
                            existing.add_line(&simp, out.len() + added.len());
                            added.push(Draft::new(b, Some(h), t_lid));
                            *count += 1;
                        }
                    }
                }
                run.clear();
                *risk_n = 0;
                *strip_n = 0;
            };
            for i in 0..=k_samples {
                let s = (i as f64 / k_samples as f64) * len;
                let (p, tang) = gx::along(&e.pts, s);
                let out_n = gx::mul(gx::perp(tang), sgn);
                let q_edge = gx::add(p, gx::mul(out_n, hw_s));
                let steep = if e.bridge {
                    true
                } else if let Some(zr) = ground_at(w, ground_r, q_edge) {
                    [2.0, 4.0, 6.0].iter().any(|&dist_out| {
                        ground_at(w, ground_r, gx::add(q_edge, gx::mul(out_n, dist_out))).is_some_and(|zo| {
                            let drop = zr - zo;
                            drop > g.drop && drop.atan2(dist_out).to_degrees() > g.slope_deg
                        })
                    })
                } else {
                    false
                };
                if !steep {
                    flush(&mut run, &mut risk_n, &mut strip_n, &mut added, &mut existing, &mut n);
                    continue;
                }
                risk_n += 1;
                let steps_out = (g.reach / pm).ceil() as i64;
                let mut best: Option<(P, f64, f64)> = None;
                for j in 0..=steps_out {
                    let q = gx::add(q_edge, gx::mul(out_n, j as f64 * pm));
                    if !w.in_bounds(q) || bld_boxes.contains_pt(q) || water_boxes.contains_pt(q) || existing.near(q, g.reach).is_some() {
                        continue;
                    }
                    let Some(hv) = lr.at(hb, q).map(|v| v as f64).filter(|v| v.is_finite()) else { continue };
                    if !(g.height[0]..=g.height[1]).contains(&hv) {
                        continue;
                    }
                    if veg_b.is_some_and(|vb| lr.at(vb, q).is_some_and(|v| v as f64 >= 0.3)) {
                        continue;
                    }
                    let (mut a, mut b) = (j, j);
                    let half_h = 0.55 * hv;
                    while (b - a + 1) as f64 * pm <= max_w + pm {
                        let la = a > 0 && lr.at(hb, gx::add(q_edge, gx::mul(out_n, (a - 1) as f64 * pm))).is_some_and(|v| (v as f64) >= half_h);
                        let rb = lr.at(hb, gx::add(q_edge, gx::mul(out_n, (b + 1) as f64 * pm))).is_some_and(|v| (v as f64) >= half_h);
                        if !la && !rb {
                            break;
                        }
                        if la {
                            a -= 1;
                        }
                        if rb {
                            b += 1;
                        }
                    }
                    let w_strip = (b - a + 1) as f64 * pm;
                    if w_strip <= max_w {
                        best = Some((q, hv, w_strip));
                        break;
                    }
                }
                if let Some((q, hv, w_strip)) = best {
                    strip_n += 1;
                    run.push((q, hv, w_strip));
                } else if run.len() >= 2 && gx::dist(run.last().unwrap().0, q_edge) > g.sample * 2.5 {
                    flush(&mut run, &mut risk_n, &mut strip_n, &mut added, &mut existing, &mut n);
                }
            }
            flush(&mut run, &mut risk_n, &mut strip_n, &mut added, &mut existing, &mut n);
        }
    }
    out.extend(added);
    n
}

#[cfg(test)]
mod tests {
    use super::*;
    use map::claims::{ByKind, Claim, Geom};
    use map::ledger::Ledger;
    use observe::world::Place;

    #[test]
    fn mapped_barrier_splits_outside_building_footprint() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap().parent().unwrap();
        map::defs::init(root);
        let d: Def = map::defs::load("concepts/barrier").unwrap();
        let fence = Claim {
            kind: "barrier".into(),
            source: "osm".into(),
            unit: String::new(),
            fid: "f1".into(),
            priority: 50,
            attrs_only: false,
            geom: Geom::Line(vec![P { x: -10.0, y: 0.0 }, P { x: 10.0, y: 0.0 }]),
            attrs: [("type".into(), serde_json::json!("fence"))].into(),
        };
        let mut w = World::new(Place { lat: 0.0, lon: 0.0, half: 50.0, label: "t".into() }, ByKind::new(vec![fence]), vec![], Ledger::default());
        let blds = gx::mp(gx::rect_poly(-3.0, -3.0, 3.0, 3.0));
        let got = mapped(&mut w, &d, 0, &blds);
        assert_eq!(got.len(), 2);
        let total_len: f64 = got.iter().map(|dr| gx::length(&pts(&dr.b))).sum();
        assert!((total_len - 14.0).abs() < 0.2, "got len {total_len}");
    }

    #[test]
    fn non_lidar_barrier_colours_and_frontage_photos() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap().parent().unwrap();
        map::defs::init(root);
        let d: Def = map::defs::load("concepts/barrier").unwrap();
        let bp: def::BarrierPhotos = map::defs::load("concepts/barrier_photos").unwrap();
        let proj = map::proj::Proj::new(0.0, 0.0);
        let (rw, rh) = (40usize, 40usize);
        let mut r = vec![140.0f32; rw * rh];
        let mut g = vec![140.0f32; rw * rh];
        let mut b = vec![140.0f32; rw * rh];
        for y in 0..rh {
            for x in 18..=21 {
                r[y * rw + x] = 60.0;
                g[y * rw + x] = 45.0;
                b[y * rw + x] = 30.0;
            }
            for x in 0..10 {
                r[y * rw + x] = 50.0;
                g[y * rw + x] = 170.0;
                b[y * rw + x] = 50.0;
            }
        }
        let ortho = map::raster::Raster {
            source: "ortho".into(),
            bands: vec!["red".into(), "green".into(), "blue".into()],
            w: rw,
            h: rh,
            data: vec![map::raster::Band::F32(r), map::raster::Band::F32(g), map::raster::Band::F32(b)],
            merc: [-20.0, -20.0, 20.0, 20.0],
            proj,
            shift: P { x: 0.0, y: 0.0 },
        };
        let mut w = World::new(Place { lat: 0.0, lon: 0.0, half: 20.0, label: "t".into() }, ByKind::default(), vec![], Ledger::default());
        w.rasters.push(ortho);
        let empty = gx::empty();
        let bld_boxes = gx::PolyBoxes::of(&empty);
        let fence_col = own::hedge_ortho_colour(&w, &bld_boxes, &[P { x: 0.0, y: -8.0 }, P { x: 0.0, y: 8.0 }], 0.5);
        assert!(fence_col.is_none(), "hedge ortho colour must ignore non-green pixels: {fence_col:?}");
        let hedge_col = own::hedge_ortho_colour(&w, &bld_boxes, &[P { x: -15.0, y: -8.0 }, P { x: -15.0, y: 8.0 }], 0.5).unwrap();
        assert!(hedge_col[1] > hedge_col[0], "hedge colour keeps green");

        let mut w_fence = World::new(Place { lat: 0.0, lon: 0.0, half: 20.0, label: "t".into() }, ByKind::new(vec![Claim {
            kind: "barrier".into(),
            source: "osm".into(),
            unit: String::new(),
            fid: "f0".into(),
            priority: 50,
            attrs_only: false,
            geom: Geom::Line(vec![P { x: 0.0, y: -8.0 }, P { x: 0.0, y: 8.0 }]),
            attrs: [("type".into(), serde_json::json!("fence"))].into(),
        }]), vec![], Ledger::default());
        w_fence.rasters.push(w.rasters[0].clone());
        run(&mut w_fence).unwrap();
        assert_eq!(w_fence.area.barriers.len(), 1);
        assert!(w_fence.area.barriers[0].colour.is_none(), "non-hedge barrier must not get nadir ortho colour");

        let mk_photo = |fid: &str, y: f64| Claim {
            kind: "street_photo".into(),
            source: "street_photos".into(),
            unit: String::new(),
            fid: fid.into(),
            priority: 1,
            attrs_only: false,
            geom: Geom::Point(P { x: 2.0, y }),
            attrs: serde_json::from_value(serde_json::json!({
                "wall": 0.65,
                "open": 0.25,
                "wall_colour": [180, 90, 70]
            })).unwrap(),
        };
        let mut w_ph = World::new(Place { lat: 0.0, lon: 0.0, half: 20.0, label: "t".into() }, ByKind::default(), vec![], Ledger::default());
        w_ph.evidence.push(mk_photo("p1", -1.0));
        w_ph.evidence.push(mk_photo("p2", 1.0));
        let mut lot = observe::world::LotW::new(0, gx::mp(gx::rect_poly(0.0, -5.0, 12.0, 5.0)), "test", None);
        lot.rec.dwelling = Some(true);
        lot.front = vec![(P { x: 0.0, y: -5.0 }, P { x: 0.0, y: 5.0 })];
        w_ph.lots.push(lot);
        let fronts = detect::frontage_from_photos(&w_ph, &bp, &empty, d.lot_lidar.min_len);
        assert_eq!(fronts.len(), 1);
        assert_eq!(fronts[0].1, "wall");
        let (src, col) = own::photo_colour(&w_ph, &bp, &[P { x: 0.0, y: -5.0 }, P { x: 0.0, y: 5.0 }], "wall").unwrap();
        assert_eq!(src, "street_photos");
        assert_eq!(col, vec![180, 90, 70]);
    }

    #[test]
    fn guard_rail_unifies_steep_embankment_strip_and_profile_separates_hedge_vs_fence() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap().parent().unwrap();
        map::defs::init(root);
        let d: Def = map::defs::load("concepts/barrier").unwrap();
        let proj = map::proj::Proj::new(0.0, 0.0);
        let (rw, rh) = (120usize, 120usize);
        let cell = 0.25;
        let n = rw * rh;
        let mut h = vec![0.0f32; n];
        let mut ground = vec![5.0f32; n];
        let mut dtm = vec![5.0f32; n];
        let mut mid = vec![0.0f32; n];
        let mut mid_veg = vec![0.0f32; n];
        let prof0 = vec![0.0f32; n];
        let mut prof1 = vec![0.0f32; n];
        let mut prof2 = vec![0.0f32; n];
        let mut prof3 = vec![0.0f32; n];
        let mut prof4 = vec![0.0f32; n];
        let prof5 = vec![0.0f32; n];
        let prof6 = vec![0.0f32; n];
        for j in 0..rh {
            let y = 15.0 - (j as f64 + 0.5) * cell;
            for i in 0..rw {
                let x = -15.0 + (i as f64 + 0.5) * cell;
                let k = j * rw + i;
                if y > 4.0 {
                    let drop = ((y - 4.0) * 0.9).min(4.0);
                    dtm[k] = (5.0 - drop) as f32;
                }
                if (3.9..=4.15).contains(&y) && (-12.0..=12.0).contains(&x) {
                    h[k] = 0.8;
                }
                if (-8.0..=-7.0).contains(&x) && (-12.0..=-4.0).contains(&y) {
                    h[k] = 1.8;
                    ground[k] = 0.5;
                    mid[k] = 5.0;
                    mid_veg[k] = 0.4;
                    prof1[k] = 2.0;
                    prof2[k] = 3.0;
                    prof3[k] = 3.0;
                    prof4[k] = 2.0;
                }
                if (7.9..=8.15).contains(&x) && (-12.0..=-4.0).contains(&y) {
                    h[k] = 1.7;
                    ground[k] = 0.5;
                    mid[k] = 5.0;
                    mid_veg[k] = 0.0;
                    prof4[k] = 5.0;
                }
            }
        }
        let lidar = map::raster::Raster {
            source: "lidar".into(),
            bands: vec![
                "height".into(), "ground".into(), "dtm".into(), "mid".into(), "mid_veg".into(),
                "prof0".into(), "prof1".into(), "prof2".into(), "prof3".into(), "prof4".into(), "prof5".into(), "prof6".into(),
            ],
            w: rw,
            h: rh,
            data: vec![h, ground, dtm, mid, mid_veg, prof0, prof1, prof2, prof3, prof4, prof5, prof6].into_iter().map(map::raster::Band::F32).collect(),
            merc: [-15.0, -15.0, 15.0, 15.0],
            proj,
            shift: P { x: 0.0, y: 0.0 },
        };
        let mut w = World::new(Place { lat: 0.0, lon: 0.0, half: 15.0, label: "t".into() }, ByKind::default(), vec![], Ledger::default());
        w.rasters.push(lidar);
        let road_pts = vec![P { x: -14.0, y: 0.0 }, P { x: 14.0, y: 0.0 }];
        w.area.streets.push(map::area::ObservedStreet { id: 0, class: "primary".into(), line: gx::line_of(&road_pts), ..Default::default() });
        w.net.edges.push(observe::world::Edge {
            street: 0, pts: road_pts, hw: [Some(3.75), Some(3.75)], verge: [None, None], walk: [None, None],
            bridge: false, kerb_seen: [false, false], curbed: None, shared: false, walk_line: [None, None],
        });
        let mut out = vec![];
        let sw = map::street::StreetWidths::load().unwrap();
        let rails = guard_rails(&w, &d, &sw, &mut out, 2, &gx::empty(), &gx::empty());
        assert_eq!(rails, 1);
        assert_eq!(out[0].b.kind, "guard_rail");
        assert_eq!(out[0].b.material, "metal");

        let mut dr_hedge = Draft::new(draft(&d.untyped, &d.unknown, &[P { x: -7.5, y: -12.0 }, P { x: -7.5, y: -4.0 }], "lidar"), Some(1.8), 2);
        let mut dr_fence = Draft::new(draft(&d.untyped, &d.unknown, &[P { x: 8.0, y: -12.0 }, P { x: 8.0, y: -4.0 }], "lidar"), Some(1.7), 2);
        let mut tally = Tally::default();
        own::attributes(&w, &d, &mut dr_hedge, &mut tally);
        own::attributes(&w, &d, &mut dr_fence, &mut tally);
        assert_eq!(dr_hedge.b.kind, "hedge");
        assert_eq!(dr_fence.b.kind, "fence");
    }
}
