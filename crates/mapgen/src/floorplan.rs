use area::geom::{bbox, centroid};
use sim::map::{point_in_polygon, Interior, LevelKind, MapData, PassageKind, RoomKind, Vec2};

const PX: f32 = 40.0;
const PAD: f32 = 24.0;
const FONT: [u16; 26] = [
    0b010_101_111_101_101, 0b110_101_110_101_110, 0b011_100_100_100_011, 0b110_101_101_101_110, 0b111_100_110_100_111, 0b111_100_110_100_100, 0b011_100_101_101_011,
    0b101_101_111_101_101, 0b111_010_010_010_111, 0b001_001_001_101_010, 0b101_101_110_101_101, 0b100_100_100_100_111, 0b101_111_111_101_101, 0b110_101_101_101_101,
    0b010_101_101_101_010, 0b110_101_110_100_100, 0b010_101_101_110_011, 0b110_101_110_101_101, 0b011_100_010_001_110, 0b111_010_010_010_010, 0b101_101_101_101_111,
    0b101_101_101_101_010, 0b101_101_111_111_101, 0b101_101_010_101_101, 0b101_101_010_010_010, 0b111_001_010_100_111,
];

struct Sheet {
    w: usize,
    h: usize,
    px: Vec<u8>,
}

impl Sheet {
    fn dot(&mut self, x: i32, y: i32, c: [u8; 3]) {
        if x >= 0 && y >= 0 && (x as usize) < self.w && (y as usize) < self.h {
            let i = (y as usize * self.w + x as usize) * 3;
            self.px[i..i + 3].copy_from_slice(&c);
        }
    }

    fn fill(&mut self, poly: &[Vec2], c: [u8; 3]) {
        let (lo, hi) = bbox(poly);
        for y in lo.y.floor() as i32..=hi.y.ceil() as i32 {
            for x in lo.x.floor() as i32..=hi.x.ceil() as i32 {
                if point_in_polygon(Vec2::new(x as f32 + 0.5, y as f32 + 0.5), poly) {
                    self.dot(x, y, c);
                }
            }
        }
    }

    fn line(&mut self, a: Vec2, b: Vec2, half: f32, c: [u8; 3]) {
        let n = ((b - a) / a.dist(b).max(1e-3)).perp() * half;
        self.fill(&[a + n, b + n, b - n, a - n], c);
    }

    fn text(&mut self, at: Vec2, word: &str, scale: i32, c: [u8; 3]) {
        let letters: Vec<u8> = word.bytes().filter(u8::is_ascii_alphabetic).take(3).map(|b| b.to_ascii_uppercase() - b'A').collect();
        let x0 = at.x as i32 - letters.len() as i32 * scale * 2;
        for (i, l) in letters.iter().enumerate() {
            for bit in 0..15 {
                if FONT[*l as usize] >> (14 - bit) & 1 == 1 {
                    for d in 0..scale * scale {
                        self.dot(x0 + i as i32 * scale * 4 + (bit % 3) * scale + d % scale, at.y as i32 - scale * 2 + (bit / 3) * scale + d / scale, c);
                    }
                }
            }
        }
    }
}

fn tint(k: RoomKind) -> [u8; 3] {
    match k {
        RoomKind::Hall => [226, 220, 204],
        RoomKind::Living => [198, 218, 240],
        RoomKind::Kitchen => [250, 226, 170],
        RoomKind::Dining => [240, 206, 190],
        RoomKind::Bedroom => [216, 200, 236],
        RoomKind::Bathroom => [178, 226, 226],
        RoomKind::Office => [204, 230, 200],
        RoomKind::GarageBay => [186, 192, 200],
        RoomKind::Utility | RoomKind::Storage => [200, 196, 188],
        _ => [222, 222, 222],
    }
}

