use std::f32::consts::{PI, TAU};

use crate::tex::canvas::Rng;
use crate::tex::noise::{cells, fbm, hash, lerp, smooth, value};
use crate::tex::{byte, srgb};

pub const N: usize = 512;
const BIG: usize = N * 2;

macro_rules! sprigs {
    ($($name:ident),* $(,)?) => {
        #[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
        #[repr(u8)]
        pub enum Sprig { $($name),* }
        const ALL: &[Sprig] = &[$(Sprig::$name),*];
        pub const COUNT: usize = ALL.len();
    };
}

sprigs!(
    Oak, Maple, Plane, Linden, Elm, Birch, Ash, Locust, Chestnut, Beech, Poplar, Ginkgo, Cherry, Blossom, Magnolia, Olive, Gum, Mesquite, Willow, Fir, Pine, Cedar, Cypress, Yew, Box, Privet, Hawthorn, Rhodo, Bloom, Hydrangea, Rose, Twigs, Ivy,
    Frond, Fan, Daisy, Tulip, Salvia, Lavender, Herb, Fern, Reed, Hosta, Agave, Wire, Fallen, CanopyBroad, CanopyFine, CanopyNeedle, CanopyDrape, CanopyBloom, Thicket, Furrow, Plate, Smooth, White, Mottle, Fibre, Ringed, Skin,
);

impl Sprig {
    pub fn span(self) -> f32 {
        match self {
            Sprig::Oak | Sprig::Magnolia | Sprig::Cherry | Sprig::Blossom => 0.52,
            Sprig::Willow | Sprig::Gum => 0.55,
            Sprig::Maple | Sprig::Linden | Sprig::Plane | Sprig::Ash => 0.48,
            Sprig::Rhodo | Sprig::Bloom | Sprig::Chestnut => 0.58,
            Sprig::Fir | Sprig::Cedar => 0.7,
            Sprig::Elm | Sprig::Beech | Sprig::Poplar | Sprig::Ginkgo | Sprig::Locust | Sprig::Mesquite => 0.45,
            Sprig::Birch | Sprig::Pine | Sprig::Cypress | Sprig::Hydrangea => 0.4,
            Sprig::Olive | Sprig::Yew => 0.32,
            Sprig::Privet | Sprig::Hawthorn | Sprig::Rose | Sprig::Ivy => 0.3,
            Sprig::Box => 0.2,
            Sprig::Twigs => 0.8,
            _ => 0.5,
        }
    }

    pub fn canopy(self) -> Sprig {
        match self {
            Sprig::Oak | Sprig::Maple | Sprig::Plane | Sprig::Chestnut | Sprig::Magnolia | Sprig::Linden | Sprig::Rhodo => Sprig::CanopyBroad,
            Sprig::Pine | Sprig::Cedar | Sprig::Fir | Sprig::Cypress | Sprig::Yew => Sprig::CanopyNeedle,
            Sprig::Willow | Sprig::Gum => Sprig::CanopyDrape,
            Sprig::Blossom | Sprig::Bloom | Sprig::Hydrangea | Sprig::Rose => Sprig::CanopyBloom,
            Sprig::Twigs => Sprig::Twigs,
            _ => Sprig::CanopyFine,
        }
    }
}

#[derive(Clone, Copy)]
struct Dot {
    c: [f32; 3],
    n: [f32; 2],
    petal: f32,
    z: f32,
}

struct Sheet {
    at: Vec<Option<Dot>>,
    r: Rng,
}

#[derive(Clone, Copy)]
enum Form {
    Oval { wide: f32, peak: f32, teeth: f32 },
    Lobed,
    Heart,
    Palm { floor: f32, width: f32, lobes: [f32; 3] },
    Wedge,
}

const MAPLE: Form = Form::Palm { floor: 0.36, width: 0.6, lobes: [1.0, 0.95, 0.6] };
const PLANE: Form = Form::Palm { floor: 0.5, width: 0.62, lobes: [1.0, 0.95, 0.7] };
const IVY: Form = Form::Palm { floor: 0.46, width: 0.8, lobes: [1.0, 0.72, 0.5] };
const HAW: Form = Form::Palm { floor: 0.34, width: 0.5, lobes: [1.0, 0.85, 0.4] };

#[derive(Clone, Copy)]
struct Leaf {
    len: f32,
    form: Form,
    veins: f32,
    tone: f32,
    vein: f32,
    bend: f32,
    z: f32,
    petal: f32,
}

const fn oval(wide: f32, peak: f32, teeth: f32) -> Form {
    Form::Oval { wide, peak, teeth }
}

const OVATE: Leaf = Leaf { len: 0.13, form: oval(0.26, 0.8, 0.0), veins: 7.0, tone: 1.0, vein: 0.2, bend: 0.1, z: 0.0, petal: 0.0 };
const PETAL: Leaf = Leaf { veins: 0.0, tone: 1.05, vein: 0.0, petal: 1.0, ..OVATE };

struct Twig {
    shoots: usize,
    per: usize,
    arc: f32,
    reach: f32,
    paired: bool,
    stalk: [f32; 3],
}

const TWIG: Twig = Twig { shoots: 6, per: 3, arc: 0.95, reach: 0.4, paired: false, stalk: [0.62, 0.5, 0.34] };

fn sides(paired: bool, k: usize) -> &'static [f32] {
    if paired { &[-1.0, 1.0] } else if k.is_multiple_of(2) { &[-1.0] } else { &[1.0] }
}

impl Sheet {
    fn put(&mut self, x: i32, y: i32, d: Dot) {
        if x < 2 || y < 2 || x >= BIG as i32 - 2 || y >= BIG as i32 - 2 {
            return;
        }
        let q = &mut self.at[y as usize * BIG + x as usize];
        if q.is_none_or(|o| o.z <= d.z) {
            *q = Some(d);
        }
    }

    fn area(&mut self, at: [f32; 2], reach: f32, f: impl Fn(f32, f32) -> Option<Dot>) {
        let k = BIG as f32;
        let (cx, cy, r) = (at[0] * k, at[1] * k, (reach * k).ceil() as i32);
        for y in cy as i32 - r..=cy as i32 + r {
            for x in cx as i32 - r..=cx as i32 + r {
                if let Some(d) = f((x as f32 + 0.5 - cx) / k, (y as f32 + 0.5 - cy) / k) {
                    self.put(x, y, d);
                }
            }
        }
    }

