//! Walks and patios on lots, only where a source shows them. Pavement in the imagery that is not
//! the drive: a part touching the house and reaching the frontage, the drive or the sidewalk is a
//! walk; a part touching the house and nothing else is a patio. Mapped footpaths inside a lot are
//! walks too.

use map::claims::matches;
use map::grid::Mask;
use map::gx::{self, P};
use observe::world::World;
use anyhow::Result;
use geo::{Intersects, MultiPolygon};
use serde::Deserialize;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Def {
    paved: Vec<String>,
    /// specks smaller than this are noise
    min_area: f64,
    /// parts this close to the house touch it
    touch: f64,
    /// opening radius that removes one-cell slivers along roof edges
    open: f64,
    smooth: f64,
    path_classes: String,
    path_width: f64,
    walk_surface: String,
    patio_surface: String,
}


pub fn run(w: &mut World) -> Result<()> {
    let d: Def = w.def("walk")?;
    let Some(cov) = w.cover.clone() else {
        w.ledger.gap("walks and patios from imagery", "no aerial cover here");
        return Ok(());
    };
    let classes: Vec<&str> = d.paved.iter().map(String::as_str).collect();
    let paths: Vec<Vec<P>> = w.facts.get("path").iter().filter(|c| matches(c.s("class"), &d.path_classes)).filter_map(|c| c.line().cloned()).collect();
    let blds = gx::union_all(&w.bld.iter().map(|b| b.poly.clone()).collect::<Vec<_>>());
    let (mut walks, mut patios, mut mapped) = (0, 0, 0);
    let lot_results: Vec<Option<(usize, MultiPolygon, MultiPolygon, usize)>> = {
        use rayon::prelude::*;
        (0..w.lots.len())
            .into_par_iter()
            .map(|li| {
                let h = w.lots[li].house?;
                let lot_poly = &w.lots[li].poly;
                let house = &w.bld[h].poly;
                let drive = w.lots[li].drive.clone().unwrap_or_else(gx::empty);
                let win = cov.mask(&classes, lot_poly, d.touch);
                let free = Mask::of(&win, &gx::minus(&gx::minus(&gx::minus(lot_poly, &blds), &drive), &gx::parts_near(&w.mapped, lot_poly)));
                let paved = win.and(&free).open(d.open);
                let near_house = Mask::of(&win, &geo::Buffer::buffer(house, d.touch));
                let reach: Vec<MultiPolygon> = w.lots[li].front.iter().map(|(a, b)| gx::strip(&[*a, *b], d.touch, d.touch)).chain(std::iter::once(geo::Buffer::buffer(&drive, d.touch))).collect();
                let reach = Mask::of(&win, &gx::union_all(&reach));
                let (mut wk, mut pt) = (Mask::like(&win), Mask::like(&win));
                for part in paved.parts() {
                    if (part.len() as f64) * win.cell * win.cell < d.min_area || !part.iter().any(|&k| near_house.v[k]) {
                        continue;
                    }
                    let target = if part.iter().any(|&k| reach.v[k]) { &mut wk } else { &mut pt };
                    for k in part {
                        target.v[k] = true;
                    }
                }
                let mut walk = wk.polys(d.smooth);
                let mine: Vec<MultiPolygon> = paths.iter().filter(|l| geo::LineString::new(l.to_vec()).intersects(lot_poly)).map(|l| gx::strip(l, d.path_width / 2.0, d.path_width / 2.0)).collect();
                let mapped_n = mine.len();
                if !mine.is_empty() {
                    walk = gx::union_all(&[walk, gx::union_all(&mine)]);
                }
                let walk = gx::clean(gx::minus(&gx::minus(&gx::inter(&walk, lot_poly), &blds), &drive));
                let patio = gx::clean(gx::minus(&gx::inter(&pt.polys(d.smooth), lot_poly), &blds));
                Some((li, walk, patio, mapped_n))
            })
            .collect()
    };
    for (li, walk, patio, mapped_n) in lot_results.into_iter().flatten() {
        mapped += mapped_n;
        if !walk.0.is_empty() {
            walks += 1;
            w.surface(&d.walk_surface, &walk, Some(li), false, "imagery");
            w.lots[li].walk = Some(walk);
        }
        if !patio.0.is_empty() {
            patios += 1;
            w.surface(&d.patio_surface, &patio, Some(li), false, "imagery");
        }
    }
    w.ledger.observe("lots with a walk seen in the imagery or mapped", walks);
    w.ledger.observe("mapped footpaths inside lots", mapped);
    w.ledger.observe("lots with a patio seen in the imagery", patios);
    Ok(())
}
