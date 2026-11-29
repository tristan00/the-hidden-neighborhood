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
        let span = |f: fn(&Vec2) -> f32| poly.iter().map(f).fold((f32::MAX, f32::MIN), |(lo, hi), v| (lo.min(v), hi.max(v)));
        let ((x0, x1), (y0, y1)) = (span(|p| p.x), span(|p| p.y));
        for y in y0.floor() as i32..=y1.ceil() as i32 {
            for x in x0.floor() as i32..=x1.ceil() as i32 {
                if point_in_polygon(Vec2::new(x as f32 + 0.5, y as f32 + 0.5), poly) {
                    self.dot(x, y, c);
                }
            }
        }
    }

    fn line(&mut self, a: Vec2, b: Vec2, half: f32, c: [u8; 3]) {
        let len = (b.x - a.x).hypot(b.y - a.y).max(1e-3);
        let n = Vec2::new(-(b.y - a.y) / len * half, (b.x - a.x) / len * half);
        self.fill(&[Vec2::new(a.x + n.x, a.y + n.y), Vec2::new(b.x + n.x, b.y + n.y), Vec2::new(b.x - n.x, b.y - n.y), Vec2::new(a.x - n.x, a.y - n.y)], c);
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
        RoomKind::Utility | RoomKind::Storage => [200, 196, 188],
        _ => [222, 222, 222],
    }
}

fn centre(p: &[Vec2]) -> Vec2 {
    Vec2::new(p.iter().map(|q| q.x).sum::<f32>() / p.len() as f32, p.iter().map(|q| q.y).sum::<f32>() / p.len() as f32)
}

fn panel(sheet: &mut Sheet, m: &MapData, it: &Interior, li: usize, at: Vec2) {
    let b = &m.buildings[it.building as usize];
    let o = b.footprint[0];
    let u = sim::map::longest_edge_dir(&b.footprint);
    let v = Vec2::new(-u.y, u.x);
    let local = |p: Vec2| ((p.x - o.x) * u.x + (p.y - o.y) * u.y, (p.x - o.x) * v.x + (p.y - o.y) * v.y);
    let (s0, t0) = b.footprint.iter().map(|p| local(*p)).fold((f32::MAX, f32::MAX), |a, q| (a.0.min(q.0), a.1.min(q.1)));
    let to = |p: Vec2| Vec2::new(at.x + (local(p).0 - s0) * PX, at.y + (local(p).1 - t0) * PX);
    let all = |p: &[Vec2]| p.iter().map(|q| to(*q)).collect::<Vec<_>>();
    let l = it.levels[li];
    let here = |z: f32| (z - l.floor_z).abs() < 0.3;
    sheet.fill(&all(&b.footprint), [255, 255, 255]);
    for r in it.rooms.iter().filter(|r| r.level as usize == li) {
        sheet.fill(&all(&r.outline), tint(r.kind));
    }
    for p in it.passages.iter().filter(|p| p.kind == PassageKind::Stair && (here(p.bottom_z) || here(p.floor_at(1.0)))) {
        sheet.line(to(p.a), to(p.b), p.half_width_m * PX, [150, 150, 150]);
        for k in 0..(p.length() / 0.25) as usize {
            let c = Vec2::new(p.a.x + (p.b.x - p.a.x) * k as f32 * 0.25 / p.length(), p.a.y + (p.b.y - p.a.y) * k as f32 * 0.25 / p.length());
            let d = to(c);
            let e = to(Vec2::new(c.x - (p.b.y - p.a.y) / p.length() * p.half_width_m, c.y + (p.b.x - p.a.x) / p.length() * p.half_width_m));
            sheet.line(Vec2::new(2.0 * d.x - e.x, 2.0 * d.y - e.y), e, 0.6, if here(p.bottom_z) { [90, 90, 90] } else { [200, 200, 200] });
        }
    }
    for f in it.furniture.iter().filter(|f| f.level as usize == li) {
        sheet.fill(&all(&f.corners()), [120, 104, 88]);
        let inner = sim::map::Furniture { half: Vec2::new(f.half.x - 0.04, f.half.y - 0.04), ..*f };
        sheet.fill(&all(&inner.corners()), [238, 232, 222]);
        sheet.text(to(f.centre), &format!("{:?}", f.kind), 2, [70, 50, 40]);
    }
    for w in it.walls.iter().filter(|w| w.level as usize == li) {
        sheet.line(to(w.a), to(w.b), 2.5, [40, 40, 40]);
    }
    let edge: Vec<Vec2> = all(&b.footprint);
    for k in 0..edge.len() {
        sheet.line(edge[k], edge[(k + 1) % edge.len()], 3.5, [20, 20, 20]);
    }
    for p in it.passages.iter().filter(|p| here(p.bottom_z) || p.kind == PassageKind::CatFlap && here(p.bottom_z - 0.1)) {
        let c = match p.kind {
            PassageKind::Doorway => [255, 255, 255],
            PassageKind::InnerDoorGap => [214, 150, 80],
            PassageKind::DoorGap | PassageKind::OpenDoor => [40, 170, 70],
            PassageKind::CatFlap => [230, 40, 200],
            _ => continue,
        };
        sheet.line(to(p.a), to(p.b), p.half_width_m * PX, c);
    }
    for w in it.windows.iter().filter(|w| w.level as usize == li) {
        sheet.line(to(w.a), to(w.b), 2.5, [60, 130, 240]);
    }
    for s in it.stashes.iter().filter(|s| s.level as usize == li) {
        sheet.line(to(s.pos), to(Vec2::new(s.pos.x + 0.01, s.pos.y)), 4.0, [220, 40, 40]);
    }
    for r in it.rooms.iter().filter(|r| r.level as usize == li) {
        sheet.text(to(centre(&r.outline)), &format!("{:?}", r.kind), 3, [30, 30, 120]);
    }
}

pub fn sheet_png(m: &MapData, homes: &[usize]) -> Vec<u8> {
    let span = |it: &Interior| {
        let fp = &m.buildings[it.building as usize].footprint;
        let d = (0..fp.len()).flat_map(|i| (0..fp.len()).map(move |j| (i, j))).map(|(i, j)| (fp[i].x - fp[j].x).hypot(fp[i].y - fp[j].y)).fold(0.0, f32::max);
        d * PX + 2.0 * PAD
    };
    let its: Vec<&Interior> = homes.iter().filter_map(|i| m.interiors.iter().find(|it| it.building as usize == *i)).collect();
    let storeys = |it: &Interior| (0..it.levels.len()).filter(|li| it.levels[*li].kind == LevelKind::Storey).collect::<Vec<_>>();
    let w = its.iter().map(|it| span(it) * storeys(it).len() as f32).fold(1.0, f32::max) as usize;
    let h = its.iter().map(|it| span(it)).sum::<f32>().max(1.0) as usize;
    let mut sheet = Sheet { w, h, px: vec![110; w * h * 3] };
    let mut y = 0.0;
    for it in its {
        for (k, li) in storeys(it).into_iter().enumerate() {
            panel(&mut sheet, m, it, li, Vec2::new(PAD + k as f32 * span(it), y + PAD));
        }
        y += span(it);
    }
    crate::png::encode_png_rgb(w, h, &sheet.px)
}
