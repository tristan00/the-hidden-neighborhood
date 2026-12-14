//! Floor-plan sheets (EVL-109): one sheet per building with an interior, one panel per level, each
//! drawn from map.json alone: rooms filled by kind, inner walls, doors by kind, the windows and
//! doors of the outer walls that cut that level, stairs, furniture, the outline, and a north mark.
//! How filled interiors are reviewed by eye; `floorplans/index.json` gives each colour's meaning.

use map::layers::{Interior, Level};
use map::schema::{Building, Map};
use anyhow::{Context, Result};
use serde::Deserialize;
use serde_json::json;
use std::collections::BTreeMap;
use std::path::Path;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Def {
    /// scale (px per m), margin around the outline (m), gap between panels (px)
    px_per_m: f64,
    margin: f64,
    gap: u32,
    background: [u8; 3],
    outline: [u8; 3],
    wall: [u8; 3],
    stair: [u8; 3],
    furniture: [u8; 3],
    north: [u8; 3],
    /// room fill by kind, and for kinds not listed
    room: BTreeMap<String, [u8; 3]>,
    room_other: [u8; 3],
    /// inner door and outer opening colours by kind, and for kinds not listed
    opening: BTreeMap<String, [u8; 3]>,
    opening_other: [u8; 3],
    /// size of a door, furniture or north mark (px)
    mark: i64,
}

struct Panel<'a> {
    img: &'a mut image::RgbImage,
    x0: f64,
    y1: f64,
    ox: i64,
    k: f64,
    w: i64,
    h: i64,
}

impl Panel<'_> {
    fn px(&self, p: [f64; 2]) -> (f64, f64) {
        ((p[0] - self.x0) * self.k, (self.y1 - p[1]) * self.k)
    }
    fn dot(&mut self, x: i64, y: i64, c: [u8; 3]) {
        if x >= 0 && y >= 0 && x < self.w && y < self.h {
            self.img.put_pixel((x + self.ox) as u32, y as u32, image::Rgb(c));
        }
    }
    fn line(&mut self, a: [f64; 2], b: [f64; 2], c: [u8; 3]) {
        let (pa, pb) = (self.px(a), self.px(b));
        let n = (pb.0 - pa.0).abs().max((pb.1 - pa.1).abs()).ceil().max(1.0) as i64;
        for s in 0..=n {
            let t = s as f64 / n as f64;
            self.dot((pa.0 + (pb.0 - pa.0) * t) as i64, (pa.1 + (pb.1 - pa.1) * t) as i64, c);
        }
    }
    fn square(&mut self, p: [f64; 2], r: i64, c: [u8; 3]) {
        let (x, y) = self.px(p);
        for dy in -r..=r {
            for dx in -r..=r {
                self.dot(x as i64 + dx, y as i64 + dy, c);
            }
        }
    }
    fn fill(&mut self, rings: &[Vec<[f64; 2]>], c: [u8; 3]) {
        let rs: Vec<Vec<(f64, f64)>> = rings.iter().map(|r| r.iter().chain(r.first()).map(|p| self.px(*p)).collect()).collect();
        let (w, h) = (self.w, self.h);
        let mut cells = vec![];
        map::scan::scan_fill(&rs, w, h, |x, y| cells.push((x, y)));
        for (x, y) in cells {
            self.dot(x, y, c);
        }
    }
    fn rings(&mut self, rings: &[Vec<[f64; 2]>], c: [u8; 3]) {
        for r in rings {
            for (a, b) in r.iter().zip(r.iter().cycle().skip(1)) {
                self.line(*a, *b, c);
            }
        }
    }
}

/// a point `along` metres from edge `e`'s first point of ring `r`
fn on_edge(r: &[[f64; 2]], e: usize, along: f64) -> Option<[f64; 2]> {
    let (a, b) = (r.get(e)?, r.get((e + 1) % r.len())?);
    let l = (b[0] - a[0]).hypot(b[1] - a[1]);
    (l > 0.0).then(|| [a[0] + (b[0] - a[0]) * along / l, a[1] + (b[1] - a[1]) * along / l])
}

fn panel(d: &Def, img: &mut image::RgbImage, ox: i64, pw: i64, ph: i64, b: &Building, lv: &Level, bounds: [f64; 4]) {
    let mut p = Panel { img, x0: bounds[0], y1: bounds[3], ox, k: d.px_per_m, w: pw, h: ph };
    for room in &lv.rooms {
        p.fill(&room.rings, *d.room.get(&room.kind).unwrap_or(&d.room_other));
    }
    p.rings(&b.rings, d.outline);
    for w in &lv.walls {
        for s in w.line.windows(2) {
            p.line(s[0], s[1], d.wall);
        }
    }
    for st in &lv.stairs {
        p.line(st.from, st.to, d.stair);
    }
    for dr in &lv.doors {
        p.square(dr.p, d.mark / 2, *d.opening.get(&dr.kind).unwrap_or(&d.opening_other));
    }
    for f in &lv.furniture {
        p.square(f.p, d.mark / 2, d.furniture);
    }
    // the outer walls' openings whose span of height crosses this level
    for o in b.openings.iter().filter(|o| o.part.is_none() && o.sill < lv.z + lv.height && o.sill + o.height > lv.z) {
        if let Some(q) = b.rings.get(o.ring).and_then(|r| on_edge(r, o.edge, o.along)) {
            p.square(q, d.mark / 2, *d.opening.get(&o.kind).unwrap_or(&d.opening_other));
        }
    }
    // north: a bar up from the panel's top left corner
    for y in 0..d.mark * 2 {
        p.dot(d.mark, y, d.north);
    }
}

