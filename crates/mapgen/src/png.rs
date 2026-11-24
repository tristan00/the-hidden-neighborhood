//! Top-down PNG preview renderer. Indexed colour, hand-written PNG/zlib encoder (fixed Huffman
//! with RLE-style matches), so the crate needs no dependencies.

use sim::map::{AreaKind, BuildingKind, FenceMaterial, MapData, PropKind, Vec2, YardKind};

/// Pixels per metre.
pub const SCALE: f64 = 2.0;

const PALETTE: &[[u8; 3]] = &[
    [38, 48, 40],    // 0 ground
    [70, 128, 62],   // 1 park
    [104, 150, 86],  // 2 yard
    [52, 104, 170],  // 3 water
    [86, 86, 92],    // 4 road
    [120, 108, 90],  // 5 alley
    [196, 176, 130], // 6 path
    [40, 30, 30],    // 7 railway
    [214, 120, 84],  // 8 house
    [190, 100, 110], // 9 terrace
    [160, 120, 170], // 10 apartments
    [236, 190, 70],  // 11 shop
    [240, 140, 60],  // 12 restaurant
    [90, 160, 200],  // 13 school
    [150, 140, 130], // 14 shed/garage
    [170, 170, 170], // 15 other
    [20, 20, 20],    // 16 bin
    [255, 255, 160], // 17 lamp
    [30, 90, 40],    // 18 tree
    [255, 0, 255],   // 19 spawn
    [150, 112, 70],  // 20 deck
    [110, 80, 50],   // 21 compost
    [14, 14, 20],    // 22 drain
    [30, 70, 130],   // 23 dumpster
    [200, 150, 90],  // 24 bench
    [250, 232, 90],  // 25 lot line
    [70, 205, 235],  // 26 pool
    [196, 190, 180], // 27 patio
    [128, 128, 134], // 28 driveway
    [160, 112, 66],  // 29 timber deck
    [122, 70, 34],   // 30 raised bed
    [92, 64, 40],    // 31 garden bed
    [18, 18, 28],    // 32 trampoline
    [128, 88, 48],   // 33 woodpile
    [36, 120, 44],   // 34 hedge
    [175, 180, 186], // 35 chain link
    [40, 140, 200],  // 36 hot tub
    [210, 70, 60],   // 37 car / play set
    [58, 112, 60],   // 38 tree crown
    [235, 235, 235], // 39 wood fence
];

struct Canvas {
    w: usize,
    h: usize,
    px: Vec<u8>,
    /// Map height in metres (y is flipped against it).
    mh: f64,
}

impl Canvas {
    fn fill_poly(&mut self, pts: &[(f64, f64)], c: u8) {
        if pts.len() < 3 {
            return;
        }
        let (ymin, ymax) = pts.iter().fold((f64::MAX, f64::MIN), |(a, b), p| (a.min(p.1), b.max(p.1)));
        let y0 = ymin.floor().max(0.0) as usize;
        let y1 = (ymax.ceil() as usize).min(self.h - 1);
        for y in y0..=y1 {
            let yc = y as f64 + 0.5;
            let mut xs: Vec<f64> = Vec::new();
            for i in 0..pts.len() {
                let (a, b) = (pts[i], pts[(i + 1) % pts.len()]);
                if (a.1 > yc) != (b.1 > yc) {
                    xs.push(a.0 + (yc - a.1) / (b.1 - a.1) * (b.0 - a.0));
                }
            }
            xs.sort_by(|a, b| a.partial_cmp(b).unwrap());
            for pair in xs.chunks(2) {
                if let [a, b] = pair {
                    let xa = (a - 0.5).ceil().max(0.0) as usize;
                    let xb = ((b - 0.5).floor() as i64).min(self.w as i64 - 1);
                    if xb >= 0 {
                        for x in xa..=xb as usize {
                            self.px[y * self.w + x] = c;
                        }
                    }
                }
            }
        }
    }

    fn line(&mut self, pts: &[Vec2], width: f32, c: u8) {
        let h = (width as f64 * SCALE / 2.0).max(0.75);
        for s in pts.windows(2) {
            let (a, b) = (self.to_px(s[0]), self.to_px(s[1]));
            let (dx, dy) = (b.0 - a.0, b.1 - a.1);
            let l = (dx * dx + dy * dy).sqrt();
            if l < 1e-9 {
                continue;
            }
            let (nx, ny) = (-dy / l * h, dx / l * h);
            self.fill_poly(&[(a.0 + nx, a.1 + ny), (b.0 + nx, b.1 + ny), (b.0 - nx, b.1 - ny), (a.0 - nx, a.1 - ny)], c);
        }
    }

