use anyhow::{bail, Result};
use serde::Deserialize;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Def {
    classes: Vec<String>,
}

static D: std::sync::OnceLock<Def> = std::sync::OnceLock::new();

pub fn names() -> &'static [String] {
    &map::defs::once(&D, "land_cover").classes
}

#[derive(Deserialize, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct Legend {
    #[serde(default)]
    pub palette: Vec<([u8; 3], String)>,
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

pub fn tolerance(palette: &[([u8; 3], String)]) -> f32 {
    let mut min = f32::INFINITY;
    for (i, a) in palette.iter().enumerate() {
        for b in &palette[i + 1..] {
            min = min.min(l1(a.0.map(f32::from), b.0));
        }
    }
    min / 2.0
}

fn to_blend(px: [f32; 3], a: [u8; 3], b: [u8; 3]) -> f32 {
    let (a, b) = (a.map(f32::from), b.map(f32::from));
    let ab: Vec<f32> = (0..3).map(|i| b[i] - a[i]).collect();
    let len2: f32 = ab.iter().map(|x| x * x).sum();
    let t = if len2 > 0.0 { ((0..3).map(|i| (px[i] - a[i]) * ab[i]).sum::<f32>() / len2).clamp(0.0, 1.0) } else { 0.0 };
    (0..3).map(|i| (px[i] - (a[i] + t * ab[i])).abs()).sum()
}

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
