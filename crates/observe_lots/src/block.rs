use map::claims::matches;
use map::gx;
use observe::world::World;
use map::street::StreetWidths;
use anyhow::Result;
use serde::Deserialize;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Def {
    rail_half_width: f64,
    rail_types: String,
    water: String,
}

pub fn run(w: &mut World) -> Result<()> {
    let d: Def = w.def("block")?;
    let sw = StreetWidths::load()?;
    let mut cut = vec![w.net.outer.clone()];
    for e in &w.net.edges {
        let st = &w.area.streets[e.street];
        if e.bridge || st.context || st.class == "tunnel" || matches!(st.class.as_str(), "service" | "parking_aisle" | "driveway") {
            continue;
        }
        if e.hw[0].is_some() && e.hw[1].is_some() {
            continue;
        }
        let (def_hw, def_vg) = sw.half_and_verge(&st.class, None, st.lanes.map(|l| l as f64));
        let side_w = |s: usize| e.hw[s].unwrap_or_else(|| e.hw[1 - s].unwrap_or(def_hw)) + e.verge[s].unwrap_or(def_vg) + e.walk[s].unwrap_or(0.0);
        cut.push(gx::strip(&e.pts, side_w(0), side_w(1)));
    }
    for c in w.facts.get("road_area") {
        if let Some(a) = c.area() {
            if !c.s("bridge").is_some_and(|b| b != "no") && c.s("tunnel").is_none() {
                cut.push(a.clone());
            }
        }
    }
    for c in w.facts.get("rail") {
        if let Some(l) = c.line() {
            if matches(c.s("type"), &d.rail_types) && !c.s("bridge").is_some_and(|b| b != "no") && c.s("tunnel").is_none() {
                cut.push(gx::strip(l, d.rail_half_width, d.rail_half_width));
            }
        }
    }
    for wa in &w.area.water {
        if matches(Some(wa.kind.as_str()), &d.water) {
            cut.push(gx::poly_of(&wa.rings));
        }
    }
    w.blocks = gx::minus(&w.bounds, &gx::union_all(&cut));
    w.area.blocks = gx::rings_of(&w.blocks);
    w.ledger.observe("blocks", w.blocks.0.len());
    Ok(())
}

pub(crate) fn parcel_blocks(w: &World) -> Result<geo::MultiPolygon> {
    let d: Def = map::defs::load("concepts/block")?;
    let sw = StreetWidths::load()?;
    let mut cut = if w.net.edges.is_empty() && !w.net.outer.0.is_empty() {
        vec![w.net.outer.clone()]
    } else {
        vec![]
    };
    for e in &w.net.edges {
        let st = &w.area.streets[e.street];
        if e.bridge || st.context || st.class == "tunnel" || matches!(st.class.as_str(), "service" | "parking_aisle" | "driveway") {
            continue;
        }
        let (def_hw, _) = sw.half_and_verge(&st.class, None, st.lanes.map(|l| l as f64));
        let side_w = |s: usize| e.hw[s].unwrap_or_else(|| e.hw[1 - s].unwrap_or(def_hw));
        cut.push(gx::strip(&e.pts, side_w(0), side_w(1)));
    }
    for c in w.facts.get("road_area") {
        if let Some(a) = c.area() {
            if !c.s("bridge").is_some_and(|b| b != "no") && c.s("tunnel").is_none() {
                cut.push(a.clone());
            }
        }
    }
    for c in w.facts.get("rail") {
        if let Some(l) = c.line() {
            if matches(c.s("type"), &d.rail_types) && !c.s("bridge").is_some_and(|b| b != "no") && c.s("tunnel").is_none() {
                cut.push(gx::strip(l, d.rail_half_width, d.rail_half_width));
            }
        }
    }
    for wa in &w.area.water {
        if matches(Some(wa.kind.as_str()), &d.water) {
            cut.push(gx::poly_of(&wa.rings));
        }
    }
    Ok(gx::minus(&w.bounds, &gx::union_all(&cut)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use geo::Intersects;
    use map::area::ObservedStreet;
    use map::claims::ByKind;
    use map::gx::P;
    use map::ledger::Ledger;
    use observe::world::{Edge, Place};

    #[test]
    fn blocks_exclude_unmeasured_streets_missing_half_width() {
        let root = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
        map::defs::init(&root);
        let mut w = World::new(Place { lat: 65.84, lon: 13.19, half: 40.0, label: "no_0003".into() }, ByKind::default(), vec![], Ledger::default());
        let line = vec![P { x: -40.0, y: 0.0 }, P { x: 40.0, y: 0.0 }];
        w.area.streets.push(ObservedStreet { id: 0, class: "residential".into(), line: gx::line_of(&line), ..Default::default() });
        w.net.edges.push(Edge {
            street: 0,
            pts: line.clone(),
            hw: [None, None],
            verge: [None, None],
            walk: [None, None],
            bridge: false,
            kerb_seen: [false, false],
            curbed: None,
            shared: false,
            walk_line: [None, None],
        });
        run(&mut w).unwrap();
        let carriageway = gx::strip(&line, 4.5, 4.5);
        assert!(!w.blocks.intersects(&carriageway));
        assert_eq!(w.blocks.0.len(), 2);
    }

    #[test]
    fn blocks_ignore_unvalidated_raw_water_facts_when_area_water_is_empty() {
        let root = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
        map::defs::init(&root);
        let huge = map::claims::Claim {
            kind: "water".into(),
            source: "water_planimetric_arcgis".into(),
            unit: String::new(),
            fid: "8245".into(),
            priority: 1,
            attrs_only: false,
            geom: map::claims::Geom::Area(gx::mp(gx::rect_poly(-500.0, -500.0, 500.0, 500.0))),
            attrs: serde_json::from_value(serde_json::json!({ "type": "water" })).unwrap(),
        };
        let mut w = World::new(Place { lat: 43.666, lon: -79.417, half: 40.0, label: "toronto_annex".into() }, ByKind::new(vec![huge]), vec![], Ledger::default());
        run(&mut w).unwrap();
        assert_eq!(w.blocks.0.len(), 1);
    }
}
