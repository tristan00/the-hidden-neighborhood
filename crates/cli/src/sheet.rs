use anyhow::{Context, Result};
use image::{Rgb, RgbImage};
use map::defs;
use map::gx::Rings;
use map::schema::{Map, Pt};
use serde::Deserialize;
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicUsize, Ordering};

pub type Rgb3 = [u8; 3];
pub type Px = (f64, f64);

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Def {
    pub ink: Rgb3,
    pub paper: Rgb3,
    pub legend_px: u32,
    pub text_scale: u32,
    pub label_scale: u32,
    pub glyph_gap: u32,
    pub row_gap: u32,
    pub legend_top: u32,
    pub legend_left: u32,
    pub legend_indent: u32,
    pub fade_keep: f64,
    pub mark_outline_px: f64,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Font {
    glyph: BTreeMap<String, Vec<String>>,
}

#[derive(Clone, Copy, Debug)]
pub struct View {
    pub k: f64,
    pub x0: f64,
    pub y1: f64,
    pub ox: f64,
    pub oy: f64,
}

impl View {
    pub fn px(&self, p: Pt) -> Px {
        (self.ox + (p[0] - self.x0) * self.k, self.oy + (self.y1 - p[1]) * self.k)
    }
    pub fn rings(&self, r: &Rings) -> Vec<Vec<Px>> {
        r.iter().map(|ring| self.line(ring)).collect()
    }
    pub fn line(&self, l: &[Pt]) -> Vec<Px> {
        l.iter().map(|p| self.px(*p)).collect()
    }
}

pub struct Sheet {
    pub img: RgbImage,
    pub d: Def,
    font: Font,
    cols: u32,
    rows: u32,
}

static PLANS: AtomicUsize = AtomicUsize::new(0);

pub fn mix(c: Rgb3, to: Rgb3, share: f64) -> Rgb3 {
    let m = |a: u8, b: u8| (a as f64 + (b as f64 - a as f64) * share).round() as u8;
    [m(c[0], to[0]), m(c[1], to[1]), m(c[2], to[2])]
}

impl Sheet {
    pub fn blank(w: u32, h: u32) -> Result<Sheet> {
        let d: Def = defs::load("cli/sheet")?;
        let font: Font = defs::load("cli/font")?;
        let rows = font.glyph.values().map(Vec::len).max().context("defs/cli/font.toml has no glyphs")? as u32;
        let cols = font.glyph.values().flatten().map(|r| r.chars().count()).max().unwrap_or(0) as u32;
        Ok(Sheet { img: RgbImage::from_pixel(w, h, Rgb(d.paper)), d, font, cols, rows })
    }

    pub fn plan(m: &Map, window: [f64; 4], k: Option<f64>) -> Result<(Sheet, View)> {
        let tmp = std::env::temp_dir().join(format!("mapmaker_sheet_{}_{}.png", std::process::id(), PLANS.fetch_add(1, Ordering::Relaxed)));
        verify::plan::render(m, &tmp, Some(window), k)?;
        let img = image::open(&tmp).with_context(|| format!("reading the plan {}", tmp.display()))?.to_rgb8();
        let _ = std::fs::remove_file(&tmp);
        let [x0, _, x1, y1] = window;
        let kk = img.width() as f64 / (x1 - x0);
        let mut s = Sheet::blank(img.width(), img.height())?;
        s.img = img;
        Ok((s, View { k: kk, x0, y1, ox: 0.0, oy: 0.0 }))
    }

    pub fn fade(&mut self) {
        let (keep, paper) = (self.d.fade_keep, self.d.paper);
        for p in self.img.pixels_mut() {
            p.0 = mix(paper, p.0, keep);
        }
    }

    pub fn add_legend(&mut self) -> Px {
        let w = self.img.width();
        let mut img = RgbImage::from_pixel(w + self.d.legend_px, self.img.height(), Rgb(self.d.paper));
        image::imageops::replace(&mut img, &self.img, 0, 0);
        self.img = img;
        ((w + self.d.legend_left) as f64, self.d.legend_top as f64)
    }

    pub fn row_h(&self) -> f64 {
        (self.rows * self.d.text_scale + self.d.row_gap) as f64
    }

    pub fn text_h(&self, scale: u32) -> f64 {
        (self.rows * scale) as f64
    }

    pub fn text_w(&self, s: &str, scale: u32) -> f64 {
        (s.chars().count() as u32 * (self.cols + self.d.glyph_gap) * scale) as f64
    }

    fn put(&mut self, x: i64, y: i64, c: Rgb3) {
        if x >= 0 && y >= 0 && (x as u32) < self.img.width() && (y as u32) < self.img.height() {
            self.img.put_pixel(x as u32, y as u32, Rgb(c));
        }
    }

    pub fn fill(&mut self, rings: &[Vec<Px>], c: Rgb3) {
        let (w, h) = (self.img.width() as i64, self.img.height() as i64);
        let img = &mut self.img;
        map::scan::scan_fill(rings, w, h, |x, y| img.put_pixel(x as u32, y as u32, Rgb(c)));
    }

    pub fn tint(&mut self, rings: &[Vec<Px>], c: Rgb3, share: f64) {
        let (w, h) = (self.img.width() as i64, self.img.height() as i64);
        let img = &mut self.img;
        map::scan::scan_fill(rings, w, h, |x, y| {
            let p = img.get_pixel_mut(x as u32, y as u32);
            p.0 = mix(p.0, c, share);
        });
    }

    pub fn dot(&mut self, p: Px, r: f64, c: Rgb3) {
        for y in (p.1 - r).floor() as i64..=(p.1 + r).ceil() as i64 {
            for x in (p.0 - r).floor() as i64..=(p.0 + r).ceil() as i64 {
                if (x as f64 + 0.5 - p.0).powi(2) + (y as f64 + 0.5 - p.1).powi(2) <= r * r {
                    self.put(x, y, c);
                }
            }
        }
    }

    pub fn line(&mut self, l: &[Px], w: f64, c: Rgb3) {
        for s in l.windows(2) {
            let (a, b) = (s[0], s[1]);
            let n = ((b.0 - a.0).hypot(b.1 - a.1) * 2.0).ceil().max(1.0) as usize;
            for i in 0..=n {
                let t = i as f64 / n as f64;
                self.dot((a.0 + (b.0 - a.0) * t, a.1 + (b.1 - a.1) * t), (w / 2.0).max(0.5), c);
            }
        }
    }

    pub fn circle(&mut self, at: Px, r: f64, w: f64, c: Rgb3) {
        let n = (std::f64::consts::TAU * r).ceil().max(1.0) as usize;
        let ring: Vec<Px> = (0..=n).map(|i| i as f64 / n as f64 * std::f64::consts::TAU).map(|a| (at.0 + a.cos() * r, at.1 + a.sin() * r)).collect();
        self.line(&ring, w, c);
    }

    pub fn dash(&mut self, at: Px, w: f64, c: Rgb3) {
        let h = self.text_h(self.d.text_scale) / 2.0;
        self.line(&[(at.0 - h, at.1), (at.0 + h, at.1)], w, c);
    }

    pub fn outline(&mut self, rings: &[Vec<Px>], w: f64, c: Rgb3) {
        for r in rings {
            self.line(r, w, c);
        }
    }

    pub fn mark(&mut self, shape: &[[f64; 2]], at: Px, r: f64, c: Rgb3) {
        let ring = |rr: f64| vec![shape.iter().chain(shape.first()).map(|q| (at.0 + q[0] * rr, at.1 - q[1] * rr)).collect::<Vec<Px>>()];
        let ink = self.d.ink;
        self.fill(&ring(r + self.d.mark_outline_px), ink);
        self.fill(&ring(r), c);
    }

    pub fn text(&mut self, at: Px, s: &str, scale: u32, c: Rgb3) -> f64 {
        let step = (self.cols + self.d.glyph_gap) * scale;
        let mut x = at.0.round() as i64;
        let y0 = at.1.round() as i64;
        for ch in s.chars() {
            let key = if ch == '_' { ' ' } else { ch.to_ascii_uppercase() }.to_string();
            let dots: Vec<(i64, i64)> = self
                .font
                .glyph
                .get(&key)
                .into_iter()
                .flatten()
                .enumerate()
                .flat_map(|(row, line)| line.chars().enumerate().filter(|(_, d)| *d == '#').map(move |(col, _)| (col as i64, row as i64)))
                .collect();
            for (col, row) in dots {
                for dy in 0..scale as i64 {
                    for dx in 0..scale as i64 {
                        self.put(x + col * scale as i64 + dx, y0 + row * scale as i64 + dy, c);
                    }
                }
            }
            x += step as i64;
        }
        self.text_w(s, scale)
    }

    pub fn legend_row(&mut self, at: &mut Px, s: &str, swatch: impl FnOnce(&mut Sheet, Px)) {
        let half = self.text_h(self.d.text_scale) / 2.0;
        swatch(self, (at.0 + half, at.1 + half));
        let ink = self.d.ink;
        let scale = self.d.text_scale;
        let indent = self.d.legend_indent as f64;
        for line in self.wrap(s, indent) {
            self.text((at.0 + indent, at.1), &line, scale, ink);
            at.1 += self.row_h();
        }
    }

    fn wrap(&self, s: &str, indent: f64) -> Vec<String> {
        let room = (self.d.legend_px - self.d.legend_left) as f64 - indent;
        let mut lines: Vec<String> = vec![];
        for word in s.split(' ') {
            match lines.last_mut() {
                Some(l) if self.text_w(&format!("{l} {word}"), self.d.text_scale) <= room => {
                    l.push(' ');
                    l.push_str(word);
                }
                _ => lines.push(word.to_string()),
            }
        }
        lines
    }

    pub fn legend_text(&mut self, at: &mut Px, s: &str) {
        let (ink, scale) = (self.d.ink, self.d.text_scale);
        for line in self.wrap(s, 0.0) {
            self.text(*at, &line, scale, ink);
            at.1 += self.row_h();
        }
    }

    pub fn save(&self, out: &std::path::Path) -> Result<()> {
        self.img.save(out).with_context(|| format!("writing {}", out.display()))
    }
}

pub fn inside(rings: &Rings, p: Pt) -> bool {
    let mut odd = false;
    for r in rings {
        for s in r.windows(2) {
            let (a, b) = (s[0], s[1]);
            if (a[1] > p[1]) != (b[1] > p[1]) && p[0] < a[0] + (p[1] - a[1]) / (b[1] - a[1]) * (b[0] - a[0]) {
                odd = !odd;
            }
        }
    }
    odd
}

pub fn line_dist(l: &[Pt], p: Pt) -> f64 {
    let c = |q: Pt| map::gx::P { x: q[0], y: q[1] };
    match l {
        [] => f64::INFINITY,
        [a] => map::gx::dist(c(*a), c(p)),
        _ => l.windows(2).map(|s| map::gx::seg_dist(c(p), c(s[0]), c(s[1]))).fold(f64::INFINITY, f64::min),
    }
}

pub fn rings_dist(rings: &Rings, p: Pt) -> f64 {
    if inside(rings, p) {
        return 0.0;
    }
    rings.iter().map(|r| line_dist(r, p)).fold(f64::INFINITY, f64::min)
}

pub fn midpoint(l: &[Pt]) -> Pt {
    if l.len() < 2 {
        return l.first().copied().unwrap_or_default();
    }
    let c: Vec<map::gx::P> = l.iter().map(|q| map::gx::P { x: q[0], y: q[1] }).collect();
    let (p, _) = map::gx::along(&c, map::gx::length(&c) / 2.0);
    [p.x, p.y]
}

pub fn bounds(rings: &Rings) -> [f64; 4] {
    let pts = rings.iter().flatten();
    let (mut b0, mut b1) = ([f64::INFINITY; 2], [f64::NEG_INFINITY; 2]);
    for p in pts {
        b0 = [b0[0].min(p[0]), b0[1].min(p[1])];
        b1 = [b1[0].max(p[0]), b1[1].max(p[1])];
    }
    [b0[0], b0[1], b1[0], b1[1]]
}

pub fn centre(rings: &Rings) -> Option<Pt> {
    use geo::{Centroid, InteriorPoint};
    let mp = map::gx::poly_of(rings);
    let c = mp.centroid().map(|c| [c.x(), c.y()]);
    match c {
        Some(c) if inside(rings, c) => Some(c),
        _ => mp.interior_point().map(|c| [c.x(), c.y()]),
    }
}

pub fn bearing(d: Pt) -> f64 {
    d[0].atan2(d[1]).to_degrees().rem_euclid(map::units::DEG_TURN)
}

pub fn heading(deg: f64) -> Pt {
    let r = deg.to_radians();
    [r.sin(), r.cos()]
}