    fn dot(&mut self, p: Vec2, r: f64, c: u8) {
        let (x, y) = self.to_px(p);
        self.fill_poly(&[(x - r, y - r), (x + r, y - r), (x + r, y + r), (x - r, y + r)], c);
    }

    fn disc(&mut self, p: Vec2, r_m: f64, c: u8) {
        let (x, y) = self.to_px(p);
        let r = r_m * SCALE;
        let pts: Vec<(f64, f64)> = (0..16).map(|k| {
            let a = std::f64::consts::TAU * k as f64 / 16.0;
            (x + r * a.cos(), y + r * a.sin())
        }).collect();
        self.fill_poly(&pts, c);
    }

    /// Map metres (y up) to pixels (y down).
    fn to_px(&self, p: Vec2) -> (f64, f64) {
        (p.x as f64 * SCALE, (self.mh - p.y as f64) * SCALE)
    }
}

/// Render the map top-down as indexed pixels `(width, height, pixels)`.
pub fn render(m: &MapData) -> (usize, usize, Vec<u8>) {
    let w = (m.width as f64 * SCALE) as usize;
    let h = (m.height as f64 * SCALE) as usize;
    let mut c = Canvas { w, h, px: vec![0; w * h], mh: m.height as f64 };
    let poly = |pts: &[Vec2]| -> Vec<(f64, f64)> {
        pts.iter().map(|p| (p.x as f64 * SCALE, (m.height as f64 - p.y as f64) * SCALE)).collect()
    };
    for kind in [AreaKind::Field, AreaKind::Wood, AreaKind::Paved, AreaKind::Park, AreaKind::Yard, AreaKind::Water] {
        for a in m.areas.iter().filter(|a| a.kind == kind) {
            c.fill_poly(&poly(&a.polygon), match kind { AreaKind::Park | AreaKind::Field | AreaKind::Wood => 1, AreaKind::Yard => 2, AreaKind::Water => 3, AreaKind::Paved => 4 });
        }
    }
    for wy in &m.railways {
        c.line(&wy.points, wy.width, 7);
    }
    for wy in &m.paths {
        c.line(&wy.points, wy.width, 6);
    }
    for wy in &m.alleys {
        c.line(&wy.points, wy.width, 5);
    }
    for wy in &m.roads {
        c.line(&wy.points, wy.width, 4);
    }
    // Ground-level yard objects, then tree crowns (they hang over the ground as in a photo), then raised ones.
    let yard_colour = |k: YardKind| match k {
        YardKind::Pool => 26,
        YardKind::HotTub => 36,
        YardKind::Patio => 27,
        YardKind::Driveway => 28,
        YardKind::Deck | YardKind::Porch => 29,
        YardKind::RaisedBed | YardKind::Shrub => 30,
        YardKind::Bay => 15,
        YardKind::GardenBed => 31,
        YardKind::Trampoline => 32,
        YardKind::Woodpile => 33,
        YardKind::PlaySet | YardKind::Car | YardKind::Greenhouse => 37,
    };
    let low = |k: YardKind| matches!(k, YardKind::Driveway | YardKind::Patio | YardKind::GardenBed);
    for y in m.yard_objects.iter().filter(|y| low(y.kind)) {
        c.fill_poly(&poly(&y.outline), yard_colour(y.kind));
    }
    for t in &m.trees {
        if let Some(p) = m.props.get(t.prop as usize) {
            c.disc(p.pos, t.crown_radius_m as f64, 38);
        }
    }
    for y in m.yard_objects.iter().filter(|y| !low(y.kind)) {
        c.fill_poly(&poly(&y.outline), yard_colour(y.kind));
    }
    for b in &m.buildings {
        c.fill_poly(
            &poly(&b.footprint),
            match b.kind {
                BuildingKind::House => 8,
                BuildingKind::Terrace => 9,
                BuildingKind::Apartments => 10,
                BuildingKind::Shop => 11,
                BuildingKind::Restaurant => 12,
                BuildingKind::School => 13,
                BuildingKind::Shed | BuildingKind::Garage => 14,
                BuildingKind::Other => 15,
            },
        );
    }
    for l in &m.lots {
        let mut ring = l.outline.clone();
        ring.push(l.outline[0]);
        c.line(&ring, 0.15, 25);
    }
    for f in &m.fences {
        let (w, col) = match f.material {
            FenceMaterial::Hedge => (0.9, 34),
            FenceMaterial::ChainLink => (0.3, 35),
            FenceMaterial::Wood => (0.35, 39),
            _ => (0.4, 15),
        };
        c.line(&f.points, w, col);
    }
    for p in &m.props {
        let (col, r) = match p.kind {
            PropKind::Tree => (18, 3.0),
            PropKind::Streetlamp => (17, 1.5),
            PropKind::Hedge => (18, 1.2),
            PropKind::Deck => (20, 2.5),
            PropKind::Compost => (21, 1.2),
            PropKind::Drain => (22, 0.8),
            PropKind::Dumpster => (23, 2.6),
            PropKind::Bench => (24, 1.4),
            _ => (16, 2.0),
        };
        c.dot(Vec2::new(p.pos.x, p.pos.y), r, col);
    }
    c.dot(m.spawn, 4.0, 19);
    (w, h, c.px)
}


