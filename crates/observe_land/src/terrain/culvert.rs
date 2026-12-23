use map::area::ObservedProp;
use map::claims::matches;
use map::gx::{self, P};
use observe::world::World;
use anyhow::Result;
use geo::Contains;
use serde::Deserialize;
use std::collections::BTreeMap;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Def {
    kind: String,
    when: BTreeMap<String, String>,
    width_attr: String,
    prop: String,
    form: String,
    step: f64,
}

pub fn run(w: &mut World) -> Result<()> {
    let d: Def = w.def("culvert")?;
    let mut edges = gx::SegIndex::new();
    let polys: Vec<geo::MultiPolygon> = w.area.water.iter().map(|x| gx::poly_of(&x.rings)).collect();
    for (k, m) in polys.iter().enumerate() {
        edges.add_mp(m, k);
    }
    let mut ends = vec![];
    for c in w.facts.get(&d.kind) {
        let Some(l) = c.line() else { continue };
        if l.len() < 2 || !d.when.iter().all(|(k, p)| matches(c.s(k), p)) {
            continue;
        }
        for (end, prev) in [(l[l.len() - 1], l[l.len() - 2]), (l[0], l[1])] {
            if !w.in_bounds(end) {
                continue;
            }
            let dir = gx::norm(gx::sub(end, prev));
            let out = gx::add(end, gx::mul(dir, d.step));
            let body = polys.iter().position(|m| m.contains(&geo::Point(out)));
            let width = body.and_then(|_| {
                let n = gx::perp(dir);
                let a = edges.ray(out, n, 2.0 * w.half)?.0;
                let b = edges.ray(out, gx::mul(n, -1.0), 2.0 * w.half)?.0;
                Some(a + b)
            }).or_else(|| c.f(&d.width_attr));
            let height = match (body, &w.area.terrain, width) {
                (Some(k), Some(t), Some(wd)) => {
                    let n = gx::perp(dir);
                    let bank = |s: f64| t.at(gx::round_pt(gx::add(end, gx::mul(n, s * (wd / 2.0 + d.step)))));
                    bank(1.0)
                        .zip(bank(-1.0))
                        .zip(w.area.water[k].level)
                        .map(|((a, b), wl)| gx::round_pt(P { x: ((a + b) / 2.0 - wl).max(0.0), y: 0.0 })[0])
                }
                _ => None,
            };
            let mut attrs = BTreeMap::new();
            attrs.insert("form".to_string(), d.form.clone());
            if let Some(wd) = width {
                attrs.insert("width".to_string(), format!("{}", gx::round_pt(P { x: wd, y: 0.0 })[0]));
            }
            ends.push(ObservedProp {
                kind: d.prop.clone(),
                p: gx::round_pt(end),
                yaw: Some(dir.x.atan2(dir.y)),
                height,
                text: None,
                source: c.source.clone(),
                attrs,
            });
        }
    }
    w.ledger.observe("culvert ends of mapped culverted waterways", ends.len());
    w.area.props.extend(ends);
    Ok(())
}
