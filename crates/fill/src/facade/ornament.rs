//! Ornament and dress on a body's walls and eaves, by the facade table's [[ornament]] rows (each
//! keyed on the building's class, era, wall material, roof form and storeys, its source cited
//! there): cornices, parapets, string courses, rustication, quoins and corner boards, dados and
//! pilasters, eave brackets, rafter tails and vigas. Each is an element standing out from the wall
//! line (its point the middle of its box in plan), marked filled. A repeated piece (brackets,
//! rafter tails, vigas) is one element along its edge with attrs `spacing` and `piece` (its width).

use super::spec::{Ornament, Spec};
use super::walls::{add, mul, Body, Index, Run};
use super::{Storeys, FILLED_BY};
use map::layers::Element;
use map::schema::Building;

pub struct Wall<'a> {
    pub spec: &'a Spec,
    pub index: &'a Index,
    pub bi: usize,
    pub body: &'a Body<'a>,
    pub st: &'a Storeys,
    /// the run is a gable end of a pitched roof (its top is not an eave)
    pub gable: bool,
    pub pitched: bool,
}

/// the rows that apply to a body
pub fn rows<'a>(spec: &'a Spec, b: &Building, body: &Body, st: &Storeys) -> Vec<&'a Ornament> {
    let era = spec.era(b.year);
    spec.ornament.iter().filter(|o| o.when.matches(b, era, body.material, body.roof, st.levels as f64)).collect()
}

fn element(o: &Ornament, p: [f64; 2], dir: [f64; 2], z: f64, size: [f64; 3]) -> Element {
    Element { kind: o.kind.clone(), p, dir, z, size, filled_by: FILLED_BY.into(), ..Default::default() }
}

impl Wall<'_> {
    /// the run's elements for one row
    pub fn dress(&self, o: &Ornament, run: &Run, out: &mut Vec<Element>) {
        let (body, st) = (self.body, self.st);
        let (mid, _, o_mid, _, _) = run.at(run.len() / 2.0);
        let party = self.index.against(self.bi, body.part, add(mid, mul(o_mid, self.spec.neighbour.party)), body.eave - st.h, body.eave);
        if party && !o.party {
            return;
        }
        let [w, d, h] = o.size;
        let top = body.eave;
        let ground = body.base + st.floor + st.h;
        // each edge's box from z0 to z1, standing out from the wall (or in, over the wall's top)
        let edges = |z0: f64, z1: f64, inward: bool, out: &mut Vec<Element>| {
            for &e in &run.edges {
                let (a, ax, l) = run.edge(e);
                let n = run.out(ax);
                let side = if inward { -d / 2.0 } else { d / 2.0 };
                let p = add(add(a, mul(ax, l / 2.0)), mul(n, side));
                let mut el = element(o, p, n, z0, [l, d, z1 - z0]);
                if o.spacing > 0.0 {
                    el.attrs.insert("spacing".into(), format!("{}", o.spacing));
                    el.attrs.insert("piece".into(), format!("{w}"));
                }
                out.push(el);
            }
        };
        match o.anchor.as_str() {
            // under a level eave (a flat roof's edges are all eaves)
            "eave" if !self.gable => edges(top - h, top, false, out),
            // over or under the wall's top: a parapet stands on a flat roof's edge, a cornice under
            // an eave
            "top" if o.above => {
                if !self.pitched {
                    edges(top, top + h, true, out)
                }
            }
            "top" if !self.gable => edges(top - h, top, false, out),
            "floors" => {
                for l in 1..st.levels {
                    let z = body.base + st.floor + l as f64 * st.h;
                    edges(z - h, z, false, out);
                }
            }
            "ground" => edges(body.base, body.base + if h > 0.0 { h } else { ground - body.base }, false, out),
            "corners" => {
                // a strip at each end of the run, on its face
                for s in [w / 2.0, run.len() - w / 2.0] {
                    let (p, _, n, _, _) = run.at(s);
                    out.push(element(o, add(p, mul(n, d / 2.0)), n, body.base, [w, d, top - body.base]));
                }
            }
            "frame_bays" => {
                let n = (run.len() / o.spacing).floor() as usize;
                for q in 1..n {
                    let (p, _, nn, _, _) = run.at(q as f64 * run.len() / n as f64);
                    out.push(element(o, add(p, mul(nn, d / 2.0)), nn, body.base, [w, d, if h > 0.0 { h } else { top - body.base }]));
                }
            }
            _ => {}
        }
    }
}
