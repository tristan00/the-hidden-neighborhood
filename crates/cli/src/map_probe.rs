//! mapmaker probe <map dir> <x> <y> [--r M] [--png OUT]: what the built map holds at a point
//! (local metres as in map.json): the lot there, its buildings, the barriers near with where each
//! came from (observed by a source, inferred from observation, or made by a fill module), the
//! lot's yard surfaces, props and trees near; with --png a top-down crop marking them, each object
//! coloured by its provenance. Values in `defs/cli/map_probe.toml`.

use crate::sheet::{inside, line_dist, rings_dist, Rgb3, Sheet};
use crate::{arg, num, pos, read_map};
use anyhow::Result;
use map::defs;
use map::schema::{Map, Pt};
use serde::Deserialize;
use std::fmt::Write;
use std::path::Path;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Def {
    radius: f64,
    px_per_m: f64,
    observed: Rgb3,
    inferred: Rgb3,
    filled: Rgb3,
    point: Rgb3,
    point_px: f64,
    lot: Rgb3,
    lot_px: f64,
    barrier_px: f64,
    prop_px: f64,
    tree_px: f64,
}

/// where an object came from
#[derive(Clone, Copy, PartialEq, Debug)]
enum Prov {
    Observed,
    Inferred,
    Filled,
}

fn prov(inferred: bool, filled_by: &str) -> Prov {
    match (filled_by.is_empty(), inferred) {
        (false, _) => Prov::Filled,
        (true, true) => Prov::Inferred,
        (true, false) => Prov::Observed,
    }
}

/// provenance as the report writes it: observed (source), inferred (source), filled_by module
fn says(inferred: bool, filled_by: &str, source: &str) -> String {
    match prov(inferred, filled_by) {
        Prov::Filled => format!("filled_by {filled_by}"),
        Prov::Inferred => format!("inferred ({source})"),
        Prov::Observed => format!("observed ({source})"),
    }
}

fn colour(d: &Def, p: Prov) -> Rgb3 {
    match p {
        Prov::Observed => d.observed,
        Prov::Inferred => d.inferred,
        Prov::Filled => d.filled,
    }
}

/// the map's objects at and near a point: indices with their distance (m)
#[derive(Debug, Default)]
pub struct Near {
    pub lot: Option<usize>,
    pub buildings: Vec<(usize, f64)>,
    pub barriers: Vec<(usize, f64)>,
    /// surfaces of the lot (lawns, patios, drives, decks): its yard
    pub yard: Vec<usize>,
    pub props: Vec<(usize, f64)>,
    pub trees: Vec<(usize, f64)>,
}

fn sorted(mut v: Vec<(usize, f64)>, r: f64) -> Vec<(usize, f64)> {
    v.retain(|x| x.1 <= r);
    v.sort_by(|a, b| a.1.total_cmp(&b.1));
    v
}

pub fn near(m: &Map, p: Pt, r: f64) -> Near {
    let lot = m.lots.iter().position(|l| inside(&l.rings, p));
    let in_lot = |i: usize| lot.is_some_and(|l| m.lots[l].buildings.contains(&i));
    Near {
        lot,
        // the lot's buildings at any distance, others within r
        buildings: sorted(m.buildings.iter().enumerate().map(|(i, b)| (i, rings_dist(&b.rings, p))).map(|(i, d)| (i, if in_lot(i) { d.min(r) } else { d })).collect(), r),
        // the lot's barriers at any distance, others within r
        barriers: sorted(m.barriers.iter().enumerate().map(|(i, b)| (i, line_dist(&b.line, p))).map(|(i, d)| (i, if lot.is_some_and(|l| m.lots[l].barriers.contains(&i)) { d.min(r) } else { d })).collect(), r),
        yard: lot.map(|l| m.surfaces.iter().enumerate().filter(|(_, s)| s.lot == Some(m.lots[l].id)).map(|(i, _)| i).collect()).unwrap_or_default(),
        props: sorted(m.props.iter().enumerate().map(|(i, q)| (i, line_dist(&[q.p], p))).collect(), r),
        trees: sorted(m.trees.iter().enumerate().map(|(i, t)| (i, line_dist(&[t.p], p))).collect(), r),
    }
}

fn opt(o: Option<usize>) -> String {
    o.map(|i| i.to_string()).unwrap_or_else(|| "none".into())
}

fn list(v: &[String]) -> String {
    if v.is_empty() {
        " none".into()
    } else {
        format!(" [{}]", v.join(", "))
    }
}