fn panel(sheet: &mut Sheet, m: &MapData, it: &Interior, li: usize, at: Vec2, px: f32) {
    let b = &m.buildings[it.building as usize];
    let (lo, hi) = bbox(&b.footprint);
    let to = |p: Vec2| Vec2::new(at.x + (p.x - lo.x) * px, at.y + (hi.y - p.y) * px);
    let all = |p: &[Vec2]| p.iter().map(|q| to(*q)).collect::<Vec<_>>();
    let l = it.levels[li];
    let (fz, cz) = (l.floor_z - b.base_m, l.ceiling_z - b.base_m);
    let here = |z: f32| (z - l.floor_z).abs() < 0.3;
    let upper_part_only = l.kind == LevelKind::Storey && fz + 1.4 > b.height && !b.parts.is_empty();
    let is_upper_storey = l.kind == LevelKind::Storey && it.levels.iter().take(li).any(|prev| prev.kind == LevelKind::Storey);
    if upper_part_only {
        sheet.fill(&all(&b.footprint), [205, 205, 205]);
        for pt in b.parts.iter().filter(|pt| b.part_covers_level(pt, fz, cz)) {
            sheet.fill(&all(&pt.outline), [255, 255, 255]);
        }
    } else {
        sheet.fill(&all(&b.footprint), [255, 255, 255]);
        if is_upper_storey && b.parts.iter().any(|pt| pt.top_m >= cz - 0.45) {
            for pt in b.parts.iter().filter(|pt| pt.top_m < fz + 1.4) {
                sheet.fill(&all(&pt.outline), [205, 205, 205]);
            }
        }
    }
    for hole in &b.holes {
        sheet.fill(&all(hole), [110, 110, 110]);
    }
    for r in it.rooms.iter().filter(|r| r.level as usize == li) {
        sheet.fill(&all(&r.outline), tint(r.kind));
    }
    for p in it.passages.iter().filter(|p| p.kind == PassageKind::Stair && (here(p.bottom_z) || here(p.floor_at(1.0)))) {
        sheet.line(to(p.a), to(p.b), p.half_width_m * px, [150, 150, 150]);
        let n = ((p.b - p.a) / p.length()).perp() * p.half_width_m;
        for k in 0..(p.length() / 0.25) as usize {
            let c = p.a.lerp(p.b, k as f32 * 0.25 / p.length());
            sheet.line(to(c - n), to(c + n), 0.6, if here(p.bottom_z) { [90, 90, 90] } else { [200, 200, 200] });
        }
    }
    for f in it.furniture.iter().filter(|f| f.level as usize == li) {
        sheet.fill(&all(&f.corners()), [120, 104, 88]);
        let inner = sim::map::Furniture { half: f.half - Vec2::new(0.04, 0.04), ..*f };
        sheet.fill(&all(&inner.corners()), [238, 232, 222]);
        sheet.text(to(f.centre), &format!("{:?}", f.kind), 2, [70, 50, 40]);
    }
    for w in it.walls.iter().filter(|w| w.level as usize == li) {
        sheet.line(to(w.a), to(w.b), 2.5, [40, 40, 40]);
    }
    let edge: Vec<Vec2> = all(&b.footprint);
    let fp_col = if upper_part_only { [145, 145, 145] } else { [20, 20, 20] };
    for k in 0..edge.len() {
        sheet.line(edge[k], edge[(k + 1) % edge.len()], 3.5, fp_col);
    }
    if upper_part_only {
        for pt in b.parts.iter().filter(|pt| b.part_covers_level(pt, fz, cz)) {
            let pe: Vec<Vec2> = all(&pt.outline);
            for k in 0..pe.len() {
                sheet.line(pe[k], pe[(k + 1) % pe.len()], 3.5, [20, 20, 20]);
            }
        }
    }
    for hole in &b.holes {
        let he: Vec<Vec2> = all(hole);
        for k in 0..he.len() {
            sheet.line(he[k], he[(k + 1) % he.len()], 3.0, [20, 20, 20]);
        }
    }
    for p in it.passages.iter().filter(|p| here(p.bottom_z) || p.kind == PassageKind::CatFlap && here(p.bottom_z - 0.1)) {
        let c = match p.kind {
            PassageKind::Doorway => [255, 255, 255],
            PassageKind::InnerDoorGap => [214, 150, 80],
            PassageKind::DoorGap | PassageKind::OpenDoor => [40, 170, 70],
            PassageKind::GarageDoorGap => [235, 120, 20],
            PassageKind::CatFlap => [230, 40, 200],
            _ => continue,
        };
        sheet.line(to(p.a), to(p.b), p.half_width_m * px, c);
    }
    for w in it.windows.iter().filter(|w| w.level as usize == li) {
        sheet.line(to(w.a), to(w.b), 2.5, [60, 130, 240]);
    }
    for s in it.stashes.iter().filter(|s| s.level as usize == li) {
        sheet.line(to(s.pos), to(s.pos + Vec2::new(0.01, 0.0)), 4.0, [220, 40, 40]);
    }
    for r in it.rooms.iter().filter(|r| r.level as usize == li) {
        sheet.text(to(centroid(&r.outline)), &format!("{:?}", r.kind), 3, [30, 30, 120]);
    }
}

