//! Tunnels: road, rail and foot ways a source puts under the ground, where they lie in the map. At
//! an end inside the map the way surfaces: a portal (floor ramp, side and wing walls, roof edge),
//! sized by the way's stated width and clearance, else its kind's (inferred). A building passage is
//! not a tunnel (it runs at the ground's level).

use map::claims::matches;
use map::gx::{self, P};
use map::schema::Tunnel;
use observe::world::World;
use geo::BooleanOps;
use serde::Deserialize;
use std::collections::BTreeMap;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Def {
    /// claim kinds read, and the tunnel tag values meaning under the ground
    kinds: Vec<String>,
    values: String,
    /// width and clear height (m) of a tunnel stating none, by claim kind
    width: BTreeMap<String, f64>,
    height: BTreeMap<String, f64>,
    height_valid: [f64; 2],
    width_valid: [f64; 2],
}

pub fn run(w: &mut World, sd: &super::Def) {
    let d = &sd.tunnel;
    let mut out = vec![];
    let (mut portals, mut sized) = (0, 0);
    for kind in &d.kinds {
        for c in w.facts.get(kind) {
            let Some(l) = c.line() else { continue };
            if !matches(c.s("tunnel"), &d.values) {
                continue;
            }
            let ends = [l[0], l[l.len() - 1]];
            for piece in w.bounds.clip(&geo::MultiLineString::new(vec![geo::LineString::new(l.clone())]), false).0 {
                let pts: Vec<P> = piece.0;
                if pts.len() < 2 || gx::length(&pts) <= gx::gd().eps_len {
                    continue;
                }
                let mut inferred = vec![];
                let width = c.f("width").filter(|x| *x >= d.width_valid[0] && *x <= d.width_valid[1]).unwrap_or_else(|| {
                    inferred.push("width".to_string());
                    d.width.get(kind).copied().unwrap_or_default()
                });
                let height = c.f("maxheight").filter(|x| *x >= d.height_valid[0] && *x <= d.height_valid[1]).unwrap_or_else(|| {
                    inferred.push("height".to_string());
                    d.height.get(kind).copied().unwrap_or_default()
                });
                sized += inferred.is_empty() as usize;
                // an end of the piece that is an end of the way surfaces here
                let portal = [pts[0], pts[pts.len() - 1]].map(|p| ends.iter().any(|e| gx::dist(*e, p) <= gx::gd().eps_len));
                portals += portal.iter().filter(|x| **x).count();
                out.push(Tunnel { kind: kind.clone(), line: gx::line_of(&pts), width, height, portal, source: c.source.clone(), inferred });
            }
        }
    }
    w.ledger.observe("tunnel pieces under the map", out.len());
    w.ledger.observe("tunnel portals inside the map", portals);
    w.ledger.observe("tunnel pieces whose width and clearance a source states", sized);
    w.map.tunnels = out;
}
