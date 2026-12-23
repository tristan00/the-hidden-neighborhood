use map::claims::matches;
use map::grid::Mask;
use map::gx::{self, P};
use observe::world::World;
use anyhow::Result;
use geo::{Area, Euclidean, Intersects, Length, MultiPolygon, Polygon};
use serde::Deserialize;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Def {
    paved: Vec<String>,
    min_area: f64,
    touch: f64,
    open: f64,
    smooth: f64,
    path_classes: String,
    path_width: f64,
    walk_surface: String,
    patio_surface: String,
    max_lot_area: f64,
    max_walk_area: f64,
    max_patio_area: f64,
    max_walk_width: f64,
    residential_land_use: String,
    commercial_land_use: String,
    excluded_land_use: String,
}

fn keep_imagery_part(poly: &Polygon, is_walk: bool, d: &Def) -> bool {
    let area = poly.unsigned_area();
    if area < d.min_area {
        return false;
    }
    if is_walk {
        let perim = Euclidean.length(poly.exterior()) + poly.interiors().iter().map(|r| Euclidean.length(r)).sum::<f64>();
        let mean_width = if perim > 0.0 { 2.0 * area / perim } else { f64::INFINITY };
        area <= d.max_walk_area && mean_width <= d.max_walk_width
    } else {
        area <= d.max_patio_area
    }
}

fn is_residential_lot(lot: &observe::world::LotW, d: &Def) -> bool {
    if lot.rec.dwelling == Some(false) {
        return false;
    }
    if lot.rec.land_use.as_deref().is_some_and(|u| matches(Some(u), &d.excluded_land_use)) {
        return false;
    }
    lot.rec.dwelling == Some(true)
        || lot.rec.land_use.as_deref().is_some_and(|u| matches(Some(u), &d.residential_land_use))
}

fn allows_imagery_walk(lot: &observe::world::LotW, d: &Def) -> bool {
    is_residential_lot(lot, d) && lot.poly.unsigned_area() <= d.max_lot_area
}

fn allows_path_walk(lot: &observe::world::LotW, d: &Def) -> bool {
    if lot.poly.unsigned_area() > d.max_lot_area {
        return false;
    }
    is_residential_lot(lot, d)
        || lot.rec.land_use.as_deref().is_some_and(|u| matches(Some(u), &d.commercial_land_use))
}

