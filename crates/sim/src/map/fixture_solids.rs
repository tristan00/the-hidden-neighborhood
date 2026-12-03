use super::solids::Parts;
use super::{land, FixtureDetail, Form, Land, Vec2};
use area::FixtureKind as F;
use std::f32::consts::TAU;

type P = (f32, f32, f32);

pub fn model_key(detail: Option<&FixtureDetail>) -> String {
    let key: String = detail.and_then(|d| d.model.as_deref()).unwrap_or("").chars().filter(|c| !matches!(c, '_' | ' ' | '-')).collect();
    match key.as_str() {
        "swings" => "swing",
        "climbing" | "climbingwall" | "structure" | "playhouse" | "tower" => "climbingframe",
        "springy" | "springrider" | "springseat" => "springer",
        "carousel" => "roundabout",
        "nestswing" => "basketswing",
        "zipwire" => "zipline",
        "skate" | "halfpipe" => "skateramp",
        "basketball" => "basketballhoop",
        "balance" => "balancebeam",
        k => return k.into(),
    }.into()
}

pub fn gym_kind(key: &str, seed: u32) -> &'static str {
    match key.trim_start_matches("gym") {
        "" => ["pullup", "dip", "situp", "crosstrainer", "bike"][seed as usize % 5],
        "pullup" | "bars" | "horizontalbar" | "pullupbar" | "pullupbars" | "monkeybars" => "pullup",
        "dip" | "parallelbars" | "dipbars" => "dip",
        "situp" | "bench" | "pushup" => "situp",
        "bike" | "cycle" | "exercisebike" => "bike",
        _ => "crosstrainer",
    }
}

pub fn cabinet_size(l: Land) -> P {
    match l {
        Land::Us => (0.9, 1.1, 0.5),
        Land::Gb => (0.9, 1.25, 0.42),
        Land::Nl => (1.0, 1.3, 0.4),
        _ => (1.1, 1.25, 0.36),
    }
}