/// the report printed for a probe
pub fn report(m: &Map, p: Pt, r: f64, n: &Near) -> String {
    let mut s = String::new();
    let _ = writeln!(s, "{} at ({:.1}, {:.1}), {:.0} m round", m.meta.label, p[0], p[1], r);
    match n.lot {
        Some(i) => {
            let l = &m.lots[i];
            let street = l.street.and_then(|k| m.streets.get(k)).map(|st| format!(", street {} {}", st.id, st.name)).unwrap_or_default();
            let _ = writeln!(
                s,
                "lot {}: use {}, source {}{street}, house {}, driveway {}, {} buildings, {} barriers, flags{} filled{}",
                l.id,
                l.land_use,
                l.source,
                opt(l.house),
                l.driveway,
                l.buildings.len(),
                l.barriers.len(),
                list(&l.flags),
                list(&l.filled)
            );
        }
        None => s.push_str("no lot here (street, or outside every lot)\n"),
    }
    for (i, d) in &n.buildings {
        let b = &m.buildings[*i];
        let _ = writeln!(
            s,
            "  building {} ({}): {} / {}, {:.0} storeys, eave {:.1} ridge {:.1} m, roof {}, {} doors, {} openings, {} elements, inferred{} filled{}, {:.1} m",
            b.id,
            b.fid,
            b.kind,
            b.class,
            b.levels,
            b.eave,
            b.ridge,
            b.roof,
            b.doors.len(),
            b.openings.len(),
            b.elements.len(),
            list(&b.inferred),
            list(&b.filled),
            d
        );
    }
    for (i, d) in &n.barriers {
        let b = &m.barriers[*i];
        let attrs: Vec<String> = b.attr_src.iter().map(|(k, v)| format!("{k}: {v}")).collect();
        let _ = writeln!(
            s,
            "  barrier {i}: {} {} {}, {:.1} m high, {} gates, lot {}, {}, attributes from{}, {:.1} m",
            b.kind,
            b.form,
            b.material,
            b.height,
            b.gates.len(),
            opt(b.lot),
            says(b.inferred, &b.filled_by, &b.source),
            list(&attrs),
            d
        );
    }
    for i in &n.yard {
        let y = &m.surfaces[*i];
        let _ = writeln!(s, "  yard {i}: {}, {}", y.kind, says(y.inferred, &y.filled_by, &y.source));
    }
    for (i, d) in &n.props {
        let q = &m.props[*i];
        let lot = n.lot.is_some_and(|l| inside(&m.lots[l].rings, q.p));
        let _ = writeln!(s, "  prop {i}: {} {}, {}{}, {:.1} m", q.kind, q.text, says(q.inferred, &q.filled_by, &q.source), if lot { ", in the lot" } else { "" }, d);
    }
    for (i, d) in &n.trees {
        let t = &m.trees[*i];
        let name = format!("{} {}", t.genus, t.species);
        let name = if name.trim().is_empty() { "unnamed" } else { name.trim() };
        let _ = writeln!(s, "  tree {i}: {name}, {:.1} m high, crown {:.1} m, {}, {:.1} m", t.height, t.crown, says(t.inferred, &t.filled_by, &t.source), d);
    }
    s
}

/// the crop round the point with the probed objects marked by provenance
fn draw(m: &Map, p: Pt, r: f64, n: &Near, d: &Def, out: &Path) -> Result<()> {
    let (mut sh, v) = Sheet::plan(m, [p[0] - r, p[1] - r, p[0] + r, p[1] + r], Some(d.px_per_m))?;
    sh.fade();
    let ink = sh.d.ink;
    let label = sh.d.label_scale;
    if let Some(l) = n.lot {
        sh.outline(&v.rings(&m.lots[l].rings), d.lot_px, d.lot);
    }
    for i in &n.yard {
        let y = &m.surfaces[*i];
        sh.outline(&v.rings(&y.rings), sh.d.mark_outline_px / 2.0, colour(d, prov(y.inferred, &y.filled_by)));
    }
    for (i, _) in &n.trees {
        let t = &m.trees[*i];
        let c = colour(d, prov(t.inferred, &t.filled_by));
        sh.circle(v.px(t.p), t.crown / 2.0 * v.k, d.tree_px, c);
    }
    for (i, _) in &n.barriers {
        let b = &m.barriers[*i];
        sh.line(&v.line(&b.line), d.barrier_px, colour(d, prov(b.inferred, &b.filled_by)));
        sh.text(v.px(crate::sheet::midpoint(&b.line)), &i.to_string(), label, ink);
    }
    for (i, _) in &n.buildings {
        let b = &m.buildings[*i];
        let at = crate::sheet::centre(&b.rings).map(|c| v.px(c));
        if let Some(at) = at {
            sh.text(at, &format!("B{}", b.id), label, ink);
        }
    }
    for (i, _) in &n.props {
        let q = &m.props[*i];
        sh.dot(v.px(q.p), d.prop_px + sh.d.mark_outline_px, ink);
        sh.dot(v.px(q.p), d.prop_px, colour(d, prov(q.inferred, &q.filled_by)));
    }
    let c = v.px(p);
    sh.line(&[(c.0 - d.point_px, c.1), (c.0 + d.point_px, c.1)], sh.d.mark_outline_px, d.point);
    sh.line(&[(c.0, c.1 - d.point_px), (c.0, c.1 + d.point_px)], sh.d.mark_outline_px, d.point);
    let mut at = sh.add_legend();
    sh.legend_text(&mut at, &format!("PROBE {:.1} {:.1}", p[0], p[1]));
    if let Some(l) = n.lot {
        sh.legend_row(&mut at, &format!("LOT {}", m.lots[l].id), |s, q| s.dash(q, d.lot_px, d.lot));
    }
    for (name, c) in [("OBSERVED", d.observed), ("INFERRED", d.inferred), ("FILLED", d.filled)] {
        sh.legend_row(&mut at, name, |s, q| s.dash(q, d.barrier_px, c));
    }
    sh.legend_text(&mut at, "NUMBERS: BARRIER INDEX");
    sh.legend_text(&mut at, "BN: BUILDING ID");
    sh.save(out)
}

