//! Buildings no source maps but the imagery or the lidar shows.
//!
//! Candidates: roof cells in the aerial cover (which, where lidar covers the place, already stand
//! above the ground), and, where lidar covers the place, cells the lidar shows standing, planar (a
//! plane fits the surface around them) and giving few multi-return pulses (not a crown), unless the
//! imagery shows a tree or a car there or a road runs beside. Height alone is not taken: a tall
//! vehicle or a hedge stands too. Cells near a mapped footprint belong to it; cells along a railway
//! are rolling stock, not roofs. The mask is opened (walls' tops, fences and eaves go), and each part
//! is split where it narrows between cores (two roofs joined by a strip are two buildings).
//!
//! Each piece is kept when it is big enough and, where lidar covers it, when planes fitted to its
//! surface explain most of it (a roof is a few planes; a crown or a heap is not). A piece that fills
//! its minimum rectangle well is drawn as that rectangle, turned to square with the nearest street
//! when it is nearly square with it already (cell-shaped outlines look wrong from the street). It is
//! classed like a mapped footprint (land use, size); a small one must be boxy (outbuildings are), and
//! one the lidar shows hut-high is a shed. Its height comes from the building_height concept after it.

use crate::fit::{self, Ransac};
use crate::lidar_grid::{Bands, LidarGrid};
use crate::building;
use map::claims::{Claim, Geom};
use map::grid::Mask;
use map::gx::{self, P};
use observe::world::World;
use anyhow::Result;
use geo::{Area, Contains};
use serde::Deserialize;
use std::collections::VecDeque;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Def {
    roof: String,
    /// roof cells this close (m) to a mapped footprint belong to it (outline error, eaves)
    footprint_gap: f64,
    /// parts narrower than twice this (m) are walls, ridges of fences, eaves: not buildings
    open_m: f64,
    /// smallest building seen (m2)
    min_area: f64,
    /// outline simplification (m)
    simplify: f64,
    /// the source name these buildings carry
    source: String,
    lidar: LidarDef,
    split: Split,
    rail: Rail,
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
    /// a roof cell stands at least this high (m) ...
    min_height: f64,
    /// ... gives at most this share of multi-return pulses ...
    max_multi: f64,
    /// ... and the surface around it fits a plane within this RMS (m)
    max_rough: f64,
    /// lidar-only cells are not taken where the cover shows these classes
    veto_classes: Vec<String>,
    /// nor where the imagery segmentation layer names this class
    veto_layer: String,
    veto_seg: String,
    /// nor within this distance (m) of a mapped road's centreline
    road_kind: String,
    road_clear: f64,
    /// a piece is a roof when planes explain this share of its lidar samples
    min_explained: f64,
    /// planes fitted: inlier tolerance (m), tries, at most this many planes, each holding at least
    /// this share of the piece's samples
    tol: f64,
    tries: usize,
    max_planes: usize,
    plane_share: f64,
    /// pieces with fewer lidar samples than this are not judged by planes
    min_samples: usize,
}

