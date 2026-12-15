//! Mapped areas: surfaces a source draws (parking, pitches, playgrounds, paved squares, natural
//! covers: wetland, sand, rock, scrub, meadows, flowerbeds), with the surface its own tags give
//! (a pitch's own `surface` tag, never a colour guessed from its sport); they are laid after water
//! and before the imagery fills the rest. Reconciled in rule order: an earlier area wins where two
//! overlap (an area inside another becomes its hole), slivers are dropped (pieces left smaller than
//! the specks the ground concept merges into their surroundings, ground.toml `min_area`), and an area mostly
//! covered by earlier ones is not drawn and is logged as a conflict. A drawn area carries its
//! claim's use (ground.toml `uses`: the same table the ground under use areas reads).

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
    /// an area left with less than this share of itself after earlier areas is not drawn
    covered_share: f64,
}

/// the use table of the ground concept, and the smallest piece of ground it keeps
#[derive(Deserialize)]
struct Uses {
    uses: Vec<super::UseRule>,
    min_area: f64,
}

pub fn run(w: &mut World) -> Result<()> {
    let d: Def = w.def("mapped_area")?;
    let uses: Uses = w.def("ground")?;
    let blds = gx::union_all(&w.bld.iter().map(|b| b.poly.clone()).collect::<Vec<_>>());
    // a claim takes the first rule it matches; later areas do not draw over earlier ones (nor over
    // water and woods, laid before). Keep taken parts with bounding boxes so each claim only
    // subtracts overlapping earlier areas instead of growing a monolithic union every step.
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
    // rule order is drawing priority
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
