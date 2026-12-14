//! The state hash: FNV-1a over the run's state (Fowler, Noll and Vo; the parameters of
//! draft-eastlake-fnv), so a replay can be checked tick by tick and a save checked on load.

const FNV_OFFSET: u64 = 0xcbf2_9ce4_8422_2325;
const FNV_PRIME: u64 = 0x0100_0000_01b3;

#[derive(Clone, Debug)]
pub struct Hasher(u64);

impl Default for Hasher {
    fn default() -> Self {
        Hasher(FNV_OFFSET)
    }
}

impl Hasher {
    pub fn bytes(&mut self, b: &[u8]) {
        for x in b {
            self.0 ^= *x as u64;
            self.0 = self.0.wrapping_mul(FNV_PRIME);
        }
    }
    pub fn u64(&mut self, v: u64) {
        self.bytes(&v.to_le_bytes());
    }
    /// a float by its bits: a replay on the same build computes the same bits
    pub fn f64(&mut self, v: f64) {
        self.u64(v.to_bits());
    }
    pub fn str(&mut self, s: &str) {
        self.u64(s.len() as u64);
        self.bytes(s.as_bytes());
    }
    pub fn finish(&self) -> u64 {
        self.0
    }
}

/// FNV-1a of a byte string (the map and game files a run was made from)
pub fn of_bytes(b: &[u8]) -> u64 {
    let mut h = Hasher::default();
    h.bytes(b);
    h.finish()
}

#[cfg(test)]
mod tests {
    #[test]
    fn known_value() {
        // FNV-1a 64 of "a" (the reference test vector)
        assert_eq!(super::of_bytes(b"a"), 0xaf63dc4c8601ec8c);
    }
}