    fn leaf(&mut self, at: [f32; 2], angle: f32, l: Leaf) {
        let (s, c) = angle.sin_cos();
        let (tilt, wild, warm) = ([self.r.within(-0.55, 0.55), self.r.within(-0.55, 0.55)], self.r.within(0.84, 1.16), self.r.within(-0.07, 0.08));
        let (bend, squash, back) = (self.r.within(-l.bend, l.bend), self.r.within(0.62, 1.0), self.r.f() < 0.14 && l.petal == 0.0);
        let polar = matches!(l.form, Form::Heart | Form::Palm { .. } | Form::Wedge);
        self.area(at, l.len * 1.06, |x, y| {
            let (t, b) = ((x * c + y * s) / l.len, (-x * s + y * c) / l.len / squash);
            let (inner, ribs) = if polar {
                let (d, a) = (t.hypot(b), b.atan2(t));
                let (edge, lobe) = match l.form {
                    Form::Heart => (0.74 * (0.5 + 0.5 * a.cos()).max(0.0).powf(0.33) + 0.26 * (-a.abs() * 5.0).exp() + 0.015 * (a * 34.0).sin(), (a.abs() * 2.2 + 0.5).fract() - 0.5),
                    Form::Palm { floor, width, lobes } => {
                        let mut r = floor * smooth(3.15, 2.5, a.abs()).max(0.12);
                        for (k, len) in lobes.into_iter().enumerate() {
                            let off = ((a.abs() - k as f32 * 0.88).abs() / width).min(1.0);
                            let tooth = 0.07 * ((off * 3.2 + 0.35).fract() - 0.5).abs() * smooth(0.0, 0.2, off);
                            r = r.max(floor + (len - floor) * (1.0 - off.powf(0.72)) + tooth);
                        }
                        (r, (a.abs() / 0.88 + 0.5).fract() - 0.5)
                    }
                    _ => (if a.abs() < 1.15 { 0.96 - 0.3 * smooth(0.1, 0.0, a.abs()) + 0.03 * (a * 21.0).sin() } else { 0.0 }, (a * 9.0).fract() - 0.5),
                };
                (1.0 - d / edge.max(0.01), 1.0 - smooth(0.0, 0.05, lobe.abs() * d.max(0.1)))
            } else {
                if !(0.0..1.0).contains(&t) {
                    return None;
                }
                let b = b - bend * (t * PI).sin();
                let half = match l.form {
                    Form::Oval { wide, peak, teeth } => {
                        let saw = if teeth > 0.0 { 0.13 * (t * teeth).fract() } else { 0.0 };
                        wide * (PI * t.powf(peak)).sin().max(0.0).powf(0.8) * (1.0 - saw)
                    }
                    _ => 0.34 * (PI * t.powf(1.45)).sin().max(0.0).powf(0.6) * (0.66 + 0.34 * (TAU * (t * 4.1 + if b > 0.0 { 0.1 } else { 0.28 })).cos()).max(0.2) + 0.02,
                };
                let rib = 1.0 - smooth(0.0, 0.02, b.abs());
                let side = if l.veins > 0.0 { 1.0 - smooth(0.0, 0.14, ((t - b.abs() * 0.75) * l.veins).rem_euclid(1.0)) } else { 0.0 };
                (1.0 - b.abs() / half.max(0.001), rib.max(side * 0.5))
            };
            if inner < 0.0 {
                return None;
            }
            let side = b.signum();
            let rim = smooth(0.14, 0.0, inner) * 0.1;
            let tone = l.tone * wild * (0.84 + 0.2 * t + side * 0.08) * (1.0 + ribs * l.vein + rim) * if back { 1.22 } else { 1.0 };
            let curl = (t - 0.5) * 0.5;
            let n = [tilt[0] - s * side * 0.32 + c * curl, tilt[1] + c * side * 0.32 + s * curl];
            Some(Dot { c: [tone * (1.0 + warm + ribs * 0.06), tone, tone * if back { 1.12 } else { 1.0 - warm }], n, petal: l.petal, z: l.z + inner * 0.02 })
        });
    }

    fn star(&mut self, at: [f32; 2], angle: f32, r: f32, points: f32, deep: f32, l: Leaf) {
        let tilt = [self.r.within(-0.35, 0.35), self.r.within(-0.35, 0.35)];
        let (wild, warm) = (self.r.within(0.86, 1.1), self.r.within(-0.04, 0.05));
        self.area(at, r, |x, y| {
            let (d, a) = (x.hypot(y) / r, (y.atan2(x) - angle).rem_euclid(TAU));
            let k = (a * points / TAU).fract() - 0.5;
            let edge = lerp(1.0 - deep, 1.0, (k * PI).cos().max(0.0).powf(0.6));
            if d > edge {
                return None;
            }
            let tone = l.tone * wild * (0.78 + 0.26 * d) * (1.0 - 0.25 * smooth(0.4, 0.5, k.abs()));
            let fold = k.signum() * 0.25;
            Some(Dot { c: [tone * (1.0 + warm), tone, tone * (1.0 - warm)], n: [tilt[0] - a.sin() * fold, tilt[1] + a.cos() * fold], petal: l.petal, z: l.z })
        });
    }

    fn disc(&mut self, at: [f32; 2], r: f32, c: [f32; 3], petal: f32, z: f32) {
        self.area(at, r, |x, y| {
            let d = x.hypot(y) / r;
            (d < 1.0).then(|| Dot { c: c.map(|v| v * (1.0 - 0.35 * d * d)), n: [x / r * 0.7, y / r * 0.7], petal, z: z + (1.0 - d) * 0.001 })
        });
    }

    fn stem(&mut self, from: [f32; 2], to: [f32; 2], sag: f32, w0: f32, w1: f32, c: [f32; 3], z: f32) -> Vec<[f32; 2]> {
        let steps = 48;
        let (dx, dy) = (to[0] - from[0], to[1] - from[1]);
        let path: Vec<[f32; 2]> = (0..=steps).map(|i| {
            let t = i as f32 / steps as f32;
            let k = sag * (t * PI).sin();
            [from[0] + dx * t - dy * k, from[1] + dy * t + dx * k]
        }).collect();
        for (i, p) in path.iter().enumerate() {
            self.disc(*p, lerp(w0, w1, i as f32 / steps as f32).max(0.0014), c, 0.0, z);
        }
        path
    }

    fn spray(&mut self, t: Twig, leaf: impl Fn(&mut Sheet, [f32; 2], f32, f32)) {
        let top = [0.5 + self.r.within(-0.04, 0.04), 0.24];
        let sag = self.r.within(-0.06, 0.06);
        let main = self.stem([0.5, 0.99], top, sag, 0.008, 0.003, t.stalk, 0.3);
        let mut lines = vec![(main.clone(), -PI / 2.0, 0.55)];
        for k in 0..t.shoots {
            let f = 0.06 + 0.8 * (k as f32 + 0.3 * self.r.f()) / t.shoots as f32;
            for side in sides(t.paired, k) {
                let a = -PI / 2.0 + side * t.arc * self.r.within(0.8, 1.15) * (1.0 - 0.35 * f);
                let len = t.reach * (1.0 - 0.45 * f) * self.r.within(0.82, 1.15);
                let p = main[(f * 47.0) as usize];
                let path = self.stem(p, [p[0] + a.cos() * len, p[1] + a.sin() * len], 0.12 * side, 0.005, 0.002, t.stalk, 0.1);
                lines.push((path, a, 0.0));
            }
        }
        for (path, a, from) in lines {
            for i in 0..t.per {
                let f = from + (1.0 - from) * (i as f32 + 0.8) / (t.per as f32 + 0.5);
                for side in sides(t.paired, i) {
                    let turn = a + side * self.r.within(0.55, 1.05);
                    let z = self.r.f();
                    leaf(self, path[(f * 47.0) as usize], turn, z);
                }
            }
            let (turn, z) = (a + self.r.within(-0.25, 0.25), self.r.within(0.4, 1.0));
            leaf(self, path[48], turn, z);
        }
    }

    fn held(&mut self, p: [f32; 2], a: f32, stalk: f32, l: Leaf) {
        let at = [p[0] + a.cos() * stalk, p[1] + a.sin() * stalk];
        self.stem(p, at, 0.05, 0.002, 0.0015, [0.75, 0.8, 0.5], l.z - 0.05);
        self.leaf(at, a, l);
    }

