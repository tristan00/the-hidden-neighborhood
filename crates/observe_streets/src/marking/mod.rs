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
    calming::run(w, &d, &mut out);
    let Some(img) = w.raster(&d.lines.image).cloned() else {
        w.ledger.gap("road markings", format!("no {} raster here", d.lines.image));
        w.area.markings = out;
        return Ok(());
    };
    let (Some(ri), Some(gi), Some(bi)) = (img.band("red"), img.band("green"), img.band("blue")) else {
        w.ledger.gap("road markings", format!("{} has no red, green and blue bands", d.lines.image));
        w.area.markings = out;
        return Ok(());
    };
    let rgb = |p: P| -> Option<[f64; 3]> { Some([img.at(ri, p)? as f64, img.at(gi, p)? as f64, img.at(bi, p)? as f64]) };
    lines::run(w, &d.lines, &rgb, img.pixel_m(), &mut out);
    let mut cross = vec![];
    crossing::run(w, &d, &rgb, &mut cross);
    let props = w.area.props.clone();
    approach::run(w, &d, &props, &rgb, &cross, &mut out);
    out.extend(cross);
    let sp: StreetParking = map::defs::load("concepts/street")?;
    parking::run(w, &d, &sp.parking.depth, &rgb, &mut out);
    bays::run(w, &d, &rgb, &mut out);
    w.area.markings = clip_to_carriageway(&w.net.carriage, out);
    Ok(())
}

fn clip_to_carriageway(carriage: &geo::MultiPolygon, raw: Vec<map::area::ObservedMarking>) -> Vec<map::area::ObservedMarking> {
    use geo::BooleanOps;
    let mut out = Vec::with_capacity(raw.len());
    for m in raw {
        if m.line.len() < 2 {
            continue;
        }
        let ls = geo::LineString::new(m.line.iter().map(|q| P { x: q[0], y: q[1] }).collect());
        let clipped = carriage.clip(&geo::MultiLineString::new(vec![ls]), false);
        for piece in clipped.0 {
            if piece.0.len() >= 2 && map::gx::length(&piece.0) >= 0.15 {
                let mut copy = m.clone();
                copy.line = map::gx::line_of(&piece.0);
                out.push(copy);
            }
        }
    }
    out
}

pub fn luma(c: &[f64; 3]) -> f64 {
    (c[0] + c[1] + c[2]) / 3.0
}
