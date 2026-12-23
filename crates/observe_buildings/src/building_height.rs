use map::gx::P;
use map::raster::Raster;
use observe::world::World;
use anyhow::Result;
use serde::Deserialize;
use serde_json::json;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct From {
    pub raster: String,
    pub band: String,
    #[serde(default)]
    pub veg_band: Option<String>,
    #[serde(default)]
    pub veg_min: f64,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Def {
    pub from: Vec<From>,
    inset: f64,
    sample: f64,
    quantile: f64,
    min_samples: usize,
    min_height: f64,
    standing_share: f64,
    pub conflict_m: f64,
    small_area: f64,
    small_drop: f64,
    #[serde(default = "default_tiny_area")]
    tiny_area: f64,
    #[serde(default = "default_tiny_max_height")]
    tiny_max_height: f64,
    #[serde(default)]
    cover_veg_classes: Vec<String>,
    #[serde(default)]
    canopy_raster: String,
    #[serde(default)]
    canopy_band: String,
    #[serde(default)]
    canopy_min: f64,
    #[serde(default)]
    dem_max_rough: f64,
    #[serde(default)]
    dem_min_planar_share: f64,
}

fn default_tiny_area() -> f64 {
    25.0
}
fn default_tiny_max_height() -> f64 {
    5.0
}

pub struct Height {
    pub r: Raster,
    pub hb: usize,
    pub vb: Option<(usize, f64)>,
    pub cover: Option<observe::cover::Cover>,
    pub canopy: Option<(Raster, usize)>,
    pub name: String,
    pub src: String,
}

pub fn height_raster(w: &World, d: &Def) -> std::result::Result<Height, String> {
    let mut lacking = vec![];
    for f in &d.from {
        let Some(r) = w.raster(&f.raster) else { continue };
        let vb = match &f.veg_band {
            Some(v) => match r.band(v) {
                Some(b) => Some((b, f.veg_min)),
                None => {
                    lacking.push(format!("{} has no {v} band", f.raster));
                    continue;
                }
            },
            None => None,
        };
        let Some(hb) = r.band(&f.band) else {
            lacking.push(format!("{} has no {} band", f.raster, f.band));
            continue;
        };
        let cover = w.cover.clone();
        let canopy = if !d.canopy_raster.is_empty() {
            w.raster(&d.canopy_raster).and_then(|cr| cr.band(&d.canopy_band).map(|cb| (cr.clone(), cb)))
        } else {
            None
        };
        let src = format!(
            "{}.{}{}",
            f.raster,
            f.band,
            if vb.is_some() {
                ""
            } else if cover.is_some() || canopy.is_some() || d.dem_max_rough > 0.0 {
                " (crowns excluded by cover/canopy/planarity)"
            } else {
                " (no vegetation band: crowns over roofs count as roof)"
            }
        );
        return Ok(Height { r: r.clone(), hb, vb, cover, canopy, name: f.raster.clone(), src });
    }
    let names: Vec<&str> = d.from.iter().map(|f| f.raster.as_str()).collect();
    Err(if lacking.is_empty() { format!("none of the rasters {names:?} here") } else { lacking.join("; ") })
}

fn is_open_canopy(b: &observe::world::Bld) -> bool {
    b.b.open || matches!(b.b.kind.as_deref(), Some("roof" | "canopy" | "carport" | "shelter"))
}

fn is_estimated_height(b: &observe::world::Bld) -> bool {
    b.b.attr_sources.get("eave").is_some_and(|s| {
        let l = s.to_ascii_lowercase();
        l.contains("microsoft") || l.contains("google") || l.contains("ml")
    })
}

pub fn run(w: &mut World) -> Result<()> {
    let d: Def = w.def("building_height")?;
    let h = match height_raster(w, &d) {
        Ok(h) => h,
        Err(why) => {
            w.ledger.gap("building heights measured", why);
            return Ok(());
        }
    };
    use rayon::prelude::*;
    w.ledger.param("building_height.raster", json!(h.src), true, 1);
    let tops: Vec<Option<(f64, bool)>> = w.bld.par_iter().map(|b| top_of(&h, &b.poly, &d)).collect();
    let (mut measured, mut conflicts, mut small) = (0, 0, 0);
    for (b, got) in w.bld.iter_mut().zip(tops) {
        let open = is_open_canopy(b);
        let Some((top, median)) = got else { continue };
        let area = geo::Area::unsigned_area(&b.poly);
        let unstated = b.claim.f("height").is_none() && b.claim.f("levels").is_none();
        let tall_kind = matches!(b.b.kind.as_deref(), Some("tower" | "chimney" | "silo" | "water_tower" | "bunker" | "lighthouse" | "minaret" | "bell_tower" | "spire"));
        if unstated && !tall_kind && area < d.tiny_area && top > d.tiny_max_height {
            continue;
        }
        if open && top > 5.5 {
            let estimated = is_estimated_height(b);
            let explicit_high = b.claim.f("height").filter(|s| *s > 5.5 && !estimated);
            let matches_stated = explicit_high.is_some_and(|stated| (stated - top).abs() <= d.conflict_m);
            if !matches_stated {
                continue;
            }
        }
        small += usize::from(median);
        if let Some(stated) = b.claim.f("height") {
            let estimated = is_estimated_height(b);
            if (stated - top).abs() > d.conflict_m {
                let keep_stated = !estimated && !open && h.name == "dem";
                w.ledger.conflicts.push(format!(
                    "building {}: height {:.1} m stated, {:.1} m measured in {} ({})",
                    b.claim.key(),
                    stated,
                    top,
                    h.name,
                    if keep_stated { "stated kept" } else { "measured kept" }
                ));
                conflicts += 1;
                if keep_stated {
                    continue;
                }
            }
        } else if let Some(lv) = b.claim.f("levels").filter(|lv| *lv >= 2.0) {
            let stated_h = b.b.eave.map(|e| e - b.b.base.unwrap_or(0.0)).unwrap_or(lv * 3.0);
            if (stated_h - top).abs() > d.conflict_m {
                let keep_stated = h.name == "dem" && !open && top < stated_h * 0.65;
                w.ledger.conflicts.push(format!(
                    "building {}: levels {:.0} ({:.1} m) stated, {:.1} m measured in {} ({})",
                    b.claim.key(),
                    lv,
                    stated_h,
                    top,
                    h.name,
                    if keep_stated { "stated kept" } else { "measured kept" }
                ));
                conflicts += 1;
                if keep_stated {
                    continue;
                }
            }
        }
        let base = b.b.base.unwrap_or(0.0);
        b.b.eave = Some(base + top);
        b.b.ridge = Some(base + top);
        b.b.attr_sources.insert("eave".into(), h.src.clone());
        b.b.attr_sources.insert("ridge".into(), h.src.clone());
        measured += 1;
    }
    w.ledger.observe(&format!("building heights measured in {}", h.src), measured);
    w.ledger.observe(&format!("stated building heights {} disagrees with", h.name), conflicts);
    w.ledger.observe("small buildings topped at their median (a crown or chimney over the top)", small);
    Ok(())
}

pub fn top_in(h: &Height, poly: &geo::MultiPolygon, d: &Def) -> Option<f64> {
    top_of(h, poly, d).map(|(t, _)| t)
}

fn plane_roughness(r: &Raster, b: usize, p: P) -> Option<f64> {
    let (fx, fy) = r.px(p);
    let (cx, cy) = (fx.floor() as isize, fy.floor() as isize);
    if cx < 1 || cy < 1 || (cx + 1) as usize >= r.w || (cy + 1) as usize >= r.h {
        return None;
    }
    let mut g = [[0.0f64; 3]; 3];
    let mut sum = 0.0;
    for dy in 0..3 {
        for dx in 0..3 {
            let v = r.get(b, (cx + dx as isize - 1) as usize, (cy + dy as isize - 1) as usize) as f64;
            if !v.is_finite() {
                return None;
            }
            g[dy][dx] = v;
            sum += v;
        }
    }
    let mean = sum / 9.0;
    let ax = (g[0][2] + g[1][2] + g[2][2] - g[0][0] - g[1][0] - g[2][0]) / 6.0;
    let ay = (g[2][0] + g[2][1] + g[2][2] - g[0][0] - g[0][1] - g[0][2]) / 6.0;
    let mut err2 = 0.0;
    for dy in 0..3 {
        for dx in 0..3 {
            let pred = mean + ax * (dx as f64 - 1.0) + ay * (dy as f64 - 1.0);
            let e = g[dy][dx] - pred;
            err2 += e * e;
        }
    }
    Some((err2 / 9.0).sqrt())
}

fn is_crown(h: &Height, p: P, d: &Def, small: bool) -> bool {
    if let Some((vb, min)) = h.vb {
        if h.r.at(vb, p).is_none_or(|v| v as f64 >= min) {
            return true;
        }
        if !small {
            return false;
        }
    }
    if h.cover.as_ref().is_some_and(|cov| cov.at(p).is_some_and(|c| d.cover_veg_classes.iter().any(|v| v == c))) {
        return true;
    }
    if h.canopy.as_ref().is_some_and(|(cr, cb)| cr.at(*cb, p).is_some_and(|v| v as f64 >= d.canopy_min)) {
        return true;
    }
    false
}

fn top_of(h: &Height, poly: &geo::MultiPolygon, d: &Def) -> Option<(f64, bool)> {
    let area = geo::Area::unsigned_area(poly);
    let small = area < d.small_area;
    let simp = geo::Simplify::simplify(poly, 0.12);
    let src = if simp.0.is_empty() { poly } else { &simp };
    let buf = geo::Buffer::buffer(src, -d.inset);
    let inner = if buf.0.is_empty() { src } else { &buf };
    let bb = geo::BoundingRect::bounding_rect(inner)?;
    let span = (bb.max().x - bb.min().x).max(bb.max().y - bb.min().y);
    let step = d.sample.max(span / 48.0);
    let check_planar = (h.vb.is_none() || small) && d.dem_max_rough > 0.0;
    let mut hs: Vec<f64> = vec![];
    let (mut non_crown_standing, mut planar_standing) = (0usize, 0usize);
    let mut y = bb.min().y + step / 2.0;
    while y < bb.max().y {
        if let Some(iy) = h.r.row_y(y) {
            let mut x = bb.min().x + step / 2.0;
            while x < bb.max().x {
                if let Some(ix) = h.r.col_x(x) {
                    let p = P { x, y };
                    if geo::Contains::contains(inner, &geo::Point(p)) {
                        let z = h.r.get(h.hb, ix, iy);
                        if z.is_finite() {
                            let crown = match h.vb {
                                Some((vb, min)) if !small => h.r.get(vb, ix, iy) as f64 >= min,
                                _ => is_crown(h, p, d, small),
                            };
                            if !crown {
                                let z = z as f64;
                                if check_planar {
                                    let standing = z >= d.min_height;
                                    non_crown_standing += usize::from(standing);
                                    if plane_roughness(&h.r, h.hb, p).is_some_and(|r| r > d.dem_max_rough) {
                                        x += step;
                                        continue;
                                    }
                                    planar_standing += usize::from(standing);
                                }
                                hs.push(z);
                            }
                        }
                    }
                }
                x += step;
            }
        }
        y += step;
    }
    if check_planar && non_crown_standing > 0 && (planar_standing as f64) < d.dem_min_planar_share * non_crown_standing as f64 {
        return None;
    }
    if hs.len() < d.min_samples || (hs.iter().filter(|z| **z >= d.min_height).count() as f64) < d.standing_share * hs.len() as f64 {
        return None;
    }
    hs.sort_by(|a, b| a.total_cmp(b));
    let top = hs[((hs.len() - 1) as f64 * d.quantile).round() as usize];
    let median = hs[hs.len() / 2];
    if geo::Area::unsigned_area(poly) < d.small_area && top - median > d.small_drop {
        return Some((median, true));
    }
    Some((top, false))
}

#[cfg(test)]
mod tests {
    use super::*;
    use map::gx;
    use map::raster::Band;

    fn test_def() -> Def {
        serde_json::from_value(json!({
            "from": [{"raster": "dem", "band": "height"}],
            "inset": 0.5,
            "sample": 0.5,
            "quantile": 0.9,
            "min_samples": 8,
            "min_height": 2.0,
            "standing_share": 0.5,
            "conflict_m": 2.0,
            "small_area": 40.0,
            "small_drop": 1.5,
            "cover_veg_classes": ["tree", "vegetation"],
            "canopy_raster": "canopy",
            "canopy_band": "height",
            "canopy_min": 2.5,
            "dem_max_rough": 0.35,
            "dem_min_planar_share": 0.5
        }))
        .unwrap()
    }

    fn make_dem(w: usize, h: usize, cell: f64, vals: Vec<f32>) -> Height {
        let proj = map::proj::Proj::new(0.0, 0.0);
        let half_w = w as f64 * cell * 0.5;
        let half_h = h as f64 * cell * 0.5;
        let (slat, wlon) = proj.inv(P { x: -half_w, y: -half_h });
        let (nlat, elon) = proj.inv(P { x: half_w, y: half_h });
        let (wm, sm) = map::proj::merc(slat, wlon);
        let (em, nm) = map::proj::merc(nlat, elon);
        let r = Raster {
            source: "dem".into(),
            bands: vec!["height".into()],
            w,
            h,
            data: vec![Band::F32(vals)],
            merc: [wm, sm, em, nm],
            proj,
            shift: P { x: 0.0, y: 0.0 },
        };
        Height { r, hb: 0, vb: None, cover: None, canopy: None, name: "dem".into(), src: "dem.height".into() }
    }

    fn box_poly(half: f64) -> geo::MultiPolygon {
        gx::mp(gx::poly(vec![
            P { x: -half, y: -half },
            P { x: half, y: -half },
            P { x: half, y: half },
            P { x: -half, y: half },
            P { x: -half, y: -half },
        ]))
    }

    #[test]
    fn dem_pitched_roof_measures_ridge_and_rejects_rough_tree_overhang() {
        map::defs::init(&std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../.."));
        let d = test_def();
        let (w, h, cell) = (40, 40, 0.5);
        let mut vals = vec![0.0f32; w * h];
        for j in 0..h {
            for i in 0..w {
                let x = -10.0 + (i as f64 + 0.5) * cell;
                let y = -10.0 + (j as f64 + 0.5) * cell;
                if x.abs() <= 5.0 && y.abs() <= 5.0 {
                    vals[j * w + i] = (8.0 - 0.6 * x.abs()) as f32;
                }
            }
        }
        let poly = box_poly(5.0);
        let (top_clean, _) = top_of(&make_dem(w, h, cell, vals.clone()), &poly, &d).unwrap();
        assert!((top_clean - 8.0).abs() < 0.5, "clean gabled roof should measure near 8.0 m, got {top_clean}");

        for j in 0..h {
            for i in 0..w {
                let x = -10.0 + (i as f64 + 0.5) * cell;
                let y = -10.0 + (j as f64 + 0.5) * cell;
                if x > 2.5 && x <= 5.0 && y > 2.5 && y <= 5.0 {
                    vals[j * w + i] = if (i + j) % 2 == 0 { 22.0 } else { 14.0 };
                }
            }
        }
        let (top_overhung, _) = top_of(&make_dem(w, h, cell, vals.clone()), &poly, &d).unwrap();
        assert!(top_overhung < 9.0 && top_overhung > 6.5, "rough tree overhang should be excluded, got {top_overhung}");

        for j in 0..h {
            for i in 0..w {
                let x = -10.0 + (i as f64 + 0.5) * cell;
                let y = -10.0 + (j as f64 + 0.5) * cell;
                if x.abs() <= 5.0 && y.abs() <= 5.0 && y > -2.0 {
                    vals[j * w + i] = if (i + j) % 2 == 0 { 21.0 } else { 12.0 };
                }
            }
        }
        assert!(top_of(&make_dem(w, h, cell, vals), &poly, &d).is_none(), "crown-buried roof should not be measured from canopy");
    }

    #[test]
    fn open_canopy_and_estimated_height_helpers_work_with_observed_buildings() {
        let poly = box_poly(4.0);
        let mk = |kind: &str, open: bool, eave: Option<f64>, src: Option<&str>| {
            let mut attr_sources = std::collections::BTreeMap::new();
            if let Some(s) = src {
                attr_sources.insert("eave".into(), s.into());
            }
            observe::world::Bld {
                b: map::area::ObservedBuilding { kind: Some(kind.into()), open, base: Some(0.0), eave, ridge: eave, attr_sources, ..Default::default() },
                poly: poly.clone(),
                claim: map::claims::Claim { source: String::new(), unit: String::new(), fid: String::new(), kind: "building".into(), geom: map::claims::Geom::Area(poly.clone()), attrs: Default::default(), priority: 0, attrs_only: false },
            }
        };
        let blds = vec![
            mk("roof", true, Some(16.0), None),
            mk("shelter", false, Some(15.0), Some("microsoft-ml")),
            mk("house", false, Some(16.0), Some("osm")),
        ];
        assert!(is_open_canopy(&blds[0]));
        assert!(is_open_canopy(&blds[1]));
        assert!(!is_open_canopy(&blds[2]));
        assert!(!is_estimated_height(&blds[0]));
        assert!(is_estimated_height(&blds[1]));
        assert!(!is_estimated_height(&blds[2]));
    }

    #[test]
    fn lidar_height_overrides_noisy_osm_height_tag() {
        map::defs::init(&std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../.."));
        let (w_px, h_px, cell) = (40, 40, 0.5);
        let mut vals = vec![0.0f32; w_px * h_px];
        for j in 0..h_px {
            for i in 0..w_px {
                let x = -10.0 + (i as f64 + 0.5) * cell;
                let y = -10.0 + (j as f64 + 0.5) * cell;
                if x.abs() <= 5.0 && y.abs() <= 5.0 {
                    vals[j * w_px + i] = 8.1;
                }
            }
        }
        let proj = map::proj::Proj::new(0.0, 0.0);
        let (slat, wlon) = proj.inv(P { x: -10.0, y: -10.0 });
        let (nlat, elon) = proj.inv(P { x: 10.0, y: 10.0 });
        let (wm, sm) = map::proj::merc(slat, wlon);
        let (em, nm) = map::proj::merc(nlat, elon);
        let lidar = Raster {
            source: "lidar".into(),
            bands: vec!["height".into(), "multi".into()],
            w: w_px,
            h: h_px,
            data: vec![Band::F32(vals), Band::F32(vec![0.0f32; w_px * h_px])],
            merc: [wm, sm, em, nm],
            proj,
            shift: P { x: 0.0, y: 0.0 },
        };
        let poly = box_poly(5.0);
        let mut attrs = std::collections::BTreeMap::new();
        attrs.insert("height".into(), json!(15.1));
        let claim = map::claims::Claim {
            source: "osm".into(),
            unit: "osm".into(),
            fid: "1".into(),
            kind: "building".into(),
            geom: map::claims::Geom::Area(poly.clone()),
            attrs,
            priority: 50,
            attrs_only: false,
        };
        let mut world = observe::world::World::new(
            observe::world::Place { lat: 0.0, lon: 0.0, half: 20.0, label: "t".into() },
            map::claims::ByKind::new(vec![]),
            vec![],
            map::ledger::Ledger::default(),
        );
        world.rasters.push(lidar);
        world.bld.push(observe::world::Bld {
            b: map::area::ObservedBuilding { base: Some(0.0), eave: Some(15.1), ridge: Some(15.1), ..Default::default() },
            poly,
            claim,
        });
        run(&mut world).expect("building_height succeeds");
        let eave = world.bld[0].b.eave.unwrap();
        assert!((eave - 8.1).abs() < 0.2, "expected LiDAR 8.1m to override noisy 15.1m OSM tag, got {eave}");
        assert!(world.bld[0].claim.attrs.get("height").is_some_and(|v| v == 15.1));
        assert_eq!(world.bld[0].b.levels, None);
        assert!(!world.bld[0].b.attr_sources.contains_key("levels"));
    }

    #[test]
    fn lidar_leaves_unobserved_base_and_levels_none_without_mutating_claim() {
        map::defs::init(&std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../.."));
        let (w_px, h_px) = (200, 40);
        let vals = vec![8.2f32; w_px * h_px];
        let proj = map::proj::Proj::new(0.0, 0.0);
        let (slat, wlon) = proj.inv(P { x: -50.0, y: -10.0 });
        let (nlat, elon) = proj.inv(P { x: 50.0, y: 10.0 });
        let (wm, sm) = map::proj::merc(slat, wlon);
        let (em, nm) = map::proj::merc(nlat, elon);
        let lidar = Raster {
            source: "lidar".into(),
            bands: vec!["height".into(), "multi".into(), "dtm".into()],
            w: w_px,
            h: h_px,
            data: vec![Band::F32(vals), Band::F32(vec![0.0f32; w_px * h_px]), Band::F32(vec![50.0f32; w_px * h_px])],
            merc: [wm, sm, em, nm],
            proj,
            shift: P { x: 0.0, y: 0.0 },
        };
        let mut world = observe::world::World::new(
            observe::world::Place { lat: 0.0, lon: 0.0, half: 60.0, label: "t".into() },
            map::claims::ByKind::new(vec![]),
            vec![],
            map::ledger::Ledger::default(),
        );
        world.rasters.push(lidar);
        for k in 0..11 {
            let x0 = -45.0 + k as f64 * 8.0;
            let poly = gx::mp(gx::rect_poly(x0, -3.5, x0 + 6.0, 3.5));
            let levels = if k < 10 { Some(2.0) } else { None };
            world.bld.push(observe::world::Bld {
                b: map::area::ObservedBuilding {
                    id: k,
                    class: Some("house".into()),
                    levels,
                    ..Default::default()
                },
                poly: poly.clone(),
                claim: map::claims::Claim {
                    source: "osm".into(),
                    unit: "osm".into(),
                    fid: format!("b{k}"),
                    kind: "building".into(),
                    geom: map::claims::Geom::Area(poly),
                    attrs: Default::default(),
                    priority: 50,
                    attrs_only: false,
                },
            });
        }
        run(&mut world).expect("building_height succeeds");
        let target = &world.bld[10];
        assert_eq!(target.b.base, None);
        assert_eq!(target.b.attr_sources.get("base"), None);
        assert_eq!(target.b.levels, None);
        assert_eq!(target.b.attr_sources.get("levels"), None);
        assert!((target.b.eave.unwrap() - 8.2).abs() < 1e-4);
        assert!(target.claim.attrs.get("height").is_none());
    }
}