    fn pinnate(&mut self, p: [f32; 2], a: f32, len: f32, pairs: usize, leaflet: Leaf) {
        let end = [p[0] + a.cos() * len, p[1] + a.sin() * len];
        let sag = self.r.within(-0.1, 0.1);
        let path = self.stem(p, end, sag, 0.0025, 0.0016, [0.8, 0.85, 0.5], leaflet.z - 0.02);
        for i in 0..pairs {
            let q = path[(8.0 + 38.0 * i as f32 / pairs as f32) as usize];
            for side in [-1.0f32, 1.0] {
                let turn = a + side * self.r.within(0.95, 1.25);
                let z = leaflet.z + self.r.f() * 0.1;
                self.leaf(q, turn, Leaf { z, ..leaflet });
            }
        }
        self.leaf(end, a, leaflet);
    }

    fn canopy(&mut self, tufts: usize, per: usize, long: f32, form: Form, hang: bool, bloom: f32) {
        for k in 0..tufts {
            let (a, d) = (k as f32 * 2.399963, ((k as f32 + 0.5) / tufts as f32).sqrt());
            let reach = 0.36 + 0.09 * (a * 2.0 + 0.4).sin() + 0.06 * (a * 5.0 + 1.0).sin();
            let c = [0.5 + a.cos() * d * reach + self.r.within(-0.04, 0.04), 0.5 + a.sin() * d * reach + self.r.within(-0.04, 0.04)];
            let per = per * if d > 0.7 { 2 } else { 4 } / 4;
            let depth = self.r.f();
            for i in 0..per {
                let (b, e) = (i as f32 * 2.4 + self.r.f(), self.r.f().sqrt() * 0.08);
                let p = [c[0] + b.cos() * e, c[1] + b.sin() * e * 0.75];
                let turn = if hang { PI / 2.0 + self.r.within(-0.4, 0.4) } else { b + self.r.within(-0.7, 0.7) };
                let z = depth + self.r.f() * 0.3;
                let tone = 0.62 + 0.42 * depth - 2.2 * b.sin() * e;
                if self.r.f() < bloom {
                    self.star(p, turn, long * 0.75, 5.0, 0.3, Leaf { z: z + 0.2, ..PETAL });
                } else {
                    let len = long * self.r.within(0.75, 1.2);
                    self.leaf(p, turn, Leaf { len, form, veins: 0.0, vein: 0.15, tone, z, ..OVATE });
                }
            }
        }
    }

    fn fill(&mut self, f: impl Fn(f32, f32) -> Dot) {
        for (i, q) in self.at.iter_mut().enumerate() {
            *q = Some(f((i % BIG) as f32 / BIG as f32, (i / BIG) as f32 / BIG as f32));
        }
    }

    fn bark(&mut self, height: impl Fn(f32, f32) -> f32, colour: impl Fn(f32, f32, f32) -> [f32; 3], bump: f32) {
        let h: Vec<f32> = (0..N * N).map(|i| height((i % N) as f32 / N as f32, (i / N) as f32 / N as f32)).collect();
        let at = |x: usize, y: usize| h[(y % N) * N + x % N];
        self.fill(|u, v| {
            let (x, y) = ((u * N as f32) as usize, (v * N as f32) as usize);
            let n = [(at(x + N - 1, y) - at(x + 1, y)) * bump, (at(x, y + N - 1) - at(x, y + 1)) * bump];
            Dot { c: colour(u, v, at(x, y)), n: n.map(|x| x.clamp(-0.9, 0.9)), petal: 0.0, z: 0.0 }
        });
    }

    fn tuft(&mut self, p: [f32; 2], spikes: usize, len: f32, wide: f32, z: f32) {
        for k in 0..spikes {
            let (a, z, l) = (TAU * k as f32 / spikes as f32 + self.r.f(), z + self.r.f() * 0.3, len * self.r.within(0.7, 1.1));
            self.leaf(p, a, Leaf { len: l, form: oval(wide, 1.0, 0.0), veins: 0.0, vein: 0.1, tone: 0.75 + 0.4 * z, z, ..OVATE });
        }
    }
}

fn ridge(u: f32, v: f32, fx: i32, fy: i32, seed: u32) -> f32 {
    (fbm(u, v, fx, fy, 3, seed) * 2.0 - 1.0).abs() * 2.4
}

fn ridged(u: f32, v: f32, fx: i32, fy: i32, seed: u32) -> f32 {
    1.0 - (fbm(u, v, fx, fy, 3, seed) * 2.0 - 1.0).abs() * 1.6
}

fn patches(u: f32, v: f32) -> crate::tex::noise::Cell {
    cells(u + 0.06 * fbm(u, v, 4, 4, 3, 3), v + 0.06 * fbm(u, v, 4, 4, 3, 5), 5, 4, 1.0, 7)
}

fn plates(u: f32, v: f32) -> crate::tex::noise::Cell {
    cells(u + 0.07 * fbm(u, v, 7, 7, 3, 3), v + 0.05 * fbm(u, v, 9, 9, 3, 13), 9, 5, 1.0, 9)
}

fn dashes(u: f32, v: f32) -> f32 {
    smooth(0.66, 0.8, value(u * 9.0, v * 74.0, 9, 74, 12)) * smooth(0.35, 0.6, fbm(u, v, 5, 7, 2, 33))
}

