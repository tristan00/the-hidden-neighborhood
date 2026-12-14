//! Wires: each span between two points of a wire's line hangs in a catenary from the height the map
//! gives at both ends, its sag a share of the span (defs/render/wires.toml), drawn as a thin tube
//! in pieces, laid over the ground (heights are over the ground under the wire). One conductor per
//! wire: the map states no conductor count.

use anyhow::Result;
use map::schema::Map;
use render_kit::plane::dir;
use render_kit::{Builder, Paint, Rgb, P3};
use serde::Deserialize;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Def {
    /// conductor radius (m)
    radius: f64,
    /// sides of the tube
    sides: usize,
    /// the lowest point of a span sags this share of its length under the line between its ends
    sag: f64,
    /// pieces a span is drawn in
    pieces: usize,
    colour: Rgb,
}

/// the height of a catenary at u (0..1 along a span of length l between ends at za and zb) whose
/// lowest point sags s under the chord at mid-span
pub fn hang(za: f64, zb: f64, l: f64, s: f64, u: f64) -> f64 {
    let chord = za + (zb - za) * u;
    if s <= 0.0 || l <= 0.0 {
        return chord;
    }
    // y = a (cosh(x / a) - 1) with x from -l/2 to l/2; a from the sag: s = a (cosh(l / 2a) - 1),
    // solved by bisection on a
    let sag = |a: f64| a * ((l / (2.0 * a)).cosh() - 1.0);
    let (mut lo, mut hi) = (f64::MIN_POSITIVE, l * l / s);
    for _ in 0..(f64::MANTISSA_DIGITS as usize) {
        let mid = (lo + hi) / 2.0;
        if sag(mid) > s {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    let a = (lo + hi) / 2.0;
    let x = (u - 0.5) * l;
    chord - s + a * ((x / a).cosh() - 1.0)
}

pub fn draw(b: &mut Builder, map: &Map) -> Result<()> {
    let d: Def = map::defs::load("render/wires")?;
    let paint = Paint::new("wire", d.colour);
    b.stand(None);
    for w in &map.wires {
        for s in w.line.windows(2) {
            let Some((_, l)) = dir(s[0], s[1]) else { continue };
            let at = |k: usize| -> P3 {
                let t = k as f64 / d.pieces as f64;
                let p = [s[0][0] + (s[1][0] - s[0][0]) * t, s[0][1] + (s[1][1] - s[0][1]) * t];
                [p[0], p[1], hang(w.height, w.height, l, l * d.sag, t)]
            };
            for k in 0..d.pieces {
                let (a, e) = (at(k), at(k + 1));
                b.tube(a, e, d.radius, d.sides, &paint);
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_catenary_sags_as_asked() {
        // ends at 10 and 10 m, a 40 m span sagging 0.8 m: lowest at mid-span
        assert!((hang(10.0, 10.0, 40.0, 0.8, 0.5) - 9.2).abs() < 1e-6);
        assert!((hang(10.0, 10.0, 40.0, 0.8, 0.0) - 10.0).abs() < 1e-6);
        assert!((hang(10.0, 12.0, 40.0, 0.8, 1.0) - 12.0).abs() < 1e-6);
        assert!(hang(10.0, 10.0, 40.0, 0.8, 0.25) > 9.2);
    }
}