impl Parts<'_> {
    pub fn block(&mut self, (x, y, z): P, (w, h, d): P) {
        self.slab((x, -z), (w * 0.5, d * 0.5), y - h * 0.5, y + h * 0.5);
    }

    pub fn drum(&mut self, (x, z): (f32, f32), rings: &[P]) {
        for &(r, lo, hi) in rings {
            self.disc((x, -z), r, lo, hi);
        }
    }

    pub fn rod(&mut self, a: P, b: P, r: f32) {
        if (b.0 - a.0).hypot(b.2 - a.2) < 0.03 {
            return self.disc((a.0, -a.2), r, a.1.min(b.1), a.1.max(b.1));
        }
        let n = ((b.1 - a.1).abs() / 0.2).ceil().max(1.0) as i32;
        let at = |t: f32| (self.at(a.0 + (b.0 - a.0) * t, -a.2 - (b.2 - a.2) * t), a.1 + (b.1 - a.1) * t);
        let runs: Vec<_> = (0..n).map(|i| (at(i as f32 / n as f32), at((i + 1) as f32 / n as f32))).collect();
        for ((p, y), (q, z)) in runs {
            self.put(Form::wall(p, q, r), y.min(z) - r, y.max(z) + r, 200.0 * r);
        }
    }

    pub fn hoop(&mut self, (x, z): (f32, f32), w: f32, h: f32, r: f32) {
        for s in [-0.5, 0.5] {
            self.rod((x + s * w, 0.0, z), (x + s * w, h, z), r);
        }
        self.rod((x - 0.5 * w, h, z), (x + 0.5 * w, h, z), r);
    }

    pub fn chute(&mut self, pts: &[(f32, f32)], half: f32) {
        let (c, u) = (self.c, self.u);
        for p in pts.windows(2) {
            let ((y0, z0), (y1, z1)) = (p[0], p[1]);
            self.c = self.at(0.0, -(z0 + z1) * 0.5);
            self.u = Vec2::new(u.y, -u.x);
            for (off, wide, up) in [(0.0, half, 0.02), (-half, 0.02, 0.18), (half, 0.02, 0.18)] {
                self.ramp((0.0, off), ((z1 - z0) * 0.5, wide), y0.min(y1) - 0.06, (y0 + up, y1 + up));
            }
            (self.c, self.u) = (c, u);
        }
    }

    pub fn swing_frame(&mut self, w: f32, h: f32) {
        for s in [-1.0f32, 1.0] {
            for z in [-1.0f32, 1.0] {
                self.rod((s * (w * 0.5 + 0.25), 0.0, z * 0.95), (s * w * 0.5, h, 0.0), 0.055);
            }
            self.rod((s * (w * 0.5 + 0.12), h * 0.5, -0.47), (s * (w * 0.5 + 0.12), h * 0.5, 0.47), 0.035);
        }
        self.rod((-w * 0.5 - 0.1, h, 0.0), (w * 0.5 + 0.1, h, 0.0), 0.06);
    }

    fn pole(&mut self, h: f32) {
        self.disc((0.0, 0.0), 0.034, 0.0, h);
    }

    fn plinth(&mut self, w: f32, h: f32) {
        for (lo, hi, k) in [(0.0, 0.14, 1.3), (0.14, 0.2, 1.14), (0.2, h - 0.1, 1.0), (h - 0.1, h, 1.16)] {
            self.block((0.0, (lo + hi) * 0.5, 0.0), (w * k, hi - lo, w * k));
        }
    }

    fn underground(&mut self, x: f32) {
        self.block((x, 0.63, 0.0), (0.68, 1.3, 0.62));
        self.block((x, 1.35, 0.0), (0.68, 0.22, 0.5));
        self.block((x, 1.44, 0.0), (0.68, 0.16, 0.3));
    }

    fn bench(&mut self, l: Land) {
        let (seat, back, legs): (P, &[(f32, f32)], &[f32]) = match l {
            Land::Fr => ((2.2, 0.46, 0.64), &[(0.6, 0.0), (0.77, 0.0)], &[-0.95, 0.95]),
            Land::Us => ((1.66, 0.44, 0.4), &[(0.52, -0.16), (0.62, -0.2), (0.72, -0.23), (0.82, -0.27)], &[-0.8, 0.0, 0.8]),
            Land::De | Land::Nl => ((1.8, 0.44, 0.46), &[(0.58, -0.22), (0.72, -0.25), (0.86, -0.28)], &[-0.62, 0.62]),
            Land::Gb => ((1.6, 0.45, 0.46), &[(0.54, -0.18), (0.64, -0.2), (0.74, -0.23), (0.84, -0.26)], &[-0.66, 0.66]),
        };
        self.block((0.0, seat.1, 0.02), (seat.0, 0.06, seat.2));
        for &(y, z) in back {
            self.block((0.0, y, z), (seat.0, 0.12, 0.07));
        }
        for &x in legs {
            match l {
                Land::De | Land::Nl => self.block((x, 0.21, 0.0), (0.14, 0.42, 0.44)),
                _ => {
                    for z in [-0.22, 0.21] {
                        self.block((x, 0.21, z), (0.06, 0.42, 0.13));
                    }
                }
            }
            if matches!(l, Land::Gb | Land::Us) && x != 0.0 {
                self.block((x, 0.65, 0.05), (0.05, 0.08, 0.52));
                self.block((x, 0.53, 0.26), (0.05, 0.22, 0.1));
            }
        }
    }

    pub fn fixture(&mut self, kind: F, detail: Option<&FixtureDetail>, country: &str, seed: u32) {
        let l = land(country);
        let us = l == Land::Us;
        let key = model_key(detail);
        let height = |usual: f32| detail.and_then(|d| d.height_m).unwrap_or(usual);
        match kind {
            F::StreetLight => {
                let tall = height(if us { 7.0 } else { 6.0 }).clamp(2.0, 20.0);
                if key.starts_with("gas") || l == Land::Gb && tall < 4.6 {
                    let h = if key.starts_with("gas") { tall.min(4.2) } else { tall };
                    self.drum((0.0, 0.0), &[(0.17, 0.0, 0.14), (0.13, 0.0, 0.76), (0.06, 0.7, h - 0.7), (0.2, h - 0.68, h)]);
                } else if tall < 4.6 {
                    self.drum((0.0, 0.0), &[(0.09, 0.0, 0.92), (0.05, 0.9, tall - 0.45), (0.2, tall - 0.45, tall)]);
                } else {
                    let reach = if us { 1.5 } else { 0.75 };
                    self.drum((0.0, 0.0), &[(0.2, 0.0, 0.04), (0.13, 0.0, 0.66), (0.09, 0.6, 0.8), (0.055, 0.8, tall)]);
                    self.rod((0.12, tall, 0.0), (reach + 0.5, tall + reach * 0.16, 0.0), 0.06);
                }
            }
            F::Hydrant => match l {
                Land::Us => {
                    self.drum((0.0, 0.0), &[(0.17, 0.0, 0.05), (0.115, 0.0, 0.7), (0.14, 0.55, 0.6), (0.04, 0.7, 0.79)]);
                    self.block((0.0, 0.43, 0.0), (0.4, 0.12, 0.1));
                    self.block((0.0, 0.43, 0.11), (0.16, 0.16, 0.2));
                }
                Land::Fr => {
                    self.drum((0.0, 0.0), &[(0.16, 0.0, 0.06), (0.13, 0.0, 0.8), (0.17, 0.79, 0.92), (0.1, 0.9, 1.0)]);
                    self.block((0.0, 0.5, 0.06), (0.4, 0.14, 0.32));
                }
                _ => {
                    self.block((0.0, 0.4, 0.0), (0.12, 0.8, 0.1));
                    self.block((0.0, 0.7, 0.05), (0.29, 0.32, 0.03));
                }
            },
            F::StopSign => self.pole(2.7),
            F::GiveWay => self.pole(2.55),
            F::SpeedLimit | F::SpeedZone => self.pole(height(2.3).clamp(1.2, 4.0) + if us || kind == F::SpeedZone { 0.5 } else { 0.35 }),
            F::Crossing if l == Land::Gb => self.disc((0.0, 0.0), 0.055, 0.0, 3.3),
            F::Crossing | F::TrafficSign => self.pole(2.6),
            F::StreetNameSign if l == Land::Gb => {
                let w = detail.and_then(|d| d.text.as_deref()).map_or(0.7, |t| (0.32 + 0.075 * t.chars().count() as f32).clamp(0.7, 1.8));
                for x in [-0.4, 0.4] {
                    self.block((x * w, 0.4, -0.02), (0.06, 0.8, 0.06));
                }
                self.block((0.0, 0.72, 0.02), (w, 0.24, 0.03));
            }
            F::StreetNameSign => self.pole(2.5),
            F::Pole => self.pole(height(5.0).clamp(1.5, 12.0)),
            F::UtilityPole => self.disc((0.0, 0.0), 0.15, 0.0, height(9.0).clamp(3.0, 25.0)),
            F::TrafficSignals => {
                self.drum((0.0, 0.0), &[(0.16, 0.0, 0.14), (0.1, 0.0, 0.4), (if us { 0.08 } else { 0.06 }, 0.4, if us { 5.6 } else { 3.5 })]);
                self.block((0.0, 2.75, 0.22), (0.34, 1.02, 0.24));
                self.block((-0.2, 2.2, 0.0), (0.18, 0.5, 0.2));
                self.block((0.0, 1.1, 0.12), (0.13, 0.22, 0.11));
            }
            F::Bollard => self.drum((0.0, 0.0), match l {
                Land::Us => &[(0.085, 0.0, 1.02)],
                Land::Gb => &[(0.13, 0.0, 0.14), (0.1, 0.0, 0.98)],
                Land::Fr => &[(0.05, 0.0, 1.0), (0.075, 0.98, 1.14)],
                _ => &[(0.055, 0.0, 0.98)],
            }),
            F::Gate if key == "kissinggate" => {
                let hoop: Vec<(f32, f32)> = (0..=8).map(|i| { let a = TAU * 0.5 * i as f32 / 8.0; (a.cos() * 0.75, -a.sin() * 0.75) }).collect();
                for y in [0.2, 0.55, 0.9, 1.2] {
                    for p in hoop.windows(2) {
                        self.rod((p[0].0, y, p[0].1), (p[1].0, y, p[1].1), 0.02);
                    }
                }
                for &(x, z) in hoop.iter().step_by(4) {
                    self.rod((x, 0.0, z), (x, 1.2, z), 0.028);
                }
                for y in [0.2, 0.45, 0.7, 0.95, 1.18] {
                    self.block((0.0, y, -0.16), (0.03, 0.09, 1.0));
                }
                self.block((0.0, 0.67, 0.34), (0.09, 1.35, 0.09));
                self.block((0.0, 0.62, -0.64), (0.09, 1.24, 0.09));
                for x in [-0.95, 0.95] {
                    self.block((x, 0.66, 0.0), (0.11, 1.32, 0.11));
                }
            }
            F::Gate => {
                let w = detail.and_then(|d| d.size).map(|s| s.x).filter(|&w| w > 0.6).unwrap_or(if l == Land::Gb { 3.0 } else { 2.4 });
                for x in [-1.0f32, 1.0] {
                    self.block((x * (w * 0.5 + 0.1), 0.68, 0.0), (0.16, 1.36, 0.16));
                    self.block((x * (w * 0.5 - 0.06), 0.63, 0.0), (0.08, 1.1, 0.07));
                }
                for y in [0.18, 0.38, 0.6, 0.84, 1.1] {
                    self.block((0.0, y, 0.0), (w - 0.06, 0.08, 0.04));
                }
            }
            F::LiftGate => {
                let w = detail.and_then(|d| d.size).map(|s| s.x).filter(|&w| w > 1.2).unwrap_or(4.0);
                self.block((0.0, 0.58, 0.0), (0.4, 1.16, 0.32));
                self.block((w * 0.5 - 0.1, 0.92, 0.2), (w, 0.11, 0.06));
                self.block((w, 0.45, 0.2), (0.08, 0.9, 0.08));
            }
            F::CycleBarrier => {
                let w = detail.and_then(|d| d.size).map(|s| s.x).filter(|&w| w > 1.0).unwrap_or(2.4);
                let hw = (w * 0.5).min(1.6);
                for (x, z) in [(-hw * 0.5, -0.75f32), (hw * 0.5, 0.75)] {
                    self.hoop((x, z), hw, 1.05, 0.026);
                    self.rod((x - hw * 0.5, 0.55, z), (x + hw * 0.5, 0.55, z), 0.022);
                }
            }
            F::BusStop | F::TramStop => {
                match l {
                    Land::Fr => self.block((0.0, 1.3, 0.0), (0.36, 2.6, 0.1)),
                    Land::Nl => self.disc((0.0, 0.0), 0.045, 0.0, 2.8),
                    Land::De => self.pole(2.75),
                    _ => self.pole(2.9),
                }
                if !us {
                    self.block((0.0, 1.4, 0.06), (0.34, 0.5, 0.06));
                }
            }
            F::Shelter => {
                let (w, d, h) = (3.6f32, 1.4f32, 2.35f32);
                let half = (w - 0.1) * 0.5;
                for x in [-half, half] {
                    self.block((x, h * 0.5, d * 0.32), (0.06, h, 0.06));
                }
                for x in [-half, 0.0, half] {
                    self.block((x, h * 0.5, -d * 0.5), (0.08, h, 0.08));
                }
                for s in [-0.5f32, 0.5] {
                    self.block((s * half, 1.28, -d * 0.5), (w * 0.46, 1.9, 0.04));
                }
                self.block((0.0, 0.28, -d * 0.5), (w, 0.06, 0.05));
                self.block((-half, 1.28, -0.1), (0.04, 1.9, 1.0));
                self.block((half, 1.28, -0.1), (0.14, 1.9, 1.1));
                self.block((0.0, h + 0.05, 0.05), (w + 0.3, 0.12, d + 0.4));
                self.block((-0.3, 0.5, -d * 0.5 + 0.28), (w * 0.6, 0.05, 0.34));
                for x in [-0.9, 0.3] {
                    self.rod((x, 0.0, -d * 0.5 + 0.28), (x, 0.5, -d * 0.5 + 0.28), 0.025);
                }
            }
            F::Bench => self.bench(l),
            F::PicnicTable => {
                self.block((0.0, 0.74, 0.0), (1.8, 0.06, 0.74));
                for s in [-1.0f32, 1.0] {
                    self.block((0.0, 0.45, s * 0.73), (1.8, 0.05, 0.28));
                    for x in [-0.62, 0.62] {
                        self.rod((x + 0.04, 0.0, s * 0.68), (x + 0.04, 0.72, s * 0.27), 0.05);
                    }
                }
                for x in [-0.62, 0.62] {
                    self.block((x, 0.4, 0.0), (0.05, 0.1, 1.56));
                }
            }
            F::WasteBin if key == "container" => self.underground(0.0),
            F::WasteBin => match l {
                Land::Gb => self.drum((0.0, 0.0), &[(0.27, 0.0, 1.2), (0.2, 1.2, 1.32)]),
                Land::Us => self.drum((0.0, 0.0), &[(0.27, 0.0, 0.5), (0.3, 0.45, 0.88), (0.33, 0.87, 0.94), (0.22, 0.93, 1.06)]),
                Land::De => {
                    self.pole(1.25);
                    self.block((0.0, 0.8, 0.2), (0.4, 0.74, 0.31));
                }
                Land::Nl => self.block((0.0, 0.62, 0.0), (0.46, 1.26, 0.46)),
                Land::Fr => {
                    self.rod((0.0, 0.0, -0.22), (0.0, 1.2, -0.22), 0.035);
                    self.drum((0.0, 0.0), &[(0.21, 0.22, 0.6), (0.24, 0.6, 1.04), (0.27, 1.18, 1.26)]);
                }
            },
            F::Recycling => {
                let (n, gap) = match l { Land::Us => (2, 0.8), Land::Fr => (2, 1.5), Land::Nl => (3, 1.9), _ => (3, 1.5) };
                for i in 0..n {
                    let x = (i as f32 - (n - 1) as f32 * 0.5) * gap;
                    match l {
                        Land::Nl => self.underground(x),
                        Land::Us => self.wheelie(x, 1.08),
                        _ => self.drum((x, 0.0), &[(0.56, 0.0, 0.12), (0.63, 0.1, 0.48), (0.67, 0.4, 1.0), (0.6, 0.95, 1.25), (0.48, 1.2, 1.45), (0.28, 1.4, 1.63)]),
                    }
                }
            }
            F::PostBox => match l {
                Land::Gb => self.drum((0.0, 0.0), &[(0.275, 0.0, 0.21), (0.255, 0.2, 1.3), (0.295, 1.29, 1.41), (0.2, 1.4, 1.5)]),
                Land::De => {
                    self.block((0.0, 0.5, -0.04), (0.09, 1.0, 0.09));
                    self.block((0.0, 1.26, 0.01), (0.48, 0.58, 0.32));
                }
                Land::Nl => {
                    self.block((0.0, 0.28, 0.0), (0.2, 0.56, 0.2));
                    self.block((0.0, 0.98, 0.0), (0.82, 0.86, 0.44));
                }
                Land::Fr => {
                    self.block((0.0, 0.3, 0.0), (0.12, 0.6, 0.12));
                    self.block((0.0, 1.02, 0.0), (0.6, 0.88, 0.36));
                }
                Land::Us => {
                    for (x, z) in [(-0.2, -0.2), (0.2, -0.2), (0.2, 0.2), (-0.2, 0.2)] {
                        self.block((x, 0.1, z), (0.06, 0.2, 0.06));
                    }
                    self.block((0.0, 0.69, 0.0), (0.52, 1.0, 0.52));
                    self.block((0.0, 1.24, 0.0), (0.52, 0.14, 0.45));
                    self.block((0.0, 1.35, 0.0), (0.52, 0.12, 0.3));
                }
            },
            F::PhoneBox => match l {
                Land::Us => {
                    self.block((0.0, 0.6, 0.0), (0.16, 1.2, 0.12));
                    self.block((0.0, 1.5, -0.08), (0.72, 0.82, 0.2));
                    for s in [-0.36, 0.36] {
                        self.block((s, 1.5, 0.08), (0.04, 0.8, 0.4));
                    }
                    self.block((0.0, 1.92, 0.08), (0.76, 0.18, 0.44));
                }
                Land::Gb => {
                    self.block((0.0, 1.15, 0.0), (0.9, 2.3, 0.9));
                    self.block((0.0, 2.4, 0.0), (0.7, 0.24, 0.7));
                }
                _ => {
                    self.block((0.0, 1.1, 0.0), (0.94, 2.2, 0.94));
                    self.block((0.0, 2.28, 0.0), (1.02, 0.26, 1.02));
                }
            },
            F::CycleStand if key == "locker" => self.block((0.0, 0.65, 0.01), (3.26, 1.3, 1.98)),
            F::CycleStand => {
                let bike = |g: &mut Self, z: f32| {
                    g.block((0.06, 0.35, z), (1.7, 0.66, 0.05));
                    g.block((0.06, 0.75, z), (0.9, 0.5, 0.06));
                    g.block((0.36, 1.0, z), (0.1, 0.06, 0.5));
                };
                if us {
                    let wave = |j: i32| { let t = j as f32 / 10.0; (t * 1.8 - 0.9, 0.45 - 0.4 * (t * TAU * 2.5).cos(), 0.0) };
                    for j in 0..10 {
                        self.rod(wave(j), wave(j + 1), 0.03);
                    }
                    self.rod((0.9, 0.0, 0.0), (0.9, 0.86, 0.0), 0.03);
                    return bike(self, 0.14);
                }
                let row = |i: u32| (i as f32 - 1.5) * 0.9;
                for i in 0..4 {
                    self.hoop((0.0, row(i)), 0.78, 0.82, 0.026);
                    self.rod((-0.38, 0.4, row(i)), (0.38, 0.4, row(i)), 0.014);
                }
                (0..2 + seed % 2).for_each(|i| bike(self, row(i) + 0.14));
            }
            F::ChargingPoint => {
                self.block((0.0, 0.775, 0.0), (0.38, 1.55, 0.28));
                self.block((0.17, 0.55, 0.16), (0.2, 0.7, 0.2));
            }
            F::TicketMachine => {
                self.block((0.0, 0.75, 0.0), (0.34, 1.5, 0.28));
                self.block((0.0, 1.75, 0.02), (0.32, 0.5, 0.08));
            }
            F::VendingMachine if l == Land::De => {
                for x in [-0.24, 0.24] {
                    self.block((x, 0.75, -0.06), (0.06, 1.5, 0.06));
                }
                self.block((0.0, 1.22, 0.06), (0.78, 0.86, 0.24));
            }
            F::ParkingMeter => {
                self.disc((0.0, 0.0), 0.034, 0.0, 1.1);
                self.block((0.0, 1.24, 0.0), (0.17, 0.34, 0.14));
            }
            F::DrinkingFountain => self.drum((0.0, 0.0), &[(0.24, 0.0, 0.08), (0.15, 0.0, 0.74), (0.3, 0.76, 0.85), (0.32, 0.83, 0.92)]),
            F::Fountain => {
                let at = |i: i32| { let a = TAU * i as f32 / 20.0; self.at(1.98 * a.cos(), 1.98 * a.sin()) };
                let rim: Vec<Form> = (0..20).map(|i| Form::wall(at(i), at(i + 1), 0.17)).collect();
                for form in rim {
                    self.put(form, 0.0, 0.54, 34.0);
                }
                self.drum((0.0, 0.0), &[(2.2, 0.0, 0.14), (0.42, 0.0, 0.52), (0.2, 0.5, 1.2), (0.5, 1.16, 1.26), (0.9, 1.26, 1.42), (0.14, 1.4, 1.9), (0.45, 1.9, 2.02), (0.09, 2.0, 2.34)]);
            }
            F::Artwork => {
                self.plinth(0.9, 0.6);
                self.drum((0.0, 0.0), if seed & 1 == 0 { &[(0.5, 0.66, 2.1)] } else { &[(0.45, 0.6, 1.5), (0.3, 1.5, 2.2), (0.2, 2.2, 2.66)] });
            }
            F::Memorial if key == "stolperstein" => {}
            F::Memorial if matches!(key.as_str(), "warmemorial" | "cross") => {
                for (i, s) in [2.2f32, 1.6, 1.1].into_iter().enumerate() {
                    self.block((0.0, 0.11 + i as f32 * 0.22, 0.0), (s, 0.22, s));
                }
                for (w, y, h) in [(0.7, 1.16, 1.0), (0.36, 2.2, 1.1), (0.29, 3.4, 1.4)] {
                    self.block((0.0, y, 0.0), (w, h, w));
                }
                self.block((0.0, 3.4, 0.0), (1.1, 0.28, 0.26));
            }
            F::Memorial => {
                self.plinth(0.7, 1.2);
                self.drum((0.0, 0.0), &[(0.24, 1.2, 1.6), (0.14, 1.5, 1.97)]);
            }
            F::Flagpole => self.drum((0.0, 0.0), &[(0.16, 0.0, 0.1), (0.06, 0.0, height(8.0).clamp(4.0, 20.0))]),
            F::InformationBoard if matches!(key.as_str(), "guidepost" | "wegwijzer") => self.block((0.0, 1.2, 0.0), (0.11, 2.4, 0.11)),
            F::InformationBoard => {
                for x in [-0.68, 0.68] {
                    self.block((x, 1.05, 0.0), (0.12, 2.1, 0.12));
                }
                self.block((0.0, 1.4, 0.0), (1.3, 0.96, 0.08));
                self.block((0.0, 2.16, 0.0), (1.8, 0.12, 0.6));
            }
            F::Cabinet => {
                let (w, h, d) = cabinet_size(l);
                self.block((0.0, h * 0.5 + 0.03, 0.0), (w + 0.06, h + 0.12, d + 0.06));
            }
            F::Transformer if us => {
                self.block((0.0, 0.06, 0.0), (1.7, 0.14, 1.6));
                self.block((0.0, 0.66, -0.25), (1.4, 1.14, 0.9));
                self.block((0.0, 0.58, 0.4), (1.4, 1.0, 0.48));
            }
            F::Transformer => {
                self.block((0.0, 0.08, 0.0), (2.7, 0.18, 2.3));
                self.block((0.0, 1.12, 0.0), (2.5, 2.1, 2.14));
                self.block((0.0, 2.22, 0.0), (2.8, 0.14, 2.4));
            }
            F::Mast => {
                self.drum((0.0, 0.0), &[(0.5, 0.0, 0.07), (0.31, 0.0, 6.0), (0.22, 6.0, height(18.0).clamp(6.0, 40.0))]);
                self.block((1.1, 0.8, 0.0), (0.9, 1.6, 0.7));
            }
            F::Camera => self.drum((0.0, 0.0), &[(0.12, 0.0, 0.82), (0.06, 0.8, 4.6)]),
            F::Defibrillator => {
                self.block((0.0, 0.85, -0.12), (0.1, 1.7, 0.08));
                self.block((0.0, 1.38, 0.0), (0.44, 0.5, 0.22));
                self.block((0.0, 1.77, -0.06), (0.44, 0.26, 0.04));
            }
            F::Planter if seed & 1 == 0 => self.drum((0.0, 0.0), &[(0.45, 0.0, 0.25), (0.54, 0.2, 0.5), (0.62, 0.48, 0.6)]),
            F::Toilets => {
                let (w, d, h) = (3.4, 2.4, 2.7);
                self.block((0.0, 0.05, 0.0), (w + 0.2, 0.12, d + 0.2));
                self.block((0.0, h * 0.5 + 0.1, 0.02), (w, h, d + 0.06));
                self.block((0.0, h + 0.17, 0.0), (w + 0.5, 0.14, d + 0.5));
            }
            F::PlayEquipment | F::FitnessEquipment => self.play(&key, kind == F::FitnessEquipment, seed),
            _ => {
                if let Some((w, d, h)) = super::fixture_size(kind, detail) {
                    self.block((0.0, h * 0.5, 0.0), (w, h, d));
                }
            }
        }
    }
}