pub fn run(w: &mut World) -> Result<()> {
    let d: Def = w.def("walk")?;
    let Some(cov) = w.cover.clone() else {
        w.ledger.gap("walks and patios from imagery", "no aerial cover here");
        return Ok(());
    };
    let classes: Vec<&str> = d.paved.iter().map(String::as_str).collect();
    if !cov.has_any(&classes) {
        w.ledger.gap("walks and patios from imagery", "no paved cover classified in aerial cover here");
    }
    let paths: Vec<Vec<P>> = w.facts.get("path").iter().filter(|c| matches(c.s("class"), &d.path_classes)).filter_map(|c| c.line().cloned()).collect();
    let blds = gx::union_all(&w.bld.iter().map(|b| b.poly.clone()).collect::<Vec<_>>());
    let (mut walks, mut patios, mut mapped) = (0, 0, 0);
    let lot_results: Vec<Option<(usize, MultiPolygon, MultiPolygon, usize)>> = {
        use rayon::prelude::*;
        (0..w.lots.len())
            .into_par_iter()
            .map(|li| {
                let lot_poly = &w.lots[li].poly;
                let buildings = &w.lots[li].rec.buildings;
                if buildings.is_empty() {
                    return None;
                }
                let drive = w.lots[li].drive.clone().unwrap_or_else(gx::empty);
                let allows_img = allows_imagery_walk(&w.lots[li], &d);
                let allows_paths = allows_path_walk(&w.lots[li], &d);
                if !allows_img && !allows_paths {
                    return None;
                }
                let blds_in: Vec<MultiPolygon> = buildings.iter().map(|&bi| geo::Buffer::buffer(&w.bld[bi].poly, d.touch)).collect();
                let blds_touch = gx::union_all(&blds_in);
                let mut reach_parts: Vec<MultiPolygon> = w.lots[li].front.iter().map(|(a, b)| gx::strip(&[*a, *b], d.touch, d.touch)).collect();
                if !drive.0.is_empty() {
                    reach_parts.push(geo::Buffer::buffer(&drive, d.touch));
                }
                if !w.net.outer.0.is_empty() {
                    let near_street = gx::inter(&w.net.outer, &geo::Buffer::buffer(lot_poly, d.touch));
                    if !near_street.0.is_empty() {
                        reach_parts.push(geo::Buffer::buffer(&near_street, d.touch));
                    }
                }
                let reach_geom = gx::union_all(&reach_parts);
                let (mut walk, mut patio) = (gx::empty(), gx::empty());
                if allows_img {
                    let win = cov.mask(&classes, lot_poly, d.touch);
                    let free = Mask::of(&win, &gx::minus(&gx::minus(&gx::minus(lot_poly, &blds), &drive), &gx::parts_near(&w.mapped, lot_poly)));
                    let paved = win.and(&free).open(d.open);
                    let near_house = Mask::of(&win, &blds_touch);
                    let reach = Mask::of(&win, &reach_geom);
                    let (mut wk, mut pt) = (Mask::like(&win), Mask::like(&win));
                    for part in paved.parts() {
                        if (part.len() as f64) * win.cell * win.cell < d.min_area || !part.iter().any(|&k| near_house.v[k]) {
                            continue;
                        }
                        let target = if part.iter().any(|&k| reach.v[k]) { &mut wk } else { &mut pt };
                        for k in part {
                            target.v[k] = true;
                        }
                    }
                    walk = MultiPolygon(wk.polys(d.smooth).0.into_iter().filter(|p| keep_imagery_part(p, true, &d)).collect());
                    patio = MultiPolygon(pt.polys(d.smooth).0.into_iter().filter(|p| keep_imagery_part(p, false, &d)).collect());
                }
                let mut mapped_n = 0usize;
                if allows_paths && !blds_touch.0.is_empty() && !reach_geom.0.is_empty() {
                    let mine: Vec<MultiPolygon> = paths
                        .iter()
                        .filter(|l| {
                            let ls = geo::LineString::new(l.to_vec());
                            ls.intersects(lot_poly) && ls.intersects(&blds_touch) && ls.intersects(&reach_geom)
                        })
                        .map(|l| gx::strip(l, d.path_width / 2.0, d.path_width / 2.0))
                        .collect();
                    mapped_n = mine.len();
                    if !mine.is_empty() {
                        walk = gx::union_all(&[walk, gx::union_all(&mine)]);
                    }
                }
                let walk = MultiPolygon(gx::clean(gx::minus(&gx::minus(&gx::inter(&walk, lot_poly), &blds), &drive)).0.into_iter().filter(|p| keep_imagery_part(p, true, &d)).collect());
                let patio = gx::clean(gx::minus(&gx::inter(&patio, lot_poly), &blds));
                Some((li, walk, patio, mapped_n))
            })
            .collect()
    };
    for (li, walk, patio, mapped_n) in lot_results.into_iter().flatten() {
        mapped += mapped_n;
        let emit_surface = is_residential_lot(&w.lots[li], &d);
        if !walk.0.is_empty() {
            if emit_surface {
                walks += 1;
                w.surface(&d.walk_surface, &walk, Some(li), "imagery");
            }
            w.lots[li].walk = Some(walk);
        }
        if !patio.0.is_empty() && emit_surface {
            patios += 1;
            w.surface(&d.patio_surface, &patio, Some(li), "imagery");
        }
    }
    w.ledger.observe("lots with a walk seen in the imagery or mapped", walks);
    w.ledger.observe("mapped footpaths inside lots", mapped);
    w.ledger.observe("lots with a patio seen in the imagery", patios);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use map::area::ObservedBuilding;
    use map::claims::{ByKind, Claim, Geom};
    use map::ledger::Ledger;
    use observe::cover::Cover;
    use observe::world::{Bld, LotW, Place};

    #[test]
    fn park_and_industrial_lots_do_not_emit_giant_imagery_walk_or_patio() {
        let root = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
        map::defs::init(&root);
        let mut w = World::new(Place { lat: 52.21, lon: 5.39, half: 120.0, label: "nl_0013".into() }, ByKind::default(), vec![], Ledger::default());
        let b_res = gx::mp(gx::rect_poly(-50.0, -50.0, -40.0, -40.0));
        let b_park = gx::mp(gx::rect_poly(10.0, 10.0, 18.0, 18.0));
        let b_ind = gx::mp(gx::rect_poly(-50.0, 10.0, -40.0, 20.0));
        for (id, poly) in [(0, b_res), (1, b_park), (2, b_ind)] {
            w.bld.push(Bld {
                b: ObservedBuilding { id, class: Some("house".into()), rings: gx::rings_of(&poly), ..Default::default() },
                poly: poly.clone(),
                claim: Claim { kind: "building".into(), source: "osm".into(), unit: String::new(), fid: format!("b{id}"), priority: 1, attrs_only: false, geom: Geom::Area(poly), attrs: Default::default() },
            });
        }
        let mut lot_res = LotW::new(0, gx::mp(gx::rect_poly(-55.0, -55.0, -30.0, -30.0)), "parcel", Some("residential".into()));
        lot_res.rec.dwelling = Some(true);
        lot_res.rec.buildings = vec![0];
        let mut lot_park = LotW::new(1, gx::mp(gx::rect_poly(0.0, 0.0, 110.0, 110.0)), "parcel", Some("park".into()));
        lot_park.rec.buildings = vec![1];
        let mut lot_ind = LotW::new(2, gx::mp(gx::rect_poly(-60.0, 0.0, -5.0, 60.0)), "parcel", Some("industrial".into()));
        lot_ind.rec.buildings = vec![2];
        w.lots = vec![lot_res, lot_park, lot_ind];
        let n = 240usize;
        let cell = 1.0;
        let mut cls = vec![0u8; n * n];
        for j in 0..n {
            let y = -120.0 + (j as f64 + 0.5) * cell;
            for i in 0..n {
                let x = -120.0 + (i as f64 + 0.5) * cell;
                let res_patio = (-40.0..=-35.0).contains(&x) && (-48.0..=-42.0).contains(&y);
                let park_slab = (18.0..=100.0).contains(&x) && (10.0..=90.0).contains(&y);
                let ind_yard = (-40.0..=-10.0).contains(&x) && (10.0..=50.0).contains(&y);
                if res_patio || park_slab || ind_yard {
                    cls[j * n + i] = 1;
                }
            }
        }
        w.cover = Some(Cover {
            cell,
            nx: n,
            ny: n,
            x0: -120.0,
            y0: -120.0,
            names: vec!["grass".into(), "paved".into()],
            class: cls.clone(),
            under: cls,
            layers: std::collections::BTreeMap::new(),
        });
        run(&mut w).unwrap();
        assert_eq!(w.area.surfaces.iter().filter(|s| s.lot == Some(1)).count(), 0);
        assert_eq!(w.area.surfaces.iter().filter(|s| s.lot == Some(2)).count(), 0);
        assert!(w.area.surfaces.iter().any(|s| s.lot == Some(0) && s.kind == "patio"));

        let park_trail = Claim {
            kind: "path".into(),
            source: "osm".into(),
            unit: String::new(),
            fid: "pt0".into(),
            priority: 1,
            attrs_only: false,
            geom: Geom::Line(vec![P { x: 14.0, y: 18.0 }, P { x: 14.0, y: 105.0 }]),
            attrs: [("class".into(), serde_json::json!("footway"))].into(),
        };
        let res_walk_path = Claim {
            kind: "path".into(),
            source: "osm".into(),
            unit: String::new(),
            fid: "rw0".into(),
            priority: 1,
            attrs_only: false,
            geom: Geom::Line(vec![P { x: -45.0, y: -50.0 }, P { x: -45.0, y: -55.0 }]),
            attrs: [("class".into(), serde_json::json!("footway"))].into(),
        };
        let res_stray_path = Claim {
            kind: "path".into(),
            source: "osm".into(),
            unit: String::new(),
            fid: "rs0".into(),
            priority: 1,
            attrs_only: false,
            geom: Geom::Line(vec![P { x: -33.0, y: -35.0 }, P { x: -31.0, y: -35.0 }]),
            attrs: [("class".into(), serde_json::json!("footway"))].into(),
        };
        let mut w2 = World::new(Place { lat: 52.21, lon: 5.39, half: 120.0, label: "ca_qc_0017".into() }, ByKind::new(vec![park_trail, res_walk_path, res_stray_path]), vec![], Ledger::default());
        w2.bld = w.bld.clone();
        w2.lots = w.lots.clone();
        w2.lots[0].front = vec![(P { x: -55.0, y: -55.0 }, P { x: -30.0, y: -55.0 })];
        w2.lots[1].rec.dwelling = Some(false);
        w2.lots[1].rec.land_use = None;
        w2.lots[1].front = vec![(P { x: 0.0, y: 110.0 }, P { x: 110.0, y: 110.0 })];
        w2.cover = w.cover.clone();
        run(&mut w2).unwrap();
        assert_eq!(w2.area.surfaces.iter().filter(|s| s.lot == Some(1) && s.kind == "walk").count(), 0);
        let res_walks: Vec<_> = w2.area.surfaces.iter().filter(|s| s.lot == Some(0) && s.kind == "walk").collect();
        assert_eq!(res_walks.len(), 1);
        assert!(gx::poly_of(&res_walks[0].rings).unsigned_area() < 20.0);
    }
}
