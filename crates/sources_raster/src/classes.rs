//! Land-cover classes from a published legend: an image rendered in the legend's colours (a WMS
//! land-cover layer) or an image of class codes (an image service's raw pixels) becomes one band
//! "class", the index of each pixel's class in the shared list of defs/land_cover.toml, so every
//! land-cover source reads alike. A pixel that matches no legend entry is left without a class
//! (NaN): never guessed.

use anyhow::{bail, Result};
use serde::Deserialize;

/// the class names (`defs/land_cover.toml`)
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Def {
    classes: Vec<String>,
}

static D: std::sync::OnceLock<Def> = std::sync::OnceLock::new();

/// the shared class names, in index order
pub fn names() -> &'static [String] {
    &map::defs::once(&D, "land_cover").classes
}

#[derive(Deserialize, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct Legend {
    /// the publisher's legend colours: [[r, g, b], class]
    #[serde(default)]
    pub palette: Vec<([u8; 3], String)>,
    /// or the publisher's pixel codes: [code, class]
    #[serde(default)]
    pub codes: Vec<(f64, String)>,
}

fn index(m: &str, class: &str) -> Result<f32> {
    match names().iter().position(|c| c == class) {
        Some(i) => Ok(i as f32),
        None => bail!("{m}: class {class} is not in defs/land_cover.toml"),
    }
}

fn l1(a: [f32; 3], b: [u8; 3]) -> f32 {
    (0..3).map(|i| (a[i] - b[i] as f32).abs()).sum()
}

/// how far a pixel's colour may be from a legend colour and still be read as it: under half the
/// smallest distance between two legend colours, a colour is nearer one entry than any other (a
/// server resampling the image blends colours at class edges; JPEG would shift them all)
pub fn tolerance(palette: &[([u8; 3], String)]) -> f32 {
    let mut min = f32::INFINITY;
    for (i, a) in palette.iter().enumerate() {
        for b in &palette[i + 1..] {
            min = min.min(l1(a.0.map(f32::from), b.0));
        }
    }
    min / 2.0
}

/// the L1 distance from a colour to the nearest colour on the straight line between two others:
/// where a server blends two classes' colours along their edge
fn to_blend(px: [f32; 3], a: [u8; 3], b: [u8; 3]) -> f32 {
    let (a, b) = (a.map(f32::from), b.map(f32::from));
    let ab: Vec<f32> = (0..3).map(|i| b[i] - a[i]).collect();
    let len2: f32 = ab.iter().map(|x| x * x).sum();
    let t = if len2 > 0.0 { ((0..3).map(|i| (px[i] - a[i]) * ab[i]).sum::<f32>() / len2).clamp(0.0, 1.0) } else { 0.0 };
    (0..3).map(|i| (px[i] - (a[i] + t * ab[i])).abs()).sum()
}

/// the legend entry a colour is read as: the nearest, within the tolerance, unless the colour is
/// nearer a blend of two other entries' colours than that entry (a building's edge against
/// paving is not a third class whose colour lies between them); only entries the image holds
/// pure (`present`) blend
fn read(px: [f32; 3], palette: &[([u8; 3], String)], present: &[bool], tol: f32) -> Option<usize> {
    let (d, k) = palette.iter().enumerate().map(|(k, (c, _))| (l1(px, *c), k)).min_by(|a, b| a.0.total_cmp(&b.0))?;
    if d >= tol {
        return None;
    }
    let others: Vec<[u8; 3]> = palette.iter().enumerate().filter(|(j, _)| *j != k && present[*j]).map(|(_, (c, _))| *c).collect();
    for (i, a) in others.iter().enumerate() {
        for b in &others[i + 1..] {
            if to_blend(px, *a, *b) < d {
                return None;
            }
        }
    }
    Some(k)
}

