//! Seeded draws: SplitMix64 (Steele, Lea and Flood 2014, "Fast splittable pseudorandom number
//! generators"), one stream per module and purpose, so the same seed gives the same layer and a
//! change in one module does not shift the draws of another.

/// SplitMix64's increment (the golden-ratio constant) and output mixing multipliers
const GAMMA: u64 = 0x9e37_79b9_7f4a_7c15;
const MIX1: u64 = 0xbf58_476d_1ce4_e5b9;
const MIX2: u64 = 0x94d0_49bb_1331_11eb;
const SHIFT1: u32 = 30;
const SHIFT2: u32 = 27;
const SHIFT3: u32 = 31;
/// FNV-1a 64-bit offset basis and prime (IETF draft-eastlake-fnv, section 2.3)
const FNV_OFFSET: u64 = 0xcbf2_9ce4_8422_2325;
const FNV_PRIME: u64 = 0x0100_0000_01b3;
/// the 53 bits of an f64's mantissa: a u64 shifted right by the rest maps onto [0, 1) evenly
const MANTISSA_SHIFT: u32 = u64::BITS - f64::MANTISSA_DIGITS;
const MANTISSA_SCALE: f64 = (1u64 << f64::MANTISSA_DIGITS) as f64;

pub fn hash_bytes(b: &[u8]) -> String {
    format!("{:016x}", fnv(b))
}

pub fn fnv(b: &[u8]) -> u64 {
    b.iter().fold(FNV_OFFSET, |h, x| (h ^ *x as u64).wrapping_mul(FNV_PRIME))
}

#[derive(Clone)]
pub struct Rng(u64);

impl Rng {
    /// a stream for one purpose: the layer's seed mixed with a name
    pub fn new(seed: u64, purpose: &str) -> Rng {
        Rng(seed ^ fnv(purpose.as_bytes()))
    }
    pub fn u64(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(GAMMA);
        let mut z = self.0;
        z = (z ^ (z >> SHIFT1)).wrapping_mul(MIX1);
        z = (z ^ (z >> SHIFT2)).wrapping_mul(MIX2);
        z ^ (z >> SHIFT3)
    }
    /// uniform in [0, 1)
    pub fn f64(&mut self) -> f64 {
        (self.u64() >> MANTISSA_SHIFT) as f64 / MANTISSA_SCALE
    }
    pub fn range(&mut self, lo: f64, hi: f64) -> f64 {
        lo + (hi - lo) * self.f64()
    }
    pub fn below(&mut self, n: usize) -> usize {
        if n == 0 {
            return 0;
        }
        (self.f64() * n as f64) as usize % n
    }
    pub fn chance(&mut self, p: f64) -> bool {
        self.f64() < p
    }
    /// a standard normal draw (Box-Muller)
    pub fn normal(&mut self) -> f64 {
        let u = 1.0 - self.f64();
        let v = self.f64();
        (-2.0 * u.ln()).sqrt() * (std::f64::consts::TAU * v).cos()
    }
    /// an index drawn by weight (none when every weight is zero)
    pub fn weighted(&mut self, w: &[f64]) -> Option<usize> {
        let total: f64 = w.iter().filter(|x| **x > 0.0).sum();
        if total <= 0.0 {
            return None;
        }
        let mut r = self.f64() * total;
        for (i, x) in w.iter().enumerate() {
            if *x > 0.0 {
                if r < *x {
                    return Some(i);
                }
                r -= x;
            }
        }
        w.iter().rposition(|x| *x > 0.0)
    }
    pub fn shuffle<T>(&mut self, v: &mut [T]) {
        for i in (1..v.len()).rev() {
            let j = self.below(i + 1);
            v.swap(i, j);
        }
    }
}

/// whole counts for shares of a total that add up to the total exactly (largest remainder,
/// Hamilton's method): stratified, so a small place still gets each share as near as it can
pub fn apportion(total: usize, shares: &[f64]) -> Vec<usize> {
    let sum: f64 = shares.iter().sum();
    if sum <= 0.0 {
        return vec![0; shares.len()];
    }
    let exact: Vec<f64> = shares.iter().map(|s| s / sum * total as f64).collect();
    let mut n: Vec<usize> = exact.iter().map(|x| x.floor() as usize).collect();
    let mut rest: Vec<(usize, f64)> = exact.iter().enumerate().map(|(i, x)| (i, x - x.floor())).collect();
    rest.sort_by(|a, b| b.1.total_cmp(&a.1).then(a.0.cmp(&b.0)));
    let short = total - n.iter().sum::<usize>();
    for (i, _) in rest.into_iter().take(short) {
        n[i] += 1;
    }
    n
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn same_seed_same_draws_and_apportion_sums() {
        let (mut a, mut b) = (Rng::new(7, "x"), Rng::new(7, "x"));
        assert_eq!((0..10).map(|_| a.u64()).collect::<Vec<_>>(), (0..10).map(|_| b.u64()).collect::<Vec<_>>());
        assert_ne!(Rng::new(7, "x").u64(), Rng::new(7, "y").u64());
        let n = apportion(10, &[0.29, 0.35, 0.15, 0.12, 0.09]);
        assert_eq!(n.iter().sum::<usize>(), 10);
        assert_eq!(n, vec![3, 4, 1, 1, 1]);
    }
}