// ---------- PNG encoding ----------

fn crc32(data: &[u8]) -> u32 {
    let mut c = 0xFFFF_FFFFu32;
    for &b in data {
        c ^= b as u32;
        for _ in 0..8 {
            c = if c & 1 != 0 { 0xEDB8_8320 ^ (c >> 1) } else { c >> 1 };
        }
    }
    !c
}

fn adler32(data: &[u8]) -> u32 {
    let (mut a, mut b) = (1u32, 0u32);
    for &x in data {
        a = (a + x as u32) % 65521;
        b = (b + a) % 65521;
    }
    (b << 16) | a
}

struct Bits {
    out: Vec<u8>,
    acc: u64,
    n: u32,
}

impl Bits {
    fn put(&mut self, v: u32, bits: u32) {
        self.acc |= (v as u64) << self.n;
        self.n += bits;
        while self.n >= 8 {
            self.out.push(self.acc as u8);
            self.acc >>= 8;
            self.n -= 8;
        }
    }
    /// Huffman codes go MSB first.
    fn code(&mut self, code: u32, len: u32) {
        let mut r = 0;
        for i in 0..len {
            r |= ((code >> i) & 1) << (len - 1 - i);
        }
        self.put(r, len);
    }
    fn lit_len(&mut self, s: u32) {
        match s {
            0..=143 => self.code(0x30 + s, 8),
            144..=255 => self.code(0x190 + s - 144, 9),
            256..=279 => self.code(s - 256, 7),
            _ => self.code(0xC0 + s - 280, 8),
        }
    }
}

const LBASE: [u32; 29] = [3, 4, 5, 6, 7, 8, 9, 10, 11, 13, 15, 17, 19, 23, 27, 31, 35, 43, 51, 59, 67, 83, 99, 115, 131, 163, 195, 227, 258];
const LEXT: [u32; 29] = [0, 0, 0, 0, 0, 0, 0, 0, 1, 1, 1, 1, 2, 2, 2, 2, 3, 3, 3, 3, 4, 4, 4, 4, 5, 5, 5, 5, 0];
const DBASE: [u32; 30] = [1, 2, 3, 4, 5, 7, 9, 13, 17, 25, 33, 49, 65, 97, 129, 193, 257, 385, 513, 769, 1025, 1537, 2049, 3073, 4097, 6145, 8193, 12289, 16385, 24577];
const DEXT: [u32; 30] = [0, 0, 0, 0, 1, 1, 2, 2, 3, 3, 4, 4, 5, 5, 6, 6, 7, 7, 8, 8, 9, 9, 10, 10, 11, 11, 12, 12, 13, 13];

