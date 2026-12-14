//! Shop fronts: around each shop door, a window either side and a sign board above it spanning
//! both (defs/render/shopfronts.toml). No source maps shop windows or signs: the renderer draws
//! them where the map puts a shop door.

use crate::Defs;
use map::schema::Building;
use render_kit::{Builder, Paint, Rgb};
use serde::Deserialize;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Def {
    pub window: Rgb,
    /// window width each side of the door (m), sill and head heights over the floor
    pub window_width: f64,
    pub sill: f64,
    pub head: f64,
    pub sign: Rgb,
    /// sign board height (m), gap over the door head, and how far it stands out
    pub sign_height: f64,
    pub sign_gap: f64,
    pub sign_depth: f64,
    /// the ground storey of a wall holding a shop door is glazed along its length: bays at least
    /// window_width + pier wide, a pier of wall between two windows (m)
    pub pier: f64,
}

pub fn draw(b: &mut Builder, bl: &Building, d: &Defs) {
    let (s, door) = (&d.shop, &d.doors);
    let (glass, sign) = (Paint::new("window", s.window), Paint::new("sign", s.sign));
    for dr in bl.doors.iter().filter(|dr| dr.kind == "shop") {
        let ax = [-dr.dir[1], dr.dir[0]];
        let c = [dr.p[0] + dr.dir[0] * (door.out + door.depth / 2.0), dr.p[1] + dr.dir[1] * (door.out + door.depth / 2.0)];
        for side in [-1.0, 1.0] {
            let off = side * (dr.width + s.window_width) / 2.0;
            let wc = [c[0] + ax[0] * off, c[1] + ax[1] * off];
            b.boxy(wc, ax, s.window_width, door.depth, bl.base + s.sill, bl.base + s.head, &glass);
        }
        let out = door.out + s.sign_depth / 2.0;
        let sc = [dr.p[0] + dr.dir[0] * out, dr.p[1] + dr.dir[1] * out];
        let top = bl.base + dr.height.max(s.head) + s.sign_gap;
        b.boxy(sc, ax, dr.width + 2.0 * s.window_width, s.sign_depth, top, top + s.sign_height, &sign);
    }
}
