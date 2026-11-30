use bevy::prelude::*;

use super::shape::*;

pub const HIPS: usize = 0;
pub const SPINE: usize = 1;
pub const CHEST: usize = 2;
pub const NECK: usize = 3;
pub const HEAD: usize = 4;
pub const CLAV: usize = 0;
pub const UPPER: usize = 1;
pub const FORE: usize = 2;
pub const HAND: usize = 3;
pub const FINGERS: usize = 4;
pub const TIPS: usize = 5;
pub const THIGH: usize = 6;
pub const SHIN: usize = 7;
pub const FOOT: usize = 8;
pub const TOES: usize = 9;
pub const JOINTS: usize = 25;

pub const TORSO: usize = 0;
pub const THROAT: usize = 1;
pub const ARMS: usize = 2;
pub const LEGS: usize = 4;

pub fn joint(side: usize, part: usize) -> usize {
    5 + side * 10 + part
}

pub fn sign(side: usize) -> f32 {
    side as f32 * 2.0 - 1.0
}

pub fn parent(j: usize) -> Option<usize> {
    match j {
        HIPS => None,
        SPINE..=HEAD => Some(j - 1),
        _ => {
            let (side, part) = ((j - 5) / 10, (j - 5) % 10);
            Some(match part {
                CLAV => CHEST,
                THIGH => HIPS,
                _ => joint(side, part - 1),
            })
        }
    }
}

pub const ARM_SPREAD: f32 = 0.56;
pub const FRONT: Vec3 = Vec3::NEG_Z;

#[derive(Clone)]
pub struct Build {
    pub height: f32,
    pub age: f32,
    pub female: f32,
    pub fat: f32,
    pub heads: f32,
}

#[derive(Clone)]
pub struct Body {
    pub h: f32,
    pub hh: f32,
    pub child: f32,
    pub female: f32,
    pub fat: f32,
    pub f: Field,
    pub at: [Vec3; JOINTS],
    pub elbow: f32,
    pub wrist: f32,
    pub knee: f32,
    pub ankle: f32,
    ys: [(f32, f32); 9],
}

fn table(x: f32, pts: &[(f32, f32)]) -> f32 {
    let i = pts.iter().rposition(|p| p.0 <= x).unwrap_or(0).min(pts.len() - 2);
    let (a, b) = (pts[i], pts[i + 1]);
    mix(a.1, b.1, (x - a.0) / (b.0 - a.0))
}

pub fn heads(age: f32) -> f32 {
    table(age.min(18.0), &[(1.0, 4.2), (3.0, 4.8), (5.0, 5.25), (8.0, 5.85), (11.0, 6.35), (14.0, 6.6), (18.0, 6.85)])
}

