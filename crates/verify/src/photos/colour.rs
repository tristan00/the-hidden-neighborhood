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

pub(crate) fn delta_e76(a: [f64; 3], b: [f64; 3]) -> f64 {
    ((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2) + (a[2] - b[2]).powi(2)).sqrt()
}

pub(crate) fn delta_e2000(lab1: [f64; 3], lab2: [f64; 3]) -> f64 {
    let [l1, a1, b1] = lab1;
    let [l2, a2, b2] = lab2;
    let c1 = (a1 * a1 + b1 * b1).sqrt();
    let c2 = (a2 * a2 + b2 * b2).sqrt();
    let c_bar = 0.5 * (c1 + c2);
    let c_bar7 = c_bar.powi(7);
    let g = 0.5 * (1.0 - (c_bar7 / (c_bar7 + 25.0_f64.powi(7))).sqrt());
    let a1p = (1.0 + g) * a1;
    let a2p = (1.0 + g) * a2;
    let c1p = (a1p * a1p + b1 * b1).sqrt();
    let c2p = (a2p * a2p + b2 * b2).sqrt();
    let hp = |a: f64, b: f64| -> f64 {
        if a == 0.0 && b == 0.0 {
            0.0
        } else {
            let deg = b.atan2(a).to_degrees();
            if deg < 0.0 { deg + 360.0 } else { deg }
        }
    };
    let h1p = hp(a1p, b1);
    let h2p = hp(a2p, b2);
    let d_lp = l2 - l1;
    let d_cp = c2p - c1p;
    let d_hp = if c1p * c2p == 0.0 {
        0.0
    } else {
        let dh = h2p - h1p;
        if dh.abs() <= 180.0 {
            dh
        } else if dh > 180.0 {
            dh - 360.0
        } else {
            dh + 360.0
        }
    };
    let d_big_hp = 2.0 * (c1p * c2p).sqrt() * (0.5 * d_hp).to_radians().sin();
    let lp_bar = 0.5 * (l1 + l2);
    let cp_bar = 0.5 * (c1p + c2p);
    let hp_bar = if c1p * c2p == 0.0 {
        h1p + h2p
    } else if (h1p - h2p).abs() <= 180.0 {
        0.5 * (h1p + h2p)
    } else if h1p + h2p < 360.0 {
        0.5 * (h1p + h2p + 360.0)
    } else {
        0.5 * (h1p + h2p - 360.0)
    };
    let t = 1.0
        - 0.17 * (hp_bar - 30.0).to_radians().cos()
        + 0.24 * (2.0 * hp_bar).to_radians().cos()
        + 0.32 * (3.0 * hp_bar + 6.0).to_radians().cos()
        - 0.20 * (4.0 * hp_bar - 63.0).to_radians().cos();
    let d_theta = 30.0 * (-((hp_bar - 275.0) / 25.0).powi(2)).exp();
    let cp_bar7 = cp_bar.powi(7);
    let r_c = 2.0 * (cp_bar7 / (cp_bar7 + 25.0_f64.powi(7))).sqrt();
    let l_term = (lp_bar - 50.0).powi(2);
    let s_l = 1.0 + (0.015 * l_term) / (20.0 + l_term).sqrt();
    let s_c = 1.0 + 0.045 * cp_bar;
    let s_h = 1.0 + 0.015 * cp_bar * t;
    let r_t = -(2.0 * d_theta).to_radians().sin() * r_c;
    let tl = d_lp / s_l;
    let tc = d_cp / s_c;
    let th = d_big_hp / s_h;
    (tl * tl + tc * tc + th * th + r_t * tc * th).max(0.0).sqrt()
}