fn draw(s: Sprig, sh: &mut Sheet) {
    let stalk = [0.62, 0.7, 0.4];
    let wood = [0.5, 0.42, 0.34];
    match s {
        Sprig::Oak => sh.spray(Twig { reach: 0.34, ..TWIG }, |sh, p, a, z| {
            let len = sh.r.within(0.17, 0.25);
            sh.leaf(p, a, Leaf { len, form: Form::Lobed, veins: 5.0, vein: 0.24, z, ..OVATE });
        }),
        Sprig::Maple | Sprig::Plane => sh.spray(Twig { shoots: if s == Sprig::Maple { 5 } else { 4 }, per: 2, reach: 0.4, paired: true, ..TWIG }, |sh, p, a, z| {
            let (len, stalk) = (sh.r.within(0.105, 0.15) * if s == Sprig::Plane { 1.15 } else { 1.0 }, sh.r.within(0.04, 0.09));
            sh.held(p, a, stalk, Leaf { len, form: if s == Sprig::Maple { MAPLE } else { PLANE }, vein: 0.22, z, ..OVATE });
        }),
        Sprig::Linden => sh.spray(Twig { reach: 0.38, ..TWIG }, |sh, p, a, z| {
            let len = sh.r.within(0.12, 0.165);
            sh.held(p, a, 0.035, Leaf { len, form: Form::Heart, vein: 0.2, z, ..OVATE });
            if z > 0.86 {
                let b = sh.r.within(-0.5, 0.5);
                sh.leaf(p, a + b, Leaf { len: 0.1, form: oval(0.14, 1.0, 0.0), veins: 0.0, tone: 1.35, z: z + 0.1, ..OVATE });
            }
        }),
        Sprig::Elm | Sprig::Beech => sh.spray(Twig { shoots: 8, per: 5, arc: 0.9, ..TWIG }, |sh, p, a, z| {
            let len = sh.r.within(0.12, 0.17);
            let form = if s == Sprig::Elm { oval(0.25, 0.9, 13.0) } else { oval(0.31, 0.95, 0.0) };
            sh.leaf(p, a, Leaf { len, form, veins: 11.0, vein: 0.26, bend: 0.05, z, ..OVATE });
        }),
        Sprig::Birch => sh.spray(Twig { shoots: 8, per: 4, reach: 0.42, arc: 0.75, ..TWIG }, |sh, p, a, z| {
            let len = sh.r.within(0.1, 0.14);
            sh.held(p, a, 0.03, Leaf { len, form: oval(0.36, 0.6, 9.0), z, ..OVATE });
        }),
        Sprig::Poplar => sh.spray(Twig { shoots: 7, reach: 0.38, arc: 0.75, ..TWIG }, |sh, p, a, z| {
            let len = sh.r.within(0.12, 0.16);
            sh.held(p, a, 0.05, Leaf { len, form: oval(0.44, 0.52, 11.0), veins: 5.0, z, ..OVATE });
        }),
        Sprig::Ginkgo => sh.spray(Twig { shoots: 7, reach: 0.36, ..TWIG }, |sh, p, a, z| {
            let len = sh.r.within(0.12, 0.16);
            sh.held(p, a, 0.05, Leaf { len, form: Form::Wedge, vein: 0.12, z, ..OVATE });
        }),
        Sprig::Ash => sh.spray(Twig { shoots: 3, per: 1, reach: 0.22, paired: true, ..TWIG }, |sh, p, a, z| {
            let len = sh.r.within(0.26, 0.34);
            sh.pinnate(p, a, len, 4, Leaf { len: 0.115, form: oval(0.19, 0.85, 10.0), z, ..OVATE });
        }),
        Sprig::Locust => sh.spray(Twig { shoots: 5, per: 2, reach: 0.24, ..TWIG }, |sh, p, a, z| {
            let len = sh.r.within(0.24, 0.34);
            sh.pinnate(p, a, len, 9, Leaf { len: 0.06, form: oval(0.26, 1.0, 0.0), veins: 0.0, vein: 0.15, z, ..OVATE });
        }),
        Sprig::Mesquite => sh.spray(Twig { shoots: 7, reach: 0.34, ..TWIG }, |sh, p, a, z| {
            let len = sh.r.within(0.12, 0.2);
            sh.pinnate(p, a, len, 10, Leaf { len: 0.034, form: oval(0.14, 1.0, 0.0), veins: 0.0, z, ..OVATE });
        }),
        Sprig::Chestnut => sh.spray(Twig { shoots: 3, per: 1, reach: 0.22, paired: true, ..TWIG }, |sh, p, a, z| {
            let stalk = sh.r.within(0.05, 0.1);
            let c = [p[0] + a.cos() * stalk, p[1] + a.sin() * stalk];
            sh.stem(p, c, 0.0, 0.003, 0.002, [0.75, 0.8, 0.5], z - 0.1);
            for k in -3i32..=3 {
                let off = k.abs() as f32;
                sh.leaf(c, a + k as f32 * 0.55, Leaf { len: 0.2 * (1.0 - 0.13 * off), form: oval(0.19, 1.6, 14.0), veins: 12.0, vein: 0.24, z: z - off * 0.03, ..OVATE });
            }
        }),
        Sprig::Cherry => sh.spray(Twig { per: 4, reach: 0.38, ..TWIG }, |sh, p, a, z| {
            let len = sh.r.within(0.16, 0.22);
            sh.held(p, a, 0.02, Leaf { len, form: oval(0.23, 1.0, 14.0), veins: 8.0, vein: 0.24, z, ..OVATE });
        }),
        Sprig::Blossom => sh.spray(Twig { shoots: 7, per: 4, reach: 0.38, ..TWIG }, |sh, p, a, z| {
            for _ in 0..4 {
                let (b, d, r) = (sh.r.f() * TAU, sh.r.within(0.0, 0.05), sh.r.within(0.026, 0.038));
                let at = [p[0] + b.cos() * d, p[1] + b.sin() * d];
                sh.star(at, b, r, 5.0, 0.3, Leaf { z: z + 0.3, ..PETAL });
                sh.disc(at, r * 0.2, [1.0, 0.6, 0.4], 0.6, z + 0.32);
            }
            if z < 0.25 {
                sh.leaf(p, a, Leaf { len: 0.1, z, ..OVATE });
            }
        }),
        Sprig::Magnolia => sh.spray(Twig { shoots: 5, reach: 0.32, ..TWIG }, |sh, p, a, z| {
            let len = sh.r.within(0.2, 0.28);
            sh.leaf(p, a, Leaf { len, form: oval(0.24, 1.0, 0.0), veins: 9.0, vein: 0.28, z, ..OVATE });
        }),
        Sprig::Olive => sh.spray(Twig { shoots: 8, per: 5, reach: 0.42, arc: 0.7, paired: true, ..TWIG }, |sh, p, a, z| {
            let len = sh.r.within(0.1, 0.15);
            sh.leaf(p, a, Leaf { len, form: oval(0.12, 1.0, 0.0), veins: 0.0, vein: 0.3, z, ..OVATE });
        }),
        Sprig::Gum | Sprig::Willow => {
            let slim = s == Sprig::Willow;
            let count = if slim { 9 } else { 6 };
            for k in 0..count {
                let x = 0.14 + 0.72 * (k as f32 + sh.r.f() * 0.6) / count as f32;
                let (drift, end) = (sh.r.within(-0.08, 0.08), sh.r.within(0.12, 0.3));
                let path = sh.stem([lerp(0.5, x, 0.55), 0.99], [x + drift, end], drift, 0.005, 0.0018, [0.8, 0.72, 0.42], 0.0);
                for (i, p) in path.iter().enumerate().skip(4).step_by(if slim { 2 } else { 4 }) {
                    let side = if i % 4 == 0 { 1.0 } else { -1.0 };
                    let (a, z, len) = (-PI / 2.0 + side * sh.r.within(0.2, 0.8), sh.r.f(), if slim { sh.r.within(0.08, 0.13) } else { sh.r.within(0.18, 0.28) });
                    sh.leaf(*p, a, Leaf { len, form: oval(if slim { 0.1 } else { 0.085 }, 0.9, 0.0), veins: 0.0, bend: if slim { 0.06 } else { 0.22 }, z, ..OVATE });
                }
            }
        }
        Sprig::Fir | Sprig::Yew => {
            let flat = s == Sprig::Yew;
            let spine = sh.stem([0.5, 0.99], [0.5, 0.06], 0.02, 0.011, 0.004, [0.52, 0.4, 0.26], 0.2);
            let rows = if flat { 9 } else { 13 };
            for i in 0..rows {
                let t = i as f32 / rows as f32;
                let p = spine[(2.0 + t * 44.0) as usize];
                for side in [-1.0f32, 1.0] {
                    let (len, dir) = ((1.0 - t * 0.8) * sh.r.within(0.34, 0.46), sh.r.within(0.72, 0.95));
                    let a = -PI / 2.0 + side * dir;
                    let twig = sh.stem(p, [p[0] + a.cos() * len, p[1] + a.sin() * len + len * 0.1], -0.06 * side, 0.005, 0.0025, if flat { [0.6, 0.75, 0.4] } else { [0.55, 0.42, 0.26] }, 0.1);
                    for (j, q) in twig.iter().enumerate().skip(1).step_by(if flat { 2 } else { 1 }) {
                        for b in [-1.0f32, 1.0] {
                            let (turn, z) = (a + b * if flat { sh.r.within(0.8, 1.1) } else { sh.r.within(0.35, 1.0) }, sh.r.f() * 0.5);
                            let l = if flat { sh.r.within(0.055, 0.07) } else { sh.r.within(0.026, 0.036) } * (1.0 - j as f32 / 90.0);
                            let fresh = if j > 38 { 1.25 } else { 1.0 };
                            sh.leaf(*q, turn, Leaf { len: l, form: oval(if flat { 0.085 } else { 0.1 }, 1.0, 0.0), veins: 0.0, vein: 0.3, tone: fresh * (0.82 + 0.4 * z), z, ..OVATE });
                        }
                    }
                }
            }
        }
        Sprig::Pine => sh.spray(Twig { per: 2, reach: 0.34, stalk: wood, ..TWIG }, |sh, p, a, z| {
            let at = [p[0] + a.cos() * 0.02, p[1] + a.sin() * 0.02];
            for _ in 0..30 {
                let (b, len, k) = (a + sh.r.within(-1.5, 1.5), sh.r.within(0.12, 0.2), sh.r.f());
                sh.leaf(at, b, Leaf { len, form: oval(0.016, 1.0, 0.0), veins: 0.0, vein: 0.1, tone: 0.75 + 0.4 * k, bend: 0.08, z: z * 0.5 + k * 0.5, ..OVATE });
            }
        }),
        Sprig::Cedar => sh.spray(Twig { shoots: 10, per: 4, reach: 0.44, arc: 1.1, stalk: wood, ..TWIG }, |sh, p, _, z| sh.tuft(p, 15, 0.05, 0.05, z)),
        Sprig::Cypress => {
            for k in 0..13 {
                let off = k as f32 - 6.0;
                let a = -PI / 2.0 + off * 0.13;
                let len = sh.r.within(0.6, 0.84) * (1.0 - off.abs() * 0.05);
                let x = 0.5 + off * 0.03;
                let path = sh.stem([x, 0.99], [x + a.cos() * len, 0.99 + a.sin() * len], 0.02 * off, 0.006, 0.003, [0.7, 0.75, 0.45], 0.0);
                for (i, p) in path.iter().enumerate().skip(6).step_by(3) {
                    for b in [-1.0f32, 1.0] {
                        let (turn, len) = (a + b * sh.r.within(0.35, 0.7), sh.r.within(0.07, 0.12) * (1.0 - i as f32 / 80.0));
                        let z = sh.r.f();
                        let twig = sh.stem(*p, [p[0] + turn.cos() * len, p[1] + turn.sin() * len], 0.1 * b, 0.0055, 0.003, [0.7 + 0.35 * z; 3], z);
                        for q in twig.iter().step_by(12) {
                            for c in [-1.0f32, 1.0] {
                                sh.leaf(*q, turn + c * 0.5, Leaf { len: 0.028, form: oval(0.2, 1.0, 0.0), veins: 0.0, vein: 0.0, tone: 0.75 + 0.4 * z, z: z + 0.01, ..OVATE });
                            }
                        }
                    }
                }
            }
        }
        Sprig::Box => sh.spray(Twig { shoots: 9, per: 4, paired: true, ..TWIG }, |sh, p, a, z| {
            let len = sh.r.within(0.09, 0.125);
            sh.leaf(p, a, Leaf { len, form: oval(0.3, 0.95, 0.0), veins: 0.0, vein: 0.3, tone: 0.8 + 0.35 * z, z, ..OVATE });
        }),
        Sprig::Privet => sh.spray(Twig { shoots: 8, per: 4, arc: 0.7, paired: true, ..TWIG }, |sh, p, a, z| {
            let len = sh.r.within(0.12, 0.17);
            sh.leaf(p, a, Leaf { len, form: oval(0.2, 1.0, 0.0), veins: 0.0, vein: 0.3, z, ..OVATE });
        }),
        Sprig::Hawthorn => sh.spray(Twig { shoots: 9, per: 4, ..TWIG }, |sh, p, a, z| {
            let len = sh.r.within(0.1, 0.14);
            sh.leaf(p, a, Leaf { len, form: HAW, vein: 0.25, z, ..OVATE });
        }),
        Sprig::Rhodo | Sprig::Bloom => sh.spray(Twig { shoots: 5, per: 0, reach: 0.38, ..TWIG }, |sh, p, a, z| {
            for k in 0..9 {
                let len = sh.r.within(0.15, 0.21);
                sh.leaf(p, a + (k as f32 - 4.0) * 0.42, Leaf { len, form: oval(0.17, 1.0, 0.0), veins: 0.0, vein: 0.3, z: z - 0.1, ..OVATE });
            }
            if s == Sprig::Bloom && z > 0.45 {
                for k in 0..12 {
                    let (b, d, r, tone) = (k as f32 * 2.4, 0.07 * (k as f32 / 12.0).sqrt(), sh.r.within(0.034, 0.046), sh.r.within(0.9, 1.05));
                    sh.star([p[0] + b.cos() * d, p[1] + b.sin() * d], b, r, 5.0, 0.28, Leaf { tone, z: z + 0.2 + 0.02 * k as f32, ..PETAL });
                }
            }
        }),
        Sprig::Hydrangea => sh.spray(Twig { shoots: 4, per: 1, reach: 0.34, paired: true, ..TWIG }, |sh, p, a, z| {
            if z < 0.5 {
                let len = sh.r.within(0.24, 0.32);
                sh.leaf(p, a, Leaf { len, form: oval(0.32, 0.85, 16.0), veins: 8.0, vein: 0.24, z, ..OVATE });
            } else {
                for k in 0..90 {
                    let (b, d) = (k as f32 * 2.399963, (k as f32 / 90.0).sqrt());
                    let at = [p[0] + b.cos() * d * 0.13, p[1] + b.sin() * d * 0.11];
                    let (r, turn, lift) = (sh.r.within(0.015, 0.022), sh.r.f(), sh.r.f());
                    sh.star(at, turn, r, 4.0, 0.3, Leaf { tone: (1.1 - 0.35 * d) * (1.0 - 0.2 * b.sin() * d), z: 1.2 - d * 0.5 + lift * 0.1, ..PETAL });
                }
            }
        }),
        Sprig::Rose => sh.spray(Twig { per: 2, reach: 0.36, stalk, ..TWIG }, |sh, p, a, z| {
            if z > 0.8 {
                let r = sh.r.within(0.07, 0.1);
                for ring in 0..5 {
                    let turn = sh.r.f() * TAU;
                    sh.star(p, turn, r * (1.0 - ring as f32 * 0.19), 6.0 - ring as f32 * 0.5, 0.14, Leaf { tone: 0.78 + 0.1 * ring as f32, z: 1.2 + ring as f32 * 0.01, ..PETAL });
                }
            } else {
                sh.pinnate(p, a, 0.16, 2, Leaf { len: 0.1, form: oval(0.28, 0.9, 12.0), veins: 6.0, z, ..OVATE });
            }
        }),
        Sprig::Ivy => sh.spray(Twig { per: 4, reach: 0.42, arc: 1.1, stalk: wood, ..TWIG }, |sh, p, a, z| {
            let len = sh.r.within(0.1, 0.16);
            sh.held(p, a, 0.04, Leaf { len, form: IVY, vein: 0.5, z, ..OVATE });
        }),
        Sprig::Twigs => {
            for k in 0..7 {
                let off = k as f32 - 3.0;
                let a = -PI / 2.0 + off * 0.3 + sh.r.within(-0.12, 0.12);
                let (reach, sag) = (sh.r.within(0.5, 0.85) * (1.0 - 0.1 * off.abs()), sh.r.within(-0.15, 0.15));
                let path = sh.stem([0.5, 0.99], [0.5 + a.cos() * reach, 0.99 + a.sin() * reach], sag, 0.009, 0.0028, wood, 0.0);
                for i in 0..8 {
                    let p = path[7 + i * 5];
                    let side = if i % 2 == 0 { 1.0 } else { -1.0 };
                    let (b, l) = (a + side * sh.r.within(0.4, 0.8), sh.r.within(0.07, 0.17));
                    sh.stem(p, [p[0] + b.cos() * l, p[1] + b.sin() * l], 0.1 * side, 0.0042, 0.0018, wood, 0.0);
                }
            }
        }
        Sprig::Fan => {
            for k in 0..40 {
                let a = -PI / 2.0 + (k as f32 / 39.0 - 0.5) * 3.9;
                let len = 0.5 * sh.r.within(0.9, 1.0);
                sh.leaf([0.5, 0.52], a, Leaf { len, form: oval(0.05, 1.1, 0.0), veins: 0.0, vein: 0.25, z: hash(k, 3, 1), ..OVATE });
            }
            sh.stem([0.5, 0.99], [0.5, 0.52], 0.0, 0.012, 0.01, [0.9, 0.95, 0.55], 1.5);
        }
        Sprig::Frond => {
            let spine = sh.stem([0.5, 0.99], [0.5, 0.02], 0.0, 0.013, 0.004, [0.9, 0.95, 0.55], 1.5);
            for i in 0..52 {
                let t = i as f32 / 52.0;
                let p = spine[(2.0 + t * 45.0) as usize];
                for side in [-1.0f32, 1.0] {
                    let len = 0.48 * (1.0 - (t - 0.35).abs().powf(1.4) * 1.1) * sh.r.within(0.9, 1.04);
                    let a = -PI / 2.0 + side * lerp(1.25, 0.5, t) + sh.r.within(-0.07, 0.07);
                    sh.leaf(p, a, Leaf { len: len.max(0.08), form: oval(0.032, 1.0, 0.0), veins: 0.0, z: t, ..OVATE });
                }
            }
        }
        Sprig::Daisy | Sprig::Herb | Sprig::Lavender | Sprig::Tulip | Sprig::Salvia => {
            for _ in 0..match s { Sprig::Herb => 40, Sprig::Tulip => 12, _ => 34 } {
                let (x, a, z) = (sh.r.within(0.25, 0.75), -PI / 2.0 + sh.r.within(-1.0, 1.0), sh.r.f() * 0.5);
                let (len, form) = match s {
                    Sprig::Tulip => (sh.r.within(0.35, 0.6), oval(0.085, 0.8, 0.0)),
                    Sprig::Lavender => (sh.r.within(0.2, 0.45), oval(0.03, 1.0, 0.0)),
                    Sprig::Herb => (sh.r.within(0.16, 0.38), oval(0.2, 0.9, 11.0)),
                    _ => (sh.r.within(0.16, 0.38), oval(0.13, 1.1, 9.0)),
                };
                sh.leaf([x, 0.985], a, Leaf { len, form, vein: 0.25, tone: 0.75 + 0.5 * z, z, ..OVATE });
            }
            let (heads, spread) = match s { Sprig::Herb => (16, 0.0), Sprig::Tulip => (6, 0.1), Sprig::Salvia => (10, 0.05), Sprig::Lavender => (16, 0.05), _ => (12, 0.062) };
            for k in 0..heads {
                let off = k as f32 - (heads - 1) as f32 * 0.5;
                if s == Sprig::Herb {
                    let (x, a, len) = (sh.r.within(0.35, 0.65), -PI / 2.0 + sh.r.within(-0.6, 0.6), sh.r.within(0.3, 0.6));
                    let path = sh.stem([x, 0.98], [x + a.cos() * len, 0.98 + a.sin() * len], 0.05, 0.004, 0.002, stalk, 0.5);
                    for i in (12..48).step_by(7) {
                        for side in [-1.0f32, 1.0] {
                            let z = 0.5 + sh.r.f() * 0.5;
                            sh.leaf(path[i], a + side * 0.9, Leaf { len: 0.11, form: oval(0.24, 0.8, 9.0), veins: 5.0, tone: 0.8 + 0.3 * z, z, ..OVATE });
                        }
                    }
                    continue;
                }
                let top = [0.5 + off * spread + sh.r.within(-0.02, 0.02), sh.r.within(0.08, 0.34) + 0.004 * off * off];
                let sag = sh.r.within(-0.05, 0.05);
                sh.stem([0.5 + off * spread * 0.45, 0.98], top, sag, 0.0045, 0.003, stalk, 0.6);
                match s {
                    Sprig::Daisy => {
                        let (r, turn) = (sh.r.within(0.05, 0.072), sh.r.f() * TAU);
                        sh.star(top, turn, r, 13.0, 0.35, Leaf { z: 1.0, ..PETAL });
                        sh.disc(top, r * 0.32, [1.1, 0.7, 0.16], 0.6, 1.1);
                    }
                    Sprig::Tulip => for j in 0..5 {
                        let tone = 1.0 - 0.12 * (j as f32 - 2.0).abs();
                        sh.leaf([top[0], top[1] + 0.1], -PI / 2.0 + (j as f32 - 2.0) * 0.2, Leaf { len: 0.13, form: oval(0.28, 0.9, 0.0), tone, z: 1.0 + 0.1 * tone, ..PETAL });
                    },
                    _ => {
                        let (n, w, gap) = if s == Sprig::Salvia { (22, 0.026, 0.014) } else { (12, 0.016, 0.013) };
                        for j in 0..n {
                            for side in [-1.0f32, 1.0] {
                                let (half, tone, z) = (w * (0.35 + 0.65 * j as f32 / n as f32) * sh.r.within(0.7, 1.1), sh.r.within(0.75, 1.15), 1.0 + sh.r.f() * 0.1);
                                sh.leaf([top[0], top[1] + j as f32 * gap], -PI / 2.0 + side, Leaf { len: half * 1.5, form: oval(0.4, 1.0, 0.0), tone, z, ..PETAL });
                            }
                        }
                    }
                }
            }
        }
        Sprig::Hosta => {
            for k in 0..22 {
                let a = -PI / 2.0 + (k as f32 - 10.5) * 0.15;
                let len = sh.r.within(0.2, 0.5);
                let c = [0.5 + a.cos() * len * 0.7, 0.985 + a.sin() * len * 0.8];
                sh.stem([0.5, 0.985], c, 0.1, 0.006, 0.005, stalk, 0.0);
                let (z, turn) = (1.0 - len, a + sh.r.within(-0.2, 0.2));
                sh.leaf(c, turn, Leaf { len: 0.28, form: oval(0.3, 0.75, 0.0), veins: 0.0, tone: 0.8 + 0.4 * z, z, ..OVATE });
            }
        }
        Sprig::Agave => {
            for k in 0..15 {
                let z = hash(k, 5, 2);
                sh.leaf([0.5, 0.99], -PI / 2.0 + (k as f32 - 7.0) * 0.2, Leaf { len: 0.85 - 0.25 * z, form: oval(0.085, 0.85, 22.0), veins: 0.0, vein: 0.1, tone: 0.8 + 0.4 * z, bend: 0.04, z, ..OVATE });
            }
        }
        Sprig::Reed => {
            for k in 0..80 {
                let x = sh.r.within(0.36, 0.64);
                let (lean, len, z) = ((x - 0.5) * 3.0 + sh.r.within(-0.35, 0.35), sh.r.within(0.45, 0.95), sh.r.f());
                let tip = [(x + lean * 0.3 * len).clamp(0.02, 0.98), 0.99 - len * 0.96];
                sh.stem([x, 0.99], tip, lean * 0.12, 0.005, 0.0016, [0.75 + 0.4 * hash(k, 1, 9); 3], z);
                if k % 5 == 0 {
                    for j in 0..10 {
                        let wild = sh.r.within(-0.012, 0.012);
                        sh.disc([tip[0] + wild, tip[1] + j as f32 * 0.012], 0.008, [1.25, 1.1, 0.8], 0.0, 1.0);
                    }
                }
            }
        }
        Sprig::Fern => {
            for k in 0..9 {
                let off = k as f32 - 4.0;
                let a = -PI / 2.0 + off * 0.3;
                let len = sh.r.within(0.62, 0.85) * (1.0 - off.abs() * 0.06);
                let path = sh.stem([0.5, 0.985], [0.5 + a.cos() * len * 0.62, 0.985 + a.sin() * len], off * 0.06, 0.005, 0.002, stalk, 0.5);
                for (i, p) in path.iter().enumerate().skip(6).step_by(2) {
                    for side in [-1.0f32, 1.0] {
                        let z = sh.r.f();
                        sh.leaf(*p, a + side * 1.1, Leaf { len: 0.13 * (1.0 - i as f32 / 60.0), form: oval(0.14, 0.8, 14.0), veins: 0.0, z, ..OVATE });
                    }
                }
            }
        }
        Sprig::Wire => {
            for y in 0..BIG as i32 {
                for x in 0..BIG as i32 {
                    let (u, v) = (x as f32 / BIG as f32 * 10.0, y as f32 / BIG as f32 * 10.0);
                    let line = |t: f32| ((t + 0.5).rem_euclid(1.0) - 0.5).abs();
                    let (a, b) = (line(u + v), line(u - v));
                    if a.min(b) < 0.055 {
                        let k = 0.75 + 0.4 * (1.0 - a.min(b) / 0.055);
                        sh.at[y as usize * BIG + x as usize] = Some(Dot { c: [k; 3], n: [0.0; 2], petal: 0.0, z: 0.0 });
                    }
                }
            }
        }
        Sprig::Fallen => {
            let forms = [MAPLE, Form::Lobed, Form::Heart, oval(0.26, 0.9, 13.0), PLANE, oval(0.36, 0.6, 9.0), Form::Lobed, oval(0.2, 1.0, 12.0), MAPLE, oval(0.31, 0.95, 0.0), Form::Heart, Form::Wedge, oval(0.3, 0.9, 0.0), Form::Lobed, HAW, oval(0.14, 1.0, 0.0)];
            for (k, form) in forms.into_iter().enumerate() {
                let (x, y) = ((k % 4) as f32 * 0.25 + 0.125, (k / 4) as f32 * 0.25 + 0.125);
                let polar = matches!(form, Form::Heart | Form::Palm { .. } | Form::Wedge);
                let a = -PI / 2.0 + sh.r.within(-0.2, 0.2);
                let from = if polar { [x, y + 0.03] } else { [x, y + 0.085] };
                sh.stem([x, y + 0.115], from, 0.08, 0.0035, 0.003, [0.8, 0.7, 0.5], 0.0);
                sh.leaf(from, a, Leaf { len: if polar { 0.12 } else { 0.19 }, form, veins: 6.0, vein: 0.3, z: 0.5, ..OVATE });
            }
        }
        Sprig::CanopyBroad => sh.canopy(36, 16, 0.085, oval(0.4, 0.9, 5.0), false, 0.0),
        Sprig::CanopyFine => sh.canopy(46, 24, 0.058, oval(0.33, 0.9, 0.0), false, 0.0),
        Sprig::CanopyNeedle => {
            for k in 0..60 {
                let (a, d, z) = (k as f32 * 2.399963, (k as f32 / 60.0).sqrt() * 0.38, sh.r.f());
                sh.tuft([0.5 + a.cos() * d, 0.5 + a.sin() * d], 26, 0.085, 0.045, z);
            }
        }
        Sprig::CanopyDrape => sh.canopy(40, 22, 0.12, oval(0.14, 1.0, 0.0), true, 0.0),
        Sprig::CanopyBloom => sh.canopy(40, 22, 0.075, oval(0.3, 1.0, 0.0), false, 0.3),
        Sprig::Thicket => {
            sh.fill(|u, v| Dot { c: [0.3 + 0.2 * fbm(u, v, 9, 9, 3, 4); 3], n: [0.0; 2], petal: 0.0, z: -1.0 });
            for _ in 0..1500 {
                let (p, a, z) = ([sh.r.f(), sh.r.f()], sh.r.f() * TAU, sh.r.f());
                let seed = sh.r.0;
                for (dx, dy) in [(0.0, 0.0), (1.0, 0.0), (-1.0, 0.0), (0.0, 1.0), (0.0, -1.0)] {
                    sh.r.0 = seed;
                    sh.leaf([p[0] + dx, p[1] + dy], a, Leaf { len: 0.07, form: oval(0.3, 0.9, 0.0), veins: 0.0, tone: 0.45 + 0.4 * z, z, ..OVATE });
                }
            }
        }
        Sprig::Furrow => sh.bark(
            |u, v| {
                let w = u + 0.035 * (fbm(u, v, 5, 4, 3, 41) - 0.5);
                let cracks = (smooth(0.05, 0.55, ridge(w, v, 13, 2, 5)) * smooth(0.0, 0.4, ridge(w, v, 7, 4, 15))).sqrt();
                cracks * 0.62 + 0.2 * fbm(u, v, 48, 12, 3, 8) + 0.18 * fbm(u, v, 20, 60, 2, 18)
            },
            |u, v, h| {
                let (k, moss) = (0.42 + 0.72 * h, smooth(0.62, 0.8, fbm(u, v, 3, 3, 3, 31)) * 0.25);
                [k, k * (1.0 + moss * 0.35), k * (1.0 - moss * 0.6)]
            },
            2.6,
        ),
        Sprig::Plate => sh.bark(
            |u, v| { let c = plates(u, v); smooth(0.0, 0.16, c.edge) * (0.45 + 0.25 * c.id) + 0.3 * fbm(u, v, 26, 18, 4, 2) },
            |u, v, h| { let (k, c) = (0.5 + 0.62 * h, plates(u, v).id); [k * (1.0 + 0.08 * c), k, k * (0.98 - 0.06 * c)] },
            1.8,
        ),
        Sprig::Smooth => sh.bark(
            |u, v| 0.5 + 0.25 * fbm(u, v, 12, 8, 4, 6) + 0.2 * smooth(0.66, 0.8, value(u * 14.0, v * 60.0, 14, 60, 4)),
            |u, v, h| { let (k, lichen) = (0.68 + 0.42 * h, smooth(0.6, 0.75, fbm(u, v, 6, 6, 4, 14)) * 0.2); [k, k * (1.0 + lichen * 0.3), k] },
            1.0,
        ),
        Sprig::White => sh.bark(
            |u, v| 0.6 + 0.15 * fbm(u, v, 5, 24, 3, 3) - 0.3 * dashes(u, v),
            |u, v, h| { let k = (0.62 + 0.5 * h) * (1.0 - 0.75 * smooth(0.66, 0.76, fbm(u + 0.04 * fbm(u, v, 9, 9, 2, 2), v, 5, 9, 4, 21)).max(dashes(u, v) * 0.75)); let peel = 0.06 * fbm(u, v, 3, 14, 3, 44); [k * (1.02 + peel), k, k * (0.96 - peel)] },
            1.4,
        ),
        Sprig::Mottle => sh.bark(
            |u, v| { let c = patches(u, v); 0.4 + 0.5 * c.id * smooth(0.0, 0.08, c.edge) },
            |u, v, _| {
                let k = 0.85 + 0.2 * fbm(u, v, 20, 20, 3, 9);
                [[1.15, 1.1, 0.92], [0.78, 0.8, 0.62], [0.92, 0.9, 0.78], [0.62, 0.58, 0.5], [1.05, 1.02, 0.8]][(patches(u, v).id * 4.99) as usize].map(|x| x * k)
            },
            1.6,
        ),
        Sprig::Fibre => sh.bark(
            |u, v| ridged(u + 0.03 * (TAU * v).sin(), v, 22, 2, 6) * 0.7 + 0.3 * fbm(u, v, 60, 5, 3, 8),
            |_, _, h| { let k = 0.45 + 0.65 * h; [k * 1.03, k, k * 0.97] },
            2.0,
        ),
        Sprig::Ringed => sh.bark(
            |u, v| { let f = (v * 12.0 + 0.1 * fbm(u, v, 6, 6, 2, 3)).rem_euclid(1.0); smooth(0.0, 0.2, f) * (1.0 - 0.6 * f) + 0.25 * fbm(u, v, 50, 4, 3, 5) },
            |_, _, h| { let k = 0.5 + 0.6 * h; [k * 1.02, k, k * 0.95] },
            1.8,
        ),
        Sprig::Skin => sh.bark(
            |u, v| { let f = ((u * 8.0).fract() - 0.5).abs() * 2.0; 1.0 - f * f + 0.1 * fbm(u, v, 20, 20, 2, 5) },
            |u, v, h| {
                let spine = smooth(0.12, 0.0, ((u * 8.0).fract() - 0.5).abs()) * smooth(0.25, 0.15, ((v * 26.0).fract() - 0.5).abs());
                let k = 0.4 + 0.55 * h;
                [k + spine * 0.9, k + spine * 0.75, k + spine * 0.5]
            },
            0.5,
        ),
    }
}