/// the class band of an image: from its three colour bands (palette) or its first band (codes);
/// with the count of pixels that matched no legend entry
pub fn decode(m: &str, legend: &Legend, bands: &[Vec<f32>]) -> Result<(Vec<f32>, usize)> {
    if legend.palette.is_empty() == legend.codes.is_empty() {
        bail!("{m}: a legend gives a palette or codes, one of them");
    }
    let n = bands.first().map_or(0, |b| b.len());
    let mut out = vec![f32::NAN; n];
    if !legend.palette.is_empty() {
        if bands.len() < 3 {
            bail!("{m}: a palette needs a colour image");
        }
        let tol = tolerance(&legend.palette);
        let idx: Vec<f32> = legend.palette.iter().map(|(_, c)| index(m, c)).collect::<Result<_>>()?;
        let present: Vec<bool> = legend.palette.iter().map(|(c, _)| (0..n).any(|i| (0..3).all(|b| bands[b][i] == c[b] as f32))).collect();
        // a rendered image holds few colours: each is read once
        let mut seen: std::collections::HashMap<[u8; 3], f32> = Default::default();
        for (i, o) in out.iter_mut().enumerate() {
            let px = [bands[0][i], bands[1][i], bands[2][i]];
            let key = px.map(|x| x as u8);
            *o = *seen.entry(key).or_insert_with(|| read(px, &legend.palette, &present, tol).map_or(f32::NAN, |k| idx[k]));
        }
    } else {
        let idx: Vec<(f64, f32)> = legend.codes.iter().map(|(v, c)| Ok((*v, index(m, c)?))).collect::<Result<_>>()?;
        for (o, v) in out.iter_mut().zip(&bands[0]) {
            if let Some((_, k)) = idx.iter().find(|(c, _)| *c == *v as f64) {
                *o = *k;
            }
        }
    }
    let unread = out.iter().filter(|x| x.is_nan()).count();
    Ok((out, unread))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cosia() -> Legend {
        let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../sources/land_cover_fr_cosia.json");
        let m: serde_json::Value = serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap();
        serde_json::from_value(m["params"]["legend"].clone()).unwrap()
    }

    /// a CoSIA tile recorded from the IGN WMS over Montpellier (PNG, 64 px): its pixels are the
    /// published legend colours, and the server's blends at class edges are within the tolerance
    /// or left unread
    #[test]
    fn cosia_palette_tile() {
        map::defs::init(&map::defs::test_root());
        let leg = cosia();
        // the legend's two nearest colours (Terre labourée, Coupe) are 48 apart in L1
        assert_eq!(tolerance(&leg.palette), 24.0);
        let img = image::open(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/data/cosia_montpellier.png")).unwrap().to_rgb8();
        let bands: Vec<Vec<f32>> = (0..3).map(|c| img.pixels().map(|p| p[c] as f32).collect()).collect();
        let (cls, unread) = decode("t", &leg, &bands).unwrap();
        let count = |name: &str| {
            let k = names().iter().position(|c| c == name).unwrap() as f32;
            cls.iter().filter(|x| **x == k).count()
        };
        assert!(count("building") > 0 && count("paved") > 0, "buildings and paving over the city centre");
        assert_eq!(names().iter().map(|n| count(n)).sum::<usize>() + unread, cls.len());
        // the tile is 1.25 m/px, so a share of its pixels are blends along class edges: unread, and
        // never read as a third class whose colour lies between (vineyard between building and
        // paving, unsealed ground)
        assert!(unread * 10 < cls.len(), "{unread} of {} unread", cls.len());
        assert_eq!(count("vineyard") + count("unsealed"), 0);
        // a legend colour off by a little is read, a colour between two entries is not
        let px = |r: f32, g: f32, b: f32| vec![vec![r], vec![g], vec![b]];
        assert_eq!(decode("t", &leg, &px(207.0, 111.0, 120.0)).unwrap().0[0], names().iter().position(|c| c == "building").unwrap() as f32);
        assert!(decode("t", &leg, &px(0.0, 0.0, 0.0)).unwrap().0[0].is_nan());
    }

    /// C-CAP pixel codes: a listed code gives its class, an unlisted one none
    #[test]
    fn codes() {
        map::defs::init(&map::defs::test_root());
        let leg = Legend { palette: vec![], codes: vec![(2.0, "paved".into()), (21.0, "water".into())] };
        let (c, unread) = decode("t", &leg, &[vec![2.0, 21.0, 3.0]]).unwrap();
        assert_eq!(unread, 1);
        assert_eq!(c[0], names().iter().position(|x| x == "paved").unwrap() as f32);
        assert!(c[2].is_nan());
        let bad = Legend { palette: vec![], codes: vec![(1.0, "lava".into())] };
        assert!(decode("t", &bad, &[vec![1.0]]).is_err());
    }
}
