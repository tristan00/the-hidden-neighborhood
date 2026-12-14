//! A small deterministic generator (SplitMix64; constants in defs/render/figures_motion.toml), so a
//! figure's look follows from its seed alone.

use crate::defs::motion;
use map::units::HEX_RADIX;
use std::f64::consts::PI;

pub struct Rng {
    state: u64,
    mix: [u64; 3],
    shifts: [u32; 3],
}

impl Rng {
    /// a stream for `seed`, separate for each `salt` (what is being drawn)
    pub fn new(seed: u64, salt: &str) -> Rng {
        let r = &motion().random;
        let mix = r.mix.clone().map(|h| u64::from_str_radix(&h, HEX_RADIX).expect("defs/render/figures_motion.toml: random.mix is hexadecimal"));
        let salt = salt.bytes().fold(0u64, |h, b| h.wrapping_mul(mix[1]).wrapping_add(b as u64));
        let mut g = Rng { state: seed ^ salt.wrapping_mul(mix[2]), mix, shifts: r.shifts };
        g.next();
        g
    }

    pub fn next(&mut self) -> u64 {
        self.state = self.state.wrapping_add(self.mix[0]);
        let mut z = self.state;
        z = (z ^ (z >> self.shifts[0])).wrapping_mul(self.mix[1]);
        z = (z ^ (z >> self.shifts[1])).wrapping_mul(self.mix[2]);
        z ^ (z >> self.shifts[2])
    }

    /// uniform in [0, 1): the top 53 bits as a fraction
    pub fn unit(&mut self) -> f64 {
        (self.next() >> (u64::BITS - f64::MANTISSA_DIGITS)) as f64 / (1u64 << f64::MANTISSA_DIGITS) as f64
    }

    /// a standard normal deviate (Box-Muller)
    pub fn normal(&mut self) -> f64 {
        let u = 1.0 - self.unit();
        let v = self.unit();
        (-2.0 * u.ln()).sqrt() * (2.0 * PI * v).cos()
    }

    /// an index drawn with the given weights (the last when all are zero)
    pub fn pick(&mut self, weights: &[f64]) -> usize {
        let total: f64 = weights.iter().sum();
        let mut x = self.unit() * total;
        for (i, w) in weights.iter().enumerate() {
            if x < *w {
                return i;
            }
            x -= w;
        }
        weights.len().saturating_sub(1)
    }
}
