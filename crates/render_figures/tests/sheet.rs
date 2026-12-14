//! Lineup sheets: every kind front and side, people by age and by weather, poses, and gait strips,
//! drawn by a small z-buffer rasteriser (flat faces, one sun) into PNGs under target/figures/, to
//! look at without the engine. Run: cargo test --release -p render_figures --test sheet

use render_figures::defs::kinds;
use render_figures::math::{dot, sub, V3};
use render_figures::*;
use render_kit::Piece;
use std::path::PathBuf;

struct Canvas {
    w: usize,
    h: usize,
    rgb: Vec<[u8; 3]>,
    z: Vec<f64>,
}

/// a view: screen right, screen up, toward the eye
#[derive(Clone, Copy)]
struct View {
    right: V3,
    up: V3,
    eye: V3,
}

const FRONT: View = View { right: [0.0, 1.0, 0.0], up: [0.0, 0.0, 1.0], eye: [1.0, 0.0, 0.0] };
const SIDE: View = View { right: [1.0, 0.0, 0.0], up: [0.0, 0.0, 1.0], eye: [0.0, -1.0, 0.0] };
const QUARTER: View = View { right: [0.7071, 0.7071, 0.0], up: [0.0, 0.0, 1.0], eye: [0.6124, -0.6124, 0.5] };

impl Canvas {
    fn new(w: usize, h: usize) -> Canvas {
        Canvas { w, h, rgb: vec![[236, 238, 240]; w * h], z: vec![f64::MIN; w * h] }
    }

    fn line(&mut self, y: usize, x0: usize, x1: usize) {
        for x in x0..x1.min(self.w) {
            if y < self.h {
                self.rgb[y * self.w + x] = [150, 150, 150];
            }
        }
    }

    /// pieces drawn with world point `at` placed at pixel (px, py), `scale` px per metre
    fn draw(&mut self, pieces: &[Piece], v: View, at: V3, px: f64, py: f64, scale: f64) {
        let sun = render_figures::math::unit([0.4, -0.5, 0.8]);
        for p in pieces {
            let m = &p.mesh;
            for t in 0..m.positions.len() / 3 {
                let pts: Vec<V3> = (0..3).map(|k| m.positions[t * 3 + k].map(|c| c as f64)).collect();
                let mut n = m.normals[t * 3].map(|c| c as f64);
                if dot(n, v.eye) < 0.0 {
                    n = n.map(|c| -c);
                }
                let shade = 0.45 + 0.6 * dot(n, sun).max(0.0);
                let c = m.colours[t * 3].map(|x| ((x as f64) * shade).min(255.0) as u8);
                let s: Vec<(f64, f64, f64)> = pts.iter().map(|q| {
                    let d = sub(*q, at);
                    (px + dot(d, v.right) * scale, py - dot(d, v.up) * scale, dot(d, v.eye))
                }).collect();
                let (x0, x1) = (s.iter().map(|a| a.0).fold(f64::MAX, f64::min).max(0.0) as usize, s.iter().map(|a| a.0).fold(f64::MIN, f64::max).min(self.w as f64 - 1.0) as usize);
                let (y0, y1) = (s.iter().map(|a| a.1).fold(f64::MAX, f64::min).max(0.0) as usize, s.iter().map(|a| a.1).fold(f64::MIN, f64::max).min(self.h as f64 - 1.0) as usize);
                let area = (s[1].0 - s[0].0) * (s[2].1 - s[0].1) - (s[2].0 - s[0].0) * (s[1].1 - s[0].1);
                if area.abs() < 1e-12 {
                    continue;
                }
                for y in y0..=y1 {
                    for x in x0..=x1 {
                        let (fx, fy) = (x as f64 + 0.5, y as f64 + 0.5);
                        let w0 = ((s[1].0 - fx) * (s[2].1 - fy) - (s[2].0 - fx) * (s[1].1 - fy)) / area;
                        let w1 = ((s[2].0 - fx) * (s[0].1 - fy) - (s[0].0 - fx) * (s[2].1 - fy)) / area;
                        let w2 = 1.0 - w0 - w1;
                        if w0 < 0.0 || w1 < 0.0 || w2 < 0.0 {
                            continue;
                        }
                        let z = w0 * s[0].2 + w1 * s[1].2 + w2 * s[2].2;
                        let i = y * self.w + x;
                        if z > self.z[i] {
                            self.z[i] = z;
                            self.rgb[i] = c;
                        }
                    }
                }
            }
        }
    }

    fn save(&self, name: &str) {
        let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../target/figures");
        std::fs::create_dir_all(&dir).unwrap();
        let mut img = image::RgbImage::new(self.w as u32, self.h as u32);
        for (i, c) in self.rgb.iter().enumerate() {
            img.put_pixel((i % self.w) as u32, (i / self.w) as u32, image::Rgb(*c));
        }
        img.save(dir.join(name)).unwrap();
    }
}

fn flat(_: [f64; 2]) -> f64 {
    0.0
}

fn base(kind: &str, seed: u64, age: f64) -> Motion {
    Motion { kind: kind.into(), seed, age_years: age, gait: "walk".into(), mode: "ground".into(), time: 0.5, ..Default::default() }
}

fn pose_pieces(m: &Motion, w: &Weather) -> Vec<Piece> {
    let f = Figure::new(&m.spec(), w, lod::level(0.0)).unwrap();
    f.draw(&pose_at(&f, m, &flat).unwrap()).unwrap()
}

