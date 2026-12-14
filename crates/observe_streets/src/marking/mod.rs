//! Road markings: lines read in the orthophoto (`lines`), crosswalks (`crossing`), stop and
//! give-way lines and turn arrows on approaches (`approach`), kerbside parking and its paint
//! (`parking`), car-park bays (`bays`), traffic calming and mini roundabouts (`calming`). One concept,
//! `defs/concepts/marking.toml`.

mod approach;
mod bays;
mod calming;
mod crossing;
mod lines;
mod parking;

use anyhow::Result;
use map::gx::P;
use observe::world::World;
use serde::Deserialize;
use std::collections::BTreeMap;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Def {
    lines: lines::Def,
    crossing: crossing::Def,
    approach: approach::Def,
    parking: parking::Def,
    bays: bays::Def,
    calming: calming::Def,
}

impl Def {
    fn crossing_width(&self) -> f64 {
        self.crossing.width()
    }
}

#[derive(Deserialize)]
struct StreetParking {
    parking: ParkingDepth,
}

#[derive(Deserialize)]
struct ParkingDepth {
    depth: BTreeMap<String, f64>,
}

pub fn run(w: &mut World) -> Result<()> {
    let d: Def = w.def("marking")?;
    let mut out = vec![];
    // traffic calming and mini roundabouts need no imagery
    calming::run(w, &d, &mut out);
    let Some(img) = w.raster(&d.lines.image).cloned() else {
        w.ledger.gap("road markings", format!("no {} raster here", d.lines.image));
        w.map.markings = out;
        return Ok(());
    };
    let (Some(ri), Some(gi), Some(bi)) = (img.band("red"), img.band("green"), img.band("blue")) else {
        w.ledger.gap("road markings", format!("{} has no red, green and blue bands", d.lines.image));
        w.map.markings = out;
        return Ok(());
    };
    let rgb = |p: P| -> Option<[f64; 3]> { Some([img.at(ri, p)? as f64, img.at(gi, p)? as f64, img.at(bi, p)? as f64]) };
    lines::run(w, &d.lines, &rgb, img.pixel_m(), &mut out);
    let mut cross = vec![];
    crossing::run(w, &d, &rgb, &mut cross);
    let props = w.map.props.clone();
    approach::run(w, &d, &props, &rgb, &cross, &mut out);
    out.extend(cross);
    // parking rows are as deep as the street concept reads them
    let sp: StreetParking = map::defs::load("concepts/street")?;
    parking::run(w, &d, &sp.parking.depth, &rgb, &mut out);
    bays::run(w, &d, &rgb, &mut out);
    w.map.markings = out;
    Ok(())
}

/// brightness: the mean of the three colour channels
pub fn luma(c: &[f64; 3]) -> f64 {
    (c[0] + c[1] + c[2]) / 3.0
}