impl Body {
    pub fn new(b: &Build) -> Body {
        let h = b.height;
        let hh = h / b.heads;
        let child = ((15.0 - b.age) / 12.0).clamp(0.0, 1.0);
        let grown = ramp(11.0, 17.0, b.age);
        let female = b.female * grown;
        let (fat, f) = (b.fat, b.fat.max(0.0));
        let chin = 1.0 - 1.0 / b.heads;
        let crotch = mix(0.47, 0.4, child);
        let shoulder = chin - mix(0.061, 0.05, child);
        let ys = [(0.0, 0.0), (0.045, 0.045), (0.285, crotch * 0.607), (0.47, crotch), (0.515, crotch + 0.045), (0.606, mix(crotch, shoulder, 0.4)), (0.806, shoulder), (0.845, chin - 0.022), (1.0, 1.0)];
        let yy = |y: f32| table(y, &ys);
        let sex = |m: f32, w: f32| mix(m, w, female);
        let tummy = f * 0.042 + child * 0.008;
        let torso: Vec<(f32, [f32; 6])> = [
            (0.45, 0.07, 0.07, 0.05, 0.055, 0.0, 2.0),
            (0.47, 0.087, 0.09, 0.062, 0.068, 0.0, 2.2),
            (0.50, 0.097, 0.102, 0.063, 0.075, 0.0, 2.3),
            (0.53, 0.098, 0.105, 0.063, 0.072, 0.0, 2.4),
            (0.565, 0.092, 0.097, 0.062, 0.06, 0.002, 2.4),
            (0.605, 0.086, 0.081, 0.062, 0.051, 0.004, 2.4),
            (0.65, 0.09, 0.079, 0.064, 0.055, 0.003, 2.4),
            (0.70, 0.097, 0.086, 0.067, 0.062, 0.001, 2.5),
            (0.735, 0.098, 0.085, 0.069, 0.065, -0.001, 2.5),
            (0.77, 0.1, 0.085, 0.063, 0.065, -0.004, 2.5),
            (0.795, 0.098, 0.081, 0.052, 0.06, -0.008, 2.4),
            (0.812, 0.089, 0.071, 0.041, 0.052, -0.01, 2.2),
            (0.826, 0.074, 0.062, 0.034, 0.045, -0.01, 2.0),
            (0.84, 0.05, 0.043, 0.031, 0.038, -0.009, 2.0),
            (0.852, 0.036, 0.031, 0.028, 0.032, -0.008, 2.0),
        ]
        .map(|(y, m, w, front, back, z, n)| {
            let belly = bump(0.595, 0.065, y);
            let (hip, chest) = (bump(0.52, 0.05, y), bump(0.75, 0.06, y));
            let side = sex(m, w) + fat * (0.026 * belly + 0.016 * hip + 0.012 * chest) + child * 0.004 * belly - (1.0 - grown) * 0.006 * chest;
            (yy(y), [side, front + tummy * belly + fat * (0.01 * chest + 0.012 * hip) - female * 0.004 * belly, back + fat * (0.012 * belly + 0.012 * hip + 0.012 * chest), 0.0, z, n])
        })
        .to_vec();
        let mut field = Field::default();
        let k = 0.035 * h;
        field.tubes.push(Tube::new(Vec3::ZERO, Vec3::Y * h, FRONT, k, h, &torso));
        let thick = mix(0.0302, 0.0238, female) + f * 0.007 - child * 0.005;
        let nape = Vec3::new(0.0, yy(0.82) * h, 0.0105 * h);
        let skull = Vec3::new(0.0, h - 0.6 * hh, -0.002 * h);
        field.tubes.push(Tube::new(nape, skull, FRONT, 0.02 * h, h, &[(0.0, [thick * 1.1, thick, thick * 1.1, 0.0, 0.0, 2.0]), (0.35, [thick, thick, thick * 1.05, 0.0, 0.0, 2.0]), (0.7, [thick * 0.96, thick * 0.98, thick, 0.0, 0.0, 2.0]), (1.0, [thick * 0.96, thick, thick, 0.0, 0.0, 2.0])]));
        let mut at = [Vec3::ZERO; JOINTS];
        at[HIPS] = Vec3::new(0.0, yy(0.53), 0.0);
        at[SPINE] = Vec3::new(0.0, yy(0.575), 0.006);
        at[CHEST] = Vec3::new(0.0, yy(0.665), 0.01);
        at[NECK] = Vec3::new(0.0, yy(0.838), 0.0105);
        at[HEAD] = Vec3::new(0.0, 1.0 - 0.8 * hh / h, 0.004);
        let reach = mix(1.0, 0.93, child);
        let (elbow, wrist) = (0.172 * reach, 0.318 * reach);
        let stout = 1.0 + 0.24 * f + 0.1 * fat.min(0.0) - 0.1 * female + 0.05 * child;
        let (knee, ankle) = (yy(0.515) - yy(0.285), yy(0.515) - yy(0.047));
        let legy = |t: f32| if t < 0.23 { t / 0.23 * knee } else { knee + (t - 0.23) / 0.238 * (ankle - knee) };
        for s in 0..2 {
            let sg = sign(s);
            let root = Vec3::new(sg * (sex(0.094, 0.0825) - 0.004 * (1.0 - grown) + 0.004 * f), yy(0.797), 0.008);
            let dir = Vec3::new(sg * ARM_SPREAD.sin(), -ARM_SPREAD.cos(), 0.0);
            at[joint(s, CLAV)] = Vec3::new(sg * 0.018, yy(0.806), 0.0);
            at[joint(s, UPPER)] = root;
            at[joint(s, FORE)] = root + dir * elbow;
            at[joint(s, HAND)] = root + dir * wrist;
            at[joint(s, FINGERS)] = root + dir * (wrist + 0.053 * reach);
            at[joint(s, TIPS)] = root + dir * (wrist + 0.078 * reach);
            let arm = [
                (-0.045, 0.012, 0.02, 0.02, 2.0, 1.0),
                (-0.015, 0.0225, 0.03, 0.031, 2.0, 1.0),
                (0.02, 0.0295, 0.0345, 0.0355, 2.0, 1.0),
                (0.06, 0.031, 0.034, 0.034, 2.0, 1.0),
                (0.1, 0.0275, 0.032, 0.0315, 2.0, 1.0),
                (0.14, 0.0245, 0.028, 0.028, 2.0, 1.0),
                (0.172, 0.0235, 0.025, 0.0255, 2.0, 1.0),
                (0.2, 0.0255, 0.0265, 0.0255, 2.0, 1.0),
                (0.235, 0.023, 0.025, 0.0235, 2.0, 1.0),
                (0.28, 0.017, 0.02, 0.0185, 2.0, 0.7),
                (0.312, 0.0135, 0.0168, 0.0162, 2.2, 0.4),
                (0.325, 0.0125, 0.0175, 0.0168, 2.3, 0.2),
                (0.34, 0.0125, 0.021, 0.019, 2.5, 0.0),
                (0.36, 0.0118, 0.0235, 0.0215, 2.7, 0.0),
                (0.372, 0.0105, 0.0235, 0.0215, 2.7, 0.0),
                (0.38, 0.006, 0.02, 0.018, 2.5, 0.0),
            ]
            .map(|(t, side, front, back, n, flesh): (f32, f32, f32, f32, f32, f32)| {
                let g = mix(1.0 - 0.08 * female, stout * 0.94, flesh);
                (t * reach, [side * g, front * g, back * g, 0.0, 0.0, n])
            });
            field.tubes.push(Tube { apart: true, ..Tube::new(root * h, (root + dir) * h, FRONT, k, h, &arm) });
        }
        for s in 0..2 {
            let sg = sign(s);
            let hip = Vec3::new(sg * sex(0.052, 0.054), yy(0.515), 0.002);
            let foot = Vec3::new(sg * sex(0.05, 0.047), yy(0.047), 0.006);
            let dir = (foot - hip).normalize();
            at[joint(s, THIGH)] = hip;
            at[joint(s, SHIN)] = hip + dir * knee;
            at[joint(s, FOOT)] = foot;
            at[joint(s, TOES)] = Vec3::new(foot.x, 0.016, foot.z - 0.076);
            let leg = [
                (0.0, 0.05, 0.05, 0.052, 0.0, 1.0),
                (0.045, 0.052, 0.052, 0.054, 0.0, 1.0),
                (0.095, 0.0485, 0.0505, 0.05, 0.0, 1.0),
                (0.145, 0.0435, 0.0465, 0.0435, 0.0, 1.0),
                (0.185, 0.0385, 0.0395, 0.0375, 0.0, 0.8),
                (0.215, 0.0335, 0.0348, 0.0325, 0.001, 0.5),
                (0.23, 0.0325, 0.0335, 0.0325, 0.001, 0.4),
                (0.255, 0.0302, 0.0285, 0.034, 0.0, 0.5),
                (0.285, 0.0322, 0.027, 0.0385, -0.002, 0.8),
                (0.315, 0.0305, 0.0265, 0.035, -0.003, 0.8),
                (0.365, 0.0235, 0.021, 0.0262, -0.002, 0.6),
                (0.415, 0.0178, 0.0175, 0.0205, 0.0, 0.3),
                (0.455, 0.0182, 0.0195, 0.022, 0.0, 0.2),
                (0.468, 0.0182, 0.02, 0.023, 0.0, 0.2),
            ]
            .map(|(t, side, front, back, z, flesh): (f32, f32, f32, f32, f32, f32)| {
                let g = 1.0 + (0.26 * f + 0.12 * fat.min(0.0) + 0.05 * female * ramp(0.2, 0.0, t) + 0.04 * child) * flesh;
                (legy(t), [side * g, front * g, back * g, 0.0, z, 2.0])
            });
            field.tubes.push(Tube { apart: true, ..Tube::new(hip * h, (hip + dir) * h, FRONT, k, h, &leg) });
            let seat = mix(0.04, 0.046, female) + 0.006 * f;
            field.blobs.push(Blob::at(Vec3::new(sg * 0.044, yy(0.5), 0.045) * h, Vec3::new(seat, 0.046, 0.038 + 0.008 * f) * h, 0.04 * h));
            if female > 0.1 {
                let cup = female * (0.8 + 0.5 * f);
                field.blobs.push(Blob::at(Vec3::new(sg * 0.044, yy(0.728), -0.055) * h, Vec3::new(0.037, 0.039, 0.033) * h * cup.sqrt(), 0.03 * h));
            }
        }
        Body { h, hh, child, female, fat, f: field, at: at.map(|p| p * h), elbow, wrist, knee, ankle, ys }
    }

