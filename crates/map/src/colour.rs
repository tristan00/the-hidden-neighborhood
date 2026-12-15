use crate::defs;
use crate::units::HEX_RADIX;
use serde::Deserialize;
use std::collections::BTreeMap;
use std::sync::OnceLock;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Def {
    srgb_knee: f64,
    srgb_slope: f64,
    srgb_offset: f64,
    srgb_gamma: f64,
    luminance: [f64; 3],
    contrast_flare: f64,
    fnv_offset: String,
    fnv_prime: String,
    names: BTreeMap<String, String>,
}

static D: OnceLock<Def> = OnceLock::new();

const SHORT_HEX: u8 = 17;

fn hex(s: &str) -> Option<[u8; 3]> {
    let h = s.strip_prefix('#')?;
    let digits: Vec<u8> = h.chars().map(|c| c.to_digit(HEX_RADIX).map(|d| d as u8)).collect::<Option<_>>()?;
    match digits[..] {
        [r, g, b] => Some([r * SHORT_HEX, g * SHORT_HEX, b * SHORT_HEX]),
        [r1, r0, g1, g0, b1, b0] => {
            let x = HEX_RADIX as u8;
            Some([r1 * x + r0, g1 * x + g0, b1 * x + b0])
        }
        _ => None,
    }
}

pub fn parse(s: &str) -> Option<[u8; 3]> {
    let t = s.trim().to_lowercase();
    if let Some(c) = hex(&t) {
        return Some(c);
    }
    let name: String = t.chars().filter(|c| c.is_ascii_alphabetic()).collect();
    defs::once(&D, "colours").names.get(&name).and_then(|h| hex(h))
}

pub fn luminance(c: [u8; 3]) -> f64 {
    let d = defs::once(&D, "colours");
    let lin = |v: u8| {
        let x = f64::from(v) / f64::from(u8::MAX);
        if x <= d.srgb_knee {
            x / d.srgb_slope
        } else {
            ((x + d.srgb_offset) / (1.0 + d.srgb_offset)).powf(d.srgb_gamma)
        }
    };
    (0..3).map(|k| d.luminance[k] * lin(c[k])).sum()
}

pub fn contrast(a: [u8; 3], b: [u8; 3]) -> f64 {
    let f = defs::once(&D, "colours").contrast_flare;
    let (x, y) = (luminance(a), luminance(b));
    (x.max(y) + f) / (x.min(y) + f)
}

pub fn pick(key: &str, n: usize) -> usize {
    let d = defs::once(&D, "colours");
    let num = |s: &str| u64::from_str_radix(s, HEX_RADIX).unwrap_or_else(|e| panic!("defs/colours.toml FNV constant {s}: {e}"));
    let (offset, prime) = (num(&d.fnv_offset), num(&d.fnv_prime));
    let h = key.bytes().fold(offset, |h, b| (h ^ b as u64).wrapping_mul(prime));
    (h % n.max(1) as u64) as usize
}
