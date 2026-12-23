use crate::schema::Wire;
use serde::Deserialize;
use std::collections::BTreeMap;

#[derive(Deserialize, Clone)]
#[serde(deny_unknown_fields)]
pub struct WireKindDef {
    pub radius: f64,
    pub sag: f64,
    pub colour: [u8; 3],
    #[serde(default)]
    pub strands: Vec<[f64; 4]>,
}

#[derive(Deserialize, Clone)]
#[serde(deny_unknown_fields)]
pub struct WireDef {
    pub radius: f64,
    pub sides: usize,
    pub sag: f64,
    pub pieces: usize,
    pub colour: [u8; 3],
    #[serde(default)]
    pub kind: BTreeMap<String, WireKindDef>,
}

impl Default for WireDef {
    fn default() -> Self {
        Self {
            radius: 0.015,
            sides: 5,
            sag: 0.026,
            pieces: 10,
            colour: [26, 28, 32],
            kind: BTreeMap::new(),
        }
    }
}

pub fn load_def() -> anyhow::Result<WireDef> {
    crate::defs::load("render/wires")
}

pub fn kind_key(raw: &str) -> &str {
    match raw {
        "line" => "power",
        "drop" => "service_drop",
        k => k,
    }
}

pub fn default_strands(kind_key: &str) -> Vec<[f64; 4]> {
    match kind_key {
        "service_drop" | "telecom" => vec![[0.0, 0.0, 1.0, 1.0]],
        "contact" => vec![[0.0, 0.0, 1.0, 0.25], [0.0, 0.85, 0.85, 1.0]],
        _ => vec![[-0.95, -0.44, 0.95, 1.0], [0.0, -0.44, 0.95, 1.0], [0.95, -0.44, 0.95, 1.0]],
    }
}

pub fn clearance_limits(kind_key: &str) -> (f64, f64) {
    if kind_key == "service_drop" {
        (3.8, 3.6)
    } else {
        (5.2, 4.6)
    }
}

pub fn span_params<'a>(d: &'a WireDef, raw_kind: &'a str) -> (&'a str, f64, f64, [u8; 3], Vec<[f64; 4]>) {
    let key = kind_key(raw_kind);
    match d.kind.get(key) {
        Some(k) => (
            key,
            k.radius,
            k.sag,
            k.colour,
            if k.strands.is_empty() { default_strands(key) } else { k.strands.clone() },
        ),
        None => (key, d.radius, d.sag, d.colour, default_strands(key)),
    }
}

pub fn hang(za: f64, zb: f64, l: f64, s: f64, u: f64) -> f64 {
    let chord = za + (zb - za) * u;
    if s <= 0.0 || l <= 0.0 {
        return chord;
    }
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

pub fn span_heights(w: &Wire, idx: usize, is_drop: bool) -> (f64, f64) {
    let ha = w.heights.get(idx).copied().filter(|z| z.is_finite() && *z > 0.0).unwrap_or(w.height);
    let hb = w
        .heights
        .get(idx + 1)
        .copied()
        .filter(|z| z.is_finite() && *z > 0.0)
        .unwrap_or(if is_drop && w.heights.is_empty() { w.height - 0.15 } else { w.height });
    (ha, hb)
}

pub fn strand_endpoints(
    s0: [f64; 2],
    s1: [f64; 2],
    perp: [f64; 2],
    lat: f64,
    dz: f64,
    ha: f64,
    hb: f64,
    ga: f64,
    gb: f64,
    end_min: f64,
) -> ([f64; 2], [f64; 2], f64, f64) {
    let a0 = [s0[0] + perp[0] * lat, s0[1] + perp[1] * lat];
    let a1 = [s1[0] + perp[0] * lat, s1[1] + perp[1] * lat];
    let za = ga + (ha + dz).max(end_min);
    let zb = gb + (hb + dz).max(end_min);
    (a0, a1, za, zb)
}

pub fn strand_point(
    a0: [f64; 2],
    a1: [f64; 2],
    za: f64,
    zb: f64,
    l: f64,
    sag_base: f64,
    sag_mul: f64,
    mid_min: f64,
    t: f64,
    ground_at: impl Fn([f64; 2]) -> f64,
) -> [f64; 3] {
    let p = [a0[0] + (a1[0] - a0[0]) * t, a0[1] + (a1[1] - a0[1]) * t];
    let g_here = ground_at(p);
    let z = hang(za, zb, l, l * sag_base * sag_mul, t).max(g_here + mid_min);
    [p[0], p[1], z]
}
