use crate::inside::inward;
use map::schema::Building;
use render_kit::plane::{dir, open_ring};
use render_kit::{Builder, Paint, Rgb};
use serde::Deserialize;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Def {
    window: [f64; 3],
    frame: f64,
    canopy: [f64; 3],
    board: Board,
    frame_colour: Rgb,
    pane: Rgb,
    canopy_colour: Rgb,
    board_colour: Rgb,
}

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
    let f = d.frame;
    b.boxy(at(mid, f / 2.0), u, w, f / 2.0, z + sill, z + sill + h, &pane);
    b.boxy(at(mid - w / 2.0 - f / 2.0, f / 2.0), u, f, f, z + sill - f, z + sill + h + f, &frame);
    b.boxy(at(mid + w / 2.0 + f / 2.0, f / 2.0), u, f, f, z + sill - f, z + sill + h + f, &frame);
    b.boxy(at(mid, f / 2.0), u, w + 2.0 * f, f, z + sill - f, z + sill, &frame);
    b.boxy(at(mid, f / 2.0), u, w + 2.0 * f, f, z + sill + h, z + sill + h + f, &frame);
    let [depth, thick, over] = d.canopy;
    let cz = (z + sill + h + f + over).min(z + bl.eave);
    b.boxy(at(mid, depth / 2.0), u, w + 2.0 * depth, depth, cz, cz + thick, &Paint::new("trim", d.canopy_colour));
    let Board { width: bw, height: bh, foot, before, out: off, post } = d.board;
    let s = (mid - before).max(bw / 2.0);
    let p = at(s, off);
    b.boxy(p, u, post, post, z, z + foot, &frame);
    b.boxy(p, u, bw, post, z + foot, z + foot + bh, &Paint::new("sign", d.board_colour));
}