const MILD: Weather = Weather { air_c: 15.0, rain: false };

#[test]
fn sheets() {
    map::defs::init(&map::defs::test_root());
    // people by age, front and quarter
    let ages = [2.0, 6.0, 10.0, 15.0, 25.0, 35.0, 50.0, 65.0, 80.0];
    for (name, v) in [("people_front.png", FRONT), ("people_quarter.png", QUARTER), ("people_side.png", SIDE)] {
        let mut c = Canvas::new(1400, 360);
        for (i, a) in ages.iter().enumerate() {
            c.draw(&pose_pieces(&base("person", 100 + i as u64, *a), &MILD), v, [0.0; 3], 80.0 + 150.0 * i as f64, 330.0, 160.0);
        }
        c.line(331, 0, 1400);
        c.save(name);
    }
    // the same people dressed for the weather
    let weathers = [(-10.0, false), (2.0, false), (12.0, true), (18.0, false), (24.0, false), (32.0, false)];
    let mut c = Canvas::new(1500, 680);
    for row in 0..2u64 {
        for (i, (t, rain)) in weathers.iter().enumerate() {
            let m = base("person", 7 + row * 13, 30.0 + 10.0 * row as f64);
            let p = pose_pieces(&m, &Weather { air_c: *t, rain: *rain });
            c.draw(&p, QUARTER, [0.0; 3], 110.0 + 240.0 * i as f64, 320.0 + 340.0 * row as f64, 150.0);
        }
    }
    c.save("weather.png");
    // every animal kind, side and front
    let animals: Vec<String> = kinds().kind.keys().filter(|k| *k != "person").cloned().collect();
    for (name, v) in [("animals_side.png", SIDE), ("animals_front.png", FRONT), ("animals_quarter.png", QUARTER)] {
        let per = 5;
        let rows = animals.len().div_ceil(per);
        let mut c = Canvas::new(1500, 300 * rows);
        for (i, k) in animals.iter().enumerate() {
            let (col, row) = (i % per, i / per);
            let m = base(k, 3, 3.0);
            let f = Figure::new(&m.spec(), &MILD, lod::level(0.0)).unwrap();
            let scale = 180.0 / f.scale.max(0.2);
            c.draw(&f.draw(&pose_at(&f, &m, &flat).unwrap()).unwrap(), v, [0.0; 3], 150.0 + 300.0 * col as f64, 260.0 + 300.0 * row as f64, scale);
            c.line(261 + 300 * row, 300 * col + 20, 300 * col + 280);
        }
        c.save(name);
    }
    // gait strips: eight moments of a stride, side view
    let strips: [(&str, f64); 7] = [("person", 1.3), ("person", 4.0), ("red_fox", 1.0), ("red_fox", 2.5), ("red_fox", 7.0), ("cat", 0.7), ("feral_pigeon", 0.5)];
    let mut c = Canvas::new(1600, 230 * strips.len());
    for (r, (k, v)) in strips.iter().enumerate() {
        let m0 = base(k, 21, 30.0);
        let f = Figure::new(&m0.spec(), &MILD, lod::level(0.0)).unwrap();
        let s = gait::stride(&f, *v, 0.0).unwrap().unwrap();
        let scale = if *k == "person" { 110.0 } else { 90.0 } / f.scale;
        for i in 0..8 {
            let t = i as f64 / (8.0 * s.freq);
            let m = Motion { speed: *v, time: t, position: [v * t, 0.0, 0.0], ..m0.clone() };
            let pieces = f.draw(&pose_at(&f, &m, &flat).unwrap()).unwrap();
            c.draw(&pieces, SIDE, [v * t, 0.0, 0.0], 100.0 + 190.0 * i as f64, 200.0 + 230.0 * r as f64, scale);
        }
        c.line(201 + 230 * r, 0, 1600);
        println!("{k} at {v} m/s: {} stride {:.2} m at {:.2} Hz", s.gait, s.length, s.freq);
    }
    c.save("strides.png");
    // poses: a person and a raccoon in every activity, and the modes
    let keys = ["stand", "sit", "lie", "sleep", "chat", "phone", "water", "rake", "mow", "shoo", "eat", "drink", "rear", "hiss", "flee", "play_dead", "curl", "dig", "sniff", "groom", "look"];
    let props = [("phone", "phone"), ("water", "watering_can"), ("rake", "rake"), ("mow", "mower")];
    for (kind, file, scale) in [("person", "poses_person.png", 110.0), ("raccoon", "poses_raccoon.png", 260.0)] {
        let mut c = Canvas::new(1650, 3 * 260);
        for (i, k) in keys.iter().chain(["climb", "air", "swim", "squeeze"].iter()).enumerate() {
            let mode = if ["climb", "air", "swim", "squeeze"].contains(k) { *k } else { "ground" };
            let pose = if mode == "ground" { *k } else { "" };
            let prop = if kind == "person" { props.iter().find(|p| p.0 == *k).map_or("", |p| p.1) } else { "" };
            let m = Motion { pose: pose.into(), prop: prop.into(), mode: mode.into(), speed: if mode == "ground" { 0.0 } else { 0.5 }, time: 0.4, ..base(kind, 9, 40.0) };
            let (col, row) = (i % 9, i / 9);
            c.draw(&pose_pieces(&m, &MILD), QUARTER, [0.0; 3], 90.0 + 180.0 * col as f64, 230.0 + 260.0 * row as f64, scale);
        }
        c.save(file);
    }
}
