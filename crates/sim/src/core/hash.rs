use area::geom::Vec2;
use std::collections::{BTreeMap, BTreeSet};

pub struct Hasher(u64);

impl Default for Hasher {
    fn default() -> Self {
        Self::new()
    }
}

impl Hasher {
    pub fn new() -> Self { Hasher(0xcbf2_9ce4_8422_2325) }
    pub fn write_bytes(&mut self, bytes: &[u8]) {
        for &b in bytes {
            self.0 = (self.0 ^ b as u64).wrapping_mul(0x0000_0100_0000_01b3);
        }
    }
    pub fn write_bool(&mut self, v: bool) { self.write_u8(v as u8); }
    pub fn write_u8(&mut self, v: u8) { self.write_u64(v as u64); }
    pub fn write_u16(&mut self, v: u16) { self.write_u64(v as u64); }
    pub fn write_u32(&mut self, v: u32) { self.write_u64(v as u64); }
    pub fn write_i32(&mut self, v: i32) { self.write_u64(v as u64); }
    pub fn write_usize(&mut self, v: usize) { self.write_u64(v as u64); }
    pub fn write_u64(&mut self, v: u64) {
        self.0 = (self.0 ^ v).wrapping_mul(0x9e37_79b9_7f4a_7c15);
        self.0 ^= self.0 >> 29;
    }
    pub fn write_f32(&mut self, v: f32) { self.write_u32(v.to_bits()); }
    pub fn write_f64(&mut self, v: f64) { self.write_u64(v.to_bits()); }
    pub fn write_str(&mut self, s: &str) { self.write_bytes(s.as_bytes()); self.write_u8(0); }
    pub fn write_vec2(&mut self, p: Vec2) { self.write_f32(p.x); self.write_f32(p.y); }
    pub fn write_opt<T>(&mut self, v: Option<T>, f: impl FnOnce(&mut Self, T)) {
        match v {
            None => self.write_u8(0),
            Some(x) => { self.write_u8(1); f(self, x); }
        }
    }
    pub fn write_slice<T>(&mut self, xs: &[T], mut f: impl FnMut(&mut Self, &T)) {
        self.write_usize(xs.len());
        for x in xs { f(self, x); }
    }
    pub fn write_map<K, V>(&mut self, m: &BTreeMap<K, V>, mut f: impl FnMut(&mut Self, &K, &V)) {
        self.write_usize(m.len());
        for (k, v) in m { f(self, k, v); }
    }
    pub fn write_btreemap<K: StateHash, V: StateHash>(&mut self, m: &BTreeMap<K, V>) {
        self.write_map(m, |h, k, v| { k.hash_into(h); v.hash_into(h); });
    }
    pub fn write_btreeset<T: StateHash>(&mut self, s: &BTreeSet<T>) {
        self.write_usize(s.len());
        for v in s { v.hash_into(self); }
    }
    pub fn write_hash<T: StateHash + ?Sized>(&mut self, v: &T) { v.hash_into(self); }
    pub fn finish(&self) -> u64 { self.0 }
}

pub trait StateHash {
    fn hash_into(&self, h: &mut Hasher);
}

macro_rules! impl_state_hash {
    ($($t:ty => $m:ident),+ $(,)?) => {
        $(impl StateHash for $t { fn hash_into(&self, h: &mut Hasher) { h.$m(*self); } })+
    };
}

impl_state_hash!(
    bool => write_bool,
    u8 => write_u8,
    u16 => write_u16,
    u32 => write_u32,
    i32 => write_i32,
    usize => write_usize,
    u64 => write_u64,
    f32 => write_f32,
    f64 => write_f64,
    Vec2 => write_vec2,
);

impl<T: StateHash + ?Sized> StateHash for &T { fn hash_into(&self, h: &mut Hasher) { (*self).hash_into(h); } }
impl StateHash for str { fn hash_into(&self, h: &mut Hasher) { h.write_str(self); } }
impl StateHash for String { fn hash_into(&self, h: &mut Hasher) { h.write_str(self); } }
impl<const N: usize> StateHash for [u8; N] { fn hash_into(&self, h: &mut Hasher) { h.write_bytes(self); } }
impl<const N: usize> StateHash for [f32; N] { fn hash_into(&self, h: &mut Hasher) { self.iter().for_each(|&v| h.write_f32(v)); } }
impl<T: StateHash> StateHash for Option<T> { fn hash_into(&self, h: &mut Hasher) { h.write_opt(self.as_ref(), |h, x| x.hash_into(h)); } }
impl<T: StateHash> StateHash for [T] { fn hash_into(&self, h: &mut Hasher) { h.write_slice(self, |h, x| x.hash_into(h)); } }
impl<T: StateHash> StateHash for Vec<T> { fn hash_into(&self, h: &mut Hasher) { self.as_slice().hash_into(h); } }
impl<A: StateHash, B: StateHash> StateHash for (A, B) { fn hash_into(&self, h: &mut Hasher) { self.0.hash_into(h); self.1.hash_into(h); } }
impl<A: StateHash, B: StateHash, C: StateHash> StateHash for (A, B, C) { fn hash_into(&self, h: &mut Hasher) { self.0.hash_into(h); self.1.hash_into(h); self.2.hash_into(h); } }
impl<K: StateHash, V: StateHash> StateHash for BTreeMap<K, V> { fn hash_into(&self, h: &mut Hasher) { h.write_btreemap(self); } }
impl<T: StateHash> StateHash for BTreeSet<T> { fn hash_into(&self, h: &mut Hasher) { h.write_btreeset(self); } }
