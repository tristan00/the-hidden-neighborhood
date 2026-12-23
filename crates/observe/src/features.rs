use crate::world::World;
use anyhow::Result;
use geo::{Area, BoundingRect, Centroid, Contains, Euclidean, Length};
use map::gx::{SegIndex, P};
use serde::Deserialize;
use std::fmt::Write;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Def {
    shared_m: f64,
    neighbours_m: f64,
    context_m: f64,
    road_reach: f64,
    lidar_step: f64,
    lidar_q: Vec<f64>,
}

struct Shape {
    c: P,
    area: f64,
    compact: f64,
    elong: f64,
    perim: f64,
}

fn shape(poly: &geo::MultiPolygon) -> Option<Shape> {
    let c = poly.centroid()?.0;
    let area = poly.unsigned_area();
    let perim: f64 = poly.0.iter().map(|p| Euclidean.length(p.exterior())).sum();
    let b = poly.bounding_rect()?;
    let (w, h) = (b.width(), b.height());
    Some(Shape { c, area, compact: if perim > 0.0 { 2.0 * std::f64::consts::TAU * area / (perim * perim) } else { 0.0 }, elong: w.max(h) / w.min(h).max(f64::EPSILON), perim })
}

pub fn table(w: &World) -> Result<String> {
    let d: Def = map::defs::load("features")?;
    let shapes: Vec<Option<Shape>> = w.bld.iter().map(|b| shape(&b.poly)).collect();
    let mut walls = SegIndex::new();
    for (i, b) in w.bld.iter().enumerate() {
        for p in &b.poly.0 {
            walls.add_line(&p.exterior().0, i);
        }
    }
    let mut roads = SegIndex::new();
    for e in &w.net.edges {
        roads.add_line(&e.pts, 0);
    }
    let lidar = w.raster("lidar").and_then(|r| r.band("height").map(|b| (r, b)));
    let mut out = String::from("fid\tclass\tarea\tperimeter\tcompactness\telongation\tshared_share\trow\tneighbours\troad_m\tctx_area_median\tctx_levels_median\tctx_same_class_share");
    for q in &d.lidar_q {
        let _ = write!(out, "\tlidar_q{:02.0}", q * map::units::decimal_scale(2));
    }
    out.push('\n');
    for (i, b) in w.bld.iter().enumerate() {
        let Some(s) = &shapes[i] else { continue };
        let pts: Vec<P> = b.poly.0.iter().flat_map(|p| p.exterior().0.iter().copied()).collect();
        let near_other = |p: P| walls.near(p, d.shared_m).is_some_and(|(_, _, j)| j != i);
        let shared = pts.iter().filter(|p| near_other(**p)).count() as f64 / pts.len().max(1) as f64;
        let mut row = vec![i];
        let mut k = 0;
        while k < row.len() {
            let j = row[k];
            for p in w.bld[j].poly.0.iter().flat_map(|p| p.exterior().0.iter().copied()) {
                if let Some((_, _, o)) = walls.near(p, d.shared_m) {
                    if !row.contains(&o) {
                        row.push(o);
                    }
                }
            }
            k += 1;
        }
        let around: Vec<usize> = (0..w.bld.len()).filter(|&j| j != i).filter(|&j| shapes[j].as_ref().is_some_and(|o| map::gx::dist(o.c, s.c) <= d.context_m)).collect();
        let neighbours = around.iter().filter(|&&j| shapes[j].as_ref().is_some_and(|o| map::gx::dist(o.c, s.c) <= d.neighbours_m)).count();
        let road = roads.near(s.c, d.road_reach).map_or(f64::NAN, |(_, dist, _)| dist);
        let mut ctx_areas: Vec<f64> = around.iter().filter_map(|&j| shapes[j].as_ref().map(|o| o.area)).collect();
        let ctx_area = map::median(&mut ctx_areas).unwrap_or(f64::NAN);
        let mut ctx_lvs: Vec<f64> = around.iter().filter_map(|&j| w.bld[j].b.levels).collect();
        let ctx_levels = map::median(&mut ctx_lvs).unwrap_or(f64::NAN);
        let same = around.iter().filter(|&&j| w.bld[j].b.class == b.b.class).count() as f64 / around.len().max(1) as f64;
        let _ = write!(out, "{}\t{}\t{:.1}\t{:.1}\t{:.3}\t{:.2}\t{shared:.3}\t{}\t{neighbours}\t{road:.1}\t{ctx_area:.1}\t{ctx_levels:.1}\t{same:.3}", b.claim.key(), b.b.class.as_deref().unwrap_or(""), s.area, s.perim, s.compact, s.elong, row.len());
        let mut z = vec![];
        if let (Some((r, band)), Some(bb)) = (lidar, b.poly.bounding_rect()) {
            let mut y = bb.min().y;
            while y <= bb.max().y {
                let mut x = bb.min().x;
                while x <= bb.max().x {
                    let p = P { x, y };
                    if b.poly.contains(&geo::Point(p)) {
                        z.extend(r.at(band, p).map(f64::from));
                    }
                    x += d.lidar_step;
                }
                y += d.lidar_step;
            }
        }
        z.sort_by(|a, b| a.total_cmp(b));
        for q in &d.lidar_q {
            let v = if z.is_empty() { f64::NAN } else { z[((z.len() - 1) as f64 * q).round() as usize] };
            let _ = write!(out, "\t{v:.2}");
        }
        out.push('\n');
    }
    Ok(out)
}

pub fn dump(w: &World) -> Result<()> {
    let Some(dir) = std::env::var_os("MAPMAKER_DUMP_FEATURES") else { return Ok(()) };
    std::fs::create_dir_all(&dir)?;
    std::fs::write(std::path::Path::new(&dir).join("features.tsv"), table(w)?)?;
    Ok(())
}
