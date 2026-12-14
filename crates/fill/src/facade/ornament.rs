//! Ornament and dress on a body's walls and eaves, by the facade table's [[ornament]] rows (each
//! keyed on the building's class, era, wall material, roof form and storeys, its source cited
//! there): cornices, parapets, string courses, rustication, quoins and corner boards, dados and
//! pilasters, eave brackets, rafter tails and vigas. Each is an element standing out from the wall
//! line (its point the middle of its box in plan), marked filled. A repeated piece (brackets,
//! rafter tails, vigas) is one element along its edge with attrs `spacing` and `piece` (its width).
//! Dress stops at the sides of the openings it would cross.

use super::spec::{Ornament, Spec};
use super::walls::{add, mul, Body, Index, Run};
use super::{Storeys, FILLED_BY};
use map::layers::{Element, Opening};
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
    /// the spans of edge `edge` (from 0 to `l` along it) between heights z0 and z1 over the ground
    /// that no opening of the run cuts: the dress stops at each opening's sides
    fn spans(&self, run: &Run, ops: &[Opening], edge: usize, l: f64, z0: f64, z1: f64) -> Vec<(f64, f64)> {
        let base = self.body.base;
        let mut cuts: Vec<(f64, f64)> = ops
            .iter()
            .filter(|x| x.ring == run.ring && x.edge == edge && base + x.sill < z1 && base + x.sill + x.height > z0)
            .map(|x| (x.along - x.width / 2.0, x.along + x.width / 2.0))
            .collect();
        cuts.sort_by(|a, b| a.0.total_cmp(&b.0));
        let mut out = vec![];
        let mut at = 0.0;
        for (c0, c1) in cuts {
            if c0 > at {
                out.push((at, c0.min(l)));
            }
            at = at.max(c1);
        }
        if at < l {
            out.push((at, l));
        }
        out
    }

    /// the run's elements for one row, around the run's openings `ops`
    pub fn dress(&self, o: &Ornament, run: &Run, ops: &[Opening], out: &mut Vec<Element>) {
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
                for (s0, s1) in self.spans(run, ops, e % run.r.len(), l, z0, z1) {
                    let p = add(add(a, mul(ax, (s0 + s1) / 2.0)), mul(n, side));
                    let mut el = element(o, p, n, z0, [s1 - s0, d, z1 - z0]);
                    if o.spacing > 0.0 {
                        el.attrs.insert("spacing".into(), format!("{}", o.spacing));
                        el.attrs.insert("piece".into(), format!("{w}"));
                    }
                    out.push(el);
                }
            }
        };
        // a piece standing up the wall at s along the run, where no opening is
        let upright = |s: f64, width: f64, z1: f64, out: &mut Vec<Element>| {
            let (p, _, n, edge, along) = run.at(s);
            let free = self.spans(run, ops, edge, f64::INFINITY, body.base, z1).iter().any(|(a, b)| *a <= along - width / 2.0 && *b >= along + width / 2.0);
            if free {
                out.push(element(o, add(p, mul(n, d / 2.0)), n, body.base, [width, d, z1 - body.base]));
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
                    upright(s, w, top, out);
                }
            }
            "frame_bays" => {
                let n = (run.len() / o.spacing).floor() as usize;
                for q in 1..n {
                    upright(q as f64 * run.len() / n as f64, w, if h > 0.0 { body.base + h } else { top }, out);
                }
            }
            _ => {}
        }
    }
}