type Texel = ([f32; 4], [f32; 4]);

fn finish(sh: &Sheet, flat: bool) -> Vec<Texel> {
    let zs = |x: i32, y: i32| sh.at[y.clamp(0, BIG as i32 - 1) as usize * BIG + x.clamp(0, BIG as i32 - 1) as usize].map_or(-1.0, |d| d.z);
    (0..N * N).map(|i| {
        let (x, y) = ((i % N * 2) as i32, (i / N * 2) as i32);
        let (mut c, mut n, mut a) = ([0.0f32; 3], [0.0f32; 4], 0.0);
        for (dx, dy) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
            if let Some(d) = sh.at[(y + dy) as usize * BIG + (x + dx) as usize] {
                a += 0.25;
                let shade = if flat { 1.0 } else { 1.0 - 0.1 * [(3, 5), (-3, 5), (0, 8), (6, 0), (-6, 0)].iter().filter(|(ox, oy)| zs(x + dx + ox, y + dy - oy) > d.z + 0.05).count() as f32 };
                for (c, v) in c.iter_mut().zip(d.c) {
                    *c += v * shade;
                }
                for (k, v) in [d.n[0] * 0.5 + 0.5, d.n[1] * 0.5 + 0.5, d.petal, shade].into_iter().enumerate() {
                    n[k] += v;
                }
            }
        }
        let k = if a > 0.0 { 0.25 / a } else { 0.0 };
        ([c[0] * k, c[1] * k, c[2] * k, a], n.map(|v| v * k))
    }).collect()
}

