use bevy::prelude::*;
use sim::map::{AreaKind, MapData, PropKind, Vec2 as MapVec2};

use crate::geom::{signed_area, to_bevy, Geo};
use crate::paint::{candy, mix, shade};
use crate::surface::Surface;
use crate::world_mesh::{centroid, vary};

const BAND_M: f32 = 60.0;
const REACH_M: f32 = 650.0;
const CELL_M: f32 = 13.0;

struct House {
    len: f32,
    wid: f32,
    height: f32,
    rise: f32,
    wall: Color,
    roof: Color,
}

#[derive(Default)]
struct Edge {
    houses: Vec<House>,
    built: f32,
    footprint: f32,
    trees: f32,
    tree_h: f32,
    wood: f32,
}

fn unit(h: u32) -> f32 {
    (h % 1000) as f32 / 1000.0
}

fn side(map: &MapData, p: MapVec2) -> (usize, f32) {
    [(0, -p.x), (1, p.x - map.width), (2, -p.y), (3, p.y - map.height)].into_iter().max_by(|a, b| a.1.total_cmp(&b.1)).unwrap()
}

fn edges(map: &MapData) -> Vec<Edge> {
    let mut e: Vec<Edge> = (0..4).map(|_| Edge::default()).collect();
    let near = |p: MapVec2| side(map, p).1 > -BAND_M;
    for (i, b) in map.buildings.iter().enumerate() {
        let c = centroid(&b.footprint);
        let area = signed_area(&b.footprint).abs();
        if area < 15.0 || b.kind == sim::map::BuildingKind::Shed {
            continue;
        }
        let (lo, hi) = b.footprint.iter().fold((MapVec2::new(f32::MAX, f32::MAX), MapVec2::new(f32::MIN, f32::MIN)), |(lo, hi), p| (MapVec2::new(lo.x.min(p.x), lo.y.min(p.y)), MapVec2::new(hi.x.max(p.x), hi.y.max(p.y))));
        let (wall, roof, sloped) = crate::world_mesh::building_paint(b, i, map);
        let (a, w) = ((hi.x - lo.x).max(hi.y - lo.y), (hi.x - lo.x).min(hi.y - lo.y));
        let house = House { len: a.min(40.0), wid: (area / a).clamp(4.0, w.max(4.0)), height: b.height, rise: if sloped { b.roof.rise_m.max(1.5) } else { 0.0 }, wall, roof };
        let k = if near(c) { side(map, c).0 } else { (i % 4) as usize };
        if near(c) {
            e[k].built += area;
        }
        e[k].footprint += area;
        e[k].houses.push(house);
    }
    for p in map.props.iter().filter(|p| p.kind == PropKind::Tree && near(p.pos)) {
        e[side(map, p.pos).0].trees += 1.0;
    }
    for t in &map.trees {
        if let Some(p) = map.props.get(t.prop as usize).filter(|p| near(p.pos)) {
            let k = side(map, p.pos).0;
            e[k].tree_h += t.height_m;
        }
    }
    for a in map.areas.iter().filter(|a| a.kind == AreaKind::Wood && a.polygon.len() > 2) {
        let c = centroid(&a.polygon);
        if near(c) {
            e[side(map, c).0].wood += signed_area(&a.polygon).abs();
        }
    }
    for (k, edge) in e.iter_mut().enumerate() {
        let band = BAND_M * if k < 2 { map.height } else { map.width };
        edge.tree_h = if edge.trees > 0.0 { edge.tree_h / edge.trees } else { 9.0 };
        edge.footprint /= edge.houses.len().max(1) as f32;
        edge.built /= band;
        edge.trees /= band;
        edge.wood /= band;
    }
    e
}

fn grid_angle(map: &MapData) -> f32 {
    let mut best = (0.0f32, 0.0f32);
    for w in &map.roads {
        for s in w.points.windows(2) {
            let (dx, dy) = (s[1].x - s[0].x, s[1].y - s[0].y);
            let len = dx.hypot(dy);
            if len > best.0 {
                best = (len, dy.atan2(dx));
            }
        }
    }
    best.1
}

fn ground_height(map: &MapData, far: f32, p: MapVec2) -> f32 {
    let c = MapVec2::new(p.x.clamp(0.0, map.width), p.y.clamp(0.0, map.height));
    let d = (p.x - c.x).hypot(p.y - c.y);
    let t = (d / 300.0).clamp(0.0, 1.0);
    let edge = map.ground_height(c);
    edge + (far - edge) * t * t * (3.0 - 2.0 * t)
}

