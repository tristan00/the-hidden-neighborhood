use map::gx::P;
use observe::world::World;
use anyhow::Result;
use serde::Deserialize;

#[derive(Deserialize)]
struct Def {
    image: String,
    inset: f64,
    vegetation: Vec<String>,
    keep: [f64; 2],
    min_pixels: usize,
    pavement: Vec<String>,
    pavement_stride: usize,
    gain_valid: [f64; 2],
}

type Rgb = [f64; 3];

pub fn run(w: &mut World) -> Result<()> {
    let d: Def = w.def("roof_colour")?;
    let img = w.raster(&d.image).cloned();
    let bands = img.as_ref().and_then(|i| Some([i.band("red")?, i.band("green")?, i.band("blue")?]));
    let cover = w.cover.clone();
    let mut gain = [1.0; 3];
    if let (Some(img), Some(bd), Some(cov)) = (&img, bands, &cover) {
        let names: Vec<&str> = d.pavement.iter().map(String::as_str).collect();
        let m = cov.mask(&names, &w.bounds, 0.0);
        let (mut sum, mut n) = ([0f64; 3], 0usize);
        for k in (0..m.v.len()).filter(|k| m.v[*k]).step_by(d.pavement_stride.max(1)) {
            let p = P { x: m.x0 + ((k % m.nx) as f64 + 0.5) * m.cell, y: m.y0 + ((k / m.nx) as f64 + 0.5) * m.cell };
            if let Some((ix, iy)) = img.index(p) {
                let rgb = [0, 1, 2].map(|ch| img.get(bd[ch], ix, iy) as f64);
                if rgb.iter().all(|v| v.is_finite()) && rgb[0] + rgb[1] + rgb[2] > 0.0 {
                    sum[0] += rgb[0];
                    sum[1] += rgb[1];
                    sum[2] += rgb[2];
                    n += 1;
                }
            }
        }
        let grey = sum.iter().sum::<f64>() / sum.len() as f64;
        let g: Vec<f64> = sum.iter().map(|s| grey / s.max(f64::MIN_POSITIVE)).collect();
        if n >= d.min_pixels && g.iter().all(|x| x.is_finite() && *x >= d.gain_valid[0] && *x <= d.gain_valid[1]) {
            gain = [g[0], g[1], g[2]];
            w.ledger.param("roof_colour.white_balance", serde_json::json!(gain), true, n);
        } else {
            w.ledger.gap("roof colour white balance", format!("{n} pavement pixels, gains {g:?} outside {:?}: none applied", d.gain_valid));
        }
    }
    let mut haze = [0.0f64; 3];
    if let (Some(img), Some(bd)) = (&img, bands) {
        let stride = d.pavement_stride.max(1);
        let mut dark: [Vec<f64>; 3] = [vec![], vec![], vec![]];
        for iy in (0..img.h).step_by(stride * 2) {
            for ix in (0..img.w).step_by(stride * 2) {
                let rgb = [0, 1, 2].map(|ch| img.get(bd[ch], ix, iy) as f64);
                if rgb.iter().all(|v| v.is_finite()) && rgb[0] + rgb[1] + rgb[2] > 0.0 {
                    for ch in 0..3 {
                        dark[ch].push(rgb[ch] * gain[ch]);
                    }
                }
            }
        }
        if dark[0].len() >= d.min_pixels {
            for ch in 0..3 {
                dark[ch].sort_by(|a, b| a.total_cmp(b));
                let q02 = dark[ch][((dark[ch].len() - 1) as f64 * 0.02) as usize];
                if q02.is_finite() {
                    haze[ch] = ((q02 - 24.0).max(0.0) * 0.65).min(45.0);
                }
            }
            w.ledger.param("roof_colour.haze_floor", serde_json::json!(haze), true, dark[0].len());
        }
    }
    let veg: Vec<&str> = d.vegetation.iter().map(String::as_str).collect();
    let (mut stated, mut imaged) = (0, 0);
    let mut unread = vec![];
    enum ColourRes {
        Stated(Vec<u8>),
        Imaged(Vec<u8>, Option<String>),
        None(Option<String>),
    }
    let results: Vec<ColourRes> = {
        use rayon::prelude::*;
        w.bld
            .par_iter()
            .map(|b| {
                let raw = b.claim.s("roof_colour");
                if let Some(rgb) = raw.and_then(map::colour::parse) {
                    return ColourRes::Stated(rgb.to_vec());
                }
                let bad = raw.map(ToString::to_string);
                let (Some(img), Some(bd)) = (&img, bands) else { return ColourRes::None(bad) };
                let inner = geo::Buffer::buffer(&b.poly, -d.inset);
                let mut px: Vec<(f64, Rgb)> = vec![];
                for p in crate::roof_lidar::sample::grid(&inner, img.pixel_m()) {
                    if cover.as_ref().and_then(|c| c.at(p)).is_some_and(|k| veg.contains(&k)) {
                        continue;
                    }
                    if let Some((ix, iy)) = img.index(p) {
                        let raw_rgb = [0, 1, 2].map(|ch| img.get(bd[ch], ix, iy) as f64);
                        if !raw_rgb.iter().all(|v| v.is_finite()) || raw_rgb[0] + raw_rgb[1] + raw_rgb[2] <= 0.0 {
                            continue;
                        }
                        let c = [0, 1, 2].map(|ch| {
                            let raw_c = raw_rgb[ch] * gain[ch];
                            let sc = 255.0 / (255.0 - haze[ch] * 0.65).max(120.0);
                            ((raw_c - haze[ch]).max(0.0) * sc).min(255.0)
                        });
                        if c.iter().all(|v| v.is_finite()) {
                            px.push((c[0] + c[1] + c[2], c));
                        }
                    }
                }
                if px.len() < d.min_pixels {
                    return ColourRes::None(bad);
                }
                px.sort_unstable_by(|a, b| a.0.total_cmp(&b.0));
                let (lo, hi) = (((px.len() - 1) as f64 * d.keep[0]).round() as usize, ((px.len() - 1) as f64 * d.keep[1]).round() as usize);
                if lo > hi || hi >= px.len() {
                    return ColourRes::None(bad);
                }
                let kept = &px[lo..=hi];
                let n = kept.len() as f64;
                let mean: Vec<u8> = (0..3).map(|i| (kept.iter().map(|x| x.1[i]).sum::<f64>() / n).round().clamp(0.0, u8::MAX as f64) as u8).collect();
                if mean == [0, 0, 0] {
                    return ColourRes::None(bad);
                }
                ColourRes::Imaged(mean, bad)
            })
            .collect()
    };
    for (b, res) in w.bld.iter_mut().zip(results) {
        match res {
            ColourRes::Stated(rgb) if rgb.len() >= 3 => {
                b.b.roof_colour = Some([rgb[0], rgb[1], rgb[2]]);
                b.b.attr_sources.insert("roof_colour".into(), b.b.source.clone());
                stated += 1;
            }
            ColourRes::Imaged(mean, bad) if mean.len() >= 3 => {
                if let Some(r) = bad {
                    unread.push(r);
                }
                b.b.roof_colour = Some([mean[0], mean[1], mean[2]]);
                b.b.attr_sources.insert("roof_colour".into(), d.image.clone());
                imaged += 1;
            }
            ColourRes::Stated(_) | ColourRes::Imaged(_, None) | ColourRes::None(None) => {
                b.b.roof_colour = None;
            }
            ColourRes::Imaged(_, Some(r)) | ColourRes::None(Some(r)) => {
                unread.push(r);
                b.b.roof_colour = None;
            }
        }
    }
    w.ledger.observe("roof colours stated by a source", stated);
    w.ledger.observe("roof colours from the orthophoto (vegetation left out, shadows trimmed, white-balanced)", imaged);
    if imaged > 0 {
        w.ledger.gap("orthophoto roof colours checked against train-split street photos", "the street reader outputs facade material and colour only: orthophoto roof colours are kept unchecked");
    }
    if !unread.is_empty() {
        w.ledger.gap("roof colours stated in a form not read (defs/colours.toml)", format!("{} roofs: {:?}", unread.len(), map::ledger::examples(unread.iter())));
    }
    let unknown = w.bld.iter().filter(|b| b.b.roof_material.is_none() && b.b.roof_colour.is_none()).count();
    if unknown > 0 {
        w.ledger.gap("roof materials and colours", format!("{unknown} roofs: no source states the material and no orthophoto gives the colour"));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use map::claims::{ByKind, Claim, Geom};
    use map::gx;
    use map::ledger::Ledger;
    use map::proj::Proj;
    use map::raster::{Band, Raster};
    use observe::world::{Bld, Place};

    #[test]
    fn nan_pixels_do_not_turn_roofs_black_and_valid_pixels_survive() {
        map::defs::init(&std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../.."));
        let (w_px, h_px) = (80usize, 80usize);
        let mut r = vec![f32::NAN; w_px * h_px];
        let mut g = vec![f32::NAN; w_px * h_px];
        let mut b = vec![f32::NAN; w_px * h_px];
        for iy in 0..h_px {
            for ix in 0..w_px {
                if ix >= 40 && ix < 55 && iy < 40 {
                    r[iy * w_px + ix] = 150.0;
                    g[iy * w_px + ix] = 75.0;
                    b[iy * w_px + ix] = 55.0;
                }
                if ix < 35 && iy < 35 {
                    r[iy * w_px + ix] = 160.0;
                    g[iy * w_px + ix] = 80.0;
                    b[iy * w_px + ix] = 60.0;
                }
            }
        }
        let proj = Proj::new(0.0, 0.0);
        let (slat, wlon) = proj.inv(P { x: -40.0, y: -40.0 });
        let (nlat, elon) = proj.inv(P { x: 40.0, y: 40.0 });
        let (wm, sm) = map::proj::merc(slat, wlon);
        let (em, nm) = map::proj::merc(nlat, elon);
        let ortho = Raster {
            source: "ortho".into(),
            bands: vec!["red".into(), "green".into(), "blue".into()],
            w: w_px,
            h: h_px,
            data: vec![Band::F32(r), Band::F32(g), Band::F32(b)],
            merc: [wm, sm, em, nm],
            proj,
            shift: P { x: 0.0, y: 0.0 },
        };
        let mut world = World::new(Place { lat: 0.0, lon: 0.0, half: 40.0, label: "t".into() }, ByKind::new(vec![]), vec![], Ledger::default());
        world.rasters.push(ortho);
        let mk_bld = |id: usize, x0: f64, y0: f64, x1: f64, y1: f64| {
            let poly = gx::mp(gx::rect_poly(x0, y0, x1, y1));
            let claim = Claim {
                source: "osm".into(),
                unit: "osm".into(),
                fid: format!("{id}"),
                kind: "building".into(),
                geom: Geom::Area(poly.clone()),
                attrs: Default::default(),
                priority: 50,
                attrs_only: false,
            };
            Bld { b: map::area::ObservedBuilding { id, ..Default::default() }, poly, claim }
        };
        world.bld.push(mk_bld(1, -19.0, -19.0, -1.0, -1.0));
        world.bld.push(mk_bld(2, 1.0, 1.0, 19.0, 19.0));
        run(&mut world).expect("roof_colour succeeds");
        assert_eq!(world.bld[0].b.roof_colour, None);
        let col = world.bld[1].b.roof_colour.expect("partial finite pixels should produce valid colour");
        assert_ne!(col, [0, 0, 0]);
        assert!(col[0] > col[1] && col[1] > col[2]);
    }
}
