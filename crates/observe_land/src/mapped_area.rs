//! Mapped areas: surfaces a source draws (parking, pitches, playgrounds, pools, water, paved
//! squares), with the surface its own tags give; they are laid before the imagery fills the rest.
//! Mapped lines with a width (streams, ditches) are drawn as strips of their surface: the width a
//! source states, else the rule's width for the kind, marked inferred.

use map::claims::matches;
use map::gx;
use observe::world::World;
use anyhow::Result;
use geo::{Intersects, MultiPolygon};
use serde::Deserialize;
use std::collections::BTreeMap;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Rule {
    kind: String,
    #[serde(default)]
    when: BTreeMap<String, String>,
    surface: String,
}

/// a mapped line drawn as a strip
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct LineRule {
    kind: String,
    #[serde(default)]
    when: BTreeMap<String, String>,
    surface: String,
    /// the attribute stating the width (m)
    width_attr: String,
    /// the width (m) when none is stated
    width: f64,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Def {
    rule: Vec<Rule>,
    #[serde(default)]
    line: Vec<LineRule>,
}

pub fn run(w: &mut World) -> Result<()> {
    let d: Def = w.def("mapped_area")?;
    let blds = gx::union_all(&w.bld.iter().map(|b| b.poly.clone()).collect::<Vec<_>>());
    // a claim takes the first rule it matches; later areas do not draw over earlier ones
    let mut taken = gx::empty();
    let mut n: BTreeMap<String, usize> = BTreeMap::new();
    let mut claims: Vec<(usize, MultiPolygon, String, bool)> = vec![];
    for (kind, cs) in w.facts.kinds() {
        for c in cs {
            if let Some(l) = c.line() {
                // lines draw after every area rule
                if let Some((ri, r)) = d.line.iter().enumerate().find(|(_, r)| &r.kind == kind && r.when.iter().all(|(k, p)| matches(c.s(k), p))) {
                    let stated = c.f(&r.width_attr).filter(|v| *v > 0.0);
                    let half = stated.unwrap_or(r.width) / 2.0;
                    // a road crosses over a stream on a bridge or a culvert the source may not tag
                    let a = gx::minus(&gx::strip(l, half, half), &w.net.carriage);
                    if a.intersects(&w.bounds) {
                        claims.push((d.rule.len() + ri, a, r.surface.clone(), stated.is_none()));
                    }
                }
                continue;
            }
            let Some(a) = c.area() else { continue };
            if !a.intersects(&w.bounds) {
                continue;
            }
            if let Some((ri, r)) = d.rule.iter().enumerate().find(|(_, r)| &r.kind == kind && r.when.iter().all(|(k, p)| matches(c.s(k), p))) {
                claims.push((ri, a.clone(), r.surface.clone(), false));
            }
        }
    }
    // rule order is drawing priority
    claims.sort_by_key(|c| c.0);
    for (_, a, surf, inferred) in claims {
        let a = gx::clean(gx::minus(&gx::minus(&a, &blds), &taken));
        if a.0.is_empty() {
            continue;
        }
        taken = gx::union_all(&[taken, a.clone()]);
        *n.entry(surf.clone()).or_default() += 1;
        w.surface(&surf, &a, None, inferred, "mapped area");
    }
    for (s, k) in n {
        w.ledger.observe(&format!("mapped areas drawn as {s}"), k);
    }
    w.mapped = taken;
    Ok(())
}
