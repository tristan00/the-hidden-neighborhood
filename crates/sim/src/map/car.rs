use std::collections::BTreeMap;
use std::sync::{LazyLock, OnceLock};

use serde::{Deserialize, Deserializer};

use super::solids::{Owner, Parts, Solid};
use super::{country, land, Land, MapData, Vec2};

type Line = &'static [(f32, f32)];

fn de_line<'de, D: Deserializer<'de>>(d: D) -> Result<Line, D::Error> {
    Ok(Box::leak(Vec::<(f32, f32)>::deserialize(d)?.into_boxed_slice()))
}

#[derive(Clone, Copy, Deserialize)]
pub struct CarForm {
    #[serde(skip)]
    pub name: &'static str,
    pub len: f32,
    pub wide: f32,
    #[serde(deserialize_with = "de_line")]
    pub bonnet: Line,
    #[serde(deserialize_with = "de_line")]
    pub roof: Line,
    #[serde(deserialize_with = "de_line")]
    pub nose: Line,
    #[serde(deserialize_with = "de_line")]
    pub tail: Line,
    #[serde(deserialize_with = "de_line")]
    pub side: Line,
    pub shoulder: (f32, f32),
    pub belt: (f32, f32),
    pub plan: [(f32, f32); 2],
    pub bow: (f32, f32),
    pub corner: (f32, f32),
    pub edge: f32,
    pub lean: (f32, f32, f32),
    pub boat: (f32, f32),
    pub wrap: (f32, f32),
    pub crown: (f32, f32),
    pub rail: f32,
    pub axles: (f32, f32),
    pub r: f32,
    pub gap: f32,
    pub flare: f32,
    pub scoop: f32,
    pub floor: f32,
    pub hood: (f32, f32),
    pub dome: f32,
    pub bed: Option<(f32, f32, f32)>,
    pub rails: bool,
    pub head: f32,
    pub windows: ((f32, f32), (f32, f32)),
}

#[derive(Deserialize)]
struct CarsFile {
    cars: Vec<CarEntry>,
    markets: BTreeMap<String, Vec<(String, u32)>>,
}

#[derive(Deserialize)]
struct CarEntry {
    id: String,
    hull: CarForm,
}

struct CarDb {
    forms: Vec<CarForm>,
    markets: [Vec<(usize, u32)>; 5],
}

fn load_db() -> CarDb {
    let raw: CarsFile = serde_json::from_str(include_str!("../../../../assets/data/cars.json")).expect("valid assets/data/cars.json");
    let forms: Vec<CarForm> = raw
        .cars
        .into_iter()
        .map(|mut e| {
            e.hull.name = Box::leak(e.id.into_boxed_str());
            e.hull
        })
        .collect();
    let markets = ["US", "GB", "NL", "FR", "DE"].map(|c| {
        raw.markets[c].iter().filter_map(|(id, w)| Some((forms.iter().position(|f| f.name == id)?, *w))).collect()
    });
    CarDb { forms, markets }
}

static DB: LazyLock<CarDb> = LazyLock::new(load_db);

pub static CAR_FORMS: LazyLock<&'static [CarForm]> = LazyLock::new(|| DB.forms.as_slice());

pub fn car_forms() -> &'static [CarForm] {
    &DB.forms
}

const FLEET: u32 = 40;

fn market(l: Land) -> &'static [(usize, u32)] {
    let i = match l {
        Land::Us => 0,
        Land::Gb => 1,
        Land::Nl => 2,
        Land::Fr => 3,
        Land::De => 4,
    };
    &DB.markets[i]
}

pub fn car_stir(seed: u32, n: u32) -> u32 {
    let h = (seed ^ n.wrapping_mul(0x9e37_79b9)).wrapping_mul(0x85eb_ca6b);
    let h = (h ^ (h >> 13)).wrapping_mul(0xc2b2_ae35);
    h ^ (h >> 16)
}

pub fn smax(a: f32, b: f32, k: f32) -> f32 {
    let h = (k - (a - b).abs()).max(0.0);
    a.max(b) + h * h / (4.0 * k)
}

