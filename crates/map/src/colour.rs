//! Stated colours (a tag such as `building:colour`): `#rgb`, `#rrggbb` or a CSS colour name from
//! `defs/colours.toml`. Anything else is not a colour this reads, and the caller counts it.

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

/// a three-digit hex colour (CSS Color Module Level 4, 5.2) doubles each digit (`#abc` is `#aabbcc`): digit x 0x11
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

/// the colour a source states, if it is one this reads
pub fn parse(s: &str) -> Option<[u8; 3]> {
    let t = s.trim().to_lowercase();
    if let Some(c) = hex(&t) {
        return Some(c);
    }
    let name: String = t.chars().filter(|c| c.is_ascii_alphabetic()).collect();
    defs::once(&D, "colours").names.get(&name).and_then(|h| hex(h))
}

/// WCAG 2 relative luminance of an sRGB colour (WCAG 2.1, "relative luminance"): each channel
/// linearised, weighted 0.2126, 0.7152, 0.0722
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

/// WCAG 2 contrast ratio of two colours, (L1 + 0.05) / (L2 + 0.05) with L1 the lighter
pub fn contrast(a: [u8; 3], b: [u8; 3]) -> f64 {
    let f = defs::once(&D, "colours").contrast_flare;
    let (x, y) = (luminance(a), luminance(b));
    (x.max(y) + f) / (x.min(y) + f)
}

/// a stable pick among n by a key (the same key always picks the same one): FNV-1a 64-bit
pub fn pick(key: &str, n: usize) -> usize {
    let d = defs::once(&D, "colours");
    let num = |s: &str| u64::from_str_radix(s, HEX_RADIX).unwrap_or_else(|e| panic!("defs/colours.toml FNV constant {s}: {e}"));
    let (offset, prime) = (num(&d.fnv_offset), num(&d.fnv_prime));
    let h = key.bytes().fold(offset, |h, b| (h ^ b as u64).wrapping_mul(prime));
    (h % n.max(1) as u64) as usize
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_hex_and_names() {
        defs::init(&defs::test_root());
        assert_eq!(parse("#C08B78"), Some([0xc0, 0x8b, 0x78]));
        assert_eq!(parse("#fff"), Some([255, 255, 255]));
        assert_eq!(parse("Light Grey"), Some([0xd3, 0xd3, 0xd3]));
        assert_eq!(parse("dim_grey"), Some([0x69, 0x69, 0x69]));
        assert_eq!(parse("brick red"), None);
        assert_eq!(parse("#12345"), None);
    }
}
