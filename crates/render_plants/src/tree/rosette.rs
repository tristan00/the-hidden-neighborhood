//! Habits of leaves in a rosette and of columns: a palm (a trunk to its top, fronds arching from it,
//! a fan at each tip for fan palms, dead fronds hanging in a skirt), an agave (leaves from the
//! ground), a saguaro (a stem with arms).

use super::crown::trunk;
use super::{Def, Habit};
use map::schema::Tree;
use render_kit::solid::polygon;
use render_kit::{Builder, Paint, Rgb, P3};
use std::f64::consts::TAU;

/// leaves radiating from `top`, each along the habit's blade, `r` long
fn blades(b: &mut Builder, top: P3, r: f64, h: &Habit, phase: f64, paint: &Paint) {
    let w = r * h.width / 2.0;
    for i in 0..h.fronds {
        let a = phase + TAU * i as f64 / h.fronds as f64;
        let (dx, dy) = (a.cos(), a.sin());
        let at = |[f, z, wd]: [f64; 3], side: f64| -> P3 { [top[0] + dx * r * f - dy * w * wd * side, top[1] + dy * r * f + dx * w * wd * side, top[2] + z * r] };
        let sections: Vec<(P3, P3)> = h.blade.iter().map(|q| (at(*q, -1.0), at(*q, 1.0))).collect();
        b.loft(&sections, true, paint);
        if h.fan > 0.0 {
            // a fan leaf at the tip, upright across the frond
            let tip = at(h.blade[h.blade.len() - 1], 0.0);
            b.plate(tip, [-dy, dx, 0.0], [0.0, 0.0, 1.0], &polygon(2.0 * r * h.fan, 2.0 * r * h.fan, h.fronds, 0.0), 0.0, paint);
        }
    }
}

fn phase(t: &Tree, d: &Def) -> f64 {
    let x = (t.p[0] + t.p[1]) * d.r2[0];
    (x - x.floor()) * TAU
}

pub fn palm(b: &mut Builder, t: &Tree, h: &Habit, d: &Def, r: f64, bark: &Paint, leaves: Rgb) {
    let cr = t.crown / 2.0;
    // the crown's top is the tree's height: the trunk stops under it by as much as the fronds rise
    let tip = h.blade.last().map_or(0.0, |q| q[1]) + h.fan;
    let rise = h.blade.iter().map(|q| q[1]).fold(tip, f64::max) * cr;
    let z = (t.height - rise).max(0.0);
    trunk(b, t.p, r, z, d, bark);
    let top = [t.p[0], t.p[1], z];
    blades(b, top, cr, h, phase(t, d), &Paint::new("foliage", leaves));
    if h.skirt[0] > 0.0 {
        // dead fronds hanging against the trunk under the crown, in the bark's colour, widening up
        let z0 = z * (1.0 - h.skirt[0]);
        b.revolve(t.p, cr * h.skirt[1], z0, z, &[[0.0, r / (cr * h.skirt[1]).max(r)], [1.0, 1.0]], d.trunk_sides, bark);
    }
}

pub fn agave(b: &mut Builder, t: &Tree, h: &Habit, d: &Def, leaves: Rgb) {
    // leaves as long as half the rosette across, rising to the plant's height
    let cr = t.crown / 2.0;
    let rise = Habit { blade: h.blade.iter().map(|q| [q[0], q[1] * t.height / cr.max(f64::MIN_POSITIVE), q[2]]).collect(), ..h.clone() };
    blades(b, [t.p[0], t.p[1], 0.0], cr, &rise, phase(t, d), &Paint::new("foliage", leaves));
}

pub fn column(b: &mut Builder, t: &Tree, h: &Habit, d: &Def, r: f64, leaves: Rgb) {
    let paint = Paint::new("foliage", leaves);
    let stem = (t.crown / 2.0 * h.width).max(r);
    b.revolve(t.p, stem, 0.0, t.height, &[[0.0, 1.0], [1.0 - h.dome, 1.0], [1.0, 0.0]], d.trunk_sides, &paint);
    let ph = phase(t, d);
    for k in 0..h.arms {
        let a = ph + TAU * k as f64 / h.arms as f64;
        let out = t.crown / 2.0 - stem;
        let (z0, z1) = (t.height * h.arm_from, t.height * h.arm_to);
        let elbow = [t.p[0] + a.cos() * out, t.p[1] + a.sin() * out, z0];
        b.tube([t.p[0], t.p[1], z0 - stem], elbow, stem * h.limb_share, d.trunk_sides, &paint);
        b.tube(elbow, [elbow[0], elbow[1], z1], stem * h.limb_share, d.trunk_sides, &paint);
    }
}
