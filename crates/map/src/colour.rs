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