pub fn curve(pts: &[(f32, f32)], x: f32) -> f32 {
    let n = pts.len();
    let slope = |i: usize| (pts[i + 1].1 - pts[i].1) / (pts[i + 1].0 - pts[i].0);
    if x <= pts[0].0 {
        return pts[0].1 + slope(0) * (x - pts[0].0);
    }
    if x >= pts[n - 1].0 {
        return pts[n - 1].1 + slope(n - 2) * (x - pts[n - 1].0);
    }
    let i = (1..n).find(|&i| x < pts[i].0).map_or(n - 2, |i| i - 1);
    let tangent = |j: usize| {
        if j == 0 || j == n - 1 {
            return slope(j.min(n - 2));
        }
        let (a, b, p, q) = (slope(j - 1), slope(j), pts[j].0 - pts[j - 1].0, pts[j + 1].0 - pts[j].0);
        if a * b <= 0.0 { 0.0 } else { 3.0 * (p + q) / ((q * 2.0 + p) / a + (p * 2.0 + q) / b) }
    };
    let h = pts[i + 1].0 - pts[i].0;
    let t = (x - pts[i].0) / h;
    let (t2, t3) = (t * t, t * t * t);
    pts[i].1 * (2.0 * t3 - 3.0 * t2 + 1.0) + tangent(i) * h * (t3 - 2.0 * t2 + t) + pts[i + 1].1 * (3.0 * t2 - 2.0 * t3) + tangent(i + 1) * h * (t3 - t2)
}

fn graph(pts: &[(f32, f32)], x: f32) -> (f32, f32) {
    let d = (curve(pts, x + 0.01) - curve(pts, x - 0.01)) * 50.0;
    (curve(pts, x), 1.0 / (1.0 + d * d).sqrt())
}

pub struct CarCut {
    pub bowed: f32,
    pub side: f32,
    pub deck: f32,
    pub pillar: f32,
    pub roof: f32,
    pub cabin: f32,
    pub d: f32,
}

impl CarForm {
    pub fn high(&self) -> f32 {
        self.roof.iter().map(|p| p.1).fold(0.0, f32::max)
    }

    pub fn belt_at(&self, s: f32) -> f32 {
        self.belt.0 + (self.belt.1 - self.belt.0) * (s / self.len)
    }

    pub fn shoulder_at(&self, s: f32) -> f32 {
        self.shoulder.0 + (self.shoulder.1 - self.shoulder.0) * (s / self.len)
    }

    pub fn under(&self, s: f32) -> f32 {
        self.floor + 0.05 * (1.0 - s / 0.55).max(0.0).powi(2) + 0.1 * (1.0 - (self.len - s) / 0.7).max(0.0).powi(2)
    }

    pub fn sill_at(&self, s: f32) -> f32 {
        self.floor + 0.15 + 0.11 * (s / self.len)
    }

    pub fn x(&self, s: f32) -> f32 {
        self.len * 0.5 - s
    }

    pub fn arch(&self, s: f32, y: f32) -> f32 {
        (s - self.axles.0).hypot(y - self.r).min((s - self.axles.1).hypot(y - self.r)) - self.r - self.gap
    }

