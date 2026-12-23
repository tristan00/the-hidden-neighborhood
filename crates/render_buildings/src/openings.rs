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
    pub ajar_deg: f64,
    pub dark: Rgb,
    pub depth: f64,
    pub stile: f64,
    pub panel: f64,
    pub shade: f64,
    pub plank: f64,
    pub groove: f64,
    pub groove_shade: f64,
    pub dark_depth: f64,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Covering {
    pub curtain: Rgb,
    pub curtain_share: f64,
    pub blind: Rgb,
    pub blind_share: f64,
    pub behind: f64,
    pub depth: f64,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Vent {
    pub colour: Rgb,
    pub hole: Rgb,
    pub slat: f64,
    pub depth: f64,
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

pub struct Place {
    pub a: Pt,
    pub ax: Pt,
    pub out: Pt,
    pub base: f64,
    pub wall: Rgb,
    pub glass: Paint,
}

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
    u: f64,
}

impl At<'_> {
    #[allow(clippy::too_many_arguments)]
    fn block(&mut self, u0: f64, u1: f64, d0: f64, d1: f64, z0: f64, z1: f64, paint: &Paint) {
        if u1 <= u0 || d1 <= d0 || z1 <= z0 {
            return;
        }
        let (u, d) = (self.u + (u0 + u1) / 2.0, (d0 + d1) / 2.0);
        let c = [self.p.a[0] + self.p.ax[0] * u + self.p.out[0] * d, self.p.a[1] + self.p.ax[1] * u + self.p.out[1] * d];
        self.b.boxy(c, self.p.ax, u1 - u0, d1 - d0, self.p.base + z0, self.p.base + z1, paint);
    }

    fn face(&mut self, corners: [[f64; 3]; 4], double_sided: bool, paint: &Paint) {
        let mut pts = corners.map(|[u, d, z]| [
            self.p.a[0] + self.p.ax[0] * (self.u + u) + self.p.out[0] * d,
            self.p.a[1] + self.p.ax[1] * (self.u + u) + self.p.out[1] * d,
            self.p.base + z,
        ]);
        if self.p.ax[1] * self.p.out[0] < self.p.ax[0] * self.p.out[1] {
            pts.reverse();
        }
        let [a, b, c, d] = pts;
        if matches!(paint.material.as_str(), "glass" | "glass/clear") {
            let band = 2.0 * (1.0 + (self.variation(corners[0][2] + 23.0) * 64.0).floor() as f32);
            let uv = pts.map(|p| [f32::from(p == b || p == c), -band - f32::from(p[2] > (a[2] + c[2]) * 0.5)]);
            let mut pane = |i, j, k| {
                self.b.tri_n_uv(pts[i], pts[j], pts[k], None, Some([uv[i], uv[j], uv[k]]), paint);
            };
            pane(0, 1, 2);
            pane(0, 2, 3);
            if double_sided {
                pane(3, 2, 1);
                pane(3, 1, 0);
            }
            return;
        }
        self.b.quad(a, b, c, d, paint);
        if double_sided {
            self.b.quad(d, c, b, a, paint);
        }
    }

    fn sheet(&mut self, u0: f64, u1: f64, d: f64, z0: f64, z1: f64, double_sided: bool, paint: &Paint) {
        if u1 > u0 && z1 > z0 {
            self.face([[u0, d, z0], [u1, d, z0], [u1, d, z1], [u0, d, z1]], double_sided, paint);
        }
    }

    fn variation(&self, salt: f64) -> f64 {
        let x = self.p.a[0] + self.p.ax[0] * self.u;
        let y = self.p.a[1] + self.p.ax[1] * self.u;
        ((x * 12.9898 + y * 78.233 + salt * 37.719).sin() * 43758.5453).rem_euclid(1.0)
    }

    fn panel(&mut self, u: f64, z: f64, w: f64, h: f64, d: f64, dd: &Door, colour: Rgb) {
        if w < 0.08 || h < 0.08 {
            return;
        }
        let border = 0.036_f64.min(w.min(h) * 0.22);
        let ring = |k: f64, depth: f64| {
            let (x0, x1) = (u + k * border, u + w - k * border);
            let (z0, z1) = (z + k * border, z + h - k * border);
            let y = d + dd.panel * depth;
            [[x0, y, z0], [x1, y, z0], [x1, y, z1], [x0, y, z1]]
        };
        let mut outer = ring(0.0, 0.0);
        for (inset, height, shade) in [(0.34, 1.2, 1.10), (0.6, 0.14, 0.64), (1.0, 0.82, 0.95)] {
            let inner = ring(inset, height);
            let paint = Paint::new("door", scale(colour, shade));
            for i in 0..4 {
                let j = (i + 1) % 4;
                self.face([outer[i], outer[j], inner[j], inner[i]], false, &paint);
            }
            outer = inner;
        }
        self.face(outer, false, &Paint::new("door", scale(colour, dd.shade)));
    }

    #[allow(clippy::too_many_arguments)]
    fn glazed(&mut self, f: &Frame, glass: &Paint, frame: &Paint, w: f64, z0: f64, z1: f64, d: f64, panes: [u32; 2]) {
        let (fw, fd) = (f.width, f.depth);
        let (x0, x1) = (-w / 2.0, w / 2.0);
        self.block(x0, x0 + fw, d - fd, d, z0, z1, frame);
        self.block(x1 - fw, x1, d - fd, d, z0, z1, frame);
        self.block(x0 + fw, x1 - fw, d - fd, d, z0, z0 + fw, frame);
        self.block(x0 + fw, x1 - fw, d - fd, d, z1 - fw, z1, frame);
        let mid = d - fd / 2.0;
        self.sheet(x0 + fw, x1 - fw, mid, z0 + fw, z1 - fw, glass.material == "glass/clear", glass);
        let (iw, ih) = (w - 2.0 * fw, z1 - z0 - 2.0 * fw);
        if iw > 0.12 && ih > 0.12 {
            let seal = Paint::new("frame", scale(frame.colour, 0.35));
            let bead = |inset: f64, y: f64| {
                let x = x1 - fw - inset;
                let (a, b) = (z0 + fw + inset, z1 - fw - inset);
                [[-x, y, a], [x, y, a], [x, y, b], [-x, y, b]]
            };
            let outer = bead(0.0, mid + 0.014);
            let inner = bead(0.011, mid + 0.001);
            for i in 0..4 {
                let j = (i + 1) % 4;
                self.face([outer[i], outer[j], inner[j], inner[i]], false, &seal);
            }
        }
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
    let glass = if p.glass.material == "glass/clear" {
        Paint::new("glass/clear", [68, 86, 102])
    } else {
        p.glass.clone()
    };
    match o.kind.as_str() {
        "door" | "garage_door" => door(&mut at, o, def, &glass, w, z0, z1, r),
        "cat_flap" => cat_flap(&mut at, o, w, z0, z1, r),
        "open" => {}
        "wall_vent" | "air_brick" | "crawl_vent" | "pipe_hole" | "roof_vent" | "soffit_vent" | "soffit_gap" => vent(&mut at, o, &def.vent, w, z0, z1, r),
        "broken_window" => {
            let fc = colour(o.attrs.get("frame_colour")).unwrap_or([68, 72, 78]);
            let fw = def.frame.width;
            let frame = Paint::new("frame", fc);
            let (x0, x1) = (-w / 2.0, w / 2.0);
            at.block(x0, x0 + fw, -r - def.frame.depth, -r, z0, z1, &frame);
            at.block(x1 - fw, x1, -r - def.frame.depth, -r, z0, z1, &frame);
            at.block(x0 + fw, x1 - fw, -r - def.frame.depth, -r, z0, z0 + fw, &frame);
            at.block(x0 + fw, x1 - fw, -r - def.frame.depth, -r, z1 - fw, z1, &frame);
            if glass.material != "glass/clear" {
                at.block(x0 + fw, x1 - fw, -r - def.frame.depth - 0.045, -r - def.frame.depth * 0.7, z0 + fw, z1 - fw, &Paint::new("inner_wall", [24, 26, 30]));
            }
        }
        _ => {
            let state = o.attrs.get("state").map(String::as_str);
            let ajar = o
                .attrs
                .get("ajar")
                .and_then(|v| v.parse::<f64>().ok())
                .or_else(|| (state == Some("ajar") || o.kind == "ajar_window").then_some(0.45))
                .or_else(|| (state == Some("open") || o.kind == "open_window").then_some(1.0))
                .map_or(0.0, |a| a.clamp(0.0, 1.0));
            let z_open = z0;
            let z0 = if ajar > 0.0 {
                let top = z0 + (z1 - z0) * ajar * 0.55;
                if glass.material != "glass/clear" {
                    at.block(-w / 2.0, w / 2.0, -r - def.frame.depth, -r - def.frame.bar, z0, top, &Paint::new("prop", def.frame.ajar_colour));
                }
                top
            } else {
                z0
            };
            let mut panes = grid(o.attrs.get("panes"));
            if o.kind == "window" && panes == [1, 1] && z1 - z0 >= 1.15 {
                panes = [1, 2];
            }
            if o.kind == "shopfront" {
                let mut frame = Frame { width: (def.frame.width * 1.35).min(w * 0.15), depth: def.frame.depth, bar: def.frame.bar, ajar_colour: def.frame.ajar_colour };
                let mut fc = colour(o.attrs.get("frame_colour")).unwrap_or([54, 58, 66]);
                let diff = (fc[0] as i32 - p.wall[0] as i32).abs() + (fc[1] as i32 - p.wall[1] as i32).abs() + (fc[2] as i32 - p.wall[2] as i32).abs();
                if diff < 95 {
                    fc = scale(fc, 0.46);
                }
                let d_face = (-r + 0.015).min(0.015);
                if glass.material != "glass/clear" {
                    let bay_d = 0.58;
                    let back_d = d_face - frame.depth - bay_d;
                    let inner_w0 = -w / 2.0 + frame.width;
                    let inner_w1 = w / 2.0 - frame.width;
                    let bay_floor = Paint::new("floor/wood", [176, 148, 114]);
                    let bay_wall = Paint::new("inner_wall", [228, 222, 212]);
                    let bay_glow = Paint::new("lamp", [228, 198, 148]);
                    at.block(inner_w0, inner_w1, back_d, d_face - frame.depth, z0, z0 + 0.08, &bay_floor);
                    at.block(inner_w0, inner_w1, back_d, d_face - frame.depth, z1 - 0.06, z1, &bay_wall);
                    at.block(inner_w0, inner_w0 + 0.06, back_d, d_face - frame.depth, z0 + 0.08, z1 - 0.06, &bay_wall);
                    at.block(inner_w1 - 0.06, inner_w1, back_d, d_face - frame.depth, z0 + 0.08, z1 - 0.06, &bay_wall);
                    at.block(inner_w0, inner_w1, back_d - 0.04, back_d, z0, z1, &bay_wall);
                    let strip_z0 = (z1 - 0.22).max(z0 + 0.25);
                    let strip_z1 = (z1 - 0.12).max(strip_z0 + 0.04);
                    at.block(inner_w0 + 0.14, inner_w1 - 0.14, back_d + 0.02, back_d + 0.08, strip_z0, strip_z1, &bay_glow);
                }
                let inner_w0 = -w / 2.0 + frame.width;
                let inner_w1 = w / 2.0 - frame.width;
                let trim_p = Paint::new("frame", scale(fc, 0.78));
                at.block(-w / 2.0 - 0.02, w / 2.0 + 0.02, -r - frame.depth, d_face + 0.028, z0 - 0.05, z0 + frame.width * 1.35, &trim_p);
                at.block(-w / 2.0 - 0.02, w / 2.0 + 0.02, -r - frame.depth, d_face + 0.024, z1, z1 + 0.055, &trim_p);
                if z1 - z0 >= 1.9 {
                    let zt = z0 + (z1 - z0) * 0.77;
                    at.block(inner_w0, inner_w1, d_face - frame.depth * 0.85, d_face + 0.008, zt - 0.032, zt + 0.032, &Paint::new("frame", fc));
                }
                if panes[0] == 1 && w >= 2.2 {
                    panes[0] = 2;
                }
                let shop_glass = if glass.material == "glass/clear" { Paint::new("glass/clear", glass.colour) } else { glass.clone() };
                if glass.material != "glass/clear" {
                    at.block(-w / 2.0 + frame.width, w / 2.0 - frame.width, d_face - frame.depth - 0.045, d_face - frame.depth * 0.7, z0 + frame.width, z1 - frame.width, &Paint::new("inner_wall", [30, 34, 40]));
                }
                frame.bar = frame.bar.max(0.036);
                at.glazed(&frame, &shop_glass, &Paint::new("frame", fc), w, z0, z1, d_face, panes);
            } else {
                let fc = colour(o.attrs.get("frame_colour")).unwrap_or([68, 72, 78]);
                if ajar > 0.0 {
                    let frame_p = Paint::new("frame", fc);
                    let fw = def.frame.width;
                    at.block(-w / 2.0, -w / 2.0 + fw, -r - def.frame.depth, -r, z_open, z0, &frame_p);
                    at.block(w / 2.0 - fw, w / 2.0, -r - def.frame.depth, -r, z_open, z0, &frame_p);
                    at.block(-w / 2.0 + fw, w / 2.0 - fw, -r - def.frame.depth, -r, z_open, z_open + fw, &frame_p);
                }
                if glass.material != "glass/clear" {
                    let fw = def.frame.width;
                    at.sheet(-w / 2.0 + fw, w / 2.0 - fw, -r - def.frame.depth * 0.7, z0 + fw, z1 - fw, false, &Paint::new("inner_wall", [30, 34, 40]));
                }
                if z1 - z0 > def.frame.width * 2.1 {
                    at.glazed(&def.frame, &glass, &Paint::new("frame", fc), w, z0, z1, -r, panes);
                }
            }
        }
    }
    if o.kind == "window" {
        covering(&mut at, o, &def.covering, &def.frame, w, z0, z1, r, glass.material == "glass/clear");
    }
    let sill_attr = o.attrs.get("sill").map(String::as_str);
    if sill_attr == Some("ledge") || (o.kind == "window" && sill_attr.is_none()) {
        let s = &def.sill;
        let sill_col = if sill_attr.is_some() { s.colour } else { scale(s.colour, 0.90) };
        at.block(-w / 2.0 - s.past, w / 2.0 + s.past, -r, s.out * 1.35, z0 - s.height, z0, &Paint::new("trim", sill_col));
        at.block(-w / 2.0 - s.past * 0.8, w / 2.0 + s.past * 0.8, -r, s.out * 0.95, z0 - s.height - 0.018, z0 - s.height, &Paint::new("trim", scale(sill_col, 0.65)));
    }
    let h = &def.head;
    match o.attrs.get("head").map(String::as_str) {
        Some("lintel") => at.block(-w / 2.0 - h.past, w / 2.0 + h.past, -r, def.casing.depth * 1.4, z1, z1 + h.height, &Paint::new("trim", h.lintel)),
        Some("soldier") => {
            let span = w + 2.0 * h.past;
            let count = (span / 0.075).round().clamp(1.0, 120.0) as usize;
            let pitch = span / count as f64;
            let depth = def.casing.depth * 0.75;
            let top = z1 + h.soldier_height;
            let mortar = p.wall.map(|v| ((v as u16 + 310) / 3) as u8);
            at.block(-span * 0.5, span * 0.5, -r, depth, z1, top, &Paint::new("trim", mortar));
            for i in 0..count {
                let start = i as f64 * pitch - 0.5 * span;
                let shade = h.soldier_shade * (0.93 + 0.25 * at.variation(i as f64 + z1));
                let brick = Paint::new("trim", scale(p.wall, shade));
                at.sheet(start + 0.004, start + pitch - 0.004, depth + 0.003, z1 + 0.004, top - 0.004, false, &brick);
            }
        }
        None if o.kind == "window" => at.block(-w / 2.0 - h.past * 0.8, w / 2.0 + h.past * 0.8, -r, def.casing.depth * 1.25, z1, z1 + h.height * 0.82, &Paint::new("trim", scale(h.lintel, 0.88))),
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
        let sc = colour(o.attrs.get("shutter_colour")).unwrap_or([68, 88, 78]);
        let frame_p = Paint::new("frame", sc);
        let louver_p = Paint::new("frame", scale(sc, 0.74));
        let sw = (w * 0.44).clamp(0.24, 0.58);
        let stile = (sw * 0.16).clamp(0.032, 0.055);
        let d0 = 0.008;
        let d1 = def.door.depth.clamp(0.032, 0.045);
        let gap = 0.02;
        for (u0, u1) in [(-w / 2.0 - gap - sw, -w / 2.0 - gap), (w / 2.0 + gap, w / 2.0 + gap + sw)] {
            at.block(u0, u0 + stile, d0, d1, z0, z1, &frame_p);
            at.block(u1 - stile, u1, d0, d1, z0, z1, &frame_p);
            at.block(u0 + stile, u1 - stile, d0, d1, z0, z0 + stile, &frame_p);
            at.block(u0 + stile, u1 - stile, d0, d1, z1 - stile, z1, &frame_p);
            let zm = 0.5 * (z0 + z1);
            at.block(u0 + stile, u1 - stile, d0, d1, zm - stile * 0.45, zm + stile * 0.45, &frame_p);
            let slat_step = 0.075;
            let mut zs = z0 + stile + slat_step * 0.5;
            while zs < z1 - stile {
                if (zs - zm).abs() > stile * 0.65 {
                    at.block(u0 + stile, u1 - stile, d0, d1 * 0.88, zs - 0.012, zs + 0.012, &louver_p);
                }
                zs += slat_step;
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn cat_flap(at: &mut At, o: &Opening, w: f64, z0: f64, z1: f64, r: f64) {
    let fw = (w * 0.14).clamp(0.018, 0.035);
    let col = colour(o.attrs.get("colour")).or_else(|| colour(o.attrs.get("frame_colour"))).unwrap_or([224, 224, 220]);
    let frame = Paint::new("frame", col);
    let flap = Paint::new("glass/clear", [168, 178, 186]);
    let dark = Paint::new("prop", [28, 30, 34]);
    let (x0, x1) = (-w / 2.0, w / 2.0);
    at.block(x0, x0 + fw, -r - 0.04, -r + 0.014, z0, z1, &frame);
    at.block(x1 - fw, x1, -r - 0.04, -r + 0.014, z0, z1, &frame);
    at.block(x0 + fw, x1 - fw, -r - 0.04, -r + 0.014, z0, z0 + fw, &frame);
    at.block(x0 + fw, x1 - fw, -r - 0.04, -r + 0.014, z1 - fw, z1, &frame);
    at.block(x0 + fw, x1 - fw, -r - 0.04, -r - 0.025, z0 + fw, z1 - fw, &dark);
    at.block(x0 + fw + 0.005, x1 - fw - 0.005, -r - 0.015, -r - 0.005, z0 + fw + 0.006, z1 - fw - 0.004, &flap);
    at.block(-0.025, 0.025, -r - 0.005, -r + 0.018, z0 + 0.004, z0 + fw * 0.9, &Paint::new("rail", [110, 114, 120]));
}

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

#[allow(clippy::too_many_arguments)]
fn covering(at: &mut At, o: &Opening, c: &Covering, f: &Frame, w: f64, z0: f64, z1: f64, r: f64, double_sided: bool) {
    let d_mid = -r - f.depth - c.behind - c.depth * 0.5;
    let (lo, hi) = (z0 + f.width * 0.5, z1 - f.width * 0.5);
    if hi <= lo || w <= f.width * 2.0 {
        return;
    }
    if o.attrs.get("curtains").is_some_and(|v| v == "yes") {
        let cloth = colour(o.attrs.get("curtain_colour")).unwrap_or(c.curtain);
        let share = (c.curtain_share * (0.85 + 1.3 * at.variation(z0))).clamp(0.08, 0.46);
        for side in [-1.0, 1.0] {
            let width = w * share * (0.95 + 0.1 * at.variation(z0 + side));
            let folds = (width / 0.092).round().clamp(2.0, 7.0) as usize;
            let segments = folds * 2;
            let edge = |i: usize| {
                let t = i as f64 / segments as f64;
                let u = side * (0.5 * w - t * width);
                let pleat = if i % 2 == 0 { -1.0 } else { 1.0 };
                let y = d_mid - 0.025 + pleat * 0.019;
                ([u, y, lo + 0.006 * pleat], [u + side * t * width * 0.09, y - 0.003 * pleat, hi])
            };
            for i in 0..segments {
                let (a, d) = edge(i);
                let (b, c) = edge(i + 1);
                let shade = [0.97, 0.75][i % 2];
                at.face([a, b, c, d], double_sided, &Paint::new("fabric", scale(cloth, shade)));
            }
        }
    }
    if o.attrs.get("blinds").is_some_and(|v| v == "yes") {
        let cloth = colour(o.attrs.get("blind_colour")).unwrap_or(c.blind);
        let drop = (c.blind_share * (0.65 + at.variation(z1) * 1.5)).clamp(0.08, 0.95);
        let bottom = hi - (hi - lo) * drop;
        let x = (w - f.width) * 0.5;
        at.sheet(-x, x, d_mid + 0.016, bottom, hi, double_sided, &Paint::new("fabric", cloth));
        at.block(-x, x, d_mid + 0.008, d_mid + 0.024, bottom - 0.017, bottom, &Paint::new("frame", scale(cloth, 0.70)));
    }
}

fn dock_shelter(at: &mut At, w: f64, sill: f64, head: f64) {
    let half = w * 0.5;
    let alloy = Paint::new("frame", [145, 153, 158]);
    let seal = Paint::new("prop", [39, 43, 46]);
    let apron = Paint::new("prop", [54, 59, 65]);
    let guide = Paint::new("trim", [241, 183, 46]);
    let x = half + 0.24;
    for sign in [-1.0, 1.0] {
        let post = sign * (x - 0.075);
        at.block(post - 0.075, post + 0.075, -0.025, 0.42, sill, head + 0.12, &seal);
        let lip = sign * (x - 0.17);
        at.block(lip - 0.17, lip + 0.17, 0.415, 0.451, sill + 0.02, head, &apron);
        let edge = sign * (x - 0.02);
        at.block(edge - 0.022, edge + 0.022, 0.43, 0.465, sill, head + 0.10, &alloy);
        at.sheet(lip - 0.032, lip + 0.032, 0.454, sill + 0.18, sill + 1.32, false, &guide);
        for z in [1.38, 1.51] {
            at.sheet(lip - 0.032, lip + 0.032, 0.454, sill + z, sill + z + 0.07, false, &guide);
        }
    }
    at.block(-x, x, -0.025, 0.46, head + 0.045, head + 0.13, &seal);
    at.block(-x - 0.025, x + 0.025, -0.035, 0.53, head + 0.13, head + 0.175, &alloy);
    at.block(-x + 0.04, x - 0.04, 0.453, 0.483, head - 0.20, head + 0.11, &apron);
    at.block(-x + 0.04, x - 0.04, 0.48, 0.49, head - 0.215, head - 0.19, &seal);
}

fn freight_panels(at: &mut At, w: f64, z0: f64, z1: f64, front: f64, c: Rgb) {
    let half = w * 0.5;
    let h = z1 - z0;
    let rows = (h / 0.5).round().max(1.0) as usize;
    let pitch = h / rows as f64;
    let joint = Paint::new("door", scale(c, 0.47));
    let gasket = Paint::new("prop", [36, 39, 42]);
    let metal = Paint::new("frame", [126, 134, 140]);
    let pane = Paint::new("window", [58, 79, 91]);
    let colour = scale(c, 0.92 + at.variation(5.2) * 0.15);
    for i in 0..rows {
        let base = z0 + i as f64 * pitch;
        let top = base + pitch;
        at.block(-half + 0.025, half - 0.025, front, front + 0.022, base + 0.01, top - 0.006, &Paint::new("door", colour));
        at.sheet(-half, half, front + 0.003, base, base + 0.01, false, &joint);
        if rows >= 4 && i == rows / 2 && pitch >= 0.34 {
            for col in [-1.0, 0.0, 1.0] {
                let x = col * w * 0.29;
                let a = w * 0.102;
                let z = base + pitch * 0.5;
                at.block(x - a, x + a, front + 0.02, front + 0.05, z - 0.14, z + 0.14, &gasket);
                at.sheet(x - a + 0.026, x + a - 0.026, front + 0.052, z - 0.115, z + 0.115, false, &pane);
            }
        } else {
            for f in [0.24, 0.50, 0.76] {
                let z = base + f * pitch;
                at.sheet(-half + 0.03, half - 0.03, front + 0.024, z, z + 0.009, false, &Paint::new("door", scale(colour, 0.79)));
            }
        }
    }
    for x in [-half + 0.02, half - 0.02] {
        at.block(x - 0.026, x + 0.026, front, front + 0.065, z0, z1, &metal);
    }
    at.block(-half, half, front, front + 0.048, z0, z0 + h.min(0.055), &gasket);
    if h > 0.4 {
        at.block(-0.15, 0.15, front + 0.022, front + 0.043, z0 + 0.20, z0 + 0.29, &gasket);
        at.block(-0.125, 0.125, front + 0.04, front + 0.068, z0 + 0.25, z0 + 0.28, &metal);
    }
}

fn door(at: &mut At, o: &Opening, def: &Def, glass: &Paint, w: f64, z0: f64, z1: f64, r: f64) {
    let dd = &def.door;
    let dark = Paint::new("prop", dd.dark);
    let loading = o.attrs.get("door").is_some_and(|v| v == "loading") && w >= 2.0 && z1 - z0 >= 2.2;
    let r = if loading { -0.012 } else { r };
    if loading {
        dock_shelter(at, w, z0, z1);
    }
    let raised = o.attrs.get("raised").and_then(|v| v.parse::<f64>().ok()).map_or(0.0, |s| s.clamp(0.0, 1.0));
    let z0 = if raised > 0.0 {
        let top = z0 + (z1 - z0) * raised;
        if glass.material != "glass/clear" {
            at.block(-w / 2.0, w / 2.0, -r - dd.depth - dd.dark_depth, -r - dd.depth, z0, top, &dark);
        }
        top
    } else {
        z0
    };
    if z1 <= z0 {
        return;
    }
    let state = o.attrs.get("state").map(String::as_str);
    let ajar = o
        .attrs
        .get("ajar")
        .map(|v| if v == "yes" { dd.ajar_deg } else { v.parse::<f64>().unwrap_or(0.0) })
        .or_else(|| (state == Some("ajar")).then_some(dd.ajar_deg.max(55.0)))
        .or_else(|| (state == Some("open")).then_some(85.0))
        .unwrap_or(0.0);
    if ajar > 0.0 {
        if glass.material != "glass/clear" {
            at.block(-w / 2.0, w / 2.0, -r - dd.depth - dd.dark_depth, -r - dd.depth, z0, z1, &dark);
        }
        let a = ajar.to_radians();
        let hinge = at.u - w / 2.0;
        let p = at.p;
        let base = p.base;
        let pt = |s: f64, d: f64| -> Pt { [p.a[0] + p.ax[0] * s + p.out[0] * d, p.a[1] + p.ax[1] * s + p.out[1] * d] };
        let h0 = pt(hinge, -r - dd.depth / 2.0);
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
            let kick = (z0 + 0.34).min(z1 - 0.5);
            at.block(-w / 2.0, w / 2.0, back, -r, z0, kick, &paint);
            let df = Frame {
                width: def.frame.width.max(0.065),
                depth: def.frame.depth,
                bar: def.frame.bar.max(0.036),
                ajar_colour: def.frame.ajar_colour,
            };
            let dp = [if w >= 1.35 { panels[0].max(2) } else { panels[0] }, panels[1].max(2)];
            if glass.material != "glass/clear" {
                at.block(-w / 2.0 + df.width, w / 2.0 - df.width, -r - df.depth - 0.045, -r - df.depth * 0.7, kick + df.width, z1 - df.width, &Paint::new("inner_wall", [30, 34, 40]));
            }
            at.glazed(&df, glass, &paint, w, kick, z1, -r, dp);
            let iw = w - 2.0 * df.width;
            let ih = z1 - kick - 2.0 * df.width;
            if dp[0] >= 2 {
                let stile_h = (df.bar * 0.75).max(0.028);
                at.block(-stile_h, stile_h, -r - df.depth, -r + 0.008, z0, z1, &paint);
            }
            for k in 1..dp[1] {
                let z = kick + df.width + ih * k as f64 / dp[1] as f64;
                at.block(-iw / 2.0, iw / 2.0, -r - df.depth * 0.72, -r + 0.004, z - df.bar * 0.5, z + df.bar * 0.5, &paint);
            }
            let handle = Paint::new("rail", [185, 178, 160]);
            let hz = (z0 + 1.0).min(z1 - 0.3);
            let hx = if dp[0] >= 2 { 0.09 } else { w / 2.0 - df.width * 1.4 };
            at.block(hx - 0.018, hx + 0.018, -r, -r + 0.05, hz - 0.14, hz + 0.14, &handle);
            if dp[0] >= 2 {
                at.block(-hx - 0.018, -hx + 0.018, -r, -r + 0.05, hz - 0.14, hz + 0.14, &handle);
            }
            at.block(-w / 2.0, w / 2.0, -r, 0.02, z0, z0 + 0.03, &Paint::new("plinth", scale(c, 0.55)));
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
            for i in 0..panels[0] {
                for j in 0..panels[1] {
                    let u = -w / 2.0 + st + i as f64 * (pw + st);
                    let z = z0 + st + j as f64 * (ph + st);
                    at.panel(u, z, pw, ph, -r, dd, c);
                }
            }
        }
        "sectional" if loading => freight_panels(at, w, z0, z1, -r, c),
        "sectional" => {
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
    if o.kind == "door" && h >= 1.5 && w >= 0.6 {
        let jf = Paint::new("frame", scale(c, 0.72));
        let jw = 0.045f64.min(w * 0.08);
        at.block(-w / 2.0, -w / 2.0 + jw, -r, -r + 0.02, z0, z1, &jf);
        at.block(w / 2.0 - jw, w / 2.0, -r, -r + 0.02, z0, z1, &jf);
        at.block(-w / 2.0, w / 2.0, -r, -r + 0.02, z1 - jw, z1, &jf);
        let handle = Paint::new("rail", [185, 178, 160]);
        let hz = (z0 + 1.0).min(z1 - 0.3);
        let hx = w / 2.0 - st.min(w * 0.16) * 0.85;
        at.block(hx - 0.023, hx + 0.023, -r, -r + 0.012, hz - 0.13, hz + 0.045, &handle);
        at.block(hx - 0.013, hx + 0.013, -r + 0.012, -r + 0.071, hz - 0.013, hz + 0.013, &handle);
        at.block(hx - 0.115, hx + 0.013, -r + 0.052, -r + 0.072, hz - 0.012, hz + 0.012, &handle);
        at.sheet(hx - 0.005, hx + 0.005, -r + 0.013, hz - 0.093, hz - 0.071, false, &dark);
        at.block(-w / 2.0, w / 2.0, -r, 0.02, z0, z0 + 0.03, &Paint::new("plinth", scale(c, 0.55)));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn defs() -> Def {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap().parent().unwrap();
        map::defs::init(root);
        map::defs::load("render/openings").unwrap()
    }

    fn wall(side: f64) -> Place {
        Place { a: [0.0, 0.0], ax: [1.0, 0.0], out: [0.0, side], base: 0.0, wall: [180, 120, 95], glass: Paint::new("glass/clear", [68, 86, 102]) }
    }

    #[test]
    fn dock_seals_stay_fixed_and_windows_follow_the_raised_leaf() {
        let def = defs();
        let place = wall(1.0);
        for raised in [0.0, 0.2, 1.0] {
            let mut b = Builder::new(None);
            let mut at = At { b: &mut b, p: &place, u: 0.0 };
            let mut o = Opening::default();
            o.attrs.insert("door".into(), "loading".into());
            o.attrs.insert("leaf".into(), "sectional".into());
            o.attrs.insert("raised".into(), raised.to_string());
            door(&mut at, &o, &def, &place.glass, 2.74, 1.22, 4.27, 0.15);
            let parts = b.finish();
            let seals = &parts.iter().find(|p| p.material == "prop").unwrap().mesh;
            assert!(seals.positions.iter().any(|p| p[1] > 0.40 && p[2] < 1.3));
            let panes = parts.iter().find(|p| p.material == "window");
            assert_eq!(panes.is_some(), raised < 1.0);
            if let Some(panes) = panes {
                assert_eq!(panes.mesh.positions.len(), 18);
                assert!(panes.mesh.positions.iter().all(|p| p[1] < 0.10 && p[2] as f64 > 1.22 + raised * 3.05));
            }
        }
    }

    #[test]
    fn glazing_keeps_one_upright_local_frame_on_both_sides() {
        for sign in [-1.0, 1.0] {
            let mut b = Builder::new(None);
            let place = wall(sign);
            let mut at = At { b: &mut b, p: &place, u: 2.0 };
            at.sheet(-0.5, 0.5, -0.1, 0.8, 1.8, true, &place.glass);
            let mesh = &b.finish()[0].mesh;
            let band = mesh.uvs.iter().map(|v| -v[1]).fold(f32::INFINITY, f32::min);
            assert_eq!(mesh.uvs.len(), 12);
            assert!(band >= 2.0 && band % 2.0 == 0.0);
            for (p, uv) in mesh.positions.iter().zip(&mesh.uvs) {
                assert_eq!(uv[0], p[0] - 1.5);
                assert_eq!(-uv[1] - band, f32::from(p[2] > 1.0));
            }
        }
    }

    #[test]
    fn mouldings_face_out_on_both_wall_windings() {
        let def = defs();
        for sign in [-1.0, 1.0] {
            let mut b = Builder::new(None);
            let place = wall(sign);
            let mut at = At { b: &mut b, p: &place, u: 0.0 };
            at.panel(0.1, 0.2, 0.3, 0.55, -0.1, &def.door, [90, 65, 41]);
            let mesh = &b.finish()[0].mesh;
            assert!(mesh.normals.iter().all(|n| n[1] * sign as f32 > 0.0));
            assert!(mesh.normals.iter().any(|n| n[2].abs() > 0.4));
            assert!(mesh.positions.iter().all(|p| (-0.101..-0.08).contains(&(p[1] * sign as f32))));
        }
    }

    #[test]
    fn folded_curtains_clear_the_blind_and_window_frame() {
        let def = defs();
        let mut b = Builder::new(None);
        let place = wall(1.0);
        let mut at = At { b: &mut b, p: &place, u: 2.1 };
        let mut o = Opening::default();
        o.attrs.insert("curtains".into(), "yes".into());
        o.attrs.insert("blinds".into(), "yes".into());
        covering(&mut at, &o, &def.covering, &def.frame, 1.45, 0.85, 2.2, 0.12, true);
        let pieces = b.finish();
        let cloth = &pieces.iter().find(|p| p.material == "fabric").unwrap().mesh.positions;
        assert!(cloth.iter().all(|p| p[1] < -0.19 && p[2] >= 0.85 && p[2] <= 2.2));
        let folds = &cloth[..cloth.len() - 12];
        assert!(folds.iter().any(|p| p[1] < -0.28));
        assert!(folds.iter().all(|p| p[1] < cloth.last().unwrap()[1] - 0.01));
    }
}
