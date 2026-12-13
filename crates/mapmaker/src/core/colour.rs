//! Stated colours (a tag such as `building:colour`): `#rgb`, `#rrggbb` or a CSS colour name from
//! `defs/colours.toml`. Anything else is not a colour this reads, and the caller counts it.

use crate::core::defs;
use serde::Deserialize;
use std::collections::BTreeMap;
use std::sync::OnceLock;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Def {
    names: BTreeMap<String, String>,
}

static D: OnceLock<Def> = OnceLock::new();

fn hex(s: &str) -> Option<[u8; 3]> {
    let h = s.strip_prefix('#')?;
    let digits: Vec<u8> = h.chars().map(|c| c.to_digit(16).map(|d| d as u8)).collect::<Option<_>>()?;
    match digits[..] {
        [r, g, b] => Some([r * 17, g * 17, b * 17]),
        [r1, r0, g1, g0, b1, b0] => Some([r1 * 16 + r0, g1 * 16 + g0, b1 * 16 + b0]),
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
