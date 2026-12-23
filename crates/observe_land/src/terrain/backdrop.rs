use map::area::{ObservedBackdrop, ObservedFarBuilding, ObservedFarRoad, ObservedHorizon, ObservedTerrain};
use map::gx::{self, P};
use map::land::FarTree;
use map::street::StreetWidths;
use observe::world::World;
use super::elevation::{bilinear, boxed};
use anyhow::Result;
use geo::{Area, BooleanOps, Intersects};
use serde::Deserialize;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Def {
    terrain: Vec<(String, String)>,
    cell: f64,
    lidar: String,
    height_band: String,
    height_attr: String,
    canopy: String,
    tree_block: f64,
    tree_min: f64,
    road: String,
    width_attr: String,
    horizon: (String, String),
    rings: usize,
    far: f64,
    bins: usize,
}

fn horizon(w: &mut World, d: &Def, reach: f64, datum: f64) -> Option<ObservedHorizon> {
    let Some((r, bi)) = w.raster(&d.horizon.0).and_then(|r| Some((r, r.band(&d.horizon.1)?))) else {
        w.ledger.gap("horizon", "no wide elevation raster here");
        return None;
    };
    let near = reach * std::f64::consts::SQRT_2;
    let rings: Vec<f64> = (0..d.rings).map(|k| near * (d.far / near).powf(k as f64 / (d.rings - 1).max(1) as f64)).map(|v| v.round()).collect();
    let mut h = ObservedHorizon {
        rings,
        bins: d.bins,
        z: vec![None; d.rings * d.bins],
        source: format!("{}/{}", d.horizon.0, d.horizon.1),
    };
    let at: Vec<P> = (0..h.z.len()).map(|k| h.node(k / d.bins, k % d.bins)).map(|[x, y, _]| P { x, y }).collect();
    h.z = at.into_iter().map(|p| bilinear(r, bi, p).map(|v| (v - datum) as f32)).collect();
    let obs = h.z.iter().filter(|v| v.is_some()).count();
    if obs == 0 {
        w.ledger.gap("horizon", "the wide elevation raster misses the rings");
        return None;
    }
    w.ledger.observe("horizon ring nodes", obs);
    if obs < h.z.len() {
        w.ledger.gap("horizon ring coverage", format!("{} nodes beyond wide elevation raster (left None)", h.z.len() - obs));
    }
    Some(h)
}