pub(crate) fn masked_ssim(a: &RgbImage, b: &RgbImage, mask: &[bool]) -> Option<f64> {
    let luma = |px: [u8; 3]| 0.2126 * px[0] as f64 + 0.7152 * px[1] as f64 + 0.0722 * px[2] as f64;
    let mut n = 0usize;
    let (mut sx, mut sy) = (0.0, 0.0);
    for ((pa, pb), &m) in a.pixels().zip(b.pixels()).zip(mask) {
        if m {
            sx += luma(pa.0);
            sy += luma(pb.0);
            n += 1;
        }
    }
    if n < 2 {
        return None;
    }
    let nf = n as f64;
    let (mux, muy) = (sx / nf, sy / nf);
    let (mut vx, mut vy, mut cov) = (0.0, 0.0, 0.0);
    for ((pa, pb), &m) in a.pixels().zip(b.pixels()).zip(mask) {
        if m {
            let dx = luma(pa.0) - mux;
            let dy = luma(pb.0) - muy;
            vx += dx * dx;
            vy += dy * dy;
            cov += dx * dy;
        }
    }
    let (vx, vy, cov) = (vx / (nf - 1.0), vy / (nf - 1.0), cov / (nf - 1.0));
    let c1 = (0.01 * 255.0_f64).powi(2);
    let c2 = (0.03 * 255.0_f64).powi(2);
    let num = (2.0 * mux * muy + c1) * (2.0 * cov + c2);
    let den = (mux * mux + muy * muy + c1) * (vx + vy + c2);
    Some((num / den).clamp(-1.0, 1.0))
}

fn group_metrics(
    photo: &RgbImage,
    ren: &RgbImage,
    mask: &[bool],
    photo_road_rgb: [f64; 3],
    ren_road_rgb: [f64; 3],
    d: &DifferenceDef,
) -> Option<([f64; 3], [f64; 3], f64, f64, Option<f64>)> {
    let pw = balance(mean(photo, mask)?, photo_road_rgb);
    let rw = balance(mean(ren, mask)?, ren_road_rgb);
    let (lp, lr) = (lab(pw, d), lab(rw, d));
    Some((lp, lr, delta_e76(lp, lr), delta_e2000(lp, lr), masked_ssim(photo, ren, mask)))
}

