use std::f32::consts::{PI, TAU};

use bevy::prelude::*;

use super::body::*;
use super::head::{Head, SKIN};
use super::look::*;
use super::shape::*;

pub struct Tailor<'a> {
    pub b: &'a Body,
    pub l: &'a Look,
    pub fine: f32,
    pub s: Sheet,
}

struct Panel<'f> {
    f: &'f Field,
    own: usize,
    nu: usize,
    nv: usize,
    arc: Option<(f32, f32)>,
    spare: f32,
}

const INK: Vec3 = Vec3::new(0.012, 0.012, 0.014);

impl Tailor<'_> {
    pub fn make(mut self) -> Sheet {
        let l = self.l;
        Head::new(self.b, l, self.fine).build(&mut self.s);
        let outer = l.jacket.unwrap_or(l.top);
        let hem = self.bottom();
        self.bare(&outer, hem);
        if l.jacket.is_none_or(|j| j.open || j.sleeve == 0.0 || j.neck == Neck::Vee) {
            let under = Top { ease: if l.jacket.is_some() { 0.006 } else { l.top.ease }, ..l.top };
            self.top(&under, l.jacket.is_some_and(|j| j.sleeve > 0.0), false);
        }
        if let Some(j) = &l.jacket {
            self.top(j, false, true);
        }
        for s in 0..2 {
            self.shoe(s, hem);
        }
        self.bag(&outer);
        self.s
    }

    fn n(&self, full: usize, least: usize) -> usize {
        ((full as f32 * self.fine).round() as usize).max(least)
    }

    fn panel(&mut self, w: Panel, rows: &dyn Fn(f32, f32) -> (f32, f32), lips: &[(f32, f32)], fold: &dyn Fn(Vec3, f32, f32) -> f32, paint: &dyn Fn(Vec3, f32, f32, f32) -> Option<(Vec3, [f32; 2])>) {
        let (b, h) = (self.b, self.b.h);
        let tube = &w.f.tubes[w.own];
        let nv = w.nv + lips.len();
        let angle = |i: usize| match w.arc {
            None => i as f32 / w.nu as f32 * TAU - PI,
            Some((a, z)) => mix(a, z, (i.clamp(1, w.nu - 1) - 1) as f32 / (w.nu - 2) as f32),
        };
        let row = |i: usize, j: usize| {
            let a = angle(i);
            let edge = if w.arc.is_some() && (i == 0 || i == w.nu) { -0.009 } else { 0.0 };
            let (t, off) = if j <= w.nv {
                rows(a, j as f32 / w.nv as f32)
            } else {
                let (t, off) = rows(a, 1.0);
                let lip = lips[j - w.nv - 1];
                (t + lip.0, off + lip.1)
            };
            (a, t, off + edge)
        };
        let at = |i: usize, j: usize| {
            let (a, t, off) = row(i, j);
            let (c, d) = (tube.centre(t), tube.out(a));
            let own = tube.reach(t, a);
            let mut r = w.f.march(c, d, own, own + w.spare * h);
            if w.own >= LEGS {
                let sg = sign(w.own - LEGS);
                let room = c.x * sg - 0.0015;
                if d.x * sg < -1e-3 {
                    r = r.min(room / -(d.x * sg));
                }
            }
            let p = c + d * r;
            p + d * (off + fold(p, a, t))
        };
        let round = [0.085, 0.034, 0.026, 0.026, 0.042, 0.042][w.own] * h;
        let down = rows(0.0, 1.0).0 < rows(0.0, 0.0).0;
        self.s.grid(w.nu, nv, w.arc.is_none(), tube.flip != down, &at, &|p, n, i, j| {
            let (a, t, _) = row(i, j);
            let a = if w.arc.is_none() && i == w.nu { PI } else { a };
            let (col, tag) = paint(p, a, t, j as f32 / w.nv as f32)?;
            let crest = (fold(p, a, t) * 34.0).clamp(-0.24, 0.12);
            let col = col * w.f.shade(p, n) * (1.0 + crest) * if j > w.nv { 0.45 } else { 1.0 };
            let u = match w.own {
                TORSO => {
                    let across = if a.cos() > 0.0 { p.x } else { a.signum() * PI * round - p.x } * 1.1;
                    mix(a * round, across, ramp(b.y(0.72), b.y(0.8), t))
                }
                _ => a * round,
            };
            Some(Skin { col, uv: [u, t * h], tag, bond: b.bond(p, w.own) })
        });
    }

    fn bare(&mut self, outer: &Top, hem: f32) {
        let (b, l) = (self.b, self.l);
        let h = b.h;
        let top = if l.jacket.is_some_and(|j| j.sleeve > 0.0) { outer } else { &l.top };
        let tone = move |k: f32, warm: f32| l.skin * Vec3::new(1.0, 1.0 - 0.13 * warm, 1.0 - 0.13 * warm) * k;
        let skin = |c: Vec3| Some((c, [SKIN, 0.15]));
        let (neck, chest) = (self.n(20, 10), self.n(7, 4));
        self.panel(Panel { f: &b.f, own: THROAT, nu: neck, nv: chest, arc: None, spare: 0.02 }, &|_, v| (v, 0.002 - 0.03 * ramp(0.6, 0.85, v)), &[], &|p, _, _| if b.female < 0.5 && b.child < 0.3 { 0.004 * bump(0.0, 0.018, p.x) * bump(b.y(0.862) * h, 0.012 * h, p.y) * ramp(0.0, -0.02, p.z) } else { 0.0 }, &|_, _, _, _| skin(tone(1.0, 0.05)));
        self.panel(Panel { f: &b.f, own: TORSO, nu: self.n(26, 12), nv: chest, arc: None, spare: 0.02 }, &|_, v| (mix(b.y(0.78), b.y(0.848), v), -0.003), &[], &|_, _, _| 0.0, &|p, _, _, _| if p.x.abs() < 0.07 * h { skin(tone(1.0, 0.08)) } else { None });
        let reach = b.elbow / 0.172;
        for s in 0..2 {
            let from = if top.sleeve >= 0.99 { b.wrist - 0.02 } else { mix(-0.02, b.wrist, top.sleeve) - 0.025 };
            let long = 0.38 * reach - from;
            let nv = ((long / 0.4 * self.fine * 26.0) as usize + 4).max(6);
            let (elbow, knuckle) = (b.elbow, 0.372 * reach);
            let own = ARMS + s;
            self.panel(Panel { f: &b.f, own, nu: self.n(16, 6), nv, arc: None, spare: 0.01 }, &|_, v| (from + long * v.powf(0.85), 0.0), &[], &|p, a, t| {
                let out = -(a.sin()) * sign(s);
                let _ = p;
                0.0016 * bump(knuckle - 0.004, 0.006, t) * (a.cos() * 9.0).cos() * ramp(0.0, -0.4, out)
            }, &|_, _, t, _| skin(tone(1.0 - 0.05 * ramp(b.wrist, knuckle, t), 0.5 * bump(elbow, 0.03, t) + 0.8 * ramp(b.wrist + 0.02, knuckle, t))));
            self.fingers(s, reach);
            if hem < b.ankle - 0.03 {
                let own = LEGS + s;
                let from = hem - 0.03;
                let skirt = matches!(l.bottom.cut, Cutting::Skirt { .. });
                let nv = ((b.ankle - from) / 0.4 * self.fine * 22.0) as usize + 5;
                self.panel(Panel { f: &b.f, own, nu: self.n(16, 7), nv, arc: None, spare: 0.01 }, &|_, v| {
                    let t = mix(from, b.ankle, v);
                    (t, if skirt { -0.022 * h * ramp(from + 0.09, from + 0.03, t) } else { 0.0 })
                }, &[], &|_, a, t| 0.0045 * bump(b.knee - 0.006, 0.015, t) * ramp(0.45, 0.95, a.cos()) - 0.002 * bump(b.knee + 0.016, 0.01, t) * ramp(0.3, 0.9, a.cos()) + 0.0035 * bump(b.ankle - 0.004, 0.011, t) * ramp(0.75, 1.0, a.sin().abs()) - 0.003 * bump(b.knee, 0.02, t) * ramp(0.5, 1.0, -a.cos()), &|_, a, t, _| skin(tone(1.0, 0.7 * bump(b.knee, 0.025, t) * ramp(-0.2, 1.0, a.cos()))));
            }
        }
    }

    fn fingers(&mut self, s: usize, reach: f32) {
        let (b, l, h) = (self.b, self.l, self.b.h);
        let tube = &b.f.tubes[ARMS + s];
        let (d, palm) = (tube.dir, -tube.x * sign(s));
        let sides = self.n(6, 4);
        let base = |t: f32, f: f32, side: f32| tube.centre(t * reach) + (tube.f * f + palm * side) * h * reach;
        for (f, len, r, hook) in [(0.0172f32, 0.041f32, 0.0052f32, 0.7f32), (0.0058, 0.0455, 0.0054, 1.0), (-0.0058, 0.0425, 0.0051, 1.35), (-0.0166, 0.0335, 0.0046, 1.8)] {
            let root = base(0.362, f, 0.0005);
            let way = (d + tube.f * f * 5.0).normalize();
            let rings: Vec<(Vec3, f32, f32)> = [(0.0f32, 0.9f32, 0.0f32), (0.2, 1.0, 0.0), (0.42, 1.06, 0.004), (0.6, 0.94, 0.012), (0.74, 0.98, 0.022), (0.9, 0.86, 0.045), (0.98, 0.5, 0.062), (1.0, 0.0, 0.066)]
                .map(|(t, k, curl)| (root + (way * (t * (len + 0.01)) + palm * curl * hook * len * 1.6) * h * reach, r * k * h * reach, r * k * h * reach))
                .to_vec();
            self.s.loft(&rings, sides, palm, &|u, t, _| {
                let nail = ramp(0.8, 0.86, t) * bump(0.75, 0.16, u);
                Skin { col: l.skin * Vec3::new(0.97, 0.86, 0.85) * (1.0 + 0.2 * nail), uv: [u * 0.04, t * 0.09], tag: [SKIN, 0.15 + 0.5 * nail], bond: if t < 0.2 { share(joint(s, HAND), joint(s, FINGERS), t * 4.0) } else { share(joint(s, FINGERS), joint(s, TIPS), ramp(0.36, 0.56, t)) } }
            });
        }
        let rings: Vec<(Vec3, f32, f32)> = [(0.322f32, 0.006f32, 0.002f32, 0.01f32), (0.335, 0.018, 0.004, 0.0105), (0.348, 0.027, 0.008, 0.0088), (0.36, 0.032, 0.012, 0.007), (0.37, 0.0345, 0.014, 0.0066), (0.38, 0.036, 0.016, 0.0056), (0.3845, 0.0365, 0.017, 0.0)]
            .map(|(t, f, side, r)| (base(t, f, side), r * h * reach, r * h * reach))
            .to_vec();
        self.s.loft(&rings, sides, palm, &|u, t, _| Skin { col: l.skin * Vec3::new(0.97, 0.87, 0.86), uv: [u * 0.05, t * 0.08], tag: [SKIN, 0.15], bond: only(joint(s, HAND)) });
    }

    fn bottom(&mut self) -> f32 {
        let (b, l, h) = (self.b, self.l, self.b.h);
        let cloth = l.bottom.cloth;
        let (hem, opening, shorts) = match l.bottom.cut {
            Cutting::Trousers { opening, .. } => (b.ankle - 0.006 - if opening == 0.0 { 0.02 } else { 0.0 }, opening, false),
            Cutting::Shorts { length, opening } => (length / 0.23 * b.knee, opening, true),
            Cutting::Skirt { length, flare } => {
                self.skirt(length, flare);
                return (b.y(0.515) - b.y(0.52) + length - 0.055).max(0.03);
            }
        };
        let tight = opening == 0.0;
        let thigh = b.f.tubes[LEGS].cut(0.06).side;
        let grow = if tight { 0.0025 } else { 0.005 + if shorts { 0.006 } else { 0.0 } };
        let f = b.worn(
            &|i, t, c| match i {
                TORSO => c.grown(if tight { 0.003 } else { 0.006 }),
                _ if i >= LEGS && !tight => {
                    let open = opening / 1.75 * h;
                    let line = if shorts { mix(thigh + 0.01, open, ramp(0.0, hem, t)) } else { mix(thigh * 0.98 + 0.003, open, ((t - 0.05) / (b.ankle - 0.05)).clamp(0.0, 1.0).powf(0.62)) };
                    let c = c.grown(grow * ramp(b.ankle, b.ankle * 0.6, t).max(0.3)).least(line);
                    Cut { z: c.z - 0.004 * ramp(b.knee, b.ankle, t), ..c }
                }
                _ if i >= LEGS => c.grown(grow),
                _ => c,
            },
            0.006,
        );
        let amp = if tight { 0.0012 } else if cloth.kind == DENIM { 0.0072 } else { 0.0078 };
        let tag = [cloth.kind, cloth.print + if tight { 0.15 } else { 0.75 }];
        let top = (b.y(0.45), b.y(0.6));
        let (nu, nv) = (self.n(30, 12), self.n(8, 4));
        let fade = move |t: f32, a: f32| if cloth.kind == DENIM { 1.0 + 0.28 * bump(0.1, 0.07, t) * ramp(0.2, 1.0, a.cos()) + 0.2 * bump(b.knee, 0.04, t) * ramp(0.3, 1.0, a.cos()) } else { 1.0 };
        self.panel(Panel { f: &f, own: TORSO, nu, nv, arc: None, spare: 0.012 }, &|_, v| {
            let t = mix(top.0, top.1, v);
            (t, -0.009 * ramp(b.y(0.515), b.y(0.49), t))
        }, &[], &|_, _, _| 0.0, &|_, _, _, _| Some((cloth.col, tag)));
        for s in 0..2 {
            let own = LEGS + s;
            let nv = ((hem + 0.02) / 0.49 * self.fine * 36.0) as usize + 4;
            let nu = self.n(20, 8);
            self.panel(
                Panel { f: &f, own, nu, nv: nv.max(6), arc: None, spare: 0.016 },
                &|_, v| {
                    let t = mix(-0.025, hem, v);
                    (t, -0.009 * ramp(0.005, -0.025, t))
                },
                &[(0.0015, -0.004), (-0.012, -0.007)],
                &|p, _, t| crease(b, l, own, p, amp, hem) * ramp(-0.01, 0.05, t),
                &|_, a, t, v| {
                    let seam = if shorts || tight { 1.0 } else { 1.0 - 0.16 * bump(1.0, 0.035, a.sin().abs()) };
                    Some((cloth.col * fade(t, a) * seam * if v > 0.97 { 0.9 } else { 1.0 }, tag))
                },
            );
            if l.bottom.pockets && self.fine > 0.7 {
                let side = sign(s);
                let mid = PI - side * -0.35;
                self.patch(&f, own, (0.0, 0.052), (mid - 0.5, mid + 0.5), 0.004, &|p, _, _| crease(b, l, own, p, amp, hem), cloth.col * 0.94, tag);
            }
        }
        hem
    }

    fn patch(&mut self, f: &Field, own: usize, span: (f32, f32), arc: (f32, f32), lift: f32, fold: &dyn Fn(Vec3, f32, f32) -> f32, col: Vec3, tag: [f32; 2]) {
        self.panel(Panel { f, own, nu: 7, nv: 5, arc: Some(arc), spare: 0.02 }, &|_, v| (mix(span.0, span.1, v), if v == 0.0 || v == 1.0 { -0.003 } else { lift }), &[], fold, &|_, _, _, v| Some((col * if v < 0.25 { 0.82 } else { 1.0 }, tag)));
    }

    fn skirt(&mut self, length: f32, flare: f32) {
        let b = self.b;
        let tube = b.f.tubes[TORSO].eased(|_, c| c.grown(0.015));
        self.drape(&tube, b.y(0.612), b.y(0.52) - length, flare, self.l.bottom.cloth, None);
    }

    fn drape(&mut self, tube: &Tube, waist: f32, hem: f32, flare: f32, cloth: Cloth, gap: Option<f32>) {
        let (b, h) = (self.b, self.b.h);
        let hip = b.y(0.52).min(waist - 0.01);
        let (nu, nv) = (self.n(52, 16), self.n(14, 6));
        let lips: &[(f32, f32, f32)] = if gap.is_some() { &[(0.002, 0.985, 0.7), (0.012, 0.97, 0.4)] } else { &[(0.002, 0.985, 0.7), (0.012, 0.965, 0.35)] };
        let angle = |i: usize| gap.map_or(i as f32 / nu as f32 * TAU - PI, |g| mix(g, TAU - g, i as f32 / nu as f32));
        let at = |i: usize, j: usize| {
            let a = angle(i);
            let v = (j.min(nv)) as f32 / nv as f32;
            let y = mix(waist, hem, v);
            let drop = ((hip - y) / (hip - hem)).clamp(0.0, 1.0);
            let r = tube.reach(y.max(hip), a).max(tube.reach(hip, a) * ramp(waist, hip, y)) + drop * flare * (hip - hem) * h;
            let pleat = (a * 8.0 + 3.0 * noise(Vec3::new(a.sin() * 2.0, a.cos() * 2.0, 4.0)) + 0.8 * v).cos() * 0.5 + noise(Vec3::new(a.sin() * 5.0, v * 1.5, a.cos() * 5.0)) * 0.8 - 0.2;
            let r = r + pleat * drop.powf(0.7) * (0.012 + flare * 0.09) * h / 1.7 + 0.016 * drop * ramp(-0.2, -1.0, a.cos());
            let (dy, k) = if j > nv { (lips[j - nv - 1].0, lips[j - nv - 1].1) } else { (0.0, 1.0) };
            let dy = dy + 0.008 * drop * noise(Vec3::new(a.sin() * 3.0, 7.0, a.cos() * 3.0));
            Vec3::new(0.0, (y + dy) * h, 0.0) + tube.out(a) * r * k + tube.f * tube.cut(y.max(hip)).z
        };
        let tag = [cloth.kind, cloth.print + 0.4];
        self.s.grid(nu, nv + lips.len(), gap.is_none(), false, &at, &|p, n, i, j| {
            let y = p.y / h;
            let k = if j > nv { lips[j - nv - 1].2 } else { 0.8 + 0.2 * b.f.shade(p, n) } * if flare < 0.09 && angle(i).abs() < 0.09 { 0.84 } else if flare >= 0.09 && y > b.y(0.597) { 0.8 } else { 1.0 };
            let drop = ramp(b.y(0.53), b.y(0.53) - 0.16, y);
            let right = ramp(-0.055, 0.055, p.x / h);
            let shin = 0.85 * ramp(b.y(0.36), b.y(0.22), y);
            let mut sum = [0.0; JOINTS];
            sum[HIPS] = 1.0 - 0.93 * drop;
            for (s, w) in [(0, 1.0 - right), (1, right)] {
                sum[joint(s, THIGH)] = 0.93 * drop * w * (1.0 - shin);
                sum[joint(s, SHIN)] = 0.93 * drop * w * shin;
            }
            Some(Skin { col: cloth.col * k, uv: [angle(i) * 0.1 * h, y * h], tag, bond: four(sum) })
        });
    }

    fn top(&mut self, top: &Top, hidden: bool, outer: bool) {
        let (b, l, h) = (self.b, self.l, self.b.h);
        let cloth = top.cloth;
        let e = top.ease;
        let soft = cloth.kind == WOOL || top.neck == Neck::Hood;
        let chest = b.f.tubes[TORSO].cut(b.y(0.735));
        let boxy = if top.hem > 0.57 { 0.0 } else { (e / 0.02).clamp(0.4, 1.0) };
        let cuff = top.sleeve >= 0.99 && (soft || top.quilted);
        let end = if top.sleeve >= 0.99 { b.wrist - 0.004 } else { mix(-0.02, b.wrist, top.sleeve) };
        let tucked = matches!(l.bottom.cut, Cutting::Skirt { .. }) && top.hem > 0.58;
        let skirted = top.hem < 0.46;
        let f = b.worn(
            &|i, t, c| match i {
                TORSO => {
                    let low = ramp(b.y(0.72), b.y(0.6), t);
                    let c = c.grown(e * ramp(b.y(0.85), b.y(0.79), t) + 0.004);
                    Cut { side: c.side.max(chest.side * mix(0.8, 0.96, boxy) * low), front: c.front.max((chest.front + e * 0.5 + if b.female > 0.5 { 0.016 } else { 0.0 }) * mix(0.8, 1.0, boxy) * low), back: c.back.max(chest.back * 0.95 * low * boxy), ..c }
                }
                THROAT => c.grown(mix(0.004, -0.02, ramp(0.2, 0.5, t))),
                _ if i < LEGS => {
                    let loose = e * if top.sleeve < 0.99 { 0.8 } else { 0.75 };
                    let arm = b.f.tubes[ARMS].cut(0.09).side;
                    let tight = if cuff { ramp(end, end - 0.02, t) } else { 1.0 };
                    c.grown(loose * tight.max(0.35) * ramp(-0.04, 0.05, t)).least(ramp(0.0, 0.06, t) * (mix(arm * 1.02, 0.021 * h, ramp(0.05, b.wrist, t)) + e * 0.5) * tight)
                }
                _ => c.grown(e * 0.8),
            },
            e * 0.6,
        );
        let amp = if top.quilted { 0.003 } else if cloth.kind == WOOL { 0.005 } else { 0.0055 + e * 0.3 };
        let tag = [cloth.kind, cloth.print + if top.quilted { 0.2 } else { 0.35 + (e * 12.0).min(0.4) }];
        let hem = b.y(top.hem.max(0.505));
        let collar = |a: f32| {
            let front = ramp(-0.2, 1.0, a.cos());
            b.y(mix(0.8495, match top.neck {
                Neck::Vee => if cloth.kind == WOOL || top.tape { 0.755 } else { 0.79 },
                Neck::Collar if top.open => 0.79,
                Neck::Collar => 0.834,
                _ => 0.838,
            }, if top.neck == Neck::Vee { (1.0 - a.cos().clamp(-1.0, 1.0).acos() / 0.95).max(0.12 * front) } else { front }))
        };
        let gap = if top.open { Some(0.32f32) } else { None };
        let arc = if hidden { Some((-1.5, 1.5)) } else { gap.map(|g| (g, TAU - g)) };
        let baffle = move |t: f32| if top.quilted { 0.015 * (((t * h) / 0.075 * PI).sin().abs().powf(0.6) - 0.5) } else { 0.0 };
        let ribbed = |t: f32| soft && !top.open && t < hem + 0.028;
        let flap = move |a: f32, t: f32| if top.open { 0.012 * ramp(b.y(0.8), b.y(0.6), t) * ramp(0.6, 1.0, a.cos()) } else { 0.0 };
        let nv = ((b.y(0.84) - hem) / 0.335 * self.fine * 27.0) as usize + 3;
        let (nu, tape) = (self.n(34, 14), top.tape);
        let buttons = top.neck == Neck::Collar && cloth.kind == TWILL && !top.open;
        let fold = |p: Vec3, a: f32, t: f32| (crease(b, l, TORSO, p, amp, hem) * if ribbed(t) { 0.2 } else { 1.0 } + baffle(t) + flap(a, t)) * ramp(b.y(0.845), b.y(0.8), t).max(0.15);
        self.panel(
            Panel { f: &f, own: TORSO, nu, nv: nv.max(8), arc, spare: 0.02 },
            &|a, v| {
                let t = mix(collar(a), hem - if skirted { 0.0 } else { 0.006 * a.cos() }, v);
                (t, if v == 0.0 || ribbed(t) { -0.004 } else if tucked { -0.016 * ramp(b.y(0.64), b.y(0.608), t) } else { 0.0 })
            },
            &[(0.001, -0.004), (0.012, -0.008)],
            &fold,
            &|_, a, t, v| {
                let mut c = cloth.col;
                let mut k = tag;
                if v < 0.04 || ribbed(t) {
                    c *= 0.9;
                    k = if cloth.kind == WOOL || cloth.kind == JERSEY { [WOOL, 0.1] } else { [cloth.kind, cloth.print + 0.1] };
                }
                if buttons && a.abs() < 0.07 {
                    c *= 0.9;
                }
                if tape && ((t - b.y(0.6)).abs() < 0.014 || (t - b.y(0.68)).abs() < 0.014) {
                    (c, k) = (Vec3::splat(0.62), [REFLECT, 0.0]);
                }
                Some((c, k))
            },
        );
        if self.fine > 0.4 && !top.open && !top.tape && outer {
            let zip = cloth.kind == NYLON;
            let wide = if zip { 0.05 } else { 0.13 };
            self.panel(Panel { f: &f, own: TORSO, nu: 6, nv: 24, arc: Some((-wide, wide)), spare: 0.02 }, &|_, v| (mix(collar(0.0), hem, v), 0.005), &[], &fold, &|_, _, _, _| Some(if zip { (cloth.col * 0.35, [RUBBER, 0.6]) } else { (cloth.col * 0.82, [cloth.kind, cloth.print + 0.1]) }));
        }
        if skirted && !hidden {
            self.drape(&f.tubes[TORSO].eased(|_, c| c.grown(0.004)), b.y(0.54), b.y(top.hem), 0.08, cloth, gap);
        }
        for s in 0..2 {
            if top.sleeve == 0.0 || hidden {
                continue;
            }
            let own = ARMS + s;
            let nv = ((end + 0.02) / 0.34 * self.fine * 26.0) as usize + 3;
            let ribbed = |t: f32| cuff && t > end - 0.03;
            self.panel(
                Panel { f: &f, own, nu: self.n(16, 7), nv: nv.max(5), arc: None, spare: 0.014 },
                &|_, v| {
                    let t = mix(-0.045, end, v);
                    (t, -0.014 * ramp(0.005, -0.04, t))
                },
                &[(0.001, -0.004), (-0.012, -0.006)],
                &|p, _, t| (crease(b, l, own, p, amp * 1.15, end) * if ribbed(t) { 0.3 } else { 1.0 } + baffle(t) * ramp(0.0, 0.05, t) * 0.8) * ramp(-0.015, 0.03, t),
                &|_, _, t, v| {
                    let mut k = (cloth.col, tag);
                    if ribbed(t) || v > 0.96 {
                        k = (cloth.col * 0.92, if cuff { [WOOL, 0.1] } else { [cloth.kind, cloth.print + 0.1] });
                    }
                    if tape && (t - 0.13).abs() < 0.012 {
                        k = (Vec3::splat(0.62), [REFLECT, 0.0]);
                    }
                    Some(k)
                },
            );
        }
        if hidden && top.neck == Neck::Hood {
            return;
        }
        self.neckline(top, &f, &collar, outer);
        if self.fine > 0.7 && !hidden {
            if top.neck == Neck::Hood && cloth.kind == JERSEY && !top.open {
                self.patch(&f, TORSO, (b.y(0.535), b.y(0.6)), (-0.85, 0.85), 0.007, &fold, cloth.col * 0.95, tag);
            }
            if outer && top.sleeve > 0.9 && (top.open || cloth.kind == NYLON || cloth.kind == DENIM) {
                for s in [-1.0, 1.0] {
                    self.patch(&f, TORSO, (b.y(0.57), b.y(0.578)), (s * 0.75 - 0.22, s * 0.75 + 0.22), 0.005, &fold, cloth.col * 0.6, tag);
                }
            }
            if buttons {
                let count = if outer { 5 } else { 7 };
                for k in 0..count {
                    let t = mix(b.y(0.815), hem + 0.03, k as f32 / (count - 1) as f32);
                    let tube = &f.tubes[TORSO];
                    let p = tube.centre(t) + FRONT * (f.march(tube.centre(t), FRONT, tube.reach(t, 0.0), 1.0) + 0.006);
                    let r = if outer { 0.011 } else { 0.0055 };
                    self.s.loft(&[(p, r, r), (p + FRONT * 0.002, r, r), (p + FRONT * 0.002, 0.0, 0.0)], 6, Vec3::Y, &|_, _, q| Skin { col: cloth.col * 0.6 + Vec3::splat(0.12), uv: [0.0; 2], tag: [RUBBER, 0.3], bond: b.bond(q, TORSO) });
                }
            }
        }
    }

    fn neckline(&mut self, top: &Top, f: &Field, collar: &dyn Fn(f32) -> f32, outer: bool) {
        let (b, h) = (self.b, self.b.h);
        let cloth = top.cloth;
        let tube = &f.tubes[TORSO];
        let edge = |a: f32, up: f32, out: f32| {
            let t = collar(a);
            let (c, d) = (tube.centre(t), tube.out(a));
            let own = tube.reach(t, a);
            c + d * (f.march(c, d, own, own + 0.02 * h) + out) + Vec3::Y * up
        };
        let nu = self.n(40, 12);
        let tag = if cloth.kind == JERSEY || cloth.kind == WOOL { [WOOL, 0.1] } else { [cloth.kind, cloth.print + 0.1] };
        let put = |p: Vec3, a: f32, v: f32, k: f32| Skin { col: cloth.col * k, uv: [a * 0.07 * h, v], tag, bond: b.bond(p, TORSO) };
        let lean = |a: f32| Vec3::new(0.0, 0.0, 0.0) + tube.out(a);
        match top.neck {
            Neck::Crew | Neck::Vee => {
                let at = |i: usize, j: usize| {
                    let a = i as f32 / nu as f32 * TAU - PI;
                    let (up, out) = [(-0.016, 0.001), (-0.008, 0.005), (0.006, 0.0035), (0.004, -0.004), (-0.016, -0.007)][j];
                    edge(a, up, out)
                };
                self.s.grid(nu, 4, true, true, &at, &|p, _, i, j| Some(put(p, i as f32 / nu as f32 * TAU, j as f32 * 0.008, if j > 2 { 0.4 } else { 0.86 })));
            }
            Neck::Roll => {
                let at = |i: usize, j: usize| {
                    let a = i as f32 / nu as f32 * TAU - PI;
                    let (up, out) = [(-0.02, 0.004), (0.0, 0.012), (0.025, 0.004), (0.045, -0.004), (0.052, -0.012), (0.045, -0.02), (0.0, -0.016)][j];
                    let base = edge(a, 0.0, out);
                    base + Vec3::Y * up * (h / 1.7) - lean(a) * 0.25 * up.max(0.0)
                };
                self.s.grid(nu, 6, true, true, &at, &|p, _, i, j| Some(put(p, i as f32 / nu as f32 * TAU, j as f32 * 0.02, if j > 4 { 0.4 } else { 0.95 })));
            }
            Neck::Collar => {
                let open = if top.open { 0.36 } else { 0.1 };
                let big = if outer { 1.6 } else { 1.0 } * (h / 1.75);
                let at = |i: usize, j: usize| {
                    let a = mix(open, TAU - open, i as f32 / nu as f32);
                    let front = ramp(0.35, 1.0, a.cos());
                    let (up, out) = [(-0.022, 0.003), (0.01, 0.003), (0.025, 0.003), (0.029, 0.007), (0.02, 0.012), (0.0, 0.016), (-0.004, 0.014), (0.006, 0.008)][j];
                    let drop = if (4..=7).contains(&j) { front * 0.03 * ((j.min(6) - 3) as f32 / 3.0) } else { 0.0 };
                    let p = edge(a, 0.0, 0.0);
                    p + (Vec3::Y * (up - drop) + lean(a) * (out + front * if j >= 4 { 0.006 } else { 0.0 } - 0.3 * up.max(0.0))) * big
                };
                self.s.grid(nu, 7, false, true, &at, &|p, _, i, j| Some(put(p, i as f32 / nu as f32 * TAU, j as f32 * 0.012, if j < 2 || j == 7 { 0.55 } else { 1.0 })));
            }
            Neck::Hood => {
                let n = self.n(24, 10);
                let rings: Vec<(Vec3, f32, f32)> = (0..=n)
                    .map(|i| {
                        let s = i as f32 / n as f32 * 2.0 - 1.0;
                        let a = PI + s * 2.75;
                        let back = 1.0 - s.abs();
                        let fat = (0.011 + 0.028 * ramp(0.1, 0.9, back)) * if s.abs() > 0.97 { 0.3 } else { 1.0 };
                        let p = edge(a, 0.0, 0.006 + 0.014 * back) + Vec3::Y * (0.008 - 0.02 * ramp(0.3, 1.0, back));
                        (p, fat * 0.8 * h / 1.7, fat * h / 1.7)
                    })
                    .collect();
                self.s.loft(&rings, self.n(12, 6), Vec3::Y, &|u, t, p| put(p, u * 2.0, t * 0.5, 0.82 + 0.18 * noise(p * 40.0)));
                if self.fine > 0.7 && cloth.kind == JERSEY {
                    for s in [-1.0f32, 1.0] {
                        let p = edge(s * 0.3, -0.005, 0.008);
                        let q = edge(s * 0.34, -0.14, 0.012);
                        let m = (p + q) * 0.5;
                        let m = f.push(m, 0.008);
                        self.s.loft(&[(p, 0.0025, 0.0025), (m, 0.0025, 0.0025), (f.push(q, 0.008), 0.0025, 0.0025), (f.push(q, 0.008) - Vec3::Y * 0.015, 0.0035, 0.0035), (f.push(q, 0.008) - Vec3::Y * 0.016, 0.0, 0.0)], 5, Vec3::Z, &|_, t, p| Skin { col: cloth.col * 0.5 + Vec3::splat(0.2), uv: [0.0, t], tag: [WOOL, 0.0], bond: b.bond(p, TORSO) });
                    }
                }
            }
        }
    }

    fn shoe(&mut self, s: usize, hem: f32) {
        let (b, l, h) = (self.b, self.l, self.b.h);
        let (kind, col, sole_col) = l.shoe;
        let foot = b.at[joint(s, FOOT)];
        let (len, heel) = (0.154 * h, foot.z + 0.043 * h);
        let sole = match kind {
            Shoe::Trainer => 0.0145,
            Shoe::Leather => 0.0075,
            _ => 0.012,
        } * h;
        let side = sign(s);
        let wide = |t: f32| curve(t, &[(0.0, 0.0), (0.012, 0.009), (0.04, 0.0155), (0.1, 0.0195), (0.3, 0.02), (0.5, 0.0225), (0.68, 0.028), (0.82, 0.026), (0.93, 0.018), (0.98, 0.009), (1.0, 0.001)]) * h * 0.94;
        let high = |t: f32| curve(t, &[(0.0, 0.034), (0.06, 0.048), (0.2, 0.055), (0.36, 0.052), (0.5, 0.041), (0.65, 0.032), (0.8, 0.026), (0.92, 0.0215), (1.0, 0.014)]) * h;
        let bent = |t: f32| foot.x - side * 0.006 * h * ramp(0.4, 1.0, t) + side * 0.004 * h * bump(0.68, 0.2, t);
        let bond = move |p: Vec3| share(joint(s, FOOT), joint(s, TOES), ramp(0.012, -0.012, (p.z - b.at[joint(s, TOES)].z) / h));
        let mat = match kind {
            Shoe::Trainer => TWILL,
            Shoe::Welly => RUBBER,
            _ => LEATHER,
        };
        let (nu, nv) = (self.n(12, 6), self.n(17, 8));
        let at = |i: usize, j: usize| {
            let u = j as f32 / nv as f32;
            let (a, t) = (i as f32 / nu as f32 * PI, mix(u, u * u * (3.0 - 2.0 * u), 0.5));
            let (c, v) = (a.cos(), a.sin().max(0.0));
            let w = wide(t) * (1.0 - 0.2 * v * v * ramp(0.15, 0.5, t));
            Vec3::new(bent(t) - c.signum() * c.abs().powf(0.75) * w, sole * 0.6 + (high(t) - sole * 0.6) * v.powf(0.7), heel - t * len)
        };
        self.s.grid(nu, nv, false, false, &at, &|p, _, i, j| {
            let (a, t) = (i as f32 / nu as f32, j as f32 / nv as f32);
            let mut c = col;
            if kind == Shoe::Trainer {
                let mid = (a - 0.5).abs();
                if mid < 0.16 && t > 0.42 && t < 0.74 {
                    c *= 0.55;
                } else if t > 0.88 || t < 0.1 {
                    c *= 0.8;
                } else if (mid > 0.3 && mid < 0.44) && (0.42..0.6).contains(&t) {
                    c = c * 0.6 + Vec3::splat(0.06);
                }
            }
            Some(Skin { col: c * ramp(0.0, 0.03, p.y / h).max(0.6), uv: [a * 0.2, t * 0.28], tag: [mat, 0.4], bond: bond(p) })
        });
        let n = self.n(24, 12);
        let out = |i: usize| {
            let u = i as f32 / n as f32;
            let (t, sd) = if u < 0.5 { (u * 2.0, 1.0) } else { (2.0 - u * 2.0, -1.0) };
            (t * t * (3.0 - 2.0 * t), sd)
        };
        let at = |i: usize, j: usize| {
            let (t, sd) = out(i);
            let (y, grow) = [(0.0, -1.0), (0.0, -0.003), (0.15, 0.0015), (0.85, 0.0025), (1.0, 0.001), (1.0, -0.004)][j];
            let grow: f32 = grow;
            let w = if grow == -1.0 { 0.0 } else { (wide(t) + grow * h * 1.2).max(0.0) };
            let end = if grow == -1.0 { 0.0 } else { (grow.max(0.0) * 1.2 + 0.001) * h * ((t - 0.5) * 2.0).powi(5) };
            let spring = 0.011 * h * ramp(0.78, 1.0, t) * if kind == Shoe::Trainer { 1.0 } else { 0.7 };
            Vec3::new(bent(t) + sd * w, y * sole + spring, heel - t * len - end)
        };
        self.s.grid(n, 5, true, false, &at, &|p, _, _, j| Some(Skin { col: sole_col * [0.3, 0.35, 0.9, 1.0, 0.9, 0.8][j], uv: [p.x, p.z], tag: [RUBBER, 0.8], bond: bond(p) }));
        let up = match kind {
            Shoe::Boot => 0.095,
            Shoe::Welly => 0.2,
            _ => 0.062,
        };
        let tube = &b.f.tubes[LEGS + s];
        let sock = if matches!(kind, Shoe::Trainer) && hem < b.ankle - 0.05 { 0.03 } else { 0.008 };
        let tall = b.y(0.047) + up - 0.047 - 0.001;
        let cuffs: Vec<(f32, f32, u8)> = vec![(0.028, 0.006, 0), (mix(0.028, tall, 0.6), 0.0045, 0), (tall, 0.0055, 0), (tall + 0.002, 0.003, 1), (tall - 0.004, 0.002, 1), (tall + sock * 0.6, 0.0022, 2), (tall + sock, 0.0024, 2), (tall + sock + 0.001, -0.004, 2)];
        let skip = if hem > b.ankle - 0.03 { 5 } else { 8 };
        let nu = self.n(14, 7);
        let cuffs = &cuffs[..skip];
        let at = |i: usize, j: usize| {
            let a = i as f32 / nu as f32 * TAU - PI;
            let (y, grow, _) = cuffs[j];
            let t = tube.along(Vec3::new(foot.x, y * h, foot.z)).min(tube.span[1]);
            let low = ramp(0.05, 0.03, y);
            let c = tube.centre(t);
            let d = tube.out(a);
            Vec3::new(c.x, y * h, c.z) + d * (tube.reach(t, a) * (1.0 + 0.1 * low) + grow * h * 0.8)
        };
        self.s.grid(nu, skip - 1, true, true, &at, &|p, _, i, j| {
            let (c, m) = match cuffs[j].2 {
                0 => (col * 0.85, mat),
                1 => (INK, TWILL),
                _ => (if l.seed & 64 == 0 { Vec3::splat(0.6) } else { Vec3::splat(0.04) }, WOOL),
            };
            Some(Skin { col: c, uv: [i as f32 * 0.02, p.y], tag: [m, 0.3], bond: if p.y < 0.07 * h { only(joint(s, FOOT)) } else { b.bond(p, LEGS + s) } })
        });
        if self.fine > 0.7 && kind != Shoe::Welly {
            for k in 0..4 {
                let t = 0.46 + k as f32 * 0.065;
                let w = wide(t) * 0.42;
                let y = high(t) + 0.0015 * h;
                let p = |x: f32, dy: f32, dt: f32| Vec3::new(bent(t) + x, y + dy, heel - (t + dt) * len);
                for sg in [-1.0, 1.0] {
                    let rings = [(p(-w * sg, -0.004 * h, 0.0), 0.0018, 0.0018), (p(0.0, 0.001 * h, 0.02), 0.0026, 0.0022), (p(w * sg, -0.004 * h, 0.045), 0.0018, 0.0018)];
                    let lace = if col.max_element() > 0.4 { col * 0.7 } else { Vec3::splat(0.5) };
                    self.s.loft(&rings, 4, Vec3::Y, &|_, t, p| Skin { col: if kind == Shoe::Trainer { lace } else { INK * 2.0 }, uv: [0.0, t * 0.05], tag: [WOOL, 0.0], bond: bond(p) });
                }
            }
        }
    }

    fn pod(&mut self, c: Vec3, r: Vec3, q: Quat, power: f32, skin: &dyn Fn(Vec3, Vec3) -> Skin) {
        let (nu, nv) = (self.n(20, 10), self.n(14, 7));
        let pw = |x: f32| x.signum() * x.abs().powf(power);
        let at = |i: usize, j: usize| {
            let (a, v) = (i as f32 / nu as f32 * TAU, (j as f32 / nv as f32 - 0.5) * PI);
            c + q * (Vec3::new(pw(a.cos()) * pw(v.cos()), pw(v.sin()), pw(a.sin()) * pw(v.cos())) * r)
        };
        self.s.grid(nu, nv, true, true, &at, &|p, _, _, _| Some(skin(p, q.inverse() * (p - c) / r)));
    }

    fn bag(&mut self, outer: &Top) {
        let (b, l, h) = (self.b, self.l, self.b.h);
        let (bag, col) = l.bag;
        if matches!(bag, Bag::None | Bag::Tote) {
            return;
        }
        let thick = outer.ease + 0.008;
        let f = b.worn(&|i, _, c| if i == THROAT { c.grown(-0.015) } else { c.grown(thick) }, thick * 0.7);
        let cloth = |k: f32, p: Vec3, uv: [f32; 2]| Skin { col: col * k, uv, tag: [if bag == Bag::Cross { LEATHER } else { NYLON }, 0.3], bond: b.bond(p, TORSO) };
        match bag {
            Bag::Backpack => {
                let size = h.max(1.25) / 1.75;
                let back = -f.tubes[TORSO].reach(b.y(0.7), PI);
                let c = Vec3::new(0.0, b.y(0.695) * h, -back + 0.062 * size);
                self.pod(c, Vec3::new(0.15, 0.215, 0.085) * size, Quat::from_rotation_x(-0.04), 0.55, &|p, q| cloth(if (q.y - 0.35).abs() < 0.04 { 0.6 } else { 1.0 }, p, [p.x, p.y]));
                self.pod(c + Vec3::new(0.0, -0.075, 0.07) * size, Vec3::new(0.115, 0.105, 0.05) * size, Quat::IDENTITY, 0.5, &|p, q| cloth(if q.y > 0.6 { 0.7 } else { 0.92 }, p, [p.x, p.y]));
                for sg in [-1.0f32, 1.0] {
                    let pts = [(0.05, 0.76, 0.13), (0.055, 0.815, 0.07), (0.058, 0.835, 0.0), (0.06, 0.815, -0.05), (0.062, 0.77, -0.09), (0.072, 0.71, -0.09), (0.095, 0.66, -0.04), (0.105, 0.63, 0.03), (0.07, 0.615, 0.1)];
                    let pts = pts.map(|(x, y, z)| Vec3::new(sg * x * h, b.y(y) * h, z * h));
                    let rings: Vec<(Vec3, f32, f32)> = (0..=24).map(|k| (f.push(pts[k / 3].lerp(pts[(k / 3 + 1).min(8)], (k % 3) as f32 / 3.0), 0.006), 0.005, 0.02 * size)).collect();
                    self.s.loft(&rings, 6, Vec3::X, &|u, t, p| cloth(0.8, p, [u * 0.05, t]));
                }
            }
            Bag::Cross => {
                let n = self.n(30, 14);
                let c = Vec3::new(0.0, b.y(0.67) * h, 0.0);
                let along = Vec3::new(0.66, 0.75, 0.0).normalize();
                let rings: Vec<(Vec3, f32, f32)> = (0..=n)
                    .map(|i| {
                        let a = i as f32 / n as f32 * TAU;
                        let d = along * a.cos() + Vec3::Z * a.sin();
                        let p = c + d * f.march(c, d, 0.12, 0.17 * h * (1.0 + 0.3 * a.cos().abs()));
                        (p + d * 0.004, 0.0035, 0.011)
                    })
                    .collect();
                self.s.loft(&rings, 5, along.cross(Vec3::Z), &|u, t, p| cloth(0.8, p, [u * 0.03, t * 2.0]));
                let at = f.push(Vec3::new(-0.14 * h, b.y(0.53) * h, -0.02 * h), 0.035);
                self.pod(at, Vec3::new(0.035, 0.085, 0.115), Quat::from_rotation_y(0.12), 0.45, &|p, q| Skin { bond: only(HIPS), ..cloth(if q.y > 0.1 && q.y < 0.2 { 0.6 } else { 1.0 }, p, [p.z, p.y]) });
            }
            _ => {}
        }
    }
}