    pub fn cut(&self, s: f32, y: f32, z: f32) -> CarCut {
        let (z, hw) = (z.abs(), self.wide * 0.5);
        let end = |(inset, reach): (f32, f32), d: f32| inset * (1.0 - d / reach).clamp(0.0, 1.5).powf(2.2);
        let plan = end(self.plan[0], s) + end(self.plan[1], self.len - s);
        let arch = self.arch(s, y);
        let flare = self.flare * (1.0 - (arch / 0.24).clamp(0.0, 1.0)).powi(2) * ((y - 0.12) / 0.2).clamp(0.0, 1.0);
        let between = ((s - self.axles.0 - 0.4) / 0.3).clamp(0.0, 1.0) * ((self.axles.1 - 0.4 - s) / 0.3).clamp(0.0, 1.0);
        let rise = y - self.sill_at(s);
        let scoop = self.scoop * between * (-(rise / if rise > 0.0 { 0.14 } else { 0.06 }).powi(2)).exp();
        let side = (z - (hw - self.flare - plan - curve(self.side, y - self.shoulder_at(s)) + flare - scoop)) * 0.96;
        let q = z / hw;
        let (t, ct) = graph(self.bonnet, s);
        let lift = (1.0 - ((q - 0.43 - 0.1 * s) / 0.1).clamp(0.0, 1.0)) * ((self.hood.0 - 0.05 - s) * 4.0).clamp(0.0, 1.0);
        let deck = y - t + self.crown.0 * q * q - self.dome * lift * lift * (3.0 - 2.0 * lift);
        let nose = (curve(self.nose, y) + self.bow.0 * q.powf(2.4) - s) * 0.95;
        let tail = (s - self.len + curve(self.tail, y) + self.bow.1 * q.powf(2.4)) * 0.95;
        let low = self.under(s) - y;
        let ends = smax(smax(side, nose, self.corner.0), tail, self.corner.1);
        let lower = smax(smax(deck * ct, ends, self.edge), low, 0.06);
        let up = (y - self.belt_at(s)).max(0.0);
        let mid = self.len * 0.5;
        let k = ((s - mid) / 1.2 + 0.5).clamp(0.0, 1.0);
        let k = k * k * (3.0 - 2.0 * k);
        let gw = hw - self.lean.0 - plan * 0.6 - self.boat.0 * ((mid - s) / mid).max(0.0).powi(2) - self.boat.1 * ((s - mid) / mid).max(0.0).powi(2);
        let pillar = (z - gw + self.lean.1 * up + self.lean.2 * up * up) / (1.0 + self.lean.1 * self.lean.1).sqrt();
        let bowed = s + q * q * (self.wrap.1 * k - self.wrap.0 * (1.0 - k));
        let (r, cr) = graph(self.roof, bowed);
        let roof = (y - r + self.crown.1 * q * q) * cr;
        let cabin = smax(smax(smax(pillar, roof, self.rail), tail, 0.07), self.belt_at(s) - 0.12 - y, 0.02);
        let d = -smax(-lower, -cabin, 0.05);
        CarCut { bowed, side, deck, pillar, roof, cabin, d }
    }

    pub fn tyre(&self) -> f32 {
        (0.17 + self.wide * 0.028).min(0.27)
    }
}

fn fleet(country: &str) -> Vec<(usize, u32)> {
    let shares = market(land(country));
    let total: u32 = shares.iter().map(|s| s.1).sum();
    (0..FLEET)
        .filter_map(|n| {
            let mut pick = (2 * n + 1) * total / (2 * FLEET);
            let idx = shares.iter().find(|s| {
                let hit = pick < s.1;
                pick = pick.wrapping_sub(s.1);
                hit
            })?.0;
            Some((idx, car_stir(n, 21)))
        })
        .collect()
}

pub fn car_sized(country: &str, room: f32, seed: u32) -> (f32, f32) {
    let forms = car_forms();
    let held: Vec<&CarForm> = fleet(country).into_iter().map(|k| &forms[k.0]).filter(|f| f.len <= room).collect();
    let f = held[car_stir(seed, 31) as usize % held.len()];
    (f.len, f.wide)
}

pub fn car_pick(country: &str, len: f32, wide: f32, seed: u32) -> (usize, u32) {
    let forms = car_forms();
    let pool = fleet(country);
    if let Some(i) = forms.iter().position(|f| (f.len - len).abs() < 0.004 && (f.wide - wide).abs() < 0.004) {
        let looks: Vec<u32> = pool.iter().filter(|k| k.0 == i).map(|k| k.1).collect();
        return (i, looks.get(seed as usize % looks.len().max(1)).copied().unwrap_or(car_stir(seed % 4, 21)));
    }
    let fit = |i: usize| {
        let d = forms[i].len - len;
        if !(-1.05..=0.02).contains(&d) || forms[i].wide > wide + 0.08 { 0.0 } else { (-(d / 1.1) * (d / 1.1)).exp() }
    };
    let held: Vec<((usize, u32), f32)> = pool.into_iter().map(|k| (k, fit(k.0))).filter(|k| k.1 > 0.0).collect();
    let mut at = held.iter().map(|k| k.1).sum::<f32>() * (car_stir(seed, 31) % 10_000) as f32 / 10_000.0;
    held.iter().find(|k| {
        at -= k.1;
        at <= 0.0
    }).map_or_else(
        || ((0..forms.len()).min_by(|a, b| (forms[*a].len - len).abs().total_cmp(&(forms[*b].len - len).abs())).unwrap_or(0), seed),
        |k| k.0,
    )
}

pub struct CarPose {
    pub height: f32,
    pub pitch: f32,
    pub roll: f32,
}

