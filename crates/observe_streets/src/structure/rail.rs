use map::claims::matches;
use map::gx::{self, P};
use map::area::ObservedRail;
use observe::world::World;
use geo::{BooleanOps, Intersects};
use serde::Deserialize;

#[derive(Deserialize)]
pub struct Def {
    kind: String,
    types: String,
    off_ground: String,
    gauge_valid: [f64; 2],
    gauge_unit: f64,
    in_street_share: f64,
    sample: f64,
}

fn split_by_street(pts: &[P], street: &geo::MultiPolygon, sample: f64, whole_share: f64) -> Vec<(Vec<P>, bool)> {
    let len = gx::length(pts);
    let n = (len / sample).ceil().max(1.0) as usize;
    let in_at: Vec<(P, bool)> = (0..=n)
        .map(|k| {
            let p = gx::along(pts, len * k as f64 / n as f64).0;
            (p, geo::Contains::contains(street, &geo::Point(p)))
        })
        .collect();
    let hits = in_at.iter().filter(|x| x.1).count();
    if hits == 0 {
        return vec![(pts.to_vec(), false)];
    }
    if hits as f64 >= whole_share * in_at.len() as f64 {
        return vec![(pts.to_vec(), true)];
    }
    let mut out = vec![];
    let mut i = 0usize;
    while i < in_at.len() {
        let state = in_at[i].1;
        let mut j = i + 1;
        while j < in_at.len() && in_at[j].1 == state {
            j += 1;
        }
        let end = j.min(in_at.len() - 1);
        let seg: Vec<P> = in_at[i..=end].iter().map(|x| x.0).collect();
        if seg.len() >= 2 && gx::length(&seg) > gx::gd().eps_len {
            out.push((seg, state));
        }
        i = j;
    }
    out
}