pub(crate) fn row(panel: &Path, render: &Path, colours: &std::collections::BTreeMap<String, [u8; 3]>, d: &DifferenceDef) -> Option<Value> {
    let p = image::open(panel).ok()?.to_rgb8();
    let (w, h3) = p.dimensions();
    let h = h3 / 3;
    let photo = image::imageops::crop_imm(&p, 0, 0, w, h).to_image();
    let photo_labels = image::imageops::crop_imm(&p, 0, h, w, h).to_image();
    let map_labels = image::imageops::crop_imm(&p, 0, 2 * h, w, h).to_image();
    let ren = image::imageops::resize(&image::open(render).ok()?.to_rgb8(), w, h, image::imageops::FilterType::Triangle);
    let all_mask = vec![true; (w * h) as usize];
    let frame_ssim = masked_ssim(&photo, &ren, &all_mask);
    let (b, r) = (colours.get(&d.building)?, colours.get(&d.road)?);
    let is = |img: &RgbImage, c: &[u8; 3]| img.pixels().map(|px| px.0 == *c).collect::<Vec<bool>>();
    let both: Vec<bool> = is(&photo_labels, b).iter().zip(is(&map_labels, b)).map(|(a, m)| *a && m).collect();
    let (photo_road, map_road) = (is(&photo_labels, r), is(&map_labels, r));
    let count = |m: &[bool]| m.iter().filter(|x| **x).count();
    if count(&both) < d.min_px || count(&photo_road) < d.min_px || count(&map_road) < d.min_px {
        return Some(json!({"building_px": count(&both), "frame_ssim": frame_ssim, "reason": "too few building or road pixels on one side"}));
    }
    let photo_road_rgb = mean(&photo, &photo_road)?;
    let ren_road_rgb = mean(&ren, &map_road)?;
    let (lp, lr, de76, de2000, b_ssim) = group_metrics(&photo, &ren, &both, photo_road_rgb, ren_road_rgb, d)?;
    let mut groups = serde_json::Map::new();
    for (name, c) in colours {
        let g_mask: Vec<bool> = is(&photo_labels, c).iter().zip(is(&map_labels, c)).map(|(a, m)| *a && m).collect();
        let px = count(&g_mask);
        if px >= d.min_px {
            if let Some((glp, glr, gde76, gde2000, gssim)) = group_metrics(&photo, &ren, &g_mask, photo_road_rgb, ren_road_rgb, d) {
                groups.insert(name.clone(), json!({
                    "px": px,
                    "photo_lab": glp,
                    "render_lab": glr,
                    "delta_e76": gde76,
                    "delta_e2000": gde2000,
                    "ssim": gssim,
                }));
            }
        }
    }
    Some(json!({
        "building_px": count(&both),
        "photo_lab": lp,
        "render_lab": lr,
        "delta_e76": de76,
        "delta_e2000": de2000,
        "building_ssim": b_ssim,
        "frame_ssim": frame_ssim,
        "groups": groups,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn srgb_def() -> DifferenceDef {
        DifferenceDef {
            building: "building".into(),
            road: "road".into(),
            min_px: 4,
            full: 255.0,
            knee: 0.04045,
            slope: 12.92,
            offset: 0.055,
            gamma: 2.4,
            to_xyz: [
                [0.4124564, 0.3575761, 0.1804375],
                [0.2126729, 0.7151522, 0.0721750],
                [0.0193339, 0.1191920, 0.9503041],
            ],
            white: [0.95047, 1.0, 1.08883],
            epsilon: 0.008856,
            kappa: 903.3,
            lab_offset: 16.0 / 116.0,
            scale: [116.0, 500.0, 200.0],
            l_offset: 16.0,
        }
    }

    #[test]
    fn ciede2000_and_ssim_behave_as_expected() {
        let same = delta_e2000([50.0, 10.0, -5.0], [50.0, 10.0, -5.0]);
        assert!(same.abs() < 1e-9);
        let diff = delta_e2000([50.0, 2.5, 0.0], [50.0, 0.0, -2.5]);
        assert!(diff > 1.0 && diff < 10.0);

        let mut a = RgbImage::new(8, 8);
        let mut b = RgbImage::new(8, 8);
        for y in 0..8 {
            for x in 0..8 {
                let v = ((x + y) * 16) as u8;
                a.put_pixel(x, y, image::Rgb([v, v, v]));
                b.put_pixel(x, y, image::Rgb([v.saturating_add(4), v.saturating_add(4), v.saturating_add(4)]));
            }
        }
        let mask = vec![true; 64];
        assert!(masked_ssim(&a, &a, &mask).unwrap() > 0.9999);
        let s = masked_ssim(&a, &b, &mask).unwrap();
        assert!(s > 0.98 && s < 1.0);
    }

    #[test]
    fn row_reports_delta_e2000_ssim_and_group_breakdown() {
        let dir = std::env::temp_dir().join("verify_colour_metrics_test");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let panel_p = dir.join("panel.png");
        let render_p = dir.join("render.png");
        let mut panel = RgbImage::new(8, 12);
        let mut ren = RgbImage::new(8, 4);
        for y in 0..4 {
            for x in 0..8 {
                let is_b = y < 2;
                let rgb = if is_b { [180 + x as u8 * 5, 130, 100] } else { [110 + x as u8 * 2, 110 + x as u8 * 2, 110 + x as u8 * 2] };
                let lbl = if is_b { [200, 100, 50] } else { [90, 90, 90] };
                panel.put_pixel(x, y, image::Rgb(rgb));
                panel.put_pixel(x, y + 4, image::Rgb(lbl));
                panel.put_pixel(x, y + 8, image::Rgb(lbl));
                let r_rgb = if is_b { [175 + x as u8 * 5, 128, 98] } else { rgb };
                ren.put_pixel(x, y, image::Rgb(r_rgb));
            }
        }
        panel.save(&panel_p).unwrap();
        ren.save(&render_p).unwrap();
        let mut colours = std::collections::BTreeMap::new();
        colours.insert("building".into(), [200, 100, 50]);
        colours.insert("road".into(), [90, 90, 90]);
        let r = row(&panel_p, &render_p, &colours, &srgb_def()).unwrap();
        assert_eq!(r["building_px"], 16);
        assert!(r["delta_e2000"].as_f64().unwrap() < 3.0);
        assert!(r["building_ssim"].as_f64().unwrap() > 0.9);
        assert!(r["frame_ssim"].as_f64().unwrap() > 0.9);
        assert!(r["groups"]["building"]["delta_e2000"].as_f64().is_some());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
