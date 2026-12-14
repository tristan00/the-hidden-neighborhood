//! The one random source of a run: SplitMix64 (Steele, Lea and Flood, "Fast splittable
//! pseudorandom number generators", OOPSLA 2014), seeded from the run's seed, so a run is the same
//! every time. Each user draws from its own stream (`fork`), so adding a draw in one place does not
//! shift every other.

/// SplitMix64's increment: the odd integer nearest 2^64 / golden ratio
const GOLDEN: u64 = 0x9e37_79b9_7f4a_7c15;
/// SplitMix64's output mix (Stafford's "Mix13" variant of the MurmurHash3 finaliser)
const MIX_A: u64 = 0xbf58_476d_1ce4_e5b9;
const MIX_B: u64 = 0x94d0_49bb_1331_11eb;
const SHIFT_A: u32 = 30;
const SHIFT_B: u32 = 27;
const SHIFT_C: u32 = 31;
/// bits of an f64's mantissa: a draw in 0..1 uses the top 53 bits of a 64-bit word
const MANTISSA: u32 = f64::MANTISSA_DIGITS;

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Rng(u64);

fn mix(mut z: u64) -> u64 {
    z = (z ^ (z >> SHIFT_A)).wrapping_mul(MIX_A);
    z = (z ^ (z >> SHIFT_B)).wrapping_mul(MIX_B);
    z ^ (z >> SHIFT_C)
}

impl Rng {
    pub fn new(seed: u64) -> Rng {
        Rng(mix(seed))
    }
    /// an independent stream for `salt` (an id, a purpose)
    pub fn fork(&self, salt: u64) -> Rng {
        Rng(mix(self.0 ^ mix(salt.wrapping_add(GOLDEN))))
    }
    pub fn next_u64(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(GOLDEN);
        mix(self.0)
    }
    /// uniform in 0..1
    pub fn f(&mut self) -> f64 {
        (self.next_u64() >> (u64::BITS - MANTISSA)) as f64 / (1u64 << MANTISSA) as f64
    }
    /// uniform in lo..hi
    pub fn range(&mut self, lo: f64, hi: f64) -> f64 {
        lo + (hi - lo) * self.f()
    }
    /// uniform index below n (n > 0)
    pub fn below(&mut self, n: usize) -> usize {
        ((self.f() * n as f64) as usize).min(n.saturating_sub(1))
    }
    pub fn chance(&mut self, p: f64) -> bool {
        self.f() < p
    }
    /// the state, for the state hash
    pub fn state(&self) -> u64 {
        self.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn same_seed_same_draws_and_streams_differ() {
        let (mut a, mut b) = (Rng::new(7), Rng::new(7));
        let x: Vec<f64> = (0..5).map(|_| a.f()).collect();
        let y: Vec<f64> = (0..5).map(|_| b.f()).collect();
        assert_eq!(x, y);
        assert!(x.iter().all(|v| (0.0..1.0).contains(v)));
        assert_ne!(Rng::new(7).fork(1).next_u64(), Rng::new(7).fork(2).next_u64());
        let mut r = Rng::new(3);
        let mean = (0..10_000).map(|_| r.f()).sum::<f64>() / 10_000.0;
        assert!((mean - 0.5).abs() < 0.02);
    }
}
