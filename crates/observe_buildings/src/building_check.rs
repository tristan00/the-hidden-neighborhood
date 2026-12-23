use observe::world::{Bld, World};
use map::claims::matches;
use map::gx::{self, P};
use anyhow::Result;
use geo::{BoundingRect, Contains};
use serde::Deserialize;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Def {
    roof: String,
    open: Vec<String>,
    max_roof: f64,
    min_open: f64,
    min_cells: usize,
    #[serde(default)]
    height: Option<Height>,
    lean: Lean,
    strict: Strict,
    ghost: Ghost,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Strict {
    max_pixel_m: f64,
    max_roof: f64,
    min_open: f64,
    min_site_roof: f64,
    min_cells: usize,
    max_height: f64,
    max_standing_share: f64,
    min_height_samples: usize,
    inset: f64,
    open: Vec<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Height {
    raster: String,
    band: String,
    min: f64,
    share: f64,
    sample: f64,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Lean {
    max_off_nadir: f64,
    step: f64,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Ghost {
    sources: String,
    road_kind: String,
    step: f64,
    min_points: usize,
    under: Vec<String>,
}

fn shifts(cap: f64, cell: f64) -> Vec<P> {
    let n = (cap / cell).floor() as i64;
    let mut v: Vec<P> = (-n..=n).flat_map(|i| (-n..=n).map(move |j| P { x: i as f64 * cell, y: j as f64 * cell })).filter(|p| gx::len(*p) <= cap).collect();
    v.sort_by(|a, b| gx::len(*a).total_cmp(&gx::len(*b)));
    v
}

fn is_authoritative(source: &str) -> bool {
    matches!(source, "osm" | "overture_buildings" | "ms_buildings" | "lidar")
        || source.starts_with("buildings_")
        || source.starts_with("citygml")
        || source.starts_with("cadastre")
        || source.starts_with("lod2_")
}

fn is_protected(source: &str) -> bool {
    source == "lidar" || source.starts_with("citygml") || source.starts_with("lod2_")
}

pub fn run(w: &mut World) -> Result<()> {
    let d: Def = w.def("building_check")?;
    ghosts(w, &d.ghost);
    if w.raster("ortho").is_some_and(|img| img.band("red").is_some() && img.band("green").is_some() && img.band("blue").is_some() && map::raster::validate_rgb_ortho(img).is_err()) {
        w.ledger.gap("footprint check against imagery", "the orthophoto is monochrome, low-variance, or mostly nodata");
        return Ok(());
    }
    let Some(cov) = w.cover.clone() else {
        w.ledger.gap("footprint check against imagery", "no aerial cover here");
        return Ok(());
    };
    let site_roof = match cov.names.iter().position(|n| n == &d.roof) {
        Some(ri) => {
            let valid = cov.class.iter().filter(|&&c| cov.names.get(c as usize).is_some_and(|s| s != "unknown")).count();
            if valid == 0 {
                0.0
            } else {
                cov.class.iter().filter(|&&c| c as usize == ri).count() as f64 / valid as f64
            }
        }
        None => 0.0,
    };
    let ortho_sharp = w.raster("ortho").is_some_and(|r| r.pixel_m() <= d.strict.max_pixel_m);
    let height = d.height.as_ref().and_then(|h| w.raster(&h.raster).and_then(|r| r.band(&h.band).map(|b| (h, r.clone(), b))));
    let standing = |poly: &geo::MultiPolygon| -> Option<f64> {
        let (h, r, b) = height.as_ref()?;
        let bb = poly.bounding_rect()?;
        let (mut n, mut up) = (0usize, 0usize);
        let mut y = bb.min().y + h.sample / 2.0;
        while y < bb.max().y {
            let mut x = bb.min().x + h.sample / 2.0;
            while x < bb.max().x {
                let p = P { x, y };
                if poly.contains(&geo::Point(p)) {
                    if let Some(v) = r.at(*b, p) {
                        n += 1;
                        up += (v as f64 >= h.min) as usize;
                    }
                }
                x += h.sample;
            }
            y += h.sample;
        }
        (n > 0).then(|| up as f64 / n as f64)
    };
    let height_stats = |poly: &geo::MultiPolygon| -> Option<(f64, f64, usize)> {
        let (h, r, b) = height.as_ref()?;
        let buf = geo::Buffer::buffer(poly, -d.strict.inset);
        let sample_poly = if buf.0.is_empty() { poly } else { &buf };
        let bb = sample_poly.bounding_rect()?;
        let mut vals: Vec<f64> = vec![];
        let mut y = bb.min().y + h.sample / 2.0;
        while y < bb.max().y {
            let mut x = bb.min().x + h.sample / 2.0;
            while x < bb.max().x {
                let p = P { x, y };
                if sample_poly.contains(&geo::Point(p)) {
                    if let Some(v) = r.at(*b, p) {
                        if v.is_finite() {
                            vals.push(v as f64);
                        }
                    }
                }
                x += h.sample;
            }
            y += h.sample;
        }
        if vals.len() < d.strict.min_height_samples {
            return None;
        }
        vals.sort_by(|a, c| a.total_cmp(c));
        let p90 = vals[((vals.len() - 1) as f64 * 0.9).round() as usize];
        let up = vals.iter().filter(|&&v| v >= d.strict.max_height).count();
        Some((p90, up as f64 / vals.len() as f64, vals.len()))
    };
    let tan = d.lean.max_off_nadir.to_radians().tan();
    let judge = |poly: &geo::MultiPolygon| -> (f64, f64, usize) {
        let (sh, n) = cov.shares(poly);
        (sh.get(&d.roof).copied().unwrap_or(0.0), d.open.iter().map(|k| sh.get(k).copied().unwrap_or(0.0)).sum(), n)
    };
    let judge_strict = |poly: &geo::MultiPolygon| -> (f64, f64, usize) {
        let (sh, n) = cov.shares(poly);
        (sh.get(&d.roof).copied().unwrap_or(0.0), d.strict.open.iter().map(|k| sh.get(k).copied().unwrap_or(0.0)).sum(), n)
    };
    let contradicted = |roof: f64, open: f64, n: usize| n >= d.min_cells && roof < d.max_roof && open > d.min_open;
    let strict_contradicted = |roof: f64, open: f64, n: usize| n >= d.strict.min_cells && roof <= d.strict.max_roof && open >= d.strict.min_open;
    let mut keep = vec![];
    let (mut dropped, mut strict_dropped, mut upheld, mut leaned) = (0, 0, 0, 0);
    for b in std::mem::take(&mut w.bld) {
        if is_authoritative(&b.claim.source) {
            if !is_protected(&b.claim.source) && ortho_sharp && site_roof >= d.strict.min_site_roof && height.is_some() {
                let (roof, open, n) = judge_strict(&b.poly);
                if strict_contradicted(roof, open, n) {
                    if let Some((p90, up_share, _)) = height_stats(&b.poly) {
                        if p90 < d.strict.max_height && up_share <= d.strict.max_standing_share {
                            let top = b.claim.f("height").or_else(|| Some(b.b.eave? - b.b.base.unwrap_or(0.0))).unwrap_or(0.0).max(0.0);
                            let best = shifts(top * tan, d.lean.step)
                                .into_iter()
                                .skip(1)
                                .map(|s| judge_strict(&geo::Translate::translate(&b.poly, s.x, s.y)))
                                .max_by(|a, c| a.0.total_cmp(&c.0));
                            if let Some((r2, o2, n2)) = best.filter(|(r2, ..)| *r2 > roof) {
                                if !strict_contradicted(r2, o2, n2) {
                                    leaned += 1;
                                    keep.push(b);
                                    continue;
                                }
                            }
                            w.ledger.conflicts.push(format!(
                                "building {} left out: sharp imagery shows {:.0}% open/tree and {:.0}% roof with lidar p90 {:.1} m",
                                b.claim.key(),
                                open * 100.0,
                                roof * 100.0,
                                p90
                            ));
                            strict_dropped += 1;
                            continue;
                        }
                    }
                }
            }
            keep.push(b);
            continue;
        }
        let (roof, open, n) = judge(&b.poly);
        if contradicted(roof, open, n) {
            let top = b.claim.f("height").or_else(|| Some(b.b.eave? - b.b.base.unwrap_or(0.0))).unwrap_or(0.0).max(0.0);
            let best = shifts(top * tan, d.lean.step)
                .into_iter()
                .skip(1)
                .map(|s| judge(&geo::Translate::translate(&b.poly, s.x, s.y)))
                .max_by(|a, c| a.0.total_cmp(&c.0));
            if let Some((r2, o2, n2)) = best.filter(|(r2, ..)| *r2 > roof) {
                if !contradicted(r2, o2, n2) {
                    leaned += 1;
                    keep.push(b);
                    continue;
                }
            }
            if let (Some(sh), Some((h, _, _))) = (standing(&b.poly), height.as_ref()) {
                if sh >= h.share {
                    upheld += 1;
                    keep.push(b);
                    continue;
                }
            }
            w.ledger.conflicts.push(format!("building {} left out: the imagery shows {:.0}% open ground and {:.0}% roof on its footprint", b.claim.key(), open * 100.0, roof * 100.0));
            dropped += 1;
            continue;
        }
        keep.push(b);
    }
    w.ledger.observe("footprints left out because the current imagery shows open ground", dropped);
    w.ledger.observe("vector or ML footprints left out because sharp imagery and lidar both show no standing building", strict_dropped);
    w.ledger.observe("footprints kept because their roof shows in the imagery displaced by its lean (relief displacement)", leaned);
    w.ledger.observe("footprints the cover reads as open ground, kept because the lidar shows them standing", upheld);
    w.bld = keep;
    Ok(())
}

fn ghosts(w: &mut World, g: &Ghost) {
    let roads: Vec<Vec<P>> = w
        .facts
        .get(&g.road_kind)
        .iter()
        .filter(|c| !g.under.iter().any(|k| c.s(k).is_some_and(|v| !v.eq_ignore_ascii_case("no"))))
        .filter_map(|c| c.line().cloned())
        .collect();
    let mut pts: Vec<P> = vec![];
    for l in &roads {
        let n = (gx::length(l) / g.step).floor() as usize;
        pts.extend((0..=n).map(|k| gx::along(l, k as f64 * g.step).0));
    }
    let is_ml = |b: &Bld| matches(Some(&b.claim.source), &g.sources);
    let before = w.bld.len();
    let mut left = vec![];
    w.bld.retain(|b| {
        if !is_ml(b) {
            return true;
        }
        let Some(bb) = b.poly.bounding_rect() else { return true };
        let inside = pts.iter().filter(|p| p.x >= bb.min().x && p.x <= bb.max().x && p.y >= bb.min().y && p.y <= bb.max().y && b.poly.contains(&geo::Point(**p))).count();
        if inside >= g.min_points {
            left.push(b.claim.key());
            return false;
        }
        true
    });
    for k in &left {
        w.ledger.conflicts.push(format!("building {k} left out: a model-traced footprint that a mapped road runs through"));
    }
    w.ledger.observe("model-traced footprints left out because a mapped road runs through them", before - w.bld.len());
}

#[cfg(test)]
mod tests {
    use super::*;
    use map::claims::{ByKind, Claim, Geom};
    use map::ledger::Ledger;
    use map::area::ObservedBuilding;
    use observe::cover::Cover;
    use observe::world::Place;
    use std::collections::BTreeMap;

    #[test]
    fn authoritative_buildings_survive_open_cover() {
        map::defs::init(&std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../.."));
        assert!(is_authoritative("buildings_au_vic"));
        assert!(is_authoritative("buildings_arcgis"));
        assert!(is_authoritative("osm"));
        assert!(is_authoritative("overture_buildings"));
        assert!(is_authoritative("ms_buildings"));
        assert!(!is_authoritative("imagery"));

        let mut w = World::new(Place { lat: 0.0, lon: 0.0, half: 40.0, label: "t".into() }, ByKind::new(vec![]), vec![], Ledger::default());
        w.cover = Some(Cover {
            cell: 1.0,
            nx: 80,
            ny: 80,
            x0: -40.0,
            y0: -40.0,
            names: vec!["paved".into(), "roof".into()],
            class: vec![0; 6400],
            under: vec![0; 6400],
            layers: BTreeMap::new(),
        });
        let poly = gx::mp(gx::poly(vec![P { x: -8.0, y: -8.0 }, P { x: 8.0, y: -8.0 }, P { x: 8.0, y: 8.0 }, P { x: -8.0, y: 8.0 }, P { x: -8.0, y: -8.0 }]));
        for (id, src) in [(1, "buildings_au_vic"), (2, "osm"), (3, "overture_buildings"), (4, "ms_buildings"), (5, "imagery")] {
            let claim = Claim { kind: "building".into(), source: src.into(), unit: String::new(), fid: format!("{id}"), priority: 1, attrs_only: false, geom: Geom::Area(poly.clone()), attrs: Default::default() };
            w.bld.push(Bld { b: ObservedBuilding { id, rings: gx::rings_of(&poly), ..Default::default() }, poly: poly.clone(), claim });
        }
        run(&mut w).expect("building_check succeeds");
        let kept: Vec<usize> = w.bld.iter().map(|b| b.b.id).collect();
        assert_eq!(kept, vec![1, 2, 3, 4]);
    }

    fn make_ortho_raster(w_px: usize, h_px: usize, half_m: f64) -> map::raster::Raster {
        let proj = map::proj::Proj::new(0.0, 0.0);
        let (slat, wlon) = proj.inv(P { x: -half_m, y: -half_m });
        let (nlat, elon) = proj.inv(P { x: half_m, y: half_m });
        let (wm, sm) = map::proj::merc(slat, wlon);
        let (em, nm) = map::proj::merc(nlat, elon);
        let mut r = Vec::with_capacity(w_px * h_px);
        let mut g = Vec::with_capacity(w_px * h_px);
        let mut b = Vec::with_capacity(w_px * h_px);
        for y in 0..h_px {
            for x in 0..w_px {
                r.push(((x * 17) % 200 + 20) as u8);
                g.push(((y * 23) % 190 + 30) as u8);
                b.push((((x ^ y) * 19) % 170 + 15) as u8);
            }
        }
        map::raster::Raster {
            source: "ortho".into(),
            bands: vec!["red".into(), "green".into(), "blue".into()],
            w: w_px,
            h: h_px,
            data: vec![map::raster::Band::U8(r), map::raster::Band::U8(g), map::raster::Band::U8(b)],
            merc: [wm, sm, em, nm],
            proj,
            shift: P { x: 0.0, y: 0.0 },
        }
    }

    fn make_lidar_raster(nx: usize, ny: usize, half_m: f64, f: impl Fn(f64, f64) -> f32) -> map::raster::Raster {
        let proj = map::proj::Proj::new(0.0, 0.0);
        let (slat, wlon) = proj.inv(P { x: -half_m, y: -half_m });
        let (nlat, elon) = proj.inv(P { x: half_m, y: half_m });
        let (wm, sm) = map::proj::merc(slat, wlon);
        let (em, nm) = map::proj::merc(nlat, elon);
        let mut data = vec![0.0f32; nx * ny];
        let step = 2.0 * half_m / nx as f64;
        for j in 0..ny {
            let y = half_m - (j as f64 + 0.5) * step;
            for i in 0..nx {
                let x = -half_m + (i as f64 + 0.5) * step;
                data[j * nx + i] = f(x, y);
            }
        }
        map::raster::Raster {
            source: "lidar".into(),
            bands: vec!["height".into()],
            w: nx,
            h: ny,
            data: vec![map::raster::Band::F32(data)],
            merc: [wm, sm, em, nm],
            proj,
            shift: P { x: 0.0, y: 0.0 },
        }
    }

    fn mk_building(id: usize, src: &str, x0: f64, y0: f64, x1: f64, y1: f64) -> Bld {
        let poly = gx::mp(gx::rect_poly(x0, y0, x1, y1));
        let claim = Claim {
            kind: "building".into(),
            source: src.into(),
            unit: String::new(),
            fid: format!("{id}"),
            priority: 1,
            attrs_only: false,
            geom: Geom::Area(poly.clone()),
            attrs: Default::default(),
        };
        Bld { b: ObservedBuilding { id, rings: gx::rings_of(&poly), ..Default::default() }, poly, claim }
    }

    #[test]
    fn strict_check_drops_ghosts_but_keeps_tree_occluded_small_protected_and_no_lidar() {
        map::defs::init(&std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../.."));
        let half = 40.0;
        let cell = 0.5;
        let nx = 160usize;
        let ny = 160usize;
        let mut class = vec![0u8; nx * ny];
        for j in 0..ny {
            let y = -half + (j as f64 + 0.5) * cell;
            for i in 0..nx {
                let x = -half + (i as f64 + 0.5) * cell;
                if y < -30.0 {
                    class[j * nx + i] = 1;
                } else if x >= 0.0 && x <= 16.0 && y >= 0.0 && y <= 16.0 {
                    class[j * nx + i] = 2;
                }
            }
        }
        let cov = Cover {
            cell,
            nx,
            ny,
            x0: -half,
            y0: -half,
            names: vec!["vegetation".into(), "roof".into(), "tree".into()],
            class,
            under: vec![0; nx * ny],
            layers: BTreeMap::new(),
        };
        let lidar = make_lidar_raster(80, 80, half, |x, y| {
            if x >= 0.0 && x <= 16.0 && y >= 0.0 && y <= 16.0 {
                9.0
            } else if x >= 20.0 && x <= 26.0 && y >= 0.0 && y <= 5.0 {
                3.2
            } else {
                0.1
            }
        });
        let blds = vec![
            mk_building(1, "ms_buildings", -24.0, 0.0, -14.0, 10.0),
            mk_building(2, "overture_buildings", -24.0, 15.0, -14.0, 25.0),
            mk_building(3, "osm", -10.0, 15.0, -2.0, 25.0),
            mk_building(4, "ms_buildings", 2.0, 2.0, 14.0, 14.0),
            mk_building(5, "overture_buildings", 20.0, 0.0, 26.0, 5.0),
            mk_building(6, "lod2_nl_3dbag", -36.0, 0.0, -28.0, 10.0),
            mk_building(7, "lidar", -36.0, 15.0, -28.0, 25.0),
        ];

        let mut w = World::new(Place { lat: 0.0, lon: 0.0, half, label: "t".into() }, ByKind::new(vec![]), vec![], Ledger::default());
        w.cover = Some(cov.clone());
        w.rasters.push(make_ortho_raster(400, 400, half));
        w.rasters.push(lidar.clone());
        w.bld = blds.clone();
        run(&mut w).expect("strict building_check succeeds");
        let kept: Vec<usize> = w.bld.iter().map(|b| b.b.id).collect();
        assert_eq!(kept, vec![4, 5, 6, 7]);

        let mut w_coarse = World::new(Place { lat: 0.0, lon: 0.0, half, label: "t".into() }, ByKind::new(vec![]), vec![], Ledger::default());
        w_coarse.cover = Some(cov.clone());
        w_coarse.rasters.push(make_ortho_raster(100, 100, half));
        w_coarse.rasters.push(lidar);
        w_coarse.bld = blds.clone();
        run(&mut w_coarse).expect("coarse ortho skips strict drop");
        assert_eq!(w_coarse.bld.len(), 7);

        let mut w_no_lidar = World::new(Place { lat: 0.0, lon: 0.0, half, label: "t".into() }, ByKind::new(vec![]), vec![], Ledger::default());
        w_no_lidar.cover = Some(cov);
        w_no_lidar.rasters.push(make_ortho_raster(400, 400, half));
        w_no_lidar.bld = blds;
        run(&mut w_no_lidar).expect("no lidar skips strict drop");
        assert_eq!(w_no_lidar.bld.len(), 7);
    }
}
