//! Stable 64-bit state hashing. Floats hash by bit pattern. Bytes go through FNV-1a; whole words are mixed
//! in one multiply each (the per-tick hash covers thousands of values, so byte-at-a-time was a third of a tick).

pub struct Hasher(u64);

impl Default for Hasher {
    fn default() -> Self {
        Self::new()
    }
}

impl Hasher {
    pub fn new() -> Self {
        Hasher(0xcbf2_9ce4_8422_2325)
    }
    pub fn write_bytes(&mut self, bytes: &[u8]) {
        for &b in bytes {
            self.0 ^= b as u64;
            self.0 = self.0.wrapping_mul(0x0000_0100_0000_01b3);
        }
    }
    pub fn write_u8(&mut self, v: u8) {
        self.write_u64(v as u64);
    }
    pub fn write_u32(&mut self, v: u32) {
        self.write_u64(v as u64);
    }
    /// One word: xor in, multiply by an odd constant (a bijection, so two states differing in one word never
    /// collide), then fold the high bits down so they reach the next word's multiply.
    pub fn write_u64(&mut self, v: u64) {
        self.0 = (self.0 ^ v).wrapping_mul(0x9e37_79b9_7f4a_7c15);
        self.0 ^= self.0 >> 29;
    }
    pub fn write_f32(&mut self, v: f32) {
        self.write_u32(v.to_bits());
    }
    pub fn finish(&self) -> u64 {
        self.0
    }
}

/// Implemented by every piece of sim state that contributes to the per-tick hash.
pub trait StateHash {
    fn hash_into(&self, h: &mut Hasher);
}