    pub fn y(&self, adult: f32) -> f32 {
        table(adult, &self.ys)
    }

    pub fn worn(&self, ease: &dyn Fn(usize, f32, Cut) -> Cut, swell: f32) -> Field {
        Field {
            tubes: self.f.tubes.iter().enumerate().map(|(i, t)| t.eased(|at, c| ease(i, at, c))).collect(),
            blobs: self.f.blobs.iter().map(|b| Blob { r: b.r + swell, ..*b }).collect(),
        }
    }

    pub fn bond(&self, p: Vec3, own: usize) -> Bond {
        let mut sum = [0.0f32; JOINTS];
        let soft = 0.02 * self.h;
        let mut add = |j: usize, w: f32| sum[j] += w;
        for (i, tube) in self.f.tubes.iter().enumerate() {
            let t = tube.along(p);
            if own >= ARMS && i >= ARMS && i != own {
                continue;
            }
            let mut w = (soft / (tube.dist(p).max(0.0) + soft)).powi(4);
            if own >= LEGS && i < ARMS {
                w *= ramp(0.12, 0.0, self.f.tubes[own].along(p));
            } else if i == TORSO {
                for arm in &self.f.tubes[ARMS..LEGS] {
                    w *= mix(1.0, ramp(0.08, 0.01, arm.along(p)), ramp(0.016, 0.0, arm.dist(p) / self.h));
                }
                let hip = &self.f.tubes[LEGS + (p.x > 0.0) as usize];
                w *= mix(1.0, ramp(0.12, 0.0, hip.along(p)), ramp(0.02, 0.0, hip.dist(p) / self.h));
            }
            if own == TORSO && i >= LEGS {
                w *= ramp(0.0, 0.012, (p.x * sign(i - LEGS)) / self.h);
            }
            match i {
                TORSO => {
                    let (a, b, c) = (ramp(-0.035, 0.035, t - self.y(0.575)), ramp(-0.04, 0.04, t - self.y(0.665)), ramp(-0.012, 0.018, t - self.y(0.84)));
                    add(HIPS, w * (1.0 - a));
                    add(SPINE, w * a * (1.0 - b));
                    add(CHEST, w * b * (1.0 - c));
                    add(NECK, w * c);
                }
                THROAT => {
                    let (a, b) = (ramp(-0.1, 0.25, t), ramp(0.35, 0.75, t));
                    add(CHEST, w * (1.0 - a));
                    add(NECK, w * a * (1.0 - b));
                    add(HEAD, w * b);
                }
                _ if i < LEGS => {
                    let s = i - ARMS;
                    let (a, b, c) = (ramp(-0.04, 0.03, t), ramp(-0.028, 0.028, t - self.elbow), ramp(-0.014, 0.012, t - self.wrist));
                    add(joint(s, CLAV), w * (1.0 - a));
                    add(joint(s, UPPER), w * a * (1.0 - b));
                    add(joint(s, FORE), w * a * b * (1.0 - c));
                    add(joint(s, HAND), w * c);
                }
                _ => {
                    let s = i - LEGS;
                    let inner = ramp(0.02, -0.03, (p.x - tube.centre(t).x) * sign(s) / self.h);
                    let (a, b, c) = (ramp(-0.04, 0.05, t - 0.045 * inner), ramp(-0.034, 0.034, t - self.knee), ramp(-0.018, 0.006, t - self.ankle));
                    add(HIPS, w * (1.0 - a));
                    add(joint(s, THIGH), w * a * (1.0 - b));
                    add(joint(s, SHIN), w * a * b * (1.0 - c));
                    add(joint(s, FOOT), w * c);
                }
            }
        }
        four(sum)
    }
}

pub fn four(mut sum: [f32; JOINTS]) -> Bond {
    let (mut j, mut w) = ([0u16; 4], [0.0f32; 4]);
    for k in 0..4 {
        let i = (0..JOINTS).max_by(|a, b| sum[*a].total_cmp(&sum[*b])).unwrap();
        (j[k], w[k]) = (i as u16, sum[i]);
        sum[i] = 0.0;
    }
    let total: f32 = w.iter().sum::<f32>().max(1e-9);
    (j, w.map(|v| v / total))
}
