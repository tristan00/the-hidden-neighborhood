use crate::body::Figure;
use crate::defs::{motion, Gait};
use crate::math::{add, cross, dot, len, lerp, mul, sub, unit, V3};
use anyhow::{Context, Result};
use std::f64::consts::PI;

#[derive(Clone, Debug)]
pub struct Stride {
    pub gait: String,
    pub froude: f64,
    pub length: f64,
    pub freq: f64,
    pub duty: f64,
}

pub fn froude(speed: f64, leg_height: f64) -> f64 {
    speed * speed / (motion().gravity * leg_height)
}

pub fn gait_def(name: &str) -> Result<&'static Gait> {
    motion().gait.get(name).with_context(|| format!("no gait {name} in defs/render/figures_motion.toml"))
}

pub fn stride(fig: &Figure, speed: f64, sneak: f64) -> Result<Option<Stride>> {
    if !speed.is_finite() || speed < 1e-4 || fig.leg_height <= 0.0 {
        return Ok(None);
    }
    let m = motion();
    let fr = froude(speed, fig.leg_height);
    let mut name = fig.gaits.last().context("a figure with no gaits")?;
    for g in &fig.gaits {
        if fr <= gait_def(g)?.froude {
            name = g;
            break;
        }
    }
    let g = gait_def(name)?;
    let length = fig.leg_height * m.stride[0] * fr.powf(m.stride[1]) * lerp(1.0, m.sneak.stride, sneak);
    if !length.is_finite() || length <= 1e-6 {
        return Ok(None);
    }
    Ok(Some(Stride { gait: name.clone(), froude: fr, length, freq: speed / length, duty: g.duty }))
}

pub fn foot(phase: f64, duty: f64, length: f64, lift: f64) -> (f64, f64) {
    let reach = length * duty;
    if phase < duty {
        (reach * (0.5 - phase / duty), 0.0)
    } else {
        let s = (phase - duty) / (1.0 - duty);
        (reach * (s - 0.5), lift * (PI * s).sin())
    }
}

pub fn reach(hip: V3, target: V3, a: f64, b: f64, lateral: V3, bend: f64, straight: f64) -> (V3, V3) {
    let to = sub(target, hip);
    let d_max = longest(a, b, straight);
    let d = len(to).clamp((a - b).abs() + f64::EPSILON, d_max);
    let u = if len(to) > 0.0 { unit(to) } else { [0.0, 0.0, -1.0] };
    let mut w = cross(u, lateral);
    if len(w) == 0.0 {
        w = [1.0, 0.0, 0.0];
    }
    let w = unit(w);
    let cos_a = ((a * a + d * d - b * b) / (2.0 * a * d)).clamp(-1.0, 1.0);
    let knee = add(hip, add(mul(u, a * cos_a), mul(w, bend * a * (1.0 - cos_a * cos_a).sqrt())));
    (knee, add(hip, mul(u, d)))
}

pub fn longest(a: f64, b: f64, straight: f64) -> f64 {
    (a * a + b * b + 2.0 * a * b * straight.cos()).sqrt()
}

pub fn roll(hip: V3, pivot: V3, flat: V3, reach: f64) -> V3 {
    if len(sub(flat, hip)) <= reach {
        return flat;
    }
    let r = len(sub(flat, pivot));
    let to_hip = sub(hip, pivot);
    let d = len(to_hip);
    if !r.is_finite() || !d.is_finite() || !reach.is_finite() || d <= 0.0 || r <= 0.0 {
        return flat;
    }
    let e1 = mul(to_hip, 1.0 / d);
    let off = sub(flat, pivot);
    let side = sub(off, mul(e1, dot(off, e1)));
    let e2 = if len(side) > 0.0 { unit(side) } else { [0.0, 0.0, 1.0] };
    let x = ((r * r - reach * reach + d * d) / (2.0 * d)).clamp(-r, r);
    let y = (r * r - x * x).max(0.0).sqrt();
    add(pivot, add(mul(e1, x), mul(e2, y)))
}

pub fn frac(x: f64) -> f64 {
    x - x.floor()
}

pub fn offset(g: &Gait, key: &str) -> f64 {
    g.phases.get(key).copied().unwrap_or(0.0)
}