pub fn car_pose(map: &MapData, form: usize, at: Vec2, heading: Vec2) -> CarPose {
    let f = &car_forms()[form];
    let high = |x: f32, t: f32| map.terrain_height(Vec2::new(at.x + heading.x * x - heading.y * t, at.y + heading.y * x + heading.x * t));
    let (a, b, w) = (f.x(f.axles.0), f.x(f.axles.1), f.wide * 0.4);
    let [fl, fr, bl, br] = [(a, w), (a, -w), (b, w), (b, -w)].map(|(x, t)| high(x, t));
    let pitch = ((fl + fr - bl - br) * 0.5 / (a - b)).clamp(-0.25, 0.25);
    CarPose { height: map.walking_height(at), pitch, roll: ((fl + bl - fr - br) / (4.0 * w)).clamp(-0.15, 0.15) }
}

struct Block {
    s: (f32, f32),
    z: (f32, f32),
    lo: f32,
    top: (f32, f32),
}

impl CarForm {
    fn span(&self, s: f32, z: f32) -> Option<(f32, f32)> {
        let inside = |k: &i32| self.cut(s, *k as f32 * 0.01, z).d < 0.0;
        let top = (12..=(self.high() * 100.0) as i32 + 4).rev().find(inside)?;
        Some(((12..top).find(inside).unwrap_or(top) as f32 * 0.01, top as f32 * 0.01 + 0.015))
    }

    fn blocks(&self) -> Vec<Block> {
        let ends = [0.005, 0.06, 0.16, 0.32, 0.55];
        let mut cuts: Vec<f32> = ends.iter().flat_map(|e| [*e, self.len - e]).chain((1..16).map(|i| 0.55 + (self.len - 1.1) * i as f32 / 16.0)).chain(self.bed.iter().flat_map(|b| [b.0, b.1])).collect();
        cuts.sort_by(f32::total_cmp);
        cuts.dedup_by(|a, b| *a - *b < 0.03);
        let mut out = Vec::new();
        let outer = |s: f32, y: f32| (0..=(self.wide * 50.0) as i32 + 4).rev().map(|k| k as f32 * 0.01).find(|z| self.cut(s, y, *z).d < 0.0);
        for c in cuts.windows(2) {
            let (s0, s1, mid) = (c[0], c[1], (c[0] + c[1]) * 0.5);
            let spans: Vec<(f32, (f32, f32))> = (0..=(self.wide * 50.0) as i32 + 4).rev().map(|k| k as f32 * 0.01).filter_map(|z| Some((z, self.span(mid, z)?))).collect();
            let Some(&(wide, _)) = spans.first() else { continue };
            let mut row = |z0: f32, z1: f32, at: f32, cap: f32| {
                let Some((lo, top)) = self.span(mid, at) else { return };
                let end = |s: f32| self.span(s, at).map_or(top, |v| v.1).min(cap);
                out.push(Block { s: (s0, s1), z: (z0, z1), lo: lo.max(self.floor), top: (end(s0), end(s1)) });
            };
            if let Some((_, _, inner)) = self.bed.filter(|b| b.0 < mid && mid < b.1) {
                let rail = self.wide * 0.5 - inner;
                row(rail, wide, (rail + wide) * 0.5, 9.0);
                row(0.0, rail, 0.0, spans[spans.len() - 1].1 .1 - BED_M);
                continue;
            }
            let mut last = (wide + STEP_M, -1.0);
            for &(z, (_, top)) in &spans {
                if last.0 - z >= STEP_M && top - last.1 >= STEP_M || z == 0.0 && top - last.1 > 0.01 {
                    row(0.0, z + 0.5 * STEP_M.min(wide - z), z, 9.0);
                    last = (z, top);
                }
            }
        }
        for s in [self.axles.0, self.axles.1] {
            let z = outer(s, self.r * 2.0 + self.gap + 0.03).unwrap_or(self.wide * 0.5) - 0.022;
            for (half, lo, hi) in [(self.r, self.r * 0.5, self.r * 1.5), (self.r * 0.82, self.r * 0.2, self.r * 1.8), (self.r * 0.4, 0.0, self.r * 2.0)] {
                out.push(Block { s: (s - half, s + half), z: (z - self.tyre(), z), lo, top: (hi, hi) });
            }
        }
        let door = self.windows.0 .0 + 0.1;
        let (y, tall) = (self.belt_at(door) + 0.065, if self.len > 5.0 { 0.091 } else { 0.07 });
        let z = outer(door, y - 0.075).unwrap_or(self.wide * 0.5) + 0.125;
        out.push(Block { s: (door - 0.08, door + 0.04), z: (z - 0.125, z + 0.105), lo: y - tall, top: (y + tall, y + tall) });
        if self.rails {
            let z = self.wide * 0.5 - self.lean.0 - 0.27;
            let (a, b) = (self.head + 0.25, self.len - 0.75);
            for k in 0..4 {
                let (s0, s1) = (a + (b - a) * k as f32 * 0.25, a + (b - a) * (k + 1) as f32 * 0.25);
                let [t0, t1] = [s0, s1].map(|s| self.span(s, z).map_or(0.0, |v| v.1));
                out.push(Block { s: (s0, s1), z: (z - 0.015, z + 0.015), lo: t0.min(t1) - 0.1, top: (t0 + 0.07, t1 + 0.07) });
            }
        }
        out
    }
}

