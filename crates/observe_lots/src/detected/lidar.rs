use super::{rect, shape, share_in, Found};
use map::gx::{self, P};
use map::grid::Mask;
use observe::world::World;
use geo::{Contains, Distance, Euclidean, Intersects};
use serde::Deserialize;
use std::collections::BTreeMap;

#[derive(Deserialize, Clone)]
#[serde(deny_unknown_fields)]
pub struct Raised {
    pub kind: String,
    layer: String,
    height: [f64; 2],
    max_spread: f64,
    area: [f64; 2],
    min_fill: f64,
    #[serde(default)]
    min_aspect: f64,
    not_classes: Vec<String>,
    seg_layer: String,
    seg_classes: Vec<String>,
    car_class: String,
    max_car: f64,
    #[serde(default)]
    need: Vec<String>,
    #[serde(default)]
    need_share: f64,
    building_gap: f64,
    #[serde(default)]
    near_house: f64,
    house_class: String,
    ring: f64,
    ground_height: f64,
    ground_share: f64,
    max_ring_in_building: f64,
    imagery: String,
    min_colour_diff: f64,
}

fn colour_diff(w: &World, cv: &observe::cover::Cover, outline: &geo::MultiPolygon, d: &Raised) -> Option<f64> {
    let r = w.raster(&d.imagery)?;
    let bands: Vec<usize> = ["red", "green", "blue"].iter().map(|b| r.band(b)).collect::<Option<_>>()?;
    let ring = map::gx::minus(&geo::Buffer::buffer(outline, d.ring), outline);
    let median = |m: &geo::MultiPolygon| -> Option<Vec<f64>> {
        let rb = geo::BoundingRect::bounding_rect(m)?;
        let mut per: Vec<Vec<f64>> = vec![vec![]; bands.len()];
        let (nx, ny) = ((rb.width() / cv.cell).ceil() as usize, (rb.height() / cv.cell).ceil() as usize);
        for k in 0..nx * ny {
            let q = P { x: rb.min().x + ((k % nx) as f64 + 0.5) * cv.cell, y: rb.min().y + ((k / nx) as f64 + 0.5) * cv.cell };
            if !m.contains(&geo::Point(q)) {
                continue;
            }
            for (c, &b) in bands.iter().enumerate() {
                if let Some(v) = r.at(b, q) {
                    per[c].push(v as f64);
                }
            }
        }
        per.into_iter().map(|mut v| {
            v.sort_by(f64::total_cmp);
            v.get(v.len() / 2).copied()
        }).collect()
    };
    let (a, b) = (median(outline)?, median(&ring)?);
    Some(a.iter().zip(&b).map(|(x, y)| (x - y) * (x - y)).sum::<f64>().sqrt())
}

fn on_ground(cv: &observe::cover::Cover, h: &[f32], bm: &Mask, outline: &geo::MultiPolygon, d: &Raised) -> bool {
    let ring = map::gx::minus(&geo::Buffer::buffer(outline, d.ring), outline);
    let Some(r) = geo::BoundingRect::bounding_rect(&ring) else { return false };
    let (i0, i1) = (((r.min().x - cv.x0) / cv.cell).floor().max(0.0) as usize, (((r.max().x - cv.x0) / cv.cell).ceil().max(0.0) as usize).min(cv.nx));
    let (j0, j1) = (((r.min().y - cv.y0) / cv.cell).floor().max(0.0) as usize, (((r.max().y - cv.y0) / cv.cell).ceil().max(0.0) as usize).min(cv.ny));
    let (mut all, mut in_bld, mut free, mut ground) = (0usize, 0usize, 0usize, 0usize);
    for j in j0..j1 {
        for i in i0..i1 {
            if !ring.contains(&geo::Point(cv.centre(i, j))) {
                continue;
            }
            let k = j * cv.nx + i;
            all += 1;
            if bm.v[k] {
                in_bld += 1;
                continue;
            }
            free += 1;
            let v = h[k] as f64;
            ground += usize::from(v.is_finite() && v <= d.ground_height);
        }
    }
    all > 0 && free > 0 && (in_bld as f64) <= d.max_ring_in_building * all as f64 && (ground as f64) >= d.ground_share * free as f64
}

