use map::claims::matches;
use map::gx::{self, P};
use map::area::ObservedProp;
use map::schema::Wire;
use observe::world::World;
use serde::Deserialize;

#[derive(Deserialize)]
pub struct Def {
    rail_kind: String,
    contact: String,
    mast_kind: String,
    mast_prop: String,
    wire_kind: String,
    raster: String,
    height_band: String,
    low_band: String,
    band: [f64; 2],
    thin: f64,
    step: f64,
    share: f64,
}

pub fn run(w: &mut World, d: &Def) {
    let r = w.raster(&d.raster).and_then(|r| Some((r, r.band(&d.height_band)?, r.band(&d.low_band)?)));
    let (mut seen, mut standard) = (0, 0);
    let mut wires = vec![];
    for c in w.facts.get(&d.rail_kind) {
        let Some(l) = c.line() else { continue };
        if !matches(c.s("electrified"), &d.contact) || !geo::Intersects::intersects(&geo::LineString::new(l.clone()), &w.bounds) {
            continue;
        }
        let total = gx::length(l);
        let n = (total / d.step).ceil().max(1.0) as usize;
        let mut hs: Vec<f64> = vec![];
        if let Some((r, hb, lb)) = r {
            for k in 0..=n {
                let p: P = gx::along(l, total * k as f64 / n as f64).0;
                if let (Some(h), Some(lo)) = (r.at(hb, p), r.at(lb, p)) {
                    let (h, lo) = (h as f64, lo as f64);
                    if h >= d.band[0] && h <= d.band[1] && h - lo <= d.thin {
                        hs.push(h);
                    }
                }
            }
        }
        if hs.len() as f64 >= d.share * (n + 1) as f64 && !hs.is_empty() {
            hs.sort_by(|a, b| a.total_cmp(b));
            seen += 1;
            wires.push(Wire { kind: d.wire_kind.clone(), line: gx::line_of(l), height: hs[hs.len() / 2], heights: vec![], source: c.source.clone(), filled_by: String::new() });
        }
    }
    let mut masts = 0;
    for c in w.facts.get(&d.mast_kind) {
        let Some(p) = c.point().filter(|p| w.in_bounds(*p)) else { continue };
        masts += 1;
        w.area.props.push(ObservedProp { kind: d.mast_prop.clone(), p: gx::round_pt(p), yaw: None, height: c.f("height"), text: None, source: c.source.clone(), attrs: Default::default() });
    }
    w.ledger.observe("contact lines over electrified tracks at the height the lidar shows", seen);
    let _ = &mut standard;
    w.ledger.observe("catenary masts a source maps", masts);
    let rails = w.facts.get(&d.rail_kind);
    if !rails.is_empty() && rails.iter().all(|c| c.s("electrified").is_none()) {
        w.ledger.gap("contact lines", "no rail claim states `electrified` here");
    }
    w.area.wires.extend(wires);
}
