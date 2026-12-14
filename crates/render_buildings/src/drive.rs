//! A drive-through where a business in the building states one (drive_through=yes, as OSM and
//! Overture give it): a serving window on the wall beside the front (the edge after the one the
//! front door is on, the lane passing along it), a canopy over the window, and a menu board on a
//! post standing out from that wall before the window, where the lane reaches it first. Values in
//! defs/render/openings.toml [drive].

use crate::inside::inward;
use map::schema::Building;
use render_kit::plane::{dir, open_ring};
use render_kit::{Builder, Paint, Rgb};
use serde::Deserialize;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Def {
    /// the serving window: width, sill, height (m); its frame's width (m)
    window: [f64; 3],
    frame: f64,
    /// the canopy: depth out from the wall, thickness, and its underside over the window's head (m)
    canopy: [f64; 3],
    /// the menu board
    board: Board,
    frame_colour: Rgb,
    pane: Rgb,
    canopy_colour: Rgb,
    board_colour: Rgb,
}

/// the menu board: width, height, its foot over the ground, its distance before the window along
/// the wall and out from it (m), the post's side (m)
#[derive(Deserialize, Clone, Copy)]
#[serde(deny_unknown_fields)]
pub struct Board {
    width: f64,
    height: f64,
    foot: f64,
    before: f64,
    out: f64,
    post: f64,
}

pub fn draw(b: &mut Builder, bl: &Building, d: &Def) {
    if !bl.business.iter().any(|x| x.attrs.get("drive_through").is_some_and(|v| v == "yes")) {
        return;
    }
    let Some(ring) = bl.rings.first() else { return };
    let r = open_ring(ring);
    if r.len() < 3 {
        return;
    }
    // the front: the edge of the outline's first door; the drive-through on the edge after it
    let front = bl.openings.iter().find(|o| o.ring == 0 && o.part.is_none() && matches!(o.kind.as_str(), "door" | "shopfront")).map_or(0, |o| o.edge);
    let k = (front + 1) % r.len();
    let (a, c) = (r[k], r[(k + 1) % r.len()]);
    let Some((u, len)) = dir(a, c) else { return };
    let [w, sill, h] = d.window;
    if len < w + 2.0 * d.frame {
        return;
    }
    let n = inward(&bl.rings, a, u);
    let out = [-n[0], -n[1]];
    let at = |s: f64, o: f64| [a[0] + u[0] * s + out[0] * o, a[1] + u[1] * s + out[1] * o];
    let mid = len / 2.0;
    let z = bl.base;
    let (frame, pane) = (Paint::new("frame", d.frame_colour), Paint::new("glass", d.pane));
    // the window: a pane in a frame, proud of the wall face by the frame's depth
    let f = d.frame;
    b.boxy(at(mid, f / 2.0), u, w, f / 2.0, z + sill, z + sill + h, &pane);
    b.boxy(at(mid - w / 2.0 - f / 2.0, f / 2.0), u, f, f, z + sill - f, z + sill + h + f, &frame);
    b.boxy(at(mid + w / 2.0 + f / 2.0, f / 2.0), u, f, f, z + sill - f, z + sill + h + f, &frame);
    b.boxy(at(mid, f / 2.0), u, w + 2.0 * f, f, z + sill - f, z + sill, &frame);
    b.boxy(at(mid, f / 2.0), u, w + 2.0 * f, f, z + sill + h, z + sill + h + f, &frame);
    // the canopy over it
    let [depth, thick, over] = d.canopy;
    let cz = (z + sill + h + f + over).min(z + bl.eave);
    b.boxy(at(mid, depth / 2.0), u, w + 2.0 * depth, depth, cz, cz + thick, &Paint::new("trim", d.canopy_colour));
    // the menu board before the window, on its post
    let Board { width: bw, height: bh, foot, before, out: off, post } = d.board;
    let s = (mid - before).max(bw / 2.0);
    let p = at(s, off);
    b.boxy(p, u, post, post, z, z + foot, &frame);
    b.boxy(p, u, bw, post, z + foot, z + foot + bh, &Paint::new("sign", d.board_colour));
}
