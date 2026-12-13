//! Rail tracks at ground level where a source maps them: tram tracks run in a street's surface,
//! other rail on its own way. Each track is drawn at its stated gauge, else at the standard gauge
//! (inferred, counted). Tracks in tunnels or on bridges are not at ground level and are left out.

use crate::core::claims::matches;
use crate::core::gx::{self, P};
use crate::core::map::Rail;
use crate::core::world::World;
use anyhow::Result;
use geo::{BooleanOps, Intersects};
use serde::Deserialize;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Def {
    /// rail claim kind and the railway types drawn
    kind: String,
    types: String,
    /// tunnel and bridge values that take a track off the ground
    off_ground: String,
    /// gauge where none is stated (m), and the plausible range of a stated gauge (m)
    gauge: f64,
    gauge_valid: [f64; 2],
    /// a stated gauge is in millimetres (OSM gauge=*)
    gauge_unit: f64,
    /// a track is in a street where this share of its length lies in a street's ground
    in_street_share: f64,
    sample: f64,
}

pub fn run(w: &mut World) -> Result<()> {
    let d: Def = w.def("rail")?;
    let street = gx::union_all(&[w.net.carriage.clone(), w.net.shared.clone()]);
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
        if matches(c.s("tunnel"), &d.off_ground) || matches(c.s("bridge"), &d.off_ground) {
            off += 1;
            continue;
        }
        let stated = c.f("gauge").map(|g| g / d.gauge_unit).filter(|g| *g >= d.gauge_valid[0] && *g <= d.gauge_valid[1]);
        let gauge = stated.unwrap_or_else(|| {
            inferred += 1;
            d.gauge
        });
        for piece in w.bounds.clip(&geo::MultiLineString::new(vec![line]), false).0 {
            let pts: Vec<P> = piece.0;
            let len = gx::length(&pts);
            if pts.len() < 2 || len <= gx::gd().eps_len {
                continue;
            }
            let n = (len / d.sample).ceil().max(1.0) as usize;
            let hits = (0..=n).filter(|k| geo::Contains::contains(&street, &geo::Point(gx::along(&pts, len * *k as f64 / n as f64).0))).count();
            let is_street = hits as f64 >= d.in_street_share * (n + 1) as f64;
            in_street += is_street as usize;
            drawn += 1;
            out.push(Rail { kind: c.s("type").unwrap_or("").to_string(), line: gx::line_of(&pts), gauge, in_street: is_street, inferred: stated.is_none() });
        }
    }
    w.map.rails = out;
    w.ledger.observe("rail track pieces at ground level", drawn);
    w.ledger.observe("rail track pieces running in a street's surface", in_street);
    w.ledger.infer("rail tracks given the standard gauge (none stated)", inferred);
    w.ledger.observe("rail tracks in tunnels or on bridges (not drawn at ground level)", off);
    Ok(())
}