pub fn run(args: &[String]) -> Result<()> {
    let d: Def = defs::load("cli/map_probe")?;
    let dir = Path::new(pos(args, 1, "map directory")?);
    let p = [num(args, 2, "x")?, num(args, 3, "y")?];
    let r = arg(args, "--r").map(|s| s.parse()).transpose()?.unwrap_or(d.radius);
    let m = read_map(dir)?;
    let n = near(&m, p, r);
    print!("{}", report(&m, p, r, &n));
    if let Some(out) = arg(args, "--png") {
        draw(&m, p, r, &n, &d, Path::new(&out))?;
        println!("drew {out}");
    }
    Ok(())
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use map::schema::{Barrier, Building, Lot, Prop};

    /// a 20 x 20 m lot at the origin with one house, an observed fence and a filled one, a prop
    pub fn small_map() -> Map {
        let sq = |x0: f64, y0: f64, x1: f64, y1: f64| vec![vec![[x0, y0], [x1, y0], [x1, y1], [x0, y1], [x0, y0]]];
        let mut m = Map::default();
        m.meta.half_size = 30.0;
        m.meta.label = "test".into();
        m.lots.push(Lot { id: 0, rings: sq(-10.0, -10.0, 10.0, 10.0), land_use: "residential".into(), buildings: vec![0], barriers: vec![0, 1], source: "parcels".into(), ..Default::default() });
        m.buildings.push(Building { id: 0, rings: sq(-5.0, -4.0, 5.0, 4.0), class: "house".into(), kind: "house".into(), levels: 2.0, ..Default::default() });
        let fence = |line: Vec<Pt>, filled_by: &str| Barrier {
            kind: "fence".into(),
            material: "wood".into(),
            line,
            height: 1.2,
            gates: vec![],
            lot: Some(0),
            inferred: false,
            source: "osm".into(),
            form: "picket".into(),
            base: None,
            thickness: None,
            see_through: None,
            attr_src: Default::default(),
            filled_by: filled_by.into(),
            ..Default::default()
        };
        m.barriers.push(fence(vec![[-10.0, -10.0], [10.0, -10.0]], ""));
        m.barriers.push(fence(vec![[10.0, -10.0], [10.0, 10.0]], "lot"));
        m.props.push(Prop { kind: "bench".into(), p: [8.0, 8.0], yaw: 0.0, height: 0.5, text: String::new(), source: "osm".into(), inferred: false, attrs: Default::default(), filled_by: String::new() });
        m
    }

    #[test]
    fn probe_lists_the_lot_buildings_and_barrier_provenance() {
        defs::init(&defs::test_root());
        let m = small_map();
        let n = near(&m, [0.0, -8.0], 5.0);
        assert_eq!(n.lot, Some(0));
        assert_eq!(n.buildings.iter().map(|b| b.0).collect::<Vec<_>>(), vec![0]);
        assert_eq!(n.barriers.iter().map(|b| b.0).collect::<Vec<_>>(), vec![0, 1], "the lot's fences, the far one too, nearest first");
        let mut other = m.clone();
        other.lots[0].barriers.clear();
        assert_eq!(near(&other, [0.0, -8.0], 5.0).barriers.iter().map(|b| b.0).collect::<Vec<_>>(), vec![0], "a fence of no lot here counts within 5 m only");
        let n = near(&m, [8.0, 0.0], 5.0);
        let text = report(&m, [8.0, 0.0], 5.0, &n);
        assert!(text.contains("lot 0: use residential"), "{text}");
        assert!(text.contains("filled_by lot"), "{text}");
        assert!(text.contains("building 0"), "{text}");
        let n = near(&m, [0.0, 0.0], 12.0);
        let text = report(&m, [0.0, 0.0], 12.0, &n);
        assert!(text.contains("observed (osm)") && text.contains("prop 0: bench"), "{text}");
        let out = std::env::temp_dir().join(format!("map_probe_test_{}.png", std::process::id()));
        draw(&m, [0.0, 0.0], 12.0, &n, &defs::load("cli/map_probe").unwrap(), &out).unwrap();
        let img = image::open(&out).unwrap().to_rgb8();
        let d: Def = defs::load("cli/map_probe").unwrap();
        assert!(img.pixels().any(|p| p.0 == d.filled), "the filled fence is drawn in the filled colour");
        assert!(img.pixels().any(|p| p.0 == d.observed), "the observed fence is drawn in the observed colour");
        let _ = std::fs::remove_file(out);
    }
}
