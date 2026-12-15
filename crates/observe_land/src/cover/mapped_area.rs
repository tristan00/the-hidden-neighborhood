use map::claims::matches;
use map::gx;
use observe::world::World;
use anyhow::Result;
use geo::{Area, Intersects, MultiPolygon};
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

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Def {
    rule: Vec<Rule>,
    covered_share: f64,
}

#[derive(Deserialize)]
struct Uses {
    uses: Vec<super::UseRule>,
    min_area: f64,
}

pub fn run(w: &mut World) -> Result<()> {
    let d: Def = w.def("mapped_area")?;
    let uses: Uses = w.def("ground")?;
    let blds = gx::union_all(&w.bld.iter().map(|b| b.poly.clone()).collect::<Vec<_>>());
    use geo::BoundingRect;
    let mut taken_parts: Vec<(geo::Rect, MultiPolygon)> = vec![];
    if let Some(bb) = w.mapped.bounding_rect() {
        taken_parts.push((bb, w.mapped.clone()));
    }
    let mut n: BTreeMap<String, usize> = BTreeMap::new();
    let mut claims: Vec<(usize, MultiPolygon, String, String, String)> = vec![];
    for (kind, cs) in w.facts.kinds() {
        for c in cs {
            let Some(a) = c.area() else { continue };
            if !a.intersects(&w.bounds) {
                continue;
            }
            if let Some((ri, r)) = d.rule.iter().enumerate().find(|(_, r)| &r.kind == kind && r.when.iter().all(|(k, p)| matches(c.s(k), p))) {
                claims.push((ri, gx::inter(a, &w.bounds), r.surface.clone(), c.source.clone(), super::use_of(c, &uses.uses).unwrap_or_default()));
            }
        }
    }
    claims.sort_by_key(|c| c.0);
    let (mut covered, mut slivers) = (0, 0);
    for (_, a, surf, source, area_use) in claims {
        let no_bld = gx::minus(&a, &blds);
        let whole = no_bld.unsigned_area();
        let mut a = no_bld;
        if let Some(abb) = a.bounding_rect() {
            let over: Vec<MultiPolygon> = taken_parts.iter().filter(|(bb, _)| bb.intersects(&abb)).map(|(_, m)| m.clone()).collect();
            if !over.is_empty() {
                a = gx::minus(&a, &gx::union_all(&over));
            }
        }
        let n_parts = a.0.len();
        let a = MultiPolygon(a.0.into_iter().filter(|p| p.unsigned_area() >= uses.min_area).collect());
        slivers += n_parts - a.0.len();
        if a.0.is_empty() {
            continue;
        }
        if a.unsigned_area() < d.covered_share * whole {
            w.ledger.conflicts.push(format!("mapped {surf} area from {source}: {:.0} of its {whole:.0} m2 lie under areas drawn before it; not drawn", whole - a.unsigned_area()));
            covered += 1;
            continue;
        }
        if let Some(bb) = a.bounding_rect() {
            taken_parts.push((bb, a.clone()));
        }
        *n.entry(surf.clone()).or_default() += 1;
        super::surface_of_use(w, &surf, &a, None, false, "mapped area", &area_use);
    }
    for (s, k) in n {
        w.ledger.observe(&format!("mapped areas drawn as {s}"), k);
    }
    w.ledger.observe("mapped areas mostly under areas drawn before them (not drawn)", covered);
    w.ledger.observe("slivers of mapped areas left between areas drawn before them (dropped)", slivers);
    w.mapped = gx::union_all(&taken_parts.into_iter().map(|(_, m)| m).collect::<Vec<_>>());
    Ok(())
}
