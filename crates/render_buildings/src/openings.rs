//! The map's openings as built: each set back in its reveal; a window or shop front a frame round
//! glass divided by bars into the panes it states, with the sill, head and casing it states; a door
//! a leaf (panelled, glazed, planked or sectional, as it states) in its colour
//! (defs/render/openings.toml).

use crate::Defs;
use map::layers::Opening;
use render_kit::{scale, Builder, Paint, Pt, Rgb};
use serde::Deserialize;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Frame {
    pub width: f64,
    pub depth: f64,
    pub bar: f64,
    /// a window stated ajar (attr ajar: the share of its height its lower sash is raised): the gap
    /// under the sash shows the dark room
    pub ajar_colour: Rgb,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Sill {
    pub height: f64,
    pub out: f64,
    pub past: f64,
    pub colour: Rgb,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Head {
    pub height: f64,
    pub past: f64,
    pub lintel: Rgb,
    pub soldier_height: f64,
    pub soldier_shade: f64,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Casing {
    pub width: f64,
    pub depth: f64,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Door {
    /// a door stated open (attr ajar: "yes", or its angle in degrees) stands this far open, a dark
    /// room behind it; a garage door stated raised (attr raised: the share of its height) shows the
    /// dark garage under it (GAM81)
    pub ajar_deg: f64,
    pub dark: Rgb,
    pub depth: f64,
    pub stile: f64,
    pub panel: f64,
    pub shade: f64,
    pub plank: f64,
    pub groove: f64,
    pub groove_shade: f64,
    /// the dark room's face this far (m) behind the leaf
    pub dark_depth: f64,
}

/// curtains and blinds behind a window's glass, where the map's window states them (fill/facade
/// shares them from the observed ones)
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Covering {
    pub curtain: Rgb,
    /// the share of the window's width each drawn-back curtain covers
    pub curtain_share: f64,
    pub blind: Rgb,
    /// the share of the window's height a blind covers from the head down
    pub blind_share: f64,
    /// how far behind the glass they hang (m)
    pub behind: f64,
    /// their thickness (m)
    pub depth: f64,
}

/// wall vents, air bricks and pipe holes
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Vent {
    pub colour: Rgb,
    pub hole: Rgb,
    /// the grille's slat pitch and the depth behind the wall face (m)
    pub slat: f64,
    pub depth: f64,
    /// each slat blade's thickness (m)
    pub blade: f64,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Def {
    pub glass: Rgb,
    pub covering: Covering,
    pub vent: Vent,
    pub frame: Frame,
    pub sill: Sill,
    pub head: Head,
    pub casing: Casing,
    pub door: Door,
    pub drive: crate::drive::Def,
}

/// where an opening stands: the edge's start, its direction, out of the wall, and the wall's colour
pub struct Place {
    pub a: Pt,
    pub ax: Pt,
    pub out: Pt,
    /// the base its sill is measured from
    pub base: f64,
    pub wall: Rgb,
    /// its glazing: clear over the map's own rooms, else a pane the shader draws rooms behind
    pub glass: Paint,
}

/// "AxB" as two counts (one each where unreadable)
fn grid(s: Option<&String>) -> [u32; 2] {
    let v: Vec<u32> = s.map(|s| s.split('x').filter_map(|x| x.parse().ok()).collect()).unwrap_or_default();
    match v[..] {
        [a, b] if a > 0 && b > 0 => [a, b],
        _ => [1, 1],
    }
}

fn colour(s: Option<&String>) -> Option<Rgb> {
    s.and_then(|s| map::colour::parse(s))
}

struct At<'a> {
    b: &'a mut Builder,
    p: &'a Place,
    /// the opening's centre along the edge
    u: f64,
}

impl At<'_> {
    /// a box from u0 to u1 across the opening's middle, d0 to d1 out of the wall face (negative in),
    /// z0 to z1 over the base
    #[allow(clippy::too_many_arguments)]
    fn block(&mut self, u0: f64, u1: f64, d0: f64, d1: f64, z0: f64, z1: f64, paint: &Paint) {
        if u1 <= u0 || d1 <= d0 || z1 <= z0 {
            return;
        }
        let (u, d) = (self.u + (u0 + u1) / 2.0, (d0 + d1) / 2.0);
        let c = [self.p.a[0] + self.p.ax[0] * u + self.p.out[0] * d, self.p.a[1] + self.p.ax[1] * u + self.p.out[1] * d];
        self.b.boxy(c, self.p.ax, u1 - u0, d1 - d0, self.p.base + z0, self.p.base + z1, paint);
    }

    /// a thin sheet (glass pane, curtain, blind) across u0..u1 at depth `d`: two faces (front and
    /// back) instead of a 6-face box, saving 8 triangles per pane/curtain with identical appearance
    fn sheet(&mut self, u0: f64, u1: f64, d: f64, z0: f64, z1: f64, double_sided: bool, paint: &Paint) {
        if u1 <= u0 || z1 <= z0 {
            return;
        }
        let pt = |u: f64| -> Pt { [self.p.a[0] + self.p.ax[0] * (self.u + u) + self.p.out[0] * d, self.p.a[1] + self.p.ax[1] * (self.u + u) + self.p.out[1] * d] };
        let (pa, pb) = (pt(u0), pt(u1));
        let (z0, z1) = (self.p.base + z0, self.p.base + z1);
        // right of ax is [ax[1], -ax[0]]; match `out` so front face normal points along `out`
        let right_out = self.p.ax[1] * self.p.out[0] - self.p.ax[0] * self.p.out[1] >= 0.0;
        if right_out {
            self.b.quad([pa[0], pa[1], z0], [pb[0], pb[1], z0], [pb[0], pb[1], z1], [pa[0], pa[1], z1], paint);
            if double_sided {
                self.b.quad([pb[0], pb[1], z0], [pa[0], pa[1], z0], [pa[0], pa[1], z1], [pb[0], pb[1], z1], paint);
            }
        } else {
            self.b.quad([pb[0], pb[1], z0], [pa[0], pa[1], z0], [pa[0], pa[1], z1], [pb[0], pb[1], z1], paint);
            if double_sided {
                self.b.quad([pa[0], pa[1], z0], [pb[0], pb[1], z0], [pb[0], pb[1], z1], [pa[0], pa[1], z1], paint);
            }
        }
    }

    /// a frame round glass divided into panes, its face at depth d (negative: in the wall)
    #[allow(clippy::too_many_arguments)]
    fn glazed(&mut self, f: &Frame, glass: &Paint, frame: &Paint, w: f64, z0: f64, z1: f64, d: f64, panes: [u32; 2]) {
        let (fw, fd) = (f.width, f.depth);
        let (x0, x1) = (-w / 2.0, w / 2.0);
        self.block(x0, x0 + fw, d - fd, d, z0, z1, frame);
        self.block(x1 - fw, x1, d - fd, d, z0, z1, frame);
        self.block(x0 + fw, x1 - fw, d - fd, d, z0, z0 + fw, frame);
        self.block(x0 + fw, x1 - fw, d - fd, d, z1 - fw, z1, frame);
        // the glass in the frame's middle, the bars on it (double-sided for clear glazing over
        // real rooms, front-only for opaque parallax room glazing)
        let mid = d - fd / 2.0;
        self.sheet(x0 + fw, x1 - fw, mid, z0 + fw, z1 - fw, glass.material == "glass/clear", glass);
        let (iw, ih) = (w - 2.0 * fw, z1 - z0 - 2.0 * fw);
        for k in 1..panes[0] {
            let u = x0 + fw + iw * k as f64 / panes[0] as f64;
            self.block(u - f.bar / 2.0, u + f.bar / 2.0, mid - f.bar / 2.0, mid + f.bar / 2.0, z0 + fw, z1 - fw, frame);
        }
        for k in 1..panes[1] {
            let z = z0 + fw + ih * k as f64 / panes[1] as f64;
            self.block(x0 + fw, x1 - fw, mid - f.bar / 2.0, mid + f.bar / 2.0, z - f.bar / 2.0, z + f.bar / 2.0, frame);
        }
    }
}

pub fn draw(b: &mut Builder, o: &Opening, p: &Place, d: &Defs) {
    let def = &d.openings;
    let (w, z0, z1, r) = (o.width, o.sill, o.sill + o.height, o.reveal);
    let mut at = At { b, p, u: o.along };
    let glass = p.glass.clone();
    match o.kind.as_str() {
        "door" | "garage_door" => door(&mut at, o, def, &glass, w, z0, z1, r),
        // an open bay (a parking deck's): the cut only
        "open" => {}
        // a vent through the wall or foundation: a grille of slats in its reveal, a pipe hole dark
        "wall_vent" | "air_brick" | "crawl_vent" | "pipe_hole" => vent(&mut at, o, &def.vent, w, z0, z1, r),
        _ => {
            // a sash raised (VIS-034): the gap under it dark, the window drawn over the rest
            let ajar = o.attrs.get("ajar").and_then(|v| v.parse::<f64>().ok()).map_or(0.0, |a| a.clamp(0.0, 1.0));
            let z0 = if ajar > 0.0 {
                let top = z0 + (z1 - z0) * ajar / 2.0;
                at.block(-w / 2.0, w / 2.0, -r - def.frame.depth, -r - def.frame.bar, z0, top, &Paint::new("prop", def.frame.ajar_colour));
                top
            } else {
                z0
            };
            if let Some(c) = colour(o.attrs.get("frame_colour")) {
                let mut frame = Frame { width: def.frame.width, depth: def.frame.depth, bar: def.frame.bar, ajar_colour: def.frame.ajar_colour };
                let mut fc = c;
                let mut d_face = -r;
                if o.kind == "shopfront" {
                    // give commercial shopfronts crisp extruded architectural mullions and a subtle
                    // anodised sill rail so they read clearly against light walls
                    frame.width = (def.frame.width * 1.35).min(w * 0.15);
                    d_face = (-r + 0.015).min(0.015);
                    let diff = (fc[0] as i32 - p.wall[0] as i32).abs() + (fc[1] as i32 - p.wall[1] as i32).abs() + (fc[2] as i32 - p.wall[2] as i32).abs();
                    if diff < 75 {
                        fc = scale(fc, 0.58);
                    }
                    at.block(-w / 2.0, w / 2.0, -r - frame.depth, d_face + 0.012, z0, z0 + frame.width * 1.3, &Paint::new("frame", scale(fc, 0.85)));
                }
                at.glazed(&frame, &glass, &Paint::new("frame", fc), w, z0, z1, d_face, grid(o.attrs.get("panes")));
            } else {
                at.glazed(&def.frame, &glass, &Paint::new("frame", [72, 76, 82]), w, z0, z1, -r, grid(o.attrs.get("panes")));
            }
        }
    }
    if o.kind == "window" {
        covering(&mut at, o, &def.covering, &def.frame, w, z0, z1, r);
    }
    // what the map says frames the opening on the wall: a sill, a head, casing boards;
    // windows with no stated sill/head still receive a subtle projecting stone sill and flush lintel
    // so facade openings cast crisp architectural shadow lines instead of bare wall cutouts
    let sill_attr = o.attrs.get("sill").map(String::as_str);
    if sill_attr == Some("ledge") || (o.kind == "window" && sill_attr.is_none()) {
        let s = &def.sill;
        let sill_col = if sill_attr.is_some() { s.colour } else { scale(s.colour, 0.94) };
        at.block(-w / 2.0 - s.past, w / 2.0 + s.past, -r, s.out, z0 - s.height, z0, &Paint::new("trim", sill_col));
    }
    let h = &def.head;
    match o.attrs.get("head").map(String::as_str) {
        Some("lintel") => at.block(-w / 2.0 - h.past, w / 2.0 + h.past, -r, def.casing.depth, z1, z1 + h.height, &Paint::new("trim", h.lintel)),
        Some("soldier") => at.block(-w / 2.0 - h.past, w / 2.0 + h.past, -r, def.casing.depth, z1, z1 + h.soldier_height, &Paint::new("trim", scale(p.wall, h.soldier_shade))),
        None if o.kind == "window" => at.block(-w / 2.0 - h.past * 0.7, w / 2.0 + h.past * 0.7, -r, def.casing.depth * 0.85, z1, z1 + h.height * 0.78, &Paint::new("trim", scale(h.lintel, 0.95))),
        _ => {}
    }
    if o.attrs.get("trim").is_some_and(|t| t == "casing") {
        let c = &def.casing;
        let paint = Paint::new("trim", colour(o.attrs.get("frame_colour")).or(colour(o.attrs.get("colour"))).unwrap_or(p.wall));
        at.block(-w / 2.0 - c.width, -w / 2.0, -r, c.depth, z0 - c.width, z1 + c.width, &paint);
        at.block(w / 2.0, w / 2.0 + c.width, -r, c.depth, z0 - c.width, z1 + c.width, &paint);
        at.block(-w / 2.0, w / 2.0, -r, c.depth, z1, z1 + c.width, &paint);
        if o.kind == "window" {
            at.block(-w / 2.0, w / 2.0, -r, c.depth, z0 - c.width, z0, &paint);
        }
    }
    if o.attrs.get("shutters").is_some_and(|s| s == "yes") {
        if let Some(c) = colour(o.attrs.get("frame_colour")) {
            let paint = Paint::new("frame", c);
            at.block(-w, -w / 2.0, 0.0, def.door.depth, z0, z1, &paint);
            at.block(w / 2.0, w, 0.0, def.door.depth, z0, z1, &paint);
        }
    }
}

/// a wall vent or air brick: a grille in the reveal, slats `slat` apart across it; a pipe hole: its
/// dark depth only
#[allow(clippy::too_many_arguments)]
fn vent(at: &mut At, o: &Opening, v: &Vent, w: f64, z0: f64, z1: f64, r: f64) {
    if o.kind == "pipe_hole" {
        at.block(-w / 2.0, w / 2.0, -r - v.depth, -r, z0, z1, &Paint::new("prop", v.hole));
        return;
    }
    let paint = Paint::new("prop", colour(o.attrs.get("colour")).unwrap_or(v.colour));
    at.block(-w / 2.0, w / 2.0, -r - v.depth, -r - v.depth / 2.0, z0, z1, &Paint::new("prop", v.hole));
    let n = ((z1 - z0) / v.slat).floor() as usize;
    for k in 0..n {
        let z = z0 + (k as f64 + 0.5) * v.slat;
        at.block(-w / 2.0, w / 2.0, -r - v.depth / 2.0, -r, z - v.blade / 2.0, z + v.blade / 2.0, &paint);
    }
}

/// curtains drawn back to both sides and a blind let down from the head, behind the glass, where
/// the window states them (attrs curtains, blinds: "yes"; colours curtain_colour, blind_colour)
#[allow(clippy::too_many_arguments)]
fn covering(at: &mut At, o: &Opening, c: &Covering, f: &Frame, w: f64, z0: f64, z1: f64, r: f64) {
    let d_mid = -r - f.bar - c.behind - c.depth * 0.5;
    if o.attrs.get("curtains").is_some_and(|v| v == "yes") {
        let paint = Paint::new("fabric", colour(o.attrs.get("curtain_colour")).unwrap_or(c.curtain));
        let cw = w * c.curtain_share;
        at.sheet(-w / 2.0, -w / 2.0 + cw, d_mid, z0, z1, true, &paint);
        at.sheet(w / 2.0 - cw, w / 2.0, d_mid, z0, z1, true, &paint);
    }
    if o.attrs.get("blinds").is_some_and(|v| v == "yes") {
        let paint = Paint::new("fabric", colour(o.attrs.get("blind_colour")).unwrap_or(c.blind));
        at.sheet(-w / 2.0, w / 2.0, d_mid, z1 - (z1 - z0) * c.blind_share, z1, true, &paint);
    }
}

/// a door's leaf in its reveal: panelled, glazed, planked or sectional
fn door(at: &mut At, o: &Opening, def: &Def, glass: &Paint, w: f64, z0: f64, z1: f64, r: f64) {
    let dd = &def.door;
    let dark = Paint::new("prop", dd.dark);
    // a garage door raised by its stated share: the dark garage under it, the door rolled up above
    let raised = o.attrs.get("raised").and_then(|v| v.parse::<f64>().ok()).map_or(0.0, |s| s.clamp(0.0, 1.0));
    let z0 = if raised > 0.0 {
        let top = z0 + (z1 - z0) * raised;
        at.block(-w / 2.0, w / 2.0, -r - dd.depth - dd.dark_depth, -r - dd.depth, z0, top, &dark);
        top
    } else {
        z0
    };
    if z1 <= z0 {
        return;
    }
    // a door stated open: the dark room through the opening, the leaf swung in about its hinge
    let ajar = o.attrs.get("ajar").map(|v| if v == "yes" { dd.ajar_deg } else { v.parse::<f64>().unwrap_or(0.0) }).unwrap_or(0.0);
    if ajar > 0.0 {
        at.block(-w / 2.0, w / 2.0, -r - dd.depth - dd.dark_depth, -r - dd.depth, z0, z1, &dark);
        let a = ajar.to_radians();
        let hinge = at.u - w / 2.0;
        let p = at.p;
        let base = p.base;
        let pt = |s: f64, d: f64| -> Pt { [p.a[0] + p.ax[0] * s + p.out[0] * d, p.a[1] + p.ax[1] * s + p.out[1] * d] };
        let h0 = pt(hinge, -r - dd.depth / 2.0);
        // the leaf turned in (into the building) by the angle
        let v = [p.ax[0] * a.cos() - p.out[0] * a.sin(), p.ax[1] * a.cos() - p.out[1] * a.sin()];
        let end = [h0[0] + v[0] * w, h0[1] + v[1] * w];
        at.b.bar(h0, end, dd.depth, base + z0, base + z1, &Paint::new("door", colour(o.attrs.get("colour")).unwrap_or(def.glass)));
        return;
    }
    let c = colour(o.attrs.get("colour")).unwrap_or(def.glass);
    let (leaf, panels) = (o.attrs.get("leaf").map(String::as_str).unwrap_or(""), grid(o.attrs.get("panels")));
    let paint = Paint::new("door", c);
    let back = -r - dd.depth;
    match leaf {
        "glazed" => {
            at.glazed(&def.frame, glass, &paint, w, z0, z1, -r, panels);
            return;
        }
        _ => at.block(-w / 2.0, w / 2.0, back, -r, z0, z1, &paint),
    }
    let (h, st) = (z1 - z0, dd.stile);
    let groove = Paint::new("door", scale(c, dd.groove_shade));
    match leaf {
        "panelled" => {
            let pw = (w - (panels[0] + 1) as f64 * st) / panels[0] as f64;
            let ph = (h - (panels[1] + 1) as f64 * st) / panels[1] as f64;
            let raised = Paint::new("door", scale(c, dd.shade));
            for i in 0..panels[0] {
                for j in 0..panels[1] {
                    let u = -w / 2.0 + st + i as f64 * (pw + st);
                    let z = z0 + st + j as f64 * (ph + st);
                    at.block(u, u + pw, -r, -r + dd.panel, z, z + ph, &raised);
                }
            }
        }
        "sectional" => {
            // perimeter jamb frame + horizontal section grooves + fielded panel insets
            let jt = 0.045;
            let frame_paint = Paint::new("frame", scale(c, 0.96));
            at.block(-w / 2.0, -w / 2.0 + jt, -r, -r + 0.02, z0, z1, &frame_paint);
            at.block(w / 2.0 - jt, w / 2.0, -r, -r + 0.02, z0, z1, &frame_paint);
            at.block(-w / 2.0, w / 2.0, -r, -r + 0.02, z1 - jt, z1, &frame_paint);
            let rows = panels[1].max(3);
            let cols = panels[0].max(if w > 3.2 { 4 } else { 2 });
            let g_th = (dd.groove * 1.8).max(0.016);
            for j in 1..rows {
                let z = z0 + h * j as f64 / rows as f64;
                at.block(-w / 2.0 + jt, w / 2.0 - jt, -r, -r + dd.panel, z - g_th / 2.0, z + g_th / 2.0, &groove);
            }
            let inset = Paint::new("door", scale(c, 0.88));
            let iw = (w - 2.0 * jt).max(0.2);
            let cw = iw / cols as f64;
            let rh = h / rows as f64;
            let pad_x = (cw * 0.14).clamp(0.05, 0.14);
            let pad_z = (rh * 0.18).clamp(0.04, 0.10);
            for j in 0..rows {
                let rz0 = z0 + j as f64 * rh + pad_z;
                let rz1 = z0 + (j + 1) as f64 * rh - pad_z;
                if rz1 <= rz0 {
                    continue;
                }
                for i in 0..cols {
                    let rx0 = -w / 2.0 + jt + i as f64 * cw + pad_x;
                    let rx1 = -w / 2.0 + jt + (i + 1) as f64 * cw - pad_x;
                    if rx1 > rx0 {
                        at.block(rx0, rx1, -r, -r + dd.panel * 0.85, rz0, rz1, &inset);
                    }
                }
            }
        }
        "plank" => {
            let n = (w / dd.plank).floor() as u32;
            for k in 1..n {
                let u = -w / 2.0 + w * k as f64 / n as f64;
                at.block(u - dd.groove / 2.0, u + dd.groove / 2.0, -r, -r + dd.groove, z0, z1, &groove);
            }
        }
        _ => {}
    }
    // entry door frame, metallic handle & dark threshold sill so doors read crisply from the street
    if o.kind == "door" && h >= 1.5 && w >= 0.6 {
        let jf = Paint::new("frame", scale(c, 0.72));
        let jw = 0.045f64.min(w * 0.08);
        at.block(-w / 2.0, -w / 2.0 + jw, -r, -r + 0.02, z0, z1, &jf);
        at.block(w / 2.0 - jw, w / 2.0, -r, -r + 0.02, z0, z1, &jf);
        at.block(-w / 2.0, w / 2.0, -r, -r + 0.02, z1 - jw, z1, &jf);
        let handle = Paint::new("rail", [185, 178, 160]);
        let hz = (z0 + 1.0).min(z1 - 0.3);
        let hx = w / 2.0 - st.min(w * 0.16) * 0.85;
        at.block(hx - 0.02, hx + 0.02, -r, -r + 0.045, hz - 0.06, hz + 0.06, &handle);
        at.block(-w / 2.0, w / 2.0, -r, 0.02, z0, z0 + 0.03, &Paint::new("plinth", scale(c, 0.55)));
    }
}
