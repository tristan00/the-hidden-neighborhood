//! `mapgen_dump LAT LON SIZE OUT.json [CACHE]`: gathers every source mapgen uses for the square, builds the map
//! (`build_from_sources`, the same as `mapgen sources`) and writes its buildings, lots, fences, yard objects, trees and
//! areas as JSON in mapgen's own frame (metres from the square's south-west corner, x east, y north). Each object
//! keeps mapgen's `source` (Osm, Parcels, Aerial, Lidar, Generated, ...), so observed and generated can be told apart.

use std::fmt::Write as _;
use std::path::PathBuf;

use sim::map::{pitched_roof, MapData, PropKind, Vec2};

fn pts(v: &[Vec2]) -> String {
    let mut s = String::from("[");
    for (i, p) in v.iter().enumerate() {
        if i > 0 {
            s.push(',');
        }
        let _ = write!(s, "[{:.2},{:.2}]", p.x, p.y);
    }
    s.push(']');
    s
}

fn q(s: impl std::fmt::Debug) -> String {
    format!("\"{:?}\"", s)
}

fn dump(m: &MapData, real_lots: usize, notes: &[String]) -> String {
    let mut o = String::from("{");
    let _ = write!(o, "\"width\":{},\"height\":{},\"real_lots\":{},", m.width, m.height, real_lots);
    o.push_str("\"notes\":[");
    o.push_str(&notes.iter().map(|n| format!("{:?}", n)).collect::<Vec<_>>().join(","));
    o.push_str("],\"buildings\":[");
    let mut first = true;
    for b in &m.buildings {
        if !first {
            o.push(',');
        }
        first = false;
        let pr = pitched_roof(b);
        let (form, eave, ridge) = match pr {
            Some(r) => (format!("{:?}", r.form), r.eave, r.ridge),
            None => ("Flat".to_string(), b.height, b.height),
        };
        let _ = write!(
            o,
            "{{\"kind\":{},\"footprint\":{},\"height\":{:.2},\"storeys\":{},\"storey_count\":{},\"roof_shape\":{},\"roof_form\":\"{}\",\"rise_m\":{:.2},\"ridge_dir\":[{:.3},{:.3}],\"roof_source\":{},\"eave_m\":{:.2},\"ridge_m\":{:.2}}}",
            q(b.kind), pts(&b.footprint), b.height, b.storeys, b.storey_count(), q(b.roof.shape), form, b.roof.rise_m,
            b.roof.ridge_dir.x, b.roof.ridge_dir.y, q(b.roof.source), eave, ridge
        );
    }
    o.push_str("],\"lots\":[");
    for (i, l) in m.lots.iter().enumerate() {
        if i > 0 {
            o.push(',');
        }
        let _ = write!(o, "{{\"outline\":{},\"storeys\":{},\"year_built\":{},\"residential\":{},\"real\":{}}}", pts(&l.outline), l.storeys, l.year_built, l.residential, i < real_lots);
    }
    o.push_str("],\"fences\":[");
    for (i, f) in m.fences.iter().enumerate() {
        if i > 0 {
            o.push(',');
        }
        let _ = write!(o, "{{\"points\":{},\"height\":{:.2},\"material\":{},\"source\":{}}}", pts(&f.points), f.height, q(f.material), q(f.source));
    }
    o.push_str("],\"yard_objects\":[");
    for (i, y) in m.yard_objects.iter().enumerate() {
        if i > 0 {
            o.push(',');
        }
        let _ = write!(o, "{{\"kind\":{},\"outline\":{},\"height_m\":{:.2},\"source\":{}}}", q(y.kind), pts(&y.outline), y.height_m, q(y.source));
    }
    o.push_str("],\"trees\":[");
    for (i, t) in m.trees.iter().enumerate() {
        if i > 0 {
            o.push(',');
        }
        let p = m.props.get(t.prop as usize).map_or(Vec2::default(), |p| p.pos);
        let _ = write!(o, "{{\"pos\":[{:.2},{:.2}],\"height_m\":{:.2},\"crown_radius_m\":{:.2},\"source\":{},\"height_measured\":{}}}", p.x, p.y, t.height_m, t.crown_radius_m, q(t.source), t.height_measured);
    }
    o.push_str("],\"hedges\":[");
    let mut first = true;
    for p in m.props.iter().filter(|p| p.kind == PropKind::Hedge) {
        if !first {
            o.push(',');
        }
        first = false;
        let _ = write!(o, "[{:.2},{:.2}]", p.pos.x, p.pos.y);
    }
    o.push_str("],\"areas\":[");
    for (i, a) in m.areas.iter().enumerate() {
        if i > 0 {
            o.push(',');
        }
        let _ = write!(o, "{{\"kind\":{},\"polygon\":{}}}", q(a.kind), pts(&a.polygon));
    }
    o.push_str("],\"roads\":[");
    for (i, w) in m.roads.iter().chain(m.alleys.iter()).enumerate() {
        if i > 0 {
            o.push(',');
        }
        let _ = write!(o, "{{\"points\":{},\"width\":{:.2},\"service\":{}}}", pts(&w.points), w.width, w.service);
    }
    o.push_str("]}");
    o
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let a: Vec<String> = std::env::args().collect();
    if a.len() < 5 {
        eprintln!("usage: mapgen_dump LAT LON SIZE OUT.json [CACHE]");
        std::process::exit(2);
    }
    let (lat, lon, size): (f64, f64, f64) = (a[1].parse()?, a[2].parse()?, a[3].parse()?);
    let cache = a.get(5).map_or_else(mapgen::cache_dir, PathBuf::from);
    let g = mapgen::gather::gather(lat, lon, size, &cache)?;
    let notes: Vec<String> = g.notes.iter().map(|n| format!("{} {} {} {}", n.kind.name(), n.source, if n.ok { "ok" } else { "--" }, n.detail)).collect();
    for n in &notes {
        eprintln!("{n}");
    }
    let obs = mapgen::observe_sources(&format!("osm_{lat:.5}_{lon:.5}"), lat, lon, size, mapgen::fill::DEFAULT_SEED, &g.sources())?;
    let real_lots = obs.real_lots;
    let (m, _r) = mapgen::build_from_sources(&format!("osm_{lat:.5}_{lon:.5}"), lat, lon, size, mapgen::fill::DEFAULT_SEED, &g.sources())?;
    std::fs::write(&a[4], dump(&m, real_lots, &notes))?;
    eprintln!("wrote {} ({} buildings, {} lots, {} fences, {} yard objects, {} trees)", a[4], m.buildings.len(), m.lots.len(), m.fences.len(), m.yard_objects.len(), m.trees.len());
    Ok(())
}