pub fn run(w: &mut World) -> Result<()> {
    let d: Def = w.def("backdrop")?;
    let b: observe::build::BuildDef = map::defs::load("build")?;
    let reach = w.half + b.margin;
    let mut back = ObservedBackdrop { reach, ..Default::default() };
    let datum = w.area.terrain.as_ref().map(|t| t.datum);
    if let (Some(datum), Some((rs, band, r, bi))) = (datum, d.terrain.iter().find_map(|(rs, band)| w.raster(rs).and_then(|r| Some((rs, band, r, r.band(band)?))))) {
        let n = (2.0 * reach / d.cell).round() as usize + 1;
        let smooth = r.pixel_m() > d.cell;
        let z: Vec<Option<f32>> = (0..n * n)
            .map(|k| {
                let p = P { x: -reach + (k % n) as f64 * d.cell, y: -reach + (k / n) as f64 * d.cell };
                let v = if smooth { bilinear(r, bi, p) } else { boxed(r, bi, p, d.cell) };
                v.map(|v| (v - datum) as f32)
            })
            .collect();
        let obs = z.iter().filter(|v| v.is_some()).count();
        if obs > 0 {
            w.ledger.observe("backdrop terrain nodes measured", obs);
            back.terrain = Some(ObservedTerrain { cell: d.cell, x0: -reach, y0: -reach, nx: n, ny: n, datum, z, source: format!("{rs}/{band}") });
        }
    } else {
        w.ledger.gap("backdrop terrain", "no terrain raster here");
    }
    let outside = |m: &geo::MultiPolygon| m.difference(&w.bounds).unsigned_area() > 0.5 * m.unsigned_area();
    let ring = gx::mp(gx::rect_poly(-reach, -reach, reach, reach));
    let lidar = w.raster(&d.lidar).and_then(|r| Some((r, r.band(&d.height_band)?)));
    let (mut stated, mut measured, mut unmeasured) = (0, 0, 0);
    for c in w.facts.get("building") {
        let Some(a) = c.area() else { continue };
        if !a.intersects(&ring) || !outside(a) {
            continue;
        }
        let a = gx::inter(a, &ring);
        let lid = lidar.and_then(|(r, hb)| {
            let rings: Vec<Vec<(f64, f64)>> = gx::rings_of(&a).iter().map(|ring| ring.iter().map(|q| r.px(P { x: q[0], y: q[1] })).collect()).collect();
            let mut v = vec![];
            map::scan::scan_fill(&rings, r.w as i64, r.h as i64, |x, y| v.push(r.get(hb, x as usize, y as usize) as f64));
            map::median(&mut v).filter(|h| *h > 0.0)
        });
        let (height, source) = match (c.f(&d.height_attr), lid) {
            (Some(h), _) => {
                stated += 1;
                (Some(gx::round_pt(P { x: h, y: 0.0 })[0]), c.source.clone())
            }
            (None, Some(h)) => {
                measured += 1;
                (Some(gx::round_pt(P { x: h, y: 0.0 })[0]), d.lidar.clone())
            }
            (None, None) => {
                unmeasured += 1;
                (None, c.source.clone())
            }
        };
        back.buildings.push(ObservedFarBuilding { rings: gx::rings_of(&a), height, source });
    }
    w.ledger.observe("backdrop buildings with a stated height", stated);
    w.ledger.observe("backdrop buildings with a lidar height", measured);
    if unmeasured > 0 {
        w.ledger.gap("backdrop building heights", format!("{unmeasured} backdrop buildings unmeasured (left None)"));
    }
    let norm_road_class = |c: &map::claims::Claim| -> String {
        let raw = c.s("class").unwrap_or("");
        if raw == "service" {
            match c.s("service") {
                Some("driveway") => "driveway".into(),
                Some("parking_aisle" | "drive-through") => "parking_aisle".into(),
                Some("alley") => "alley".into(),
                _ => "service".into(),
            }
        } else if raw.ends_with("_link") {
            "link".into()
        } else {
            raw.to_string()
        }
    };
    let mut road_clearances: Vec<f64> = Vec::new();
    let sw = StreetWidths::load()?;
    for c in w.facts.get(&d.road) {
        let Some(l) = c.line() else { continue };
        if !l.iter().any(|p| !w.in_bounds(*p) && p.x.abs() <= reach && p.y.abs() <= reach) {
            continue;
        }
        let norm_cls = norm_road_class(c);
        let width = c.f(&d.width_attr).filter(|wd| *wd > 0.0).map(|wd| gx::round_pt(P { x: wd, y: 0.0 })[0]);
        let clearance = width.unwrap_or_else(|| {
            if norm_cls.is_empty() {
                0.0
            } else {
                let lanes = c.f("lanes").filter(|v| (1.0..=16.0).contains(v));
                sw.half_and_verge(&norm_cls, None, lanes).0 * 2.0
            }
        });
        road_clearances.push(clearance * 0.5 + 0.5);
        back.roads.push(ObservedFarRoad {
            line: gx::line_of(l),
            width,
            class: norm_cls,
            source: c.source.clone(),
        });
    }
    if let Some(r) = w.raster(&d.canopy) {
        let bld_all = gx::union_all(
            &w.bld
                .iter()
                .map(|b| b.poly.clone())
                .chain(back.buildings.iter().map(|b| gx::poly_of(&b.rings)))
                .collect::<Vec<_>>(),
        );
        let bld_boxes = gx::PolyBoxes::of(&bld_all);
        let mut bld_edges = gx::SegIndex::new();
        bld_edges.add_mp(&bld_all, 0);
        let mut road_idx = gx::SegIndex::new();
        let mut road_half = vec![];
        for (rd, clr) in back.roads.iter().zip(road_clearances) {
            let l: Vec<P> = rd.line.iter().map(|q| P { x: q[0], y: q[1] }).collect();
            road_idx.add_line(&l, road_half.len());
            road_half.push(clr);
        }
        for st in &w.area.streets {
            let l: Vec<P> = st.line.iter().map(|q| P { x: q[0], y: q[1] }).collect();
            road_idx.add_line(&l, road_half.len());
            road_half.push(st.half[0].or(st.half[1]).unwrap_or(0.0) + 0.5);
        }
        let max_road = road_half.iter().copied().fold(0.0f64, f64::max);
        let water_all = gx::union_all(
            &w.area
                .water
                .iter()
                .map(|wb| gx::poly_of(&wb.rings))
                .chain(w.facts.get("water").iter().filter_map(|c| c.area().cloned()))
                .collect::<Vec<_>>(),
        );
        let water_boxes = gx::PolyBoxes::of(&water_all);
        let hb = r.band("height").unwrap_or(0);
        let k = (2.0 * reach / d.tree_block).ceil() as usize;
        let px = r.pixel_m();
        let per = (d.tree_block / px).ceil() as usize;
        for j in 0..k {
            for i in 0..k {
                let (x0, y0) = (-reach + i as f64 * d.tree_block, -reach + j as f64 * d.tree_block);
                let c = P { x: x0 + d.tree_block / 2.0, y: y0 + d.tree_block / 2.0 };
                if w.in_bounds(c) {
                    continue;
                }
                let (mut top, mut at, mut n) = (0.0, c, 0);
                for bb in 0..per {
                    for aa in 0..per {
                        let p = P { x: x0 + (aa as f64 + 0.5) * px, y: y0 + (bb as f64 + 0.5) * px };
                        let h = r.at(hb, p).unwrap_or(0.0) as f64;
                        if h >= d.tree_min {
                            n += 1;
                            if h > top {
                                (top, at) = (h, p);
                            }
                        }
                    }
                }
                if n > 0 {
                    if bld_boxes.contains_pt(at) || bld_edges.near(at, 0.85).is_some() || water_boxes.contains_pt(at) {
                        continue;
                    }
                    if max_road > 0.0 && road_idx.near(at, max_road).is_some_and(|(_, dist, ri)| dist < road_half[ri]) {
                        continue;
                    }
                    let mut crown = 2.0 * (n as f64 * px * px / std::f64::consts::PI).sqrt();
                    if let Some((_, dist, _)) = bld_edges.near(at, crown * 0.5 + 1.0) {
                        let max_crown = (dist - 0.35) * 2.0;
                        if max_crown < 0.8 {
                            continue;
                        }
                        crown = crown.min(max_crown);
                    }
                    back.trees.push(FarTree { p: gx::round_pt(at), height: gx::round_pt(P { x: top, y: 0.0 })[0], crown: gx::round_pt(P { x: crown, y: 0.0 })[0] });
                }
            }
        }
    }
    w.ledger.observe("backdrop trees (canopy blocks beyond the square)", back.trees.len());
    w.ledger.observe("backdrop roads", back.roads.len());
    if let Some(datum) = datum {
        back.horizon = horizon(w, &d, reach, datum);
    }
    w.area.backdrop = Some(back);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use map::area::ObservedStreet;
    use map::claims::{ByKind, Claim, Geom};
    use map::ledger::Ledger;
    use observe::world::Place;

    #[test]
    fn backdrop_roads_leave_unstated_widths_none() {
        map::defs::init(&std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../.."));
        let mk_road = |fid: &str, class: &str, y: f64, width: Option<f64>| {
            let mut attrs = serde_json::Map::new();
            attrs.insert("class".into(), serde_json::json!(class));
            if let Some(w) = width {
                attrs.insert("width".into(), serde_json::json!(w));
            }
            Claim {
                source: "osm".into(),
                unit: String::new(),
                fid: fid.into(),
                kind: "road".into(),
                geom: Geom::Line(vec![P { x: -80.0, y }, P { x: 80.0, y }]),
                attrs: attrs.into_iter().collect(),
                priority: 50,
                attrs_only: false,
            }
        };
        let facts = ByKind::new(vec![
            mk_road("r1", "residential", 60.0, None),
            mk_road("r2", "secondary", 70.0, None),
            mk_road("r3", "primary", 80.0, Some(18.0)),
        ]);
        let mut w = World::new(Place { lat: 0.0, lon: 0.0, half: 40.0, label: "t".into() }, facts, vec![], Ledger::default());
        w.area.streets.push(ObservedStreet { id: 0, class: "residential".into(), half: [Some(3.5), Some(3.5)], ..Default::default() });
        w.area.streets.push(ObservedStreet { id: 1, class: "residential".into(), half: [Some(3.25), Some(3.25)], ..Default::default() });
        w.area.streets.push(ObservedStreet { id: 2, class: "residential".into(), half: [Some(4.0), Some(4.0)], ..Default::default() });
        run(&mut w).unwrap();
        let bk = w.area.backdrop.as_ref().unwrap();
        assert_eq!(bk.roads.len(), 3);
        let r1 = &bk.roads[0];
        assert_eq!(r1.width, None);
        assert_eq!(r1.source, "osm");
        assert_eq!(r1.class, "residential");
        let r2 = &bk.roads[1];
        assert_eq!(r2.width, None);
        assert_eq!(r2.source, "osm");
        assert_eq!(r2.class, "secondary");
        let r3 = &bk.roads[2];
        assert_eq!(r3.width, Some(18.0));
        assert_eq!(r3.source, "osm");
    }
}