/// one sheet for a building's interior
fn sheet(d: &Def, b: &Building, it: &Interior) -> image::RgbImage {
    let pts = b.rings.iter().flatten();
    let bx = pts.fold([f64::INFINITY, f64::INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY], |a, p| [a[0].min(p[0]), a[1].min(p[1]), a[2].max(p[0]), a[3].max(p[1])]);
    let bounds = [bx[0] - d.margin, bx[1] - d.margin, bx[2] + d.margin, bx[3] + d.margin];
    let pw = ((bounds[2] - bounds[0]) * d.px_per_m).ceil().max(1.0) as i64;
    let ph = ((bounds[3] - bounds[1]) * d.px_per_m).ceil().max(1.0) as i64;
    let n = it.levels.len().max(1) as i64;
    let g = d.gap as i64;
    let mut img = image::RgbImage::from_pixel((n * (pw + g)) as u32, ph as u32, image::Rgb(d.background));
    for (i, lv) in it.levels.iter().enumerate() {
        panel(d, &mut img, i as i64 * (pw + g), pw, ph, b, lv, bounds);
    }
    img
}

/// every interior of the map drawn to `<dir>/floorplans/b<building>.png`; returns the count
pub fn run(dir: &Path) -> Result<usize> {
    let d: Def = map::defs::load("report")?;
    let map: Map = serde_json::from_slice(&std::fs::read(dir.join("map.json")).context("map.json")?)?;
    let out = dir.join("floorplans");
    std::fs::create_dir_all(&out)?;
    let mut list = vec![];
    for it in &map.interiors {
        let b = map.buildings.get(it.building).with_context(|| format!("interior of building {} which is not in the map", it.building))?;
        let f = out.join(format!("b{}.png", it.building));
        sheet(&d, b, it).save(&f)?;
        list.push(json!({"building": it.building, "levels": it.levels.len(), "filled_by": it.filled_by, "file": f}));
    }
    std::fs::write(out.join("index.json"), serde_json::to_vec_pretty(&json!({"sheets": list, "room_colours": d.room, "opening_colours": d.opening, "one_panel_per_level": "left to right, lowest first; a bar at each panel's top left points north"}))?)?;
    Ok(map.interiors.len())
}

#[cfg(test)]
mod tests {
    use super::*;
    use map::layers::{InnerDoor, InnerWall, Room, Stair};

    #[test]
    fn draws_one_panel_per_level_with_rooms_and_walls() {
        map::defs::init(&map::defs::test_root());
        let d: Def = map::defs::load("report").unwrap();
        let b = Building { rings: vec![vec![[0.0, 0.0], [10.0, 0.0], [10.0, 8.0], [0.0, 8.0]]], ..Default::default() };
        let room = |kind: &str, x0: f64, x1: f64| Room { kind: kind.into(), rings: vec![vec![[x0, 0.0], [x1, 0.0], [x1, 8.0], [x0, 8.0]]], ..Default::default() };
        let lv = |z: f64| Level { z, height: 3.0, rooms: vec![room("kitchen", 0.0, 5.0), room("living", 5.0, 10.0)], walls: vec![InnerWall { line: vec![[5.0, 0.0], [5.0, 8.0]], thickness: 0.1, ..Default::default() }], doors: vec![InnerDoor { p: [5.0, 4.0], dir: [1.0, 0.0], width: 0.9, kind: "door".into(), ..Default::default() }], stairs: vec![Stair { from: [1.0, 1.0], to: [1.0, 4.0], width: 0.9, to_level: 1, ..Default::default() }], ..Default::default() };
        let it = Interior { building: 0, levels: vec![lv(0.0), lv(3.0)], ..Default::default() };
        let img = sheet(&d, &b, &it);
        let pw = ((10.0 + 2.0 * d.margin) * d.px_per_m).ceil() as u32;
        assert_eq!(img.width(), 2 * (pw + d.gap));
        // the kitchen's colour inside the first panel's left room, the living room's in the right
        let at = |x: f64, y: f64| img.get_pixel(((x + d.margin) * d.px_per_m) as u32, ((8.0 + d.margin - y) * d.px_per_m) as u32).0;
        assert_eq!(at(2.5, 6.0), d.room["kitchen"]);
        assert_eq!(at(7.5, 6.0), d.room["living"]);
    }
}