pub fn build(map: &MapData, g: &mut Geo, ground: Color, surface: Surface) {
    let rim: Vec<f32> = (0..40).map(|k| {
        let t = k as f32 / 40.0 * 4.0;
        let (s, f) = (t.floor() as usize, t.fract());
        map.ground_height(match s { 0 => MapVec2::new(f * map.width, 0.0), 1 => MapVec2::new(map.width, f * map.height), 2 => MapVec2::new((1.0 - f) * map.width, map.height), _ => MapVec2::new(0.0, (1.0 - f) * map.height) })
    }).collect();
    let far = rim.iter().sum::<f32>() / rim.len() as f32;
    let h = |p: MapVec2| ground_height(map, far, p);
    let xs = [-1500.0, -900.0, -550.0, -350.0, -220.0, -140.0, -90.0, -55.0, -30.0, -15.0];
    let axis = |len: f32| -> Vec<f32> {
        let n = (len / 5.0).ceil() as usize;
        xs.iter().copied().chain((0..=n).map(|i| len * i as f32 / n as f32)).chain(xs.iter().rev().map(|x| len - x)).collect()
    };
    let (gx, gy) = (axis(map.width), axis(map.height));
    g.paint(ground, surface, 0.0);
    for i in 0..gx.len() - 1 {
        for j in 0..gy.len() - 1 {
            let (x0, x1, y0, y1) = (gx[i], gx[i + 1], gy[j], gy[j + 1]);
            if x0 >= 0.0 && x1 <= map.width && y0 >= 0.0 && y1 <= map.height {
                continue;
            }
            let v = |x: f32, y: f32| to_bevy(MapVec2::new(x, y), h(MapVec2::new(x, y)) - 0.02);
            g.quad(v(x0, y0), v(x1, y0), v(x1, y1), v(x0, y1), Vec3::Y);
        }
    }
    let edges = edges(map);
    let season = crate::season::now();
    let leaf = mix(mix(candy(74, 96, 52), candy(170, 120, 60), season.autumn * 0.7), candy(132, 120, 110), 1.0 - season.leaves);
    let ang = grid_angle(map);
    let (u, v) = (MapVec2::new(ang.cos(), ang.sin()), MapVec2::new(-ang.sin(), ang.cos()));
    let centre = MapVec2::new(map.width * 0.5, map.height * 0.5);
    let n = ((REACH_M + map.width) / CELL_M) as i32;
    for a in -n..=n {
        for b in -n..=n {
            let hash = vary(a as f32, b as f32, 9091);
            let (ju, jv) = ((unit(hash) - 0.5) * 0.5, (unit(hash >> 10) - 0.5) * 0.5);
            let (su, sv) = ((a as f32 + ju) * CELL_M, (b as f32 + jv) * CELL_M);
            let p = MapVec2::new(centre.x + u.x * su + v.x * sv, centre.y + u.y * su + v.y * sv);
            let (k, out) = side(map, p);
            if out < 14.0 || out > REACH_M {
                continue;
            }
            let e = &edges[k];
            let street = a.rem_euclid(7) == 0 || b.rem_euclid(4) == 0;
            let base = h(p);
            let roll = unit(hash >> 5);
            let house_p = (e.built * CELL_M * CELL_M / e.footprint.max(40.0)).min(0.9);
            if !street && roll < house_p && !e.houses.is_empty() {
                let hs = &e.houses[(hash >> 13) as usize % e.houses.len()];
                let (len, wid) = (hs.len.min(CELL_M * 0.9), hs.wid.min(CELL_M * 0.8));
                let q = Quat::from_rotation_y(ang);
                let c = to_bevy(p, base);
                let corner = |x: f32, z: f32, y: f32| c + q * Vec3::new(x * len * 0.5, y, z * wid * 0.5);
                g.colour(shade(hs.wall, 0.95));
                for (x0, z0, x1, z1) in [(-1.0, -1.0, 1.0, -1.0), (1.0, -1.0, 1.0, 1.0), (1.0, 1.0, -1.0, 1.0), (-1.0, 1.0, -1.0, -1.0)] {
                    let out = q * Vec3::new(x0 + x1, 0.0, z0 + z1);
                    g.quad(corner(x0, z0, -0.5), corner(x1, z1, -0.5), corner(x1, z1, hs.height), corner(x0, z0, hs.height), out);
                    if hs.rise > 0.0 && z0 == z1 {
                        g.tri(corner(x0, z0, hs.height), corner(x1, z1, hs.height), corner(0.0, z0, hs.height + hs.rise), out);
                    }
                }
                g.colour(hs.roof);
                if hs.rise > 0.0 {
                    for z in [-1.0f32, 1.0] {
                        g.quad(corner(-1.08, z * 1.08, hs.height - 0.1), corner(1.08, z * 1.08, hs.height - 0.1), corner(1.08, 0.0, hs.height + hs.rise), corner(-1.08, 0.0, hs.height + hs.rise), q * Vec3::new(0.0, 1.0, z));
                    }
                } else {
                    g.quad(corner(-1.0, -1.0, hs.height), corner(1.0, -1.0, hs.height), corner(1.0, 1.0, hs.height), corner(-1.0, 1.0, hs.height), Vec3::Y);
                }
                continue;
            }
            let tree_p = ((e.trees + e.wood * 0.02) * CELL_M * CELL_M * 0.7).min(1.6) * if street { 0.6 } else { 1.0 };
            let count = (tree_p + unit(hash >> 17)).floor() as u32;
            for t in 0..count {
                let th = vary(p.x + t as f32, p.y, 77);
                let tp = MapVec2::new(p.x + (unit(th) - 0.5) * CELL_M * 0.7, p.y + (unit(th >> 9) - 0.5) * CELL_M * 0.7);
                let ht = e.tree_h * (0.7 + 0.6 * unit(th >> 4));
                let (r, ry) = (ht * 0.3, ht * 0.32);
                let c = to_bevy(tp, h(tp) + ht - ry);
                g.colour(candy(90, 80, 72));
                g.taper(to_bevy(tp, h(tp) - 0.2), Vec3::Y, ht - ry, ht * 0.02, ht * 0.01, 3);
                g.paint(shade(leaf, 0.85 + 0.3 * unit(th >> 12)), Surface::Foliage, 0.0);
                let ph = unit(th >> 7) * 6.0;
                g.patch(4, 7, false, &|t, a| {
                    let phi = t * std::f32::consts::PI;
                    let bump = 0.85 + 0.15 * (a * 3.0 + ph).cos();
                    (c + Vec3::new(a.cos() * r * phi.sin() * bump, -ry * phi.cos(), a.sin() * r * phi.sin() * bump), shade(leaf, 0.8 + 0.25 * t))
                });
            }
        }
    }
}