pub(super) fn raised(w: &World, d: &Raised) -> Result<Vec<Found>, String> {
    let cv = w.cover.as_ref().ok_or("no aerial cover here")?;
    let h = cv.layers.get(&d.layer).ok_or_else(|| format!("no {} layer in the aerial cover here (no lidar)", d.layer))?;
    let seg = cv.layers.get(&d.seg_layer);
    let car = d.seg_classes.iter().position(|c| *c == d.car_class).map(|k| k as f32);
    let not: Vec<u8> = d.not_classes.iter().filter_map(|c| cv.id(c)).collect();
    let mut lots = Mask::empty(cv.nx, cv.ny, cv.x0, cv.y0, cv.cell);
    for l in &w.lots {
        if l.rec.dwelling != Some(false) {
            lots.fill(&l.poly, true);
        }
    }
    let drives = gx::union_all(
        &w.lots
            .iter()
            .filter_map(|l| l.drive.clone())
            .chain(w.area.surfaces.iter().filter(|s| s.kind == "driveway").map(|s| gx::poly_of(&s.rings)))
            .collect::<Vec<_>>(),
    );
    let mut bm = Mask::like(&lots);
    let bld_bbs: Vec<Option<geo::Rect>> = w
        .bld
        .iter()
        .map(|b| {
            bm.fill(&b.poly, true);
            lots.fill(&geo::Buffer::buffer(&b.poly, d.building_gap), false);
            geo::BoundingRect::bounding_rect(&b.poly)
        })
        .collect();
    let mut m = Mask::like(&lots);
    for k in 0..m.v.len() {
        let v = h[k] as f64;
        m.v[k] = lots.v[k] && v.is_finite() && v >= d.height[0] && v <= d.height[1] && !not.contains(&cv.class[k]);
    }
    let houses: Vec<&geo::MultiPolygon> = w.bld.iter().filter(|b| super::is_dwelling_bld(b.b.class.as_deref(), &d.house_class)).map(|b| &b.poly).collect();
    let mut out = vec![];
    for part in m.parts() {
        let pts: Vec<P> = part.iter().map(|&k| cv.centre(k % cv.nx, k / cv.nx)).collect();
        let Some(s) = shape(&pts, cv.cell) else { continue };
        if s.area < d.area[0] || s.area > d.area[1] || s.fill < d.min_fill || s.hw < d.min_aspect * s.hl {
            continue;
        }
        let hs: Vec<f64> = part.iter().map(|&k| h[k] as f64).collect();
        let n = hs.len() as f64;
        let mean = hs.iter().sum::<f64>() / n;
        let sd = (hs.iter().map(|x| (x - mean) * (x - mean)).sum::<f64>() / n).sqrt();
        if sd > d.max_spread {
            continue;
        }
        if let (Some(sg), Some(c)) = (seg, car) {
            if part.iter().filter(|&&k| sg[k] == c).count() as f64 / n > d.max_car {
                continue;
            }
        }
        if !d.need.is_empty() {
            let ids: Vec<f32> = d.need.iter().filter_map(|c| d.seg_classes.iter().position(|x| x == c)).map(|k| k as f32).collect();
            let Some(sg) = seg else { continue };
            if (part.iter().filter(|&&k| ids.contains(&sg[k])).count() as f64 / n) < d.need_share {
                continue;
            }
        }
        let outline = rect(&s);
        if d.near_house > 0.0 && !houses.iter().any(|hp| Euclidean.distance(*hp, &outline) <= d.near_house) {
            continue;
        }
        if share_in(&outline, &drives) >= 0.15 || w.net.outer.intersects(&outline) && share_in(&outline, &w.net.outer) >= 0.05 {
            continue;
        }
        let pt = geo::Point(s.c);
        if w.bld.iter().zip(&bld_bbs).any(|(b, bb)| bb.is_some_and(|r| s.c.x >= r.min().x && s.c.x <= r.max().x && s.c.y >= r.min().y && s.c.y <= r.max().y) && b.poly.contains(&pt)) {
            continue;
        }
        if !on_ground(cv, h, &bm, &outline, d) {
            continue;
        }
        if colour_diff(w, cv, &outline, d).is_some_and(|c| c < d.min_colour_diff) {
            continue;
        }
        let mut attrs = BTreeMap::new();
        attrs.insert("height_spread".into(), format!("{sd:.2}"));
        out.push(Found { kind: d.kind.clone(), outline, c: s.c, u: s.u, height: mean, attrs, source: "lidar".into() });
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use map::area::ObservedBuilding;
    use map::claims::{ByKind, Claim, Geom};
    use map::gx;
    use map::ledger::Ledger;
    use observe::cover::Cover;
    use observe::world::{Bld, LotW, Place};

    #[test]
    fn deck_detected_near_unclassified_building_with_realistic_height_spread() {
        let root = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
        map::defs::init(&root);
        let mut w = World::new(Place { lat: 40.0, lon: -74.0, half: 25.0, label: "us_ne_0042".into() }, ByKind::default(), vec![], Ledger::default());
        let bld = gx::mp(gx::rect_poly(-10.0, -10.0, 0.0, 0.0));
        w.bld.push(Bld {
            b: ObservedBuilding { id: 0, class: None, rings: gx::rings_of(&bld), ..Default::default() },
            poly: bld.clone(),
            claim: Claim { kind: "building".into(), source: "osm".into(), unit: String::new(), fid: "b0".into(), priority: 1, attrs_only: false, geom: Geom::Area(bld), attrs: Default::default() },
        });
        let mut lot = LotW::new(0, gx::mp(gx::rect_poly(-15.0, -15.0, 15.0, 15.0)), "parcel", Some("residential".into()));
        lot.rec.dwelling = Some(true);
        lot.rec.buildings = vec![0];
        w.lots = vec![lot];
        let n = 100usize;
        let cell = 0.5;
        let mut h = vec![0.0f32; n * n];
        for j in 0..n {
            let y = -25.0 + (j as f64 + 0.5) * cell;
            for i in 0..n {
                let x = -25.0 + (i as f64 + 0.5) * cell;
                if (0.5..=4.5).contains(&x) && (-7.0..=-2.0).contains(&y) {
                    h[j * n + i] = if (i + j) % 2 == 0 { 0.42 } else { 0.78 };
                }
            }
        }
        w.cover = Some(Cover {
            cell,
            nx: n,
            ny: n,
            x0: -25.0,
            y0: -25.0,
            names: vec!["grass".into()],
            class: vec![0u8; n * n],
            under: vec![0u8; n * n],
            layers: std::iter::once(("height".into(), h)).collect(),
        });
        let cfg = Raised {
            kind: "deck".into(),
            layer: "height".into(),
            height: [0.15, 1.5],
            max_spread: 0.25,
            area: [6.0, 80.0],
            min_fill: 0.6,
            min_aspect: 0.25,
            not_classes: vec!["tree".into(), "vegetation".into()],
            seg_layer: "seg".into(),
            seg_classes: vec!["impervious".into(), "building".into(), "low_vegetation".into(), "tree".into(), "car".into(), "clutter".into()],
            car_class: "car".into(),
            max_car: 0.3,
            need: vec![],
            need_share: 0.0,
            building_gap: 0.5,
            near_house: 4.5,
            house_class: "house".into(),
            ring: 1.0,
            ground_height: 0.3,
            ground_share: 0.45,
            max_ring_in_building: 0.6,
            imagery: "ortho".into(),
            min_colour_diff: 12.0,
        };
        let found = raised(&w, &cfg).unwrap();
        assert_eq!(found.len(), 1);
        assert!(found[0].c.x > 0.5);
    }
}