const STEP_M: f32 = 0.035;
pub const BED_M: f32 = 0.48;

pub fn car_solids(map: &MapData, owner: Owner, c: Vec2, u: Vec2, (len, wid): (f32, f32), look: u32, out: &mut Vec<Solid>) {
    static BLOCKS: OnceLock<Vec<Vec<Block>>> = OnceLock::new();
    let forms = car_forms();
    let form = car_pick(country(map), len, wid, look).0;
    let (f, pose) = (&forms[form], car_pose(map, form, c, u));
    let mut p = Parts { owner, c, u, base: pose.height, out };
    for b in &BLOCKS.get_or_init(|| forms.iter().map(CarForm::blocks).collect())[form] {
        let (x0, x1, half) = (f.x(b.s.1), f.x(b.s.0), (b.s.1 - b.s.0) * 0.5);
        let tall = (b.top.0 + b.top.1) * 0.5;
        let lean = -pose.pitch * (b.lo + tall) * 0.5;
        let whole = b.z.0 <= 0.0 && pose.roll.abs() < 0.02;
        for side in if whole { &[0.0][..] } else { &[-1.0, 1.0] } {
            let (t, w) = if whole { (0.0, b.z.1) } else { (side * (b.z.0 + b.z.1) * 0.5, (b.z.1 - b.z.0) * 0.5) };
            let rise = |x: f32| pose.pitch * x + pose.roll * t;
            p.ramp(((x0 + x1) * 0.5 + lean, t - pose.roll * (b.lo + tall) * 0.5), (half, w), b.lo + rise(x0).min(rise(x1)), (b.top.1 + rise(x0), b.top.0 + rise(x1)));
        }
    }
}

pub fn transit_solids(map: &MapData, owner: Owner, c: Vec2, u: Vec2, (len, wid, height): (f32, f32, f32), out: &mut Vec<Solid>) {
    let mut p = Parts { owner, c, u, base: map.ground_height(c), out };
    p.ramp((0.0, 0.0), (len * 0.5, wid * 0.5), 0.25, (height, height));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn solids_follow_the_body_of_every_car() {
        for f in car_forms() {
            let blocks = f.blocks();
            let solid = |s: f32, y: f32, z: f32| blocks.iter().any(|b| b.s.0 <= s && s <= b.s.1 && b.z.0 <= z && z <= b.z.1 && b.lo <= y && y <= b.top.0 + (b.top.1 - b.top.0) * (s - b.s.0) / (b.s.1 - b.s.0));
            let (mut missing, mut inside) = (0, 0);
            for i in 1..24 {
                for k in 0..10 {
                    let (s, z) = (f.len * i as f32 / 24.0, f.wide * 0.05 * k as f32);
                    let Some((lo, top)) = f.span(s, z).filter(|v| v.1 - v.0 > 0.2) else { continue };
                    inside += 1;
                    missing += !f.bed.is_some_and(|b| b.0 - 0.1 < s && s < b.1 + 0.1) as i32 * (!solid(s, top - 0.09, z) || solid(s, top + 0.12, z) || !solid(s, (lo + top) * 0.5, z)) as i32;
                }
            }
            assert!(missing * 16 < inside, "{} {missing} of {inside}, {} blocks", f.name, blocks.len());
            assert!(blocks.len() < 220, "{} {}", f.name, blocks.len());
        }
    }
}