fn halve(level: &[Texel], n: usize, weigh: bool) -> Vec<Texel> {
    let m = n / 2;
    (0..m * m).map(|i| {
        let (x, y) = (i % m * 2, i / m * 2);
        let q = [level[y * n + x], level[y * n + x + 1], level[(y + 1) * n + x], level[(y + 1) * n + x + 1]];
        let mut out: Texel = ([0.0; 4], [0.0; 4]);
        let mut all = 0.0;
        for p in q {
            let w = if weigh { p.0[3] } else { 1.0 };
            all += w;
            for k in 0..3 {
                out.0[k] += p.0[k] * w;
            }
            out.0[3] += p.0[3] * 0.25;
            for k in 0..4 {
                out.1[k] += p.1[k] * w;
            }
        }
        if all > 0.0 {
            out.0[..3].iter_mut().for_each(|v| *v /= all);
            out.1.iter_mut().for_each(|v| *v /= all);
        }
        out
    }).collect()
}

fn bleed(t: &mut [Texel]) {
    let mut levels = vec![halve(t, N, true)];
    let mut n = N / 2;
    while n > 1 {
        levels.push(halve(&levels[levels.len() - 1], n, true));
        n /= 2;
    }
    for (i, p) in t.iter_mut().enumerate().filter(|(_, p)| p.0[3] == 0.0) {
        let (mut x, mut y, mut m) = (i % N, i / N, N);
        for l in &levels {
            (x, y, m) = (x / 2, y / 2, m / 2);
            let q = l[y * m + x];
            if q.0[3] > 0.0 {
                *p = ([q.0[0], q.0[1], q.0[2], 0.0], q.1);
                break;
            }
        }
    }
}

