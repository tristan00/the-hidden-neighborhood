use image::RgbImage;
use serde::Deserialize;
use serde_json::{json, Value};
use std::path::Path;

#[derive(Deserialize, Clone)]
#[serde(deny_unknown_fields)]
pub(crate) struct DifferenceDef {
    building: String,
    road: String,
    min_px: usize,
    full: f64,
    knee: f64,
    slope: f64,
    offset: f64,
    gamma: f64,
    to_xyz: [[f64; 3]; 3],
    white: [f64; 3],
    epsilon: f64,
    kappa: f64,
    lab_offset: f64,
    scale: [f64; 3],
    l_offset: f64,
}

fn mean(img: &RgbImage, mask: &[bool]) -> Option<[f64; 3]> {
    let mut s = [0.0; 3];
    let mut n = 0usize;
    for (px, &m) in img.pixels().zip(mask) {
        if m {
            for k in 0..3 {
                s[k] += px.0[k] as f64;
            }
            n += 1;
        }
    }
    (n > 0).then(|| s.map(|v| v / n as f64))
}

fn balance(c: [f64; 3], road: [f64; 3]) -> [f64; 3] {
    let grey = road.iter().sum::<f64>() / road.len() as f64;
    [0, 1, 2].map(|k| if road[k] > 0.0 { c[k] * grey / road[k] } else { c[k] })
}

fn lab(c: [f64; 3], d: &DifferenceDef) -> [f64; 3] {
    let lin = c.map(|v| {
        let x = (v / d.full).clamp(0.0, 1.0);
        if x <= d.knee { x / d.slope } else { ((x + d.offset) / (1.0 + d.offset)).powf(d.gamma) }
    });
    let xyz = d.to_xyz.map(|r| r[0] * lin[0] + r[1] * lin[1] + r[2] * lin[2]);
    let f = |t: f64| if t > d.epsilon { t.cbrt() } else { t / d.kappa + d.lab_offset };
    let [fx, fy, fz] = [0, 1, 2].map(|k| f(xyz[k] / d.white[k]));
    [d.scale[0] * fy - d.l_offset, d.scale[1] * (fx - fy), d.scale[2] * (fy - fz)]
}

pub(crate) fn row(panel: &Path, render: &Path, colours: &std::collections::BTreeMap<String, [u8; 3]>, d: &DifferenceDef) -> Option<Value> {
    let p = image::open(panel).ok()?.to_rgb8();
    let (w, h3) = p.dimensions();
    let h = h3 / 3;
    let photo = image::imageops::crop_imm(&p, 0, 0, w, h).to_image();
    let photo_labels = image::imageops::crop_imm(&p, 0, h, w, h).to_image();
    let map_labels = image::imageops::crop_imm(&p, 0, 2 * h, w, h).to_image();
    let ren = image::imageops::resize(&image::open(render).ok()?.to_rgb8(), w, h, image::imageops::FilterType::Triangle);
    let (b, r) = (colours.get(&d.building)?, colours.get(&d.road)?);
    let is = |img: &RgbImage, c: &[u8; 3]| img.pixels().map(|px| px.0 == *c).collect::<Vec<bool>>();
    let both: Vec<bool> = is(&photo_labels, b).iter().zip(is(&map_labels, b)).map(|(a, m)| *a && m).collect();
    let (photo_road, map_road) = (is(&photo_labels, r), is(&map_labels, r));
    let count = |m: &[bool]| m.iter().filter(|x| **x).count();
    if count(&both) < d.min_px || count(&photo_road) < d.min_px || count(&map_road) < d.min_px {
        return Some(json!({"building_px": count(&both), "reason": "too few building or road pixels on one side"}));
    }
    let pw = balance(mean(&photo, &both)?, mean(&photo, &photo_road)?);
    let rw = balance(mean(&ren, &both)?, mean(&ren, &map_road)?);
    let (lp, lr) = (lab(pw, d), lab(rw, d));
    let de = ((lp[0] - lr[0]).powi(2) + (lp[1] - lr[1]).powi(2) + (lp[2] - lr[2]).powi(2)).sqrt();
    Some(json!({"building_px": count(&both), "photo_lab": lp, "render_lab": lr, "delta_e76": de}))
}