pub fn run(w: &mut World, d: &Def) {
    let mut street_parts = vec![w.net.carriage.clone(), w.net.shared.clone()];
    for e in &w.net.edges {
        let cls = w.area.streets.get(e.street).map_or("", |s| s.class.as_str());
        if e.shared || matches!(cls, "pedestrian" | "living_street" | "footway") {
            let l = e.hw[0].unwrap_or(0.0).max(e.walk[0].unwrap_or(0.0)).max(1.5);
            let r = e.hw[1].unwrap_or(0.0).max(e.walk[1].unwrap_or(0.0)).max(1.5);
            street_parts.push(gx::strip(&e.pts, l, r));
        }
    }
    for kind in ["road", "path", "area", "landuse", "leisure_area"] {
        for c in w.facts.get(kind) {
            let tag_hit = matches(c.s("class"), "pedestrian|footway|living_street")
                || matches(c.s("type"), "pedestrian|footway|plaza|square")
                || matches(c.s("use"), "pedestrian|plaza|square")
                || matches(c.s("place"), "square")
                || (matches(c.s("area"), "yes") && matches(c.s("surface"), "paved|paving_stones|sett|cobblestone|asphalt|concrete|granite"));
            if !tag_hit {
                continue;
            }
            if let Some(a) = c.area() {
                if a.intersects(&w.bounds) {
                    street_parts.push(a.clone());
                }
            } else if let Some(l) = c.line().filter(|_| matches(c.s("class"), "pedestrian|living_street")) {
                street_parts.push(gx::strip(l, 2.0, 2.0));
            }
        }
    }
    let street = gx::union_all(&street_parts);
    let (mut drawn, mut in_street, mut inferred, mut off) = (0, 0, 0, 0);
    let mut out = vec![];
    for c in w.facts.get(&d.kind) {
        if !matches(c.s("type"), &d.types) {
            continue;
        }
        let Some(l) = c.line() else { continue };
        let line = geo::LineString::new(l.clone());
        if !line.intersects(&w.bounds) {
            continue;
        }
        if matches(c.s("tunnel"), &d.off_ground) {
            off += 1;
            continue;
        }
        let stated = c.f("gauge").map(|g| g / d.gauge_unit).filter(|g| *g >= d.gauge_valid[0] && *g <= d.gauge_valid[1]);
        let _ = &mut inferred;
        let kind = c.s("type").unwrap_or("").to_string();
        let electrified = c.s("electrified").map(|s| !matches(Some(s), "no|none|false|0"));
        let voltage = c.f("voltage").filter(|v| *v > 0.0);
        let embedded_attr = c.s("embedded").or(c.s("embedded_rails")).is_some_and(|s| matches(Some(s), "yes|true|1"));
        for piece in w.bounds.clip(&geo::MultiLineString::new(vec![line]), false).0 {
            let pts: Vec<P> = piece.0;
            let len = gx::length(&pts);
            if pts.len() < 2 || len <= gx::gd().eps_len {
                continue;
            }
            let embedded = embedded_attr
                || (kind == "tram" && matches(c.s("surface"), "paved|paving_stones|sett|cobblestone|asphalt|concrete|granite"));
            let elevated = c.s("bridge").is_some_and(|v| !matches(Some(v), "no|false|0"));
            let parts = if elevated || embedded {
                vec![(pts, embedded)]
            } else {
                split_by_street(&pts, &street, d.sample, d.in_street_share)
            };
            for (seg, is_street) in parts {
                in_street += is_street as usize;
                drawn += 1;
                out.push(ObservedRail { kind: kind.clone(), line: gx::line_of(&seg), gauge: stated, in_street: is_street, electrified, voltage, embedded: embedded || is_street, source: c.source.clone() });
            }
        }
    }
    w.area.rails = out;
    w.ledger.observe("rail track pieces above ground or at grade", drawn);
    w.ledger.observe("rail track pieces running in a street's surface", in_street);
    w.ledger.observe("rail track pieces with a stated gauge", w.area.rails.iter().filter(|r| r.gauge.is_some()).count());
    w.ledger.observe("rail track pieces with electrification info", w.area.rails.iter().filter(|r| r.electrified.is_some()).count());
    w.ledger.observe("rail track pieces with stated voltage", w.area.rails.iter().filter(|r| r.voltage.is_some()).count());
    w.ledger.observe("rail tracks in tunnels", off);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn street_running_tram_splits_in_street_segments() {
        map::defs::init(&std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../.."));
        let street = gx::mp(gx::poly(vec![P { x: 0.0, y: -5.0 }, P { x: 30.0, y: -5.0 }, P { x: 30.0, y: 5.0 }, P { x: 0.0, y: 5.0 }, P { x: 0.0, y: -5.0 }]));
        let pts = vec![P { x: 0.0, y: 0.0 }, P { x: 100.0, y: 0.0 }];
        let parts = split_by_street(&pts, &street, 2.0, 0.7);
        assert!(parts.iter().any(|(_, on)| *on));
        assert!(parts.iter().any(|(_, on)| !*on));
    }

    #[test]
    fn bridge_rails_are_captured_while_tunnel_rails_stay_skipped() {
        map::defs::init(&std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../.."));
        let mut w = observe::world::World::new(
            observe::world::Place { lat: 0.0, lon: 0.0, half: 100.0, label: String::new() },
            map::claims::ByKind::default(),
            vec![],
            map::ledger::Ledger::default(),
        );
        w.net.carriage = gx::mp(gx::rect_poly(-4., -20., 4., 20.));
        let mut br_attrs = std::collections::BTreeMap::new();
        br_attrs.insert("type".into(), serde_json::json!("rail"));
        br_attrs.insert("bridge".into(), serde_json::json!("yes"));
        w.facts.push(map::claims::Claim {
            source: String::new(),
            unit: String::new(),
            fid: String::new(),
            kind: "rail".into(),
            geom: map::claims::Geom::Line(vec![P { x: -20.0, y: 0.0 }, P { x: 20.0, y: 0.0 }]),
            attrs: br_attrs,
            priority: 0,
            attrs_only: false,
        });
        let mut tun_attrs = std::collections::BTreeMap::new();
        tun_attrs.insert("type".into(), serde_json::json!("rail"));
        tun_attrs.insert("tunnel".into(), serde_json::json!("yes"));
        w.facts.push(map::claims::Claim {
            source: String::new(),
            unit: String::new(),
            fid: String::new(),
            kind: "rail".into(),
            geom: map::claims::Geom::Line(vec![P { x: -20.0, y: 10.0 }, P { x: 20.0, y: 10.0 }]),
            attrs: tun_attrs,
            priority: 0,
            attrs_only: false,
        });
        let sd: super::super::Def = w.def("structure").unwrap();
        run(&mut w, &sd.rail);
        assert_eq!(w.area.rails.len(), 1);
        assert_eq!(w.area.rails[0].kind, "rail");
        assert!(!w.area.rails[0].in_street);
    }

    #[test]
    fn pedestrian_plaza_tram_sets_in_street_true() {
        map::defs::init(&std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../.."));
        let mut w = observe::world::World::new(
            observe::world::Place { lat: 0.0, lon: 0.0, half: 100.0, label: String::new() },
            map::claims::ByKind::default(),
            vec![],
            map::ledger::Ledger::default(),
        );
        let mut plaza_attrs = std::collections::BTreeMap::new();
        plaza_attrs.insert("type".into(), serde_json::json!("plaza"));
        w.facts.push(map::claims::Claim {
            source: String::new(),
            unit: String::new(),
            fid: String::new(),
            kind: "area".into(),
            geom: map::claims::Geom::Area(gx::mp(gx::poly(vec![
                P { x: -20.0, y: -10.0 },
                P { x: 20.0, y: -10.0 },
                P { x: 20.0, y: 10.0 },
                P { x: -20.0, y: 10.0 },
                P { x: -20.0, y: -10.0 },
            ]))),
            attrs: plaza_attrs,
            priority: 0,
            attrs_only: false,
        });
        let mut tram_attrs = std::collections::BTreeMap::new();
        tram_attrs.insert("type".into(), serde_json::json!("tram"));
        w.facts.push(map::claims::Claim {
            source: String::new(),
            unit: String::new(),
            fid: String::new(),
            kind: "rail".into(),
            geom: map::claims::Geom::Line(vec![P { x: -15.0, y: 0.0 }, P { x: 15.0, y: 0.0 }]),
            attrs: tram_attrs,
            priority: 0,
            attrs_only: false,
        });
        let sd: super::super::Def = w.def("structure").unwrap();
        run(&mut w, &sd.rail);
        assert_eq!(w.area.rails.len(), 1);
        assert!(w.area.rails[0].in_street, "tram crossing a pedestrian plaza must be flush in_street");
    }

    #[test]
    fn rail_wires_electrified_voltage_and_embedded() {
        map::defs::init(&std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../.."));
        let mut w = observe::world::World::new(
            observe::world::Place { lat: 0.0, lon: 0.0, half: 100.0, label: String::new() },
            map::claims::ByKind::default(),
            vec![],
            map::ledger::Ledger::default(),
        );
        let mut attrs = std::collections::BTreeMap::new();
        attrs.insert("type".into(), serde_json::json!("tram"));
        attrs.insert("electrified".into(), serde_json::json!("contact_line"));
        attrs.insert("voltage".into(), serde_json::json!(750));
        attrs.insert("embedded".into(), serde_json::json!("yes"));
        w.facts.push(map::claims::Claim {
            source: "osm".into(),
            unit: String::new(),
            fid: "r1".into(),
            kind: "rail".into(),
            geom: map::claims::Geom::Line(vec![P { x: -10.0, y: 0.0 }, P { x: 10.0, y: 0.0 }]),
            attrs,
            priority: 0,
            attrs_only: false,
        });
        let sd: super::super::Def = w.def("structure").unwrap();
        run(&mut w, &sd.rail);
        assert_eq!(w.area.rails.len(), 1);
        assert_eq!(w.area.rails[0].electrified, Some(true));
        assert_eq!(w.area.rails[0].voltage, Some(750.0));
        assert!(w.area.rails[0].embedded);
        assert!(w.area.rails[0].in_street);
    }
}