/// zlib stream: one fixed-Huffman deflate block; matches only at distance 1 and `stride`.
fn zlib(data: &[u8], stride: usize) -> Vec<u8> {
    let mut b = Bits { out: vec![0x78, 0x01], acc: 0, n: 0 };
    b.put(1, 1); // final
    b.put(1, 2); // fixed Huffman
    let mut i = 0;
    while i < data.len() {
        let mut best = (0usize, 0usize);
        for d in [1usize, stride] {
            if i >= d {
                let mut l = 0;
                while l < 258 && i + l < data.len() && data[i + l] == data[i + l - d] {
                    l += 1;
                }
                if l > best.0 {
                    best = (l, d);
                }
            }
        }
        if best.0 >= 3 {
            let (l, d) = (best.0 as u32, best.1 as u32);
            let li = (0..29).rev().find(|&k| LBASE[k] <= l).unwrap();
            b.lit_len(257 + li as u32);
            b.put(l - LBASE[li], LEXT[li]);
            let di = (0..30).rev().find(|&k| DBASE[k] <= d).unwrap();
            b.code(di as u32, 5);
            b.put(d - DBASE[di], DEXT[di]);
            i += best.0;
        } else {
            b.lit_len(data[i] as u32);
            i += 1;
        }
    }
    b.lit_len(256);
    if b.n > 0 {
        b.put(0, 8 - b.n);
    }
    let mut out = b.out;
    out.extend_from_slice(&adler32(data).to_be_bytes());
    out
}

fn chunk(out: &mut Vec<u8>, kind: &[u8; 4], data: &[u8]) {
    out.extend_from_slice(&(data.len() as u32).to_be_bytes());
    let mut body = kind.to_vec();
    body.extend_from_slice(data);
    out.extend_from_slice(&body);
    out.extend_from_slice(&crc32(&body).to_be_bytes());
}

/// Encode indexed pixels as a PNG file.
pub fn encode_png(w: usize, h: usize, px: &[u8]) -> Vec<u8> {
    encode_png_with(w, h, px, PALETTE)
}

/// Encode indexed pixels with a palette of up to 256 colours.
pub fn encode_png_with(w: usize, h: usize, px: &[u8], palette: &[[u8; 3]]) -> Vec<u8> {
    let mut raw = Vec::with_capacity((w + 1) * h);
    for row in px.chunks(w) {
        raw.push(0);
        raw.extend_from_slice(row);
    }
    let mut out = vec![0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A];
    let mut ihdr = Vec::new();
    ihdr.extend_from_slice(&(w as u32).to_be_bytes());
    ihdr.extend_from_slice(&(h as u32).to_be_bytes());
    ihdr.extend_from_slice(&[8, 3, 0, 0, 0]);
    chunk(&mut out, b"IHDR", &ihdr);
    chunk(&mut out, b"PLTE", &palette.concat());
    chunk(&mut out, b"IDAT", &zlib(&raw, w + 1));
    chunk(&mut out, b"IEND", &[]);
    out
}

/// Encode RGB8 pixels (`w * h * 3` bytes, rows top to bottom) as a truecolour PNG.
pub fn encode_png_rgb(w: usize, h: usize, rgb: &[u8]) -> Vec<u8> {
    let mut raw = Vec::with_capacity((w * 3 + 1) * h);
    for row in rgb.chunks(w * 3) {
        raw.push(0);
        raw.extend_from_slice(row);
    }
    let mut out = vec![0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A];
    let mut ihdr = Vec::new();
    ihdr.extend_from_slice(&(w as u32).to_be_bytes());
    ihdr.extend_from_slice(&(h as u32).to_be_bytes());
    ihdr.extend_from_slice(&[8, 2, 0, 0, 0]);
    chunk(&mut out, b"IHDR", &ihdr);
    chunk(&mut out, b"IDAT", &zlib(&raw, w * 3 + 1));
    chunk(&mut out, b"IEND", &[]);
    out
}

/// Render the map top-down as RGBA8 `(width, height, bytes)`, for showing in a UI.
pub fn render_rgba(m: &MapData) -> (usize, usize, Vec<u8>) {
    let (w, h, px) = render(m);
    let mut out = Vec::with_capacity(w * h * 4);
    for &i in &px {
        let c = PALETTE[(i as usize).min(PALETTE.len() - 1)];
        out.extend_from_slice(&[c[0], c[1], c[2], 255]);
    }
    (w, h, out)
}

/// Render a map preview PNG.
pub fn preview_png(m: &MapData) -> Vec<u8> {
    let (w, h, px) = render(m);
    encode_png(w, h, &px)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn crc_and_adler_known_values() {
        assert_eq!(crc32(b"123456789"), 0xCBF4_3926);
        assert_eq!(adler32(b"Wikipedia"), 0x11E6_0398);
    }

    #[test]
    fn png_has_signature_and_is_deterministic() {
        let m = sim::map::test_map();
        let a = preview_png(&m);
        assert_eq!(&a[1..4], b"PNG");
        assert_eq!(a, preview_png(&m));
        assert!(a.len() < 400_000, "compression should shrink flat colours, got {}", a.len());
    }
}