fn compass(sheet: &mut Sheet, c: Vec2) {
    let r = 28.0;
    sheet.line(c, Vec2::new(c.x, c.y - r), 2.5, [220, 50, 40]);
    sheet.line(c, Vec2::new(c.x, c.y + r), 2.0, [240, 240, 240]);
    sheet.line(Vec2::new(c.x - r, c.y), Vec2::new(c.x + r, c.y), 2.0, [240, 240, 240]);
    sheet.text(Vec2::new(c.x + 2.0, c.y - r - 14.0), "N", 3, [255, 110, 95]);
    sheet.text(Vec2::new(c.x + 2.0, c.y + r + 14.0), "S", 3, [245, 245, 245]);
    sheet.text(Vec2::new(c.x + r + 14.0, c.y), "E", 3, [245, 245, 245]);
    sheet.text(Vec2::new(c.x - r - 12.0, c.y), "W", 3, [245, 245, 245]);
}

pub fn sheet_png(m: &MapData, homes: &[usize]) -> Vec<u8> {
    let its: Vec<&Interior> = homes.iter().filter_map(|i| m.interiors.iter().find(|it| it.building as usize == *i)).collect();
    let storeys = |it: &Interior| (0..it.levels.len()).filter(|li| it.levels[*li].kind == LevelKind::Storey).collect::<Vec<_>>();
    let grid = |n: usize| {
        let cols = (n.max(1) as f32).sqrt().ceil().max(1.0) as usize;
        (cols, n.max(1).div_ceil(cols))
    };
    let raw_dims = |it: &Interior, px: f32| {
        let (lo, hi) = bbox(&m.buildings[it.building as usize].footprint);
        ((hi.x - lo.x) * px + 2.0 * PAD, (hi.y - lo.y) * px + 2.0 * PAD)
    };
    let raw_w = its.iter().map(|it| raw_dims(it, PX).0 * grid(storeys(it).len()).0 as f32).fold(120.0, f32::max) + 120.0;
    let raw_h = its.iter().map(|it| raw_dims(it, PX).1 * grid(storeys(it).len()).1 as f32).sum::<f32>().max(140.0);
    let max_dim = raw_w.max(raw_h);
    let px = if max_dim > 3200.0 { (PX * (3200.0 / max_dim)).max(4.0) } else { PX };
    let w = its.iter().map(|it| raw_dims(it, px).0 * grid(storeys(it).len()).0 as f32).fold(120.0, f32::max).max(160.0) as usize + 120;
    let h = its.iter().map(|it| raw_dims(it, px).1 * grid(storeys(it).len()).1 as f32).sum::<f32>().max(140.0) as usize;
    let mut sheet = Sheet { w, h, px: vec![110; w * h * 3] };
    let mut y = 0.0;
    for it in its {
        let (pw, ph) = raw_dims(it, px);
        let sts = storeys(it);
        let (cols, rows) = grid(sts.len());
        for (k, li) in sts.into_iter().enumerate() {
            panel(&mut sheet, m, it, li, Vec2::new(PAD + (k % cols) as f32 * pw, y + PAD + (k / cols) as f32 * ph), px);
        }
        y += ph * rows as f32;
    }
    compass(&mut sheet, Vec2::new(w as f32 - 60.0, 62.0));
    crate::png::encode_png_rgb(w, h, &sheet.px)
}
