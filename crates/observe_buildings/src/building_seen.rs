use crate::fit::{self, Ransac};
use crate::lidar_grid::{Bands, LidarGrid};
use crate::building;
use map::claims::{Claim, Geom};
use map::grid::Mask;
use map::gx::{self, P};
use observe::world::World;
use anyhow::Result;
use geo::{Area, Contains, Intersects};
use serde::Deserialize;
use std::collections::VecDeque;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Def {
    roof: String,
    footprint_gap: f64,
    open_m: f64,
    min_area: f64,
    simplify: f64,
    source: String,
    lidar: LidarDef,
    split: Split,
    road: Corridor,
    rail: Corridor,
    rect: Rect,
    small: Small,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct LidarDef {
    raster: String,
    height_band: String,
    dsm_band: String,
    multi_band: String,
    min_height: f64,
    max_multi: f64,
    max_rough: f64,
    veto_classes: Vec<String>,
    veto_layer: String,
    veto_seg: String,
    min_explained: f64,
    tol: f64,
    tries: usize,
    max_planes: usize,
    plane_share: f64,
    min_samples: usize,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Split {
    erode: f64,
    min_core: f64,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Corridor {
    kind: String,
    clear: f64,
    off_ground: Vec<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Rect {
    min_fill: f64,
    min_short: f64,
    street_kind: String,
    street_reach: f64,
    max_turn: f64,
}

#[derive(Deserialize)]
struct Small {
    max_aspect: f64,
}

fn split(mask: &Mask, part: &[usize], erode: f64, min_core: f64) -> Vec<Vec<usize>> {
    let (one, i0, j0) = Mask::crop(mask, part, 1);
    let core = one.shrink(erode);
    let cores: Vec<Vec<usize>> = core.parts().into_iter().filter(|c| c.len() as f64 * mask.cell * mask.cell >= min_core).collect();
    if cores.len() < 2 {
        return vec![part.to_vec()];
    }
    let mut label = vec![usize::MAX; one.v.len()];
    let mut q = VecDeque::new();
    for (l, c) in cores.iter().enumerate() {
        for &k in c {
            label[k] = l;
            q.push_back(k);
        }
    }
    while let Some(k) = q.pop_front() {
        let (i, j) = (k % one.nx, k / one.nx);
        let mut nb = [0usize; 4];
        let mut nn = 0;
        if i > 0 {
            nb[nn] = k - 1;
            nn += 1;
        }
        if i + 1 < one.nx {
            nb[nn] = k + 1;
            nn += 1;
        }
        if j > 0 {
            nb[nn] = k - one.nx;
            nn += 1;
        }
        if j + 1 < one.ny {
            nb[nn] = k + one.nx;
            nn += 1;
        }
        for &n in &nb[..nn] {
            if one.v[n] && label[n] == usize::MAX {
                label[n] = label[k];
                q.push_back(n);
            }
        }
    }
    let mut out = vec![vec![]; cores.len()];
    for &k in part {
        let lk = (k / mask.nx - j0) * one.nx + (k % mask.nx - i0);
        if label[lk] != usize::MAX {
            out[label[lk]].push(k);
        }
    }
    out
}

fn rectified(poly: &geo::MultiPolygon, r: &Rect, streets: &[Vec<P>]) -> Option<geo::MultiPolygon> {
    let (c, axis, hl, hs) = gx::obb(poly)?;
    if poly.unsigned_area() < r.min_fill * (2.0 * hl) * (2.0 * hs) || 2.0 * hs < r.min_short {
        return None;
    }
    let mut best: Option<(f64, P)> = None;
    for l in streets {
        for s in l.windows(2) {
            let dd = gx::seg_dist(c, s[0], s[1]);
            if dd <= r.street_reach && best.is_none_or(|b| dd < b.0) && gx::dist(s[0], s[1]) > 0.0 {
                best = Some((dd, gx::norm(gx::sub(s[1], s[0]))));
            }
        }
    }
    let mut u = axis;
    if let Some((_, t)) = best {
        let cand = [t, gx::perp(t), gx::mul(t, -1.0), gx::mul(gx::perp(t), -1.0)];
        let near = cand.iter().copied().max_by(|a, b| gx::dot(*a, axis).total_cmp(&gx::dot(*b, axis))).unwrap_or(axis);
        if gx::dot(near, axis).clamp(-1.0, 1.0).acos() <= r.max_turn.to_radians() {
            u = near;
        }
    }
    let v = gx::perp(u);
    let at = |a: f64, b: f64| gx::add(c, gx::add(gx::mul(u, a * hl), gx::mul(v, b * hs)));
    Some(gx::mp(gx::poly(vec![at(-1.0, -1.0), at(1.0, -1.0), at(1.0, 1.0), at(-1.0, 1.0), at(-1.0, -1.0)])))
}

pub fn run(w: &mut World) -> Result<()> {
    let d: Def = w.def("building_seen")?;
    let bd: building::Def = w.def("building")?;
    let ld = &d.lidar;
    let lg = w.raster(&ld.raster).and_then(|r| LidarGrid::read(r, &Bands { height: &ld.height_band, dsm: &ld.dsm_band, multi: &ld.multi_band }, w.half));
    if w.cover.is_none() && lg.is_none() {
        w.ledger.gap("buildings seen in imagery or lidar", "no aerial cover and no lidar here");
        return Ok(());
    }
    let cov = w.cover.clone();
    let mut roof = match (&cov, &lg) {
        (Some(c), _) => c.mask(&[d.roof.as_str()], &w.bounds, 0.0),
        (None, Some(g)) => Mask::empty(g.nx, g.ny, g.x0, g.y0, g.cell),
        (None, None) => unreachable!(),
    };
    let mut lidar_cells = 0;
    if let Some(g) = &lg {
        let veto_seg = map::defs::raw("concepts/aerial_cover")
            .ok()
            .and_then(|v| v.get("layer")?.as_array()?.iter().find(|l| l.get("name").and_then(|n| n.as_str()) == Some(&ld.veto_layer))?.get("classes")?.as_array()?.iter().position(|c| c.as_str() == Some(&ld.veto_seg)));
        let mut seen = vec![0u8; g.nx * g.ny];
        for j in 0..roof.ny {
            for i in 0..roof.nx {
                let k = j * roof.nx + i;
                if roof.v[k] {
                    continue;
                }
                let p = P { x: roof.x0 + (i as f64 + 0.5) * roof.cell, y: roof.y0 + (j as f64 + 0.5) * roof.cell };
                let Some(gk) = g.idx(p) else { continue };
                if seen[gk] == 0 {
                    let (h, m) = (g.height[gk] as f64, g.multi[gk] as f64);
                    let ok = h >= ld.min_height && m <= ld.max_multi && g.roughness(gk).is_some_and(|r| r <= ld.max_rough);
                    seen[gk] = if ok { 1 } else { 2 };
                }
                if seen[gk] != 1 {
                    continue;
                }
                if let Some(c) = &cov {
                    if c.at(p).is_some_and(|k| ld.veto_classes.iter().any(|v| v == k)) || veto_seg.is_some_and(|s| c.layer(&ld.veto_layer, p).is_some_and(|x| x as usize == s)) {
                        continue;
                    }
                }
                roof.v[k] = true;
                lidar_cells += 1;
            }
        }
    }
    {
        use rayon::prelude::*;
        let nears: Vec<geo::MultiPolygon> = w.bld.par_iter().map(|b| geo::Buffer::buffer(&b.poly, d.footprint_gap)).collect();
        for near in &nears {
            roof.fill(near, false);
        }
    }
    let mut corridors = vec![];
    for cor in [&d.road, &d.rail] {
        for c in w.facts.get(&cor.kind) {
            if cor.off_ground.iter().any(|k| c.s(k).is_some_and(|v| !v.eq_ignore_ascii_case("no"))) {
                continue;
            }
            if let Some(l) = c.line() {
                let s = gx::strip(l, cor.clear, cor.clear);
                roof.fill(&s, false);
                corridors.push(s);
            }
        }
    }
    for deck in w.facts.get("bridge_area").iter().filter_map(|c| c.area()) {
        roof.fill(deck, false);
        corridors.push(deck.clone());
    }
    for c in w.facts.get("path") {
        if ["bridge", "tunnel", "indoor"].iter().any(|k| c.s(k).is_some_and(|v| !v.eq_ignore_ascii_case("no"))) {
            continue;
        }
        if let Some(l) = c.line() {
            let s = gx::strip(l, 1.25, 1.25);
            roof.fill(&s, false);
            corridors.push(s);
        }
    }
    let roof = roof.open(d.open_m);
    let streets: Vec<Vec<P>> = w.facts.get(&d.rect.street_kind).iter().filter_map(|c| c.line().cloned()).collect();
    let n_mapped = w.bld.len();
    let (mut n, mut not_planar, mut not_boxy, mut rect, sheds, mut splits) = (0, 0, 0, 0, 0, 0);
    let mut k = 0;
    for part in roof.parts() {
        let part_area = part.len() as f64 * roof.cell * roof.cell;
        let erode = if part_area > 500.0 { d.split.erode.max(2.0) } else { d.split.erode };
        let pieces = split(&roof, &part, erode, d.split.min_core);
        splits += pieces.len() - 1;
        for piece in pieces {
            k += 1;
            let poly = Mask::cells_polys(&roof, &piece, d.simplify);
            if poly.unsigned_area() < d.min_area {
                continue;
            }
            let mut height = None;
            if let Some(g) = &lg {
                let Some(bb) = geo::BoundingRect::bounding_rect(&poly) else { continue };
                let mut pts: Vec<[f64; 3]> = vec![];
                let mut hs: Vec<f64> = vec![];
                let (i0, j0) = (((bb.min().x - g.x0) / g.cell).floor().max(0.0) as usize, ((bb.min().y - g.y0) / g.cell).floor().max(0.0) as usize);
                let i1 = (((bb.max().x - g.x0) / g.cell).ceil().max(0.0) as usize).min(g.nx);
                let j1 = (((bb.max().y - g.y0) / g.cell).ceil().max(0.0) as usize).min(g.ny);
                for j in j0..j1 {
                    for i in i0..i1 {
                        let p = g.centre(i, j);
                        let gk = j * g.nx + i;
                        if !g.dsm[gk].is_nan() && poly.contains(&geo::Point(p)) {
                            pts.push([p.x, p.y, g.dsm[gk] as f64]);
                            hs.push(g.height[gk] as f64);
                        }
                    }
                }
                if pts.len() >= ld.min_samples {
                    let r = Ransac { tol: ld.tol, tries: ld.tries, min_points: ((ld.plane_share * pts.len() as f64).ceil() as usize).max(1), max_planes: ld.max_planes };
                    let explained: usize = fit::ransac(&pts, &r).iter().map(|p| p.1.len()).sum();
                    if (explained as f64) < ld.min_explained * pts.len() as f64 {
                        not_planar += 1;
                        continue;
                    }
                    hs.sort_by(|a, b| a.total_cmp(b));
                    height = Some(hs[hs.len() / 2]);
                }
            }
            let mut poly = poly;
            for b in &w.bld[n_mapped..] {
                if poly.intersects(&b.poly) {
                    poly = gx::clean(gx::minus(&poly, &b.poly));
                }
            }
            if poly.unsigned_area() < d.min_area {
                continue;
            }
            let clear = |cand: &geo::MultiPolygon| !w.bld.iter().any(|b| cand.intersects(&b.poly)) && !corridors.iter().any(|s| cand.intersects(s));
            let shape = match rectified(&poly, &d.rect, &streets) {
                Some(r) if clear(&r) => {
                    rect += 1;
                    r
                }
                _ => poly,
            };
            let c = Claim { source: d.source.clone(), unit: d.source.clone(), fid: format!("{k}"), kind: "building".into(), geom: Geom::Area(shape), attrs: Default::default(), priority: i64::MIN, attrs_only: false };
            let Some(b) = building::make(w, &bd, c) else { continue };
            if b.poly.unsigned_area() <= 60.0 {
                let boxy = gx::obb(&b.poly).is_some_and(|(_, _, hl, hs)| hs > 0.0 && hl / hs <= d.small.max_aspect && b.poly.unsigned_area() >= d.rect.min_fill * (2.0 * hl) * (2.0 * hs));
                if !boxy {
                    not_boxy += 1;
                    continue;
                }
            }
            let _ = &height;
            w.bld.push(b);
            n += 1;
        }
    }
    w.ledger.observe("roof cells seen only in the lidar (standing, planar, few multi-returns; mapped footprints included)", lidar_cells);
    w.ledger.observe("seen roofs split where they narrow between two cores", splits);
    w.ledger.observe("seen roofs left out: planes fitted to the lidar explain too little of them", not_planar);
    w.ledger.observe("seen small roofs left out: not boxy (a car, clutter)", not_boxy);
    w.ledger.observe("seen building outlines drawn as their minimum rectangle", rect);
    let _ = sheds;
    w.ledger.observe("buildings seen in the imagery or lidar that no source maps", n);
    Ok(())
}
