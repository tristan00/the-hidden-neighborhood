//! Doors: a slab standing `out` of the wall where the map puts a door, as wide and tall as the map
//! says, `depth` thick (defs/render/doors.toml).

use map::schema::Building;
use render_kit::{Builder, Paint, Rgb};
use serde::Deserialize;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Def {
    pub colour: Rgb,
    pub depth: f64,
    pub out: f64,
}

pub fn draw(b: &mut Builder, bl: &Building, d: &Def) {
    let paint = Paint::new("door", d.colour);
    for dr in &bl.doors {
        let ax = [-dr.dir[1], dr.dir[0]];
        let c = [dr.p[0] + dr.dir[0] * (d.out + d.depth / 2.0), dr.p[1] + dr.dir[1] * (d.out + d.depth / 2.0)];
        b.boxy(c, ax, dr.width, d.depth, bl.base, bl.base + dr.height, &paint);
    }
}
