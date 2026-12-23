use map::area::ObservedDoor;
use map::gx::{self, P};
use observe::world::{Bld, World};
use anyhow::Result;
use geo::BoundingRect;
use serde::Deserialize;

fn default_street_reach() -> f64 {
    45.0
}

#[derive(Deserialize)]
struct Def {
    snap: f64,
    #[serde(default = "default_street_reach")]
    street_reach: f64,
}

pub(crate) fn on_wall(poly: &geo::MultiPolygon, p: P) -> Option<(P, P, f64)> {
    let mut best: Option<(P, P, f64)> = None;
    for pg in &poly.0 {
        let pg = geo::Orient::orient(pg, geo::orient::Direction::Default);
        for s in pg.exterior().0.windows(2) {
            let (q, _) = gx::seg_closest(p, s[0], s[1]);
            let dd = gx::dist(p, q);
            if best.is_none_or(|b| dd < b.2) {
                let t = gx::norm(gx::sub(s[1], s[0]));
                best = Some((q, gx::mul(gx::perp(t), -1.0), dd));
            }
        }
    }
    best
}

fn door_kind(b: &Bld) -> String {
    if b.b.shop || b.b.class.as_deref() == Some("commercial") {
        "shop".into()
    } else {
        "yes".into()
    }
}

pub fn run(w: &mut World) -> Result<()> {
    use rayon::prelude::*;
    let d: Def = w.def("door")?;
    let bld_bbs: Vec<Option<geo::Rect>> = w.bld.iter().map(|b| b.poly.bounding_rect()).collect();
    let entrances: Vec<(P, String, Option<f64>, Option<f64>, String)> = w
        .facts
        .get("entrance")
        .iter()
        .filter_map(|c| {
            Some((
                c.point()?,
                c.s("type").unwrap_or("yes").to_string(),
                c.f("width"),
                c.f("height"),
                c.source.clone(),
            ))
        })
        .collect();
    let mut mapped = 0;
    let mapped_per_bld: Vec<Vec<ObservedDoor>> = w
        .bld
        .par_iter()
        .zip(&bld_bbs)
        .map(|(b, bb)| {
            let mut out = Vec::new();
            let Some(r) = bb else { return out };
            for (p, kind, width, height, source) in &entrances {
                if p.x < r.min().x - d.snap || p.x > r.max().x + d.snap || p.y < r.min().y - d.snap || p.y > r.max().y + d.snap {
                    continue;
                }
                if let Some((q, n, dd)) = on_wall(&b.poly, *p) {
                    if dd <= d.snap {
                        out.push(ObservedDoor {
                            p: gx::round_pt(q),
                            dir: [n.x, n.y],
                            width: *width,
                            height: *height,
                            kind: kind.clone(),
                            source: source.clone(),
                        });
                    }
                }
            }
            out
        })
        .collect();
    for (b, ds) in w.bld.iter_mut().zip(mapped_per_bld) {
        if let Some(first_src) = ds.first().map(|x| x.source.clone()) {
            b.b.attr_sources.entry("doors".into()).or_insert(first_src);
        }
        mapped += ds.len();
        b.b.doors.extend(ds);
    }

    let mut photo_doors = 0usize;
    let facade_claims = w.facts.get("facade");
    if !facade_claims.is_empty() && !w.bld.is_empty() {
        let mut photo_added = vec![0usize; w.bld.len()];
        for c in facade_claims {
            let Some(cam_pos) = c.point() else { continue };
            let Some(doors_arr) = c.attrs.get("doors").and_then(|v| v.as_array()) else { continue };
            if doors_arr.is_empty() {
                continue;
            }
            let cam_hdg = c
                .f("cam_heading")
                .or_else(|| c.f("heading").map(|h| h - c.f("az_offset_deg").unwrap_or(0.0)));
            let Some(hdg) = cam_hdg else { continue };
            for item in doors_arr {
                let Some(az_off) = item.get("az_offset_deg").and_then(|v| v.as_f64()) else { continue };
                let a = (hdg + az_off).to_radians();
                let dir = P { x: a.sin(), y: a.cos() };
                let mut best: Option<(usize, f64)> = None;
                for (bi, (b, bb)) in w.bld.iter().zip(&bld_bbs).enumerate() {
                    if !bb.as_ref().is_some_and(|r| crate::walls::ray_bbox_hit(cam_pos, dir, d.street_reach, r)) {
                        continue;
                    }
                    if let Some(t) = crate::walls::ray_poly_hit(cam_pos, dir, d.street_reach, &b.poly) {
                        if best.is_none_or(|x| t < x.1) {
                            best = Some((bi, t));
                        }
                    }
                }
                let Some((bi, t)) = best else { continue };
                if t <= 0.1 || photo_added[bi] >= 2 {
                    continue;
                }
                let b = &w.bld[bi];
                if b.b.open || b.b.class.as_deref() == Some("outbuilding") {
                    continue;
                }
                let hit_p = gx::add(cam_pos, gx::mul(dir, t));
                let Some((q, n, dd)) = on_wall(&b.poly, hit_p) else { continue };
                if dd > 1.0 || gx::dot(n, gx::sub(cam_pos, q)) <= 0.0 {
                    continue;
                }
                if b.b.doors.iter().any(|existing| gx::dist(P { x: existing.p[0], y: existing.p[1] }, q) < 2.5) {
                    continue;
                }
                let kind = door_kind(b);
                w.bld[bi].b.doors.push(ObservedDoor {
                    p: gx::round_pt(q),
                    dir: [n.x, n.y],
                    width: None,
                    height: None,
                    kind,
                    source: "street_photos".into(),
                });
                w.bld[bi].b.attr_sources.entry("doors".into()).or_insert_with(|| "street_photos".into());
                photo_added[bi] += 1;
                photo_doors += 1;
            }
        }
    }

    w.ledger.observe("doors from mapped entrances", mapped);
    w.ledger.observe("doors ray-projected from street photos", photo_doors);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use geo::MultiPolygon;
    use map::area::ObservedBuilding;
    use map::claims::{ByKind, Claim, Geom};
    use map::ledger::Ledger;
    use observe::world::{LotW, Place};
    use std::collections::BTreeMap;

    #[test]
    fn stage1_door_places_street_photo_doors_and_leaves_walk_only_buildings_empty() {
        map::defs::init(&std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../.."));
        let b1_poly = gx::mp(gx::rect_poly(-5.0, 10.0, 5.0, 20.0));
        let b2_poly = gx::mp(gx::rect_poly(20.0, 10.0, 30.0, 20.0));
        let mk_bld = |id: usize, fid: &str, poly: MultiPolygon| Bld {
            b: ObservedBuilding { id, fid: fid.into(), class: Some("house".into()), rings: gx::rings_of(&poly), ..Default::default() },
            poly: poly.clone(),
            claim: Claim { kind: "building".into(), source: "osm".into(), unit: String::new(), fid: fid.into(), priority: 10, attrs_only: false, geom: Geom::Area(poly), attrs: Default::default() },
        };
        let mut f_attrs = BTreeMap::new();
        f_attrs.insert("cam_heading".into(), serde_json::json!(0.0));
        f_attrs.insert("heading".into(), serde_json::json!(0.0));
        f_attrs.insert("az_offset_deg".into(), serde_json::json!(0.0));
        f_attrs.insert("doors".into(), serde_json::json!([{"az_offset_deg": 0.0, "cx": 0.5, "cy": 0.7, "area_frac": 0.02}]));
        let facade = Claim {
            kind: "facade".into(),
            source: "street_read".into(),
            unit: "street_read".into(),
            fid: "p1_facade_0".into(),
            priority: 0,
            attrs_only: false,
            geom: Geom::Point(P { x: 0.0, y: 0.0 }),
            attrs: f_attrs,
        };
        let mut w = World::new(Place { lat: 0.0, lon: 0.0, half: 100.0, label: "t".into() }, ByKind::new(vec![facade]), vec![], Ledger::default());
        w.bld = vec![mk_bld(0, "b1", b1_poly), mk_bld(1, "b2", b2_poly)];
        let mut lot2 = LotW::new(0, gx::mp(gx::rect_poly(15.0, 0.0, 35.0, 25.0)), "parcel", Some("residential".into()));
        lot2.rec.buildings = vec![1];
        lot2.drive = Some(gx::mp(gx::rect_poly(20.0, 0.0, 24.0, 10.0)));
        lot2.walk = Some(gx::mp(gx::rect_poly(27.0, 0.0, 29.0, 10.0)));
        w.lots = vec![lot2];
        run(&mut w).unwrap();
        assert_eq!(w.bld[0].b.doors.len(), 1);
        assert_eq!(w.bld[0].b.doors[0].source, "street_photos");
        assert_eq!(w.bld[0].b.attr_sources.get("doors").map(String::as_str), Some("street_photos"));
        assert!((w.bld[0].b.doors[0].p[1] - 10.0).abs() < 0.1);
        assert!(w.bld[1].b.doors.is_empty());
    }
}
