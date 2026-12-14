//! Ground: everything not yet surfaced inside the map, from the aerial cover (vegetation -> grass,
//! bare -> bare, pavement -> paving), split by lot. Ground under tree crowns is taken from its
//! surroundings (the crown hides it): it is grass, marked inferred.

use map::grid::Mask;
use map::gx;
use observe::world::World;
use anyhow::Result;
use geo::MultiPolygon;
use serde::Deserialize;
use std::collections::BTreeMap;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Def {
    /// cover class -> surface
    surface: BTreeMap<String, String>,
    /// ground no class claims (hidden under crowns or roofs the footprints miss, or specks)
    hidden_surface: String,
    /// specks of one class smaller than this merge into the default
    min_area: f64,
    smooth: f64,
    /// surface for ground with no cover (no imagery here)
    default: String,
}

pub fn run(w: &mut World) -> Result<()> {
    let d: Def = w.def("ground")?;
    let taken = gx::union_all(&w.map.surfaces.iter().map(|s| gx::poly_of(&s.rings)).chain(w.bld.iter().map(|b| b.poly.clone())).collect::<Vec<_>>());
    let free = gx::minus(&w.bounds, &taken);
    let Some(cov) = w.cover.clone() else {
        w.ledger.gap("ground cover from imagery", "no aerial cover here; open ground is the default surface");
        let s = d.default.clone();
        w.surface(&s, &free, None, true, "default");
        return Ok(());
    };
    // ground by lot, then the land outside lots
    let mut regions: Vec<(Option<usize>, MultiPolygon)> = w.lots.iter().enumerate().map(|(i, l)| (Some(i), gx::inter(&l.poly, &free))).collect();
    let lots_all = gx::union_all(&w.lots.iter().map(|l| l.poly.clone()).collect::<Vec<_>>());
    regions.push((None, gx::minus(&free, &lots_all)));
    for (lot, region) in regions {
        if region.0.is_empty() {
            continue;
        }
        let win = cov.mask(&[], &region, cov.cell);
        let inside = Mask::of(&win, &region);
        let mut done = Mask::like(&win);
        for (class, surf) in &d.surface {
            let m = cov.mask(&[class.as_str()], &region, cov.cell).and(&inside);
            let m = Mask::from_cells(&m, &m.parts().into_iter().filter(|p| (p.len() as f64) * m.cell * m.cell >= d.min_area).flatten().collect::<Vec<_>>());
            done = done.or(&m);
            let p = gx::inter(&m.polys(d.smooth), &region);
            w.surface(surf, &p, lot, false, "imagery");
        }
        // hidden ground and specks: what is left
        let rest = gx::minus(&region, &done.polys(d.smooth));
        let rest = gx::clean(rest);
        if !rest.0.is_empty() {
            let s = d.hidden_surface.clone();
            w.surface(&s, &rest, lot, true, "under tree crowns or unclassified");
        }
    }
    Ok(())
}