/// joined roofs split at their narrows: cores are what survives eroding by `erode` (m), at least
/// `min_core` m2
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Split {
    erode: f64,
    min_core: f64,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Rail {
    kind: String,
    /// no building is seen this close (m) to a track's centreline
    clear: f64,
    /// tracks with any of these attributes set (not "no") are not at ground level
    off_ground: Vec<String>,
}

/// outlines drawn as their minimum rectangle
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Rect {
    /// when the piece fills at least this share of it and its short side is at least `min_short` m
    min_fill: f64,
    min_short: f64,
    /// turned to square with the nearest street within `street_reach` m, when within `max_turn`
    /// degrees of it
    street_kind: String,
    street_reach: f64,
    max_turn: f64,
}

/// small pieces (classed outbuilding) are kept only when boxy; hut-high ones are sheds
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Small {
    class: String,
    max_aspect: f64,
    hut_height: [f64; 2],
    hut_kind: String,
}

/// multi-source breadth-first split of a part's cells among its cores
fn split(mask: &Mask, part: &[usize], erode: f64, min_core: f64) -> Vec<Vec<usize>> {
    let one = Mask::from_cells(mask, part);
    let core = one.shrink(erode);
    let cores: Vec<Vec<usize>> = core.parts().into_iter().filter(|c| c.len() as f64 * mask.cell * mask.cell >= min_core).collect();
    if cores.len() < 2 {
        return vec![part.to_vec()];
    }
    let mut label = vec![usize::MAX; mask.v.len()];
    let mut q = VecDeque::new();
    for (l, c) in cores.iter().enumerate() {
        for &k in c {
            label[k] = l;
            q.push_back(k);
        }
    }
    while let Some(k) = q.pop_front() {
        let (i, j) = (k % mask.nx, k / mask.nx);
        let mut nb = vec![];
        if i > 0 {
            nb.push(k - 1);
        }
        if i + 1 < mask.nx {
            nb.push(k + 1);
        }
        if j > 0 {
            nb.push(k - mask.nx);
        }
        if j + 1 < mask.ny {
            nb.push(k + mask.nx);
        }
        for n in nb {
            if one.v[n] && label[n] == usize::MAX {
                label[n] = label[k];
                q.push_back(n);
            }
        }
    }
    let mut out = vec![vec![]; cores.len()];
    for &k in part {
        if label[k] != usize::MAX {
            out[label[k]].push(k);
        }
    }
    out
}

/// the piece as its minimum rectangle (turned to the nearest street when nearly square with it),
/// when it fills it well enough
fn rectified(poly: &geo::MultiPolygon, r: &Rect, streets: &[Vec<P>]) -> Option<geo::MultiPolygon> {
    let (c, axis, hl, hs) = gx::obb(poly)?;
    if poly.unsigned_area() < r.min_fill * (2.0 * hl) * (2.0 * hs) || 2.0 * hs < r.min_short {
        return None;
    }
    // the nearest street segment's direction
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
        // the street's direction or its perpendicular, whichever is nearer the axis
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
    // the work grid: the cover's (finer) where there is one, else the lidar's
    let mut roof = match (&cov, &lg) {
        (Some(c), _) => c.mask(&[d.roof.as_str()], &w.bounds, 0.0),
        (None, Some(g)) => Mask::empty(g.nx, g.ny, g.x0, g.y0, g.cell),
        (None, None) => unreachable!(),
    };
    let imagery_cells = roof.count();
    let mut lidar_cells = 0;
    if let Some(g) = &lg {
        let veto_seg = map::defs::raw("concepts/aerial_cover")
            .ok()
            .and_then(|v| v.get("layer")?.as_array()?.iter().find(|l| l.get("name").and_then(|n| n.as_str()) == Some(&ld.veto_layer))?.get("classes")?.as_array()?.iter().position(|c| c.as_str() == Some(&ld.veto_seg)));
        let roads: Vec<Vec<P>> = w.facts.get(&ld.road_kind).iter().filter_map(|c| c.line().cloned()).collect();
        let mut near_road = Mask::like(&roof);
        for l in &roads {
            near_road.fill(&gx::strip(l, ld.road_clear, ld.road_clear), true);
        }
        // each lidar cell judged once (the cover's cells are finer): 0 not yet, 1 roof, 2 not
        let mut seen = vec![0u8; g.nx * g.ny];
        for j in 0..roof.ny {
            for i in 0..roof.nx {
                let k = j * roof.nx + i;
                if roof.v[k] || near_road.v[k] {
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
    for b in &w.bld {
        roof.fill(&geo::Buffer::buffer(&b.poly, d.footprint_gap), false);
    }
    // rolling stock reads as roofs
    for c in w.facts.get(&d.rail.kind) {
        if d.rail.off_ground.iter().any(|k| c.s(k).is_some_and(|v| !v.eq_ignore_ascii_case("no"))) {
            continue;
        }
        if let Some(l) = c.line() {
            roof.fill(&gx::strip(l, d.rail.clear, d.rail.clear), false);
        }
    }
    let roof = roof.open(d.open_m);
    let streets: Vec<Vec<P>> = w.facts.get(&d.rect.street_kind).iter().filter_map(|c| c.line().cloned()).collect();
    let (mut n, mut not_planar, mut not_boxy, mut rect, mut sheds, mut splits) = (0, 0, 0, 0, 0, 0);
    let mut k = 0;
    for part in roof.parts() {
        let pieces = split(&roof, &part, d.split.erode, d.split.min_core);
        splits += pieces.len() - 1;
        for piece in pieces {
            k += 1;
            let poly = Mask::from_cells(&roof, &piece).polys(d.simplify);
            if poly.unsigned_area() < d.min_area {
                continue;
            }
            // lidar samples on the piece: planes must explain most of them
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
            let shape = match rectified(&poly, &d.rect, &streets) {
                Some(r) => {
                    rect += 1;
                    r
                }
                None => poly,
            };
            let c = Claim { source: d.source.clone(), unit: d.source.clone(), fid: format!("{k}"), kind: "building".into(), geom: Geom::Area(shape), attrs: Default::default(), priority: i64::MIN, attrs_only: false };
            let Some(mut b) = building::make(w, &bd, c) else { continue };
            if b.b.class == d.small.class {
                let boxy = gx::obb(&b.poly).is_some_and(|(_, _, hl, hs)| hs > 0.0 && hl / hs <= d.small.max_aspect && b.poly.unsigned_area() >= d.rect.min_fill * (2.0 * hl) * (2.0 * hs));
                if !boxy {
                    not_boxy += 1;
                    continue;
                }
                if height.is_some_and(|h| h >= d.small.hut_height[0] && h <= d.small.hut_height[1]) && building::untyped(&b.claim) {
                    b.b.kind = d.small.hut_kind.clone();
                    b.b.inferred.push("kind".into());
                    sheds += 1;
                }
            }
            b.b.inferred.push("footprint: seen in the imagery or lidar, no source maps it".into());
            w.bld.push(b);
            n += 1;
        }
    }
    w.ledger.observe("roof cells seen in the imagery outside mapped footprints", imagery_cells);
    w.ledger.observe("roof cells seen only in the lidar (standing, planar, few multi-returns)", lidar_cells);
    w.ledger.observe("seen roofs split where they narrow between two cores", splits);
    w.ledger.observe("seen roofs left out: planes fitted to the lidar explain too little of them", not_planar);
    w.ledger.observe("seen small roofs left out: not boxy (a car, clutter)", not_boxy);
    w.ledger.observe("seen building outlines drawn as their minimum rectangle", rect);
    w.ledger.infer("seen small buildings the lidar shows hut-high, typed shed", sheds);
    w.ledger.observe("buildings seen in the imagery or lidar that no source maps", n);
    Ok(())
}

#[cfg(test)]
mod tests {
    use map::grid::Mask;

    #[test]
    fn two_roofs_joined_by_a_strip_are_two() {
        // two 8x8 blocks joined by a 2-cell strip, 1 m cells
        let mut m = Mask::empty(30, 12, 0.0, 0.0, 1.0);
        let mut set = |i: usize, j: usize| m.v[j * 30 + i] = true;
        for j in 2..10 {
            for i in 2..10 {
                set(i, j);
                set(i + 16, j);
            }
        }
        for i in 10..18 {
            set(i, 5);
            set(i, 6);
        }
        let parts = m.parts();
        assert_eq!(parts.len(), 1);
        let pieces = super::split(&m, &parts[0], 1.5, 10.0);
        assert_eq!(pieces.len(), 2);
        assert_eq!(pieces.iter().map(|p| p.len()).sum::<usize>(), parts[0].len());
    }

    #[test]
    fn a_nearly_square_piece_turns_to_its_street() {
        let r = super::Rect { min_fill: 0.72, min_short: 1.8, street_kind: String::new(), street_reach: 45.0, max_turn: 20.0 };
        // a 10 x 6 rectangle turned 10 degrees, an east-west street to its south
        let a = 10f64.to_radians();
        let (u, v) = (map::gx::P { x: a.cos(), y: a.sin() }, map::gx::P { x: -a.sin(), y: a.cos() });
        let at = |s: f64, t: f64| map::gx::add(map::gx::mul(u, s), map::gx::mul(v, t));
        let poly = map::gx::mp(map::gx::poly(vec![at(-5.0, -3.0), at(5.0, -3.0), at(5.0, 3.0), at(-5.0, 3.0), at(-5.0, -3.0)]));
        let street = vec![vec![map::gx::P { x: -50.0, y: -20.0 }, map::gx::P { x: 50.0, y: -20.0 }]];
        let out = super::rectified(&poly, &r, &street).unwrap();
        let ring = &out.0[0].exterior().0;
        let e = map::gx::sub(ring[1], ring[0]);
        assert!(e.x.abs() < 1e-9 || e.y.abs() < 1e-9, "{ring:?}");
        assert!((geo::Area::unsigned_area(&out) - 60.0).abs() < 1e-6);
    }
}