fn chain(base: Vec<Texel>, most: f32) -> (Vec<u8>, Vec<u8>) {
    let (mut level, mut n) = (base, N);
    let covered = |l: &[Texel], k: f32| l.iter().filter(|p| p.0[3] * k > 0.5).count() as f32 / l.len() as f32;
    let want = covered(&level, 1.0);
    let (mut tone, mut detail) = (Vec::new(), Vec::new());
    loop {
        let (mut lo, mut hi) = (0.5f32, most);
        for _ in 0..10 {
            let mid = (lo + hi) * 0.5;
            if covered(&level, mid) < want { lo = mid } else { hi = mid }
        }
        let k = if n == N { 1.0 } else { hi };
        for p in &level {
            tone.extend([srgb(p.0[0] * 0.5), srgb(p.0[1] * 0.5), srgb(p.0[2] * 0.5), byte(p.0[3] * k)]);
            if n < N {
                detail.extend(p.1.map(byte));
            }
        }
        if n == 1 {
            return (tone, detail);
        }
        level = halve(&level, n, false);
        n /= 2;
    }
}

pub fn painted() -> (Vec<u8>, Vec<u8>) {
    let next = std::sync::atomic::AtomicUsize::new(0);
    let mut done = std::thread::scope(|s| {
        let runs: Vec<_> = (0..std::thread::available_parallelism().map_or(4, |n| n.get())).map(|_| {
            s.spawn(|| {
                let mut out = Vec::new();
                while let Some(&k) = ALL.get(next.fetch_add(1, std::sync::atomic::Ordering::Relaxed)) {
                    let mut sh = Sheet { at: vec![None; BIG * BIG], r: Rng(k as u32 * 5000 + 17) };
                    draw(k, &mut sh);
                    let mut t = finish(&sh, k >= Sprig::Furrow);
                    bleed(&mut t);
                    out.push((k, chain(t, if k == Sprig::Twigs { 1.5 } else { 6.0 })));
                }
                out
            })
        }).collect();
        runs.into_iter().flat_map(|r| r.join().expect("leaf textures")).collect::<Vec<_>>()
    });
    done.sort_by_key(|d| d.0);
    let (mut tone, mut detail) = (Vec::new(), Vec::new());
    for (_, (a, b)) in done {
        tone.extend(a);
        detail.extend(b);
    }
    (tone, detail)
}