fn crease(b: &Body, l: &Look, own: usize, p: Vec3, amp: f32, end: f32) -> f32 {
    let h = b.h;
    let tube = &b.f.tubes[own];
    let t = tube.along(p);
    let q = p - tube.centre(t);
    let (x, z, s) = (q.dot(tube.x), q.dot(tube.f), t * h);
    let (side, front) = (x / x.hypot(z).max(1e-4), z / x.hypot(z).max(1e-4));
    let seed = own as f32 * 7.3 + (l.seed & 255) as f32;
    let warp = noise(Vec3::new(x * 8.0 + seed, s * 6.0, z * 8.0)) * 2.4;
    let wave = |len: f32, at: f32, lean: f32| ((at / len * TAU + lean + warp).sin() * 0.5 + 0.5).powf(1.6) - 0.38;
    let hang = noise(Vec3::new(x * 13.0, s * 2.4, z * 13.0 + seed));
    amp * match own {
        TORSO => {
            let pit = bump(b.y(0.725), 0.06, t) * side.abs();
            let waist = bump(b.y(0.575), 0.045, t);
            0.8 * pit * wave(0.085, s - x.abs() * 1.0, 0.0) + 0.75 * waist * wave(0.07, s, 2.0 * side) + 0.9 * hang * ramp(b.y(0.74), b.y(0.56), t) + 0.3 * bump(b.y(0.76), 0.06, t) * wave(0.1, s + x.abs() * 0.9, 1.0)
        }
        _ if own < LEGS => bump(b.elbow, 0.05, t) * wave(0.06, s, 1.6 * front) + 0.8 * bump(end, 0.045, t) * wave(0.05, s, side) + 0.5 * bump(0.03, 0.05, t) * wave(0.075, s, 2.0 * side) + 0.35 * hang,
        _ => {
            let inner = -side * sign(own - LEGS);
            bump(b.knee, 0.045, t) * (0.9 - 0.4 * front) * wave(0.068, s + side.abs() * 0.02, 0.0) + 1.1 * bump(end, 0.036, t) * wave(0.052, s, 1.3 * side) + 0.8 * bump(0.045, 0.045, t) * ramp(-0.4, 0.8, inner + 0.5 * front) * wave(0.06, s * 0.7 - inner * 0.06, 0.0) + 0.55 * hang * ramp(0.0, 0.08, t)
        }
    }
}

fn curve(x: f32, pts: &[(f32, f32)]) -> f32 {
    let i = pts.iter().rposition(|p| p.0 <= x).unwrap_or(0).min(pts.len() - 2);
    mix(pts[i].1, pts[i + 1].1, ((x - pts[i].0) / (pts[i + 1].0 - pts[i].0)).clamp(0.0, 1.0))
}
