use map::area::ObservedMarking;
use map::gx::{self, P};
use observe::world::World;
use serde::Deserialize;
use std::collections::BTreeMap;

#[derive(Deserialize)]
pub struct Def {
    space_kind: String,
    step: f64,
    paint_share: f64,
    line_width: f64,
}

pub fn run(w: &mut World, md: &super::Def, rgb: &dyn Fn(P) -> Option<[f64; 3]>, out: &mut Vec<ObservedMarking>) {
    let d = &md.bays;
    let lum = |q: P| rgb(q).map(|c| super::luma(&c));
    let painted = |q: P, n: P| -> bool {
        let off = md.lines.run_width[1] * 2.0;
        match (lum(q), lum(gx::add(q, gx::mul(n, off))), lum(gx::sub(q, gx::mul(n, off)))) {
            (Some(at), Some(a), Some(b)) => at >= a.max(b) + md.lines.white_step,
            _ => false,
        }
    };
    let (mut seen, mut bare, mut typed) = (0, 0, 0);
    let spaces: Vec<(geo::MultiPolygon, String)> = w.facts.get(&d.space_kind).iter().filter_map(|c| c.area().map(|a| (a.clone(), c.s("type").unwrap_or("").to_string()))).collect();
    for (area, ty) in &spaces {
        for poly in &area.0 {
            let ring: Vec<P> = poly.exterior().coords().map(|c| P { x: c.x, y: c.y }).collect();
            if ring.len() < 3 || !w.in_bounds(ring[0]) {
                continue;
            }
            let (mut n, mut hit) = (0, 0);
            for s in ring.windows(2) {
                let len = gx::dist(s[0], s[1]);
                let Some(t) = (len > 0.0).then(|| gx::mul(gx::sub(s[1], s[0]), 1.0 / len)) else { continue };
                let mut a = d.step / 2.0;
                while a < len {
                    n += 1;
                    hit += painted(gx::add(s[0], gx::mul(t, a)), gx::perp(t)) as usize;
                    a += d.step;
                }
            }
            if n == 0 || (hit as f64) < d.paint_share * n as f64 {
                bare += 1;
                continue;
            }
            let mut attrs = BTreeMap::new();
            if !ty.is_empty() {
                attrs.insert("type".to_string(), ty.clone());
                typed += 1;
            }
            out.push(ObservedMarking { kind: "parking_bay".into(), line: gx::line_of(&ring), width: Some(d.line_width), dash: None, color: Some("white".into()), source: "orthophoto".into(), attrs });
            seen += 1;
        }
    }
    w.ledger.observe("mapped parking spaces whose bay lines show in the orthophoto", seen);
    w.ledger.observe("mapped parking spaces with a stated type (loading, disabled, ...)", typed);
    if bare > 0 {
        w.ledger.gap("parking bay lines", format!("{bare} mapped spaces show no paint along their outline"));
    }
}
