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
    pub gable: bool,
    pub pitched: bool,
}

pub fn rows<'a>(spec: &'a Spec, b: &Building, body: &Body, st: &Storeys) -> Vec<&'a Ornament> {
    let era = spec.era(b.year);
    spec.ornament.iter().filter(|o| o.when.matches(b, era, body.material, body.roof, st.levels as f64)).collect()
}

fn element(o: &Ornament, p: [f64; 2], dir: [f64; 2], z: f64, size: [f64; 3]) -> Element {
    Element { kind: o.kind.clone(), p, dir, z, size, filled_by: FILLED_BY.into(), ..Default::default() }
}

impl Wall<'_> {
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
        let edges = |z0: f64, z1: f64, out: &mut Vec<Element>| {
            for &e in &run.edges {
                let (a, ax, l) = run.edge(e);
                let n = run.out(ax);
                for (s0, s1) in self.spans(run, ops, e % run.r.len(), l, z0, z1) {
                    let p = add(a, mul(ax, (s0 + s1) / 2.0));
                    let mut el = element(o, p, n, z0, [s1 - s0, d, z1 - z0]);
                    if o.spacing > 0.0 {
                        el.attrs.insert("spacing".into(), format!("{}", o.spacing));
                        el.attrs.insert("piece".into(), format!("{w}"));
                    }
                    out.push(el);
                }
            }
        };
        let upright = |s: f64, width: f64, z1: f64, out: &mut Vec<Element>| {
            let (p, _, n, edge, along) = run.at(s);
            let edge_len = run.edge(edge).2;
            let margin = width / 2.0 + 0.08;
            if edge_len < width + 0.16 || along < margin || along > edge_len - margin {
                return;
            }
            let free = self.spans(run, ops, edge, f64::INFINITY, body.base, z1).iter().any(|(a, b)| *a <= along - width / 2.0 && *b >= along + width / 2.0);
            if free {
                out.push(element(o, p, n, body.base, [width, d, z1 - body.base]));
            }
        };
        match o.anchor.as_str() {
            "eave" if !self.gable => edges(top - h, top, out),
            "top" if o.above => {
                if !self.pitched {
                    edges(top, top + h, out)
                }
            }
            "top" if !self.gable => edges(top - h, top, out),
            "floors" => {
                for l in 1..st.levels {
                    let z = body.base + st.floor + l as f64 * st.h;
                    edges(z - h, z, out);
                }
            }
            "ground" => edges(body.base, body.base + if h > 0.0 { h } else { ground - body.base }, out),
            "corners" => {
                for s in [w / 2.0, run.len() - w / 2.0] {
                    upright(s, w, top, out);
                }
            }
            "frame_bays" => {
                let n = (run.len() / o.spacing).floor() as usize;
                let z1 = if h > 0.0 { body.base + h } else { top };
                for q in 1..n {
                    let s = q as f64 * run.len() / n as f64;
                    let (p, _, n_dir, edge, along) = run.at(s);
                    let edge_len = run.edge(edge).2;
                    let spans = self.spans(run, ops, edge, edge_len, body.base, z1);
                    if spans.iter().any(|(a, b)| *a <= along - w / 2.0 && *b >= along + w / 2.0) {
                        upright(s, w, z1, out);
                    } else if let Some((a, b)) = spans
                        .into_iter()
                        .filter(|(a, b)| *b - *a >= w + 0.16 && *a >= 0.08 && *b <= edge_len - 0.08)
                        .min_by(|(a0, b0), (a1, b1)| (((a0 + b0) * 0.5 - along).abs()).total_cmp(&((a1 + b1) * 0.5 - along).abs()))
                    {
                        let mid_along = (a + b) * 0.5;
                        let (ep, eax, _) = run.edge(edge);
                        let qp = add(ep, mul(eax, mid_along));
                        out.push(element(o, qp, n_dir, body.base, [w, d, z1 - body.base]));
                    } else {
                        let _ = p;
                    }
                }
            }
            _ => {}
        }
    }
}
