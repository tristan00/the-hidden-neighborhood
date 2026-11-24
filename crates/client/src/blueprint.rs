//! The hand-made blueprint: a CPU raster of what the player knows, drawn with slightly wobbly
//! ink lines on blue paper. Pure functions (no Bevy), so the look is unit-testable.
//!
//! Only remembered things are drawn: ground the animal has seen (the rest is fogged and
//! cross-hatched), last-seen markers, and learned places. Live positions never reach this module.

use sim::dens::{TerritoryCell, CELL_M};
use sim::humans::Alert;
use sim::map::{AreaKind, FenceMaterial, MapData, OpeningKind, PropKind, Vec2 as MapVec2, Way};

use crate::knowledge::{Knowledge, Marker, PlaceKind, CELL};
use crate::ui::humans::FigureKind;
use sim::TICKS_PER_SECOND;

type Rgb = [f32; 3];

const PAPER: Rgb = [0.094, 0.227, 0.384];
const VOID: Rgb = [0.055, 0.14, 0.25];
const FOG: Rgb = [0.045, 0.105, 0.19];
const FOG_HATCH: Rgb = [0.10, 0.21, 0.34];
const INK: Rgb = [0.80, 0.89, 0.97];
const INK_DIM: Rgb = [0.50, 0.67, 0.84];
const GRID: Rgb = [0.15, 0.31, 0.48];
const ROAD: Rgb = [0.13, 0.29, 0.46];
const AMBER: Rgb = [1.0, 0.80, 0.47];
const DEN: Rgb = [0.60, 0.92, 0.74];
/// Routes (`docs/maps/routes.md`): open gate, hole, drainpipe, roof-to-roof jump.
const ROUTE_GAP: Rgb = [0.55, 0.95, 0.60];
const ROUTE_HOLE: Rgb = [1.0, 0.45, 0.55];
const ROUTE_PIPE: Rgb = [1.0, 0.93, 0.40];
const ROUTE_JUMP: Rgb = [0.78, 0.62, 1.0];

/// A scheme drawn on the blueprint: the plan the player made (never live positions).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Overlay {
    pub target: Option<MapVec2>,
    pub escape: Option<MapVec2>,
    /// Planned posts: filled square = raider, ring = lookout, triangle = carrier, cross = distraction.
    pub posts: Vec<(MapVec2, char)>,
    /// Heat of a scheme under way (`0..=1`), drawn as how far people may notice, redder as it climbs.
    pub heat: Option<f32>,
}

const HOT: Rgb = [1.0, 0.45, 0.35];

/// Which part of the map is on the canvas.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct View {
    pub cx: f32,
    pub cy: f32,
    /// Pixels per metre.
    pub scale: f32,
    pub w: usize,
    pub h: usize,
}

impl View {
    /// The whole map, centred, with a margin.
    pub fn fit(map: &MapData, w: usize, h: usize) -> View {
        let scale = ((w as f32 - 120.0) / map.width).min((h as f32 - 120.0) / map.height);
        View { cx: map.width / 2.0, cy: map.height / 2.0, scale, w, h }
    }
    pub fn px(&self, p: MapVec2) -> (f32, f32) {
        ((p.x - self.cx) * self.scale + self.w as f32 / 2.0, self.h as f32 / 2.0 - (p.y - self.cy) * self.scale)
    }
    pub fn world(&self, x: f32, y: f32) -> MapVec2 {
        MapVec2::new((x - self.w as f32 / 2.0) / self.scale + self.cx, (self.h as f32 / 2.0 - y) / self.scale + self.cy)
    }
}

fn noise(ix: i32, iy: i32) -> f32 {
    let mut h = (ix as u32).wrapping_mul(0x9E37_79B1) ^ (iy as u32).wrapping_mul(0x85EB_CA77) ^ 0x27D4_EB2F;
    h ^= h >> 15;
    h = h.wrapping_mul(0x2C1B_3C6D);
    h ^= h >> 12;
    h = h.wrapping_mul(0x297A_2D39);
    h ^= h >> 15;
    (h & 0xFFFF) as f32 / 65535.0
}

struct Canvas {
    w: usize,
    h: usize,
    px: Vec<[f32; 3]>,
}

impl Canvas {
    fn new(w: usize, h: usize, c: Rgb) -> Canvas {
        Canvas { w, h, px: vec![c; w * h] }
    }

    fn blend(&mut self, x: i32, y: i32, c: Rgb, a: f32) {
        if x < 0 || y < 0 || x as usize >= self.w || y as usize >= self.h {
            return;
        }
        let p = &mut self.px[y as usize * self.w + x as usize];
        for i in 0..3 {
            p[i] += (c[i] - p[i]) * a;
        }
    }

    fn disc(&mut self, x: f32, y: f32, r: f32, c: Rgb, a: f32) {
        let (x0, x1, y0, y1) = ((x - r - 1.0).floor() as i32, (x + r + 1.0).ceil() as i32, (y - r - 1.0).floor() as i32, (y + r + 1.0).ceil() as i32);
        for yy in y0..=y1 {
            for xx in x0..=x1 {
                let d = ((xx as f32 + 0.5 - x).powi(2) + (yy as f32 + 0.5 - y).powi(2)).sqrt();
                let cover = (r + 0.5 - d).clamp(0.0, 1.0);
                if cover > 0.0 {
                    self.blend(xx, yy, c, a * cover);
                }
            }
        }
    }

    fn line(&mut self, a: (f32, f32), b: (f32, f32), width: f32, c: Rgb, alpha: f32) {
        let len = ((b.0 - a.0).powi(2) + (b.1 - a.1).powi(2)).sqrt();
        if len > 20_000.0 {
            return;
        }
        let steps = (len / (width * 0.35).max(0.5)).ceil().max(1.0) as u32;
        for i in 0..=steps {
            let f = i as f32 / steps as f32;
            self.disc(a.0 + (b.0 - a.0) * f, a.1 + (b.1 - a.1) * f, width * 0.5, c, alpha);
        }
    }

    fn ring(&mut self, x: f32, y: f32, r: f32, width: f32, c: Rgb, alpha: f32, dashed: bool) {
        let n = ((r * 6.28) / 2.0).ceil().max(12.0) as u32;
        for i in 0..n {
            if dashed && i % 2 == 1 {
                continue;
            }
            let (t0, t1) = (i as f32 / n as f32 * 6.2832, (i + 1) as f32 / n as f32 * 6.2832);
            self.line((x + r * t0.cos(), y + r * t0.sin()), (x + r * t1.cos(), y + r * t1.sin()), width, c, alpha);
        }
    }

    /// Even-odd polygon fill; `f(x, y)` picks the colour and strength per pixel (or skips it).
    fn fill(&mut self, pts: &[(f32, f32)], f: impl Fn(i32, i32) -> Option<(Rgb, f32)>) {
        if pts.len() < 3 {
            return;
        }
        let (ymin, ymax) = pts.iter().fold((f32::MAX, f32::MIN), |(a, b), p| (a.min(p.1), b.max(p.1)));
        let (y0, y1) = ((ymin.floor() as i32).max(0), (ymax.ceil() as i32).min(self.h as i32 - 1));
        let mut xs: Vec<f32> = Vec::new();
        for y in y0..=y1 {
            xs.clear();
            let sy = y as f32 + 0.5;
            let mut j = pts.len() - 1;
            for i in 0..pts.len() {
                let (a, b) = (pts[i], pts[j]);
                if (a.1 > sy) != (b.1 > sy) {
                    xs.push(a.0 + (sy - a.1) / (b.1 - a.1) * (b.0 - a.0));
                }
                j = i;
            }
            xs.sort_by(f32::total_cmp);
            for pair in xs.chunks_exact(2) {
                for x in (pair[0].round() as i32).max(0)..(pair[1].round() as i32).min(self.w as i32) {
                    if let Some((c, a)) = f(x, y) {
                        self.blend(x, y, c, a);
                    }
                }
            }
        }
    }
}

/// A hand-drawn stroke: the polyline is split into short pieces and each joint is nudged a
/// little, by noise keyed to the world position so the wobble stays put when you pan or zoom.
fn wobbly(p: &[MapVec2], v: &View, closed: bool, amount_m: f32) -> Vec<(f32, f32)> {
    let mut out = Vec::new();
    let n = p.len();
    let segs = if closed { n } else { n.saturating_sub(1) };
    for i in 0..segs {
        let (a, b) = (p[i], p[(i + 1) % n]);
        let len = ((b.x - a.x).powi(2) + (b.y - a.y).powi(2)).sqrt();
        let pieces = (len / 4.0).ceil().max(1.0) as i32;
        for k in 0..pieces {
            let f = k as f32 / pieces as f32;
            let q = MapVec2::new(a.x + (b.x - a.x) * f, a.y + (b.y - a.y) * f);
            let (kx, ky) = ((q.x * 2.0).round() as i32, (q.y * 2.0).round() as i32);
            let j = MapVec2::new(q.x + (noise(kx, ky) - 0.5) * amount_m, q.y + (noise(ky, kx + 7) - 0.5) * amount_m);
            out.push(v.px(j));
        }
    }
    if !closed {
        if let Some(l) = p.last() {
            out.push(v.px(*l));
        }
    } else if let Some(f) = out.first().copied() {
        out.push(f);
    }
    out
}

fn stroke(c: &mut Canvas, pts: &[(f32, f32)], width: f32, col: Rgb, alpha: f32) {
    for w in pts.windows(2) {
        c.line(w[0], w[1], width, col, alpha);
    }
}

fn way(c: &mut Canvas, w: &Way, v: &View, outline: Rgb, fill: Rgb) {
    let pts: Vec<(f32, f32)> = wobbly(&w.points, v, false, 0.3);
    let wpx = (w.width * v.scale).max(1.5);
    stroke(c, &pts, wpx + 2.4, outline, 0.85);
    stroke(c, &pts, wpx, fill, 1.0);
}

fn dashed(c: &mut Canvas, pts: &[(f32, f32)], width: f32, col: Rgb, alpha: f32, dash: f32) {
    let mut on = true;
    let mut left = dash;
    for w in pts.windows(2) {
        let len = ((w[1].0 - w[0].0).powi(2) + (w[1].1 - w[0].1).powi(2)).sqrt();
        let mut t = 0.0;
        while t < len {
            let step = left.min(len - t);
            if on {
                let (f0, f1) = (t / len, (t + step) / len);
                c.line(
                    (w[0].0 + (w[1].0 - w[0].0) * f0, w[0].1 + (w[1].1 - w[0].1) * f0),
                    (w[0].0 + (w[1].0 - w[0].0) * f1, w[0].1 + (w[1].1 - w[0].1) * f1),
                    width,
                    col,
                    alpha,
                );
            }
            t += step;
            left -= step;
            if left <= 0.01 {
                on = !on;
                left = dash;
            }
        }
    }
}

fn smooth(a: f32, b: f32, x: f32) -> f32 {
    let t = ((x - a) / (b - a)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// 0 = fogged, 1 = known, from a smoothed lookup of the explored cells with a ragged edge.
fn known_at(k: &Knowledge, p: MapVec2, px: i32, py: i32) -> f32 {
    let (fx, fy) = (p.x / CELL - 0.5, p.y / CELL - 0.5);
    let (x0, y0) = (fx.floor(), fy.floor());
    let (tx, ty) = (fx - x0, fy - y0);
    let g = |dx: i64, dy: i64| k.cell_explored(x0 as i64 + dx, y0 as i64 + dy) as u8 as f32;
    let t = (g(0, 0) * (1.0 - tx) + g(1, 0) * tx) * (1.0 - ty) + (g(0, 1) * (1.0 - tx) + g(1, 1) * tx) * ty;
    let rag = noise(px.div_euclid(3), py.div_euclid(3)) - 0.5;
    smooth(0.42, 0.58, t + rag * 0.35)
}

/// The ways in and over that mapgen made: gates (green bars across the fence), holes (pink dots), drainpipes
/// (yellow squares) and roof jumps (violet dashes between two roofs). Trees are already drawn as props.
fn routes(c: &mut Canvas, map: &MapData, v: &View) {
    for l in &map.roof_links {
        let (a, b) = (v.px(l.from), v.px(l.to));
        c.line(a, b, 1.6, ROUTE_JUMP, 0.95);
        c.disc(a.0, a.1, 1.6, ROUTE_JUMP, 0.95);
        c.disc(b.0, b.1, 1.6, ROUTE_JUMP, 0.95);
    }
    for d in &map.drainpipes {
        let (x, y) = v.px(d.pos);
        c.fill(&[(x - 2.0, y - 2.0), (x + 2.0, y - 2.0), (x + 2.0, y + 2.0), (x - 2.0, y + 2.0)], |_, _| Some((ROUTE_PIPE, 1.0)));
    }
    for o in &map.openings {
        let f = &map.fences[o.fence as usize];
        let Some(p) = point_along(f, (o.s0 + o.s1) / 2.0) else { continue };
        let (x, y) = v.px(p);
        match o.kind {
            OpeningKind::Gap => c.disc(x, y, 3.0, ROUTE_GAP, 1.0),
            OpeningKind::Hole => c.disc(x, y, 2.2, ROUTE_HOLE, 1.0),
        }
    }
}

/// The point `s` metres along a fence.
fn point_along(f: &sim::map::Fence, s: f32) -> Option<MapVec2> {
    let mut left = s;
    for w in f.points.windows(2) {
        let l = (w[1].x - w[0].x).hypot(w[1].y - w[0].y);
        if l > 1e-6 && left <= l + 1e-6 {
            let t = (left / l).clamp(0.0, 1.0);
            return Some(MapVec2::new(w[0].x + (w[1].x - w[0].x) * t, w[0].y + (w[1].y - w[0].y) * t));
        }
        left -= l;
    }
    None
}

/// `territory` is the ground the player's dens claim (their own knowledge), washed in green under the fog.
pub fn draw(map: &MapData, k: &Knowledge, v: &View, now: u64, territory: &[TerritoryCell], plan: &Overlay) -> Vec<u8> {
    let mut c = Canvas::new(v.w, v.h, VOID);
    let (a, b) = (v.px(MapVec2::new(0.0, 0.0)), v.px(MapVec2::new(map.width, map.height)));
    let sheet = [(a.0, a.1), (b.0, a.1), (b.0, b.1), (a.0, b.1)];
    // Paper with a little speckle, then the survey grid every 10 m (stronger every 50 m).
    c.fill(&sheet, |x, y| Some((PAPER, 1.0 - 0.06 * noise(x, y))));
    let mut m = 0.0;
    while m <= map.width.max(map.height) {
        let major = (m % 50.0).abs() < 0.01;
        let col = if major { INK_DIM } else { GRID };
        let (w, al) = if major { (1.0, 0.45) } else { (1.0, 0.5) };
        if m <= map.width {
            let (p, q) = (v.px(MapVec2::new(m, 0.0)), v.px(MapVec2::new(m, map.height)));
            c.line(p, q, w, col, al);
        }
        if m <= map.height {
            let (p, q) = (v.px(MapVec2::new(0.0, m)), v.px(MapVec2::new(map.width, m)));
            c.line(p, q, w, col, al);
        }
        m += 10.0;
    }

    for area in &map.areas {
        let poly: Vec<(f32, f32)> = area.polygon.iter().map(|p| v.px(*p)).collect();
        match area.kind {
            AreaKind::Park => c.fill(&poly, |x, y| (noise(x / 3, y / 3) > 0.86).then_some((INK_DIM, 0.55))),
            AreaKind::Water => c.fill(&poly, |_, y| (y % 6 == 0).then_some((INK, 0.45))),
            AreaKind::Yard => c.fill(&poly, |x, y| ((x + y) % 14 == 0).then_some((INK_DIM, 0.18))),
            AreaKind::Field => c.fill(&poly, |_, y| (y % 8 == 0).then_some((INK_DIM, 0.3))),
            AreaKind::Wood => c.fill(&poly, |x, y| (noise(x / 2, y / 2) > 0.7).then_some((INK_DIM, 0.5))),
            AreaKind::Paved => c.fill(&poly, |x, y| ((x + y) % 6 == 0).then_some((INK_DIM, 0.25))),
        }
        let edge = wobbly(&area.polygon, v, true, 0.4);
        if area.kind == AreaKind::Yard {
            dashed(&mut c, &edge, 1.0, INK_DIM, 0.7, 5.0);
        } else {
            stroke(&mut c, &edge, 1.3, INK_DIM, 0.9);
        }
    }
    for r in &map.railways {
        let pts = wobbly(&r.points, v, false, 0.2);
        stroke(&mut c, &pts, 1.4, INK_DIM, 0.9);
        dashed(&mut c, &pts, 5.0, INK_DIM, 0.55, 3.0);
    }
    for r in &map.roads {
        way(&mut c, r, v, INK_DIM, ROAD);
        dashed(&mut c, &wobbly(&r.points, v, false, 0.2), 1.0, INK, 0.55, 8.0);
    }
    for r in &map.alleys {
        way(&mut c, r, v, INK_DIM, ROAD);
    }
    for r in &map.paths {
        dashed(&mut c, &wobbly(&r.points, v, false, 0.35), 1.6, INK, 0.8, 4.0);
    }
    for bld in &map.buildings {
        let poly: Vec<(f32, f32)> = bld.footprint.iter().map(|p| v.px(*p)).collect();
        // Hatch at about 45 degrees, so each roof reads as a drawn solid.
        c.fill(&poly, |x, y| Some(if (x + y) % 6 == 0 { (INK, 0.42) } else { (PAPER, 0.5) }));
        for (pass, off) in [(0.0, 0.35), (1.0, 0.0)] {
            let edge = wobbly(&bld.footprint, v, true, 0.5 + 0.3 * pass);
            let _ = off;
            stroke(&mut c, &edge, 1.5, INK, 0.95 - 0.3 * (1.0 - pass));
        }
    }
    for f in map.fences.iter().filter(|f| f.material != FenceMaterial::Hedge) {
        stroke(&mut c, &wobbly(&f.points, v, false, 0.25), 1.0, INK, 0.65);
    }
    for p in &map.props {
        let (x, y) = v.px(p.pos);
        match p.kind {
            PropKind::Tree => {
                c.ring(x, y, (1.8 * v.scale).max(3.0), 1.0, INK_DIM, 0.9, false);
                c.line((x - 2.0, y), (x + 2.0, y), 1.0, INK_DIM, 0.8);
                c.line((x, y - 2.0), (x, y + 2.0), 1.0, INK_DIM, 0.8);
            }
            PropKind::Bin => c.fill(&[(x - 2.0, y - 2.0), (x + 2.0, y - 2.0), (x + 2.0, y + 2.0), (x - 2.0, y + 2.0)], |_, _| Some((AMBER, 0.9))),
            PropKind::Dumpster => c.fill(&[(x - 4.0, y - 2.5), (x + 4.0, y - 2.5), (x + 4.0, y + 2.5), (x - 4.0, y + 2.5)], |_, _| Some((AMBER, 0.9))),
            PropKind::Streetlamp => c.disc(x, y, 1.6, INK, 0.9),
            PropKind::Bench => c.line((x - 3.0, y), (x + 3.0, y), 2.0, INK_DIM, 0.9),
            PropKind::Drain => {
                c.line((x - 2.0, y - 2.0), (x + 2.0, y + 2.0), 1.0, INK_DIM, 0.9);
                c.line((x - 2.0, y + 2.0), (x + 2.0, y - 2.0), 1.0, INK_DIM, 0.9);
            }
            PropKind::Compost => c.disc(x, y, 1.8, INK_DIM, 0.9),
            PropKind::Deck => stroke(&mut c, &[(x - 4.0, y - 3.0), (x + 4.0, y - 3.0), (x + 4.0, y + 3.0), (x - 4.0, y + 3.0), (x - 4.0, y - 3.0)], 1.0, INK_DIM, 0.8),
            PropKind::Hedge => c.line((x - 3.0, y), (x + 3.0, y), 1.5, INK_DIM, 0.8),
            PropKind::Hydrant | PropKind::Mailbox | PropKind::PostBox => c.disc(x, y, 1.0, INK_DIM, 0.9),
            PropKind::UtilityPole | PropKind::StreetSign | PropKind::StopSign => c.disc(x, y, 0.6, INK_DIM, 0.7),
        }
    }

    routes(&mut c, map, v);

    for t in territory {
        let (x0, y0) = (t.cx as f32 * CELL_M, t.cy as f32 * CELL_M);
        let corners = [(x0, y0), (x0 + CELL_M, y0), (x0 + CELL_M, y0 + CELL_M), (x0, y0 + CELL_M)].map(|(x, y)| v.px(MapVec2::new(x.min(map.width), y.min(map.height))));
        let a = 0.12 + 0.28 * t.strength as f32 / 255.0;
        c.fill(&corners, |x, y| Some((DEN, if (x + y) % 8 == 0 { a + 0.2 } else { a })));
    }

    fog(&mut c, map, k, v);

    // Learned places.
    for p in &k.places {
        let (x, y) = v.px(p.pos);
        match p.kind {
            PlaceKind::Den => {
                c.fill(&[(x - 6.0, y + 6.0), (x + 6.0, y + 6.0), (x + 6.0, y - 1.0), (x, y - 8.0), (x - 6.0, y - 1.0)], |_, _| Some((PAPER, 0.9)));
                stroke(&mut c, &[(x - 6.0, y + 6.0), (x + 6.0, y + 6.0), (x + 6.0, y - 1.0), (x, y - 8.0), (x - 6.0, y - 1.0), (x - 6.0, y + 6.0)], 1.8, DEN, 1.0);
                c.disc(x, y + 3.0, 2.0, DEN, 1.0);
            }
            PlaceKind::Cache => {
                let d = [(x, y - 7.0), (x + 7.0, y), (x, y + 7.0), (x - 7.0, y), (x, y - 7.0)];
                c.fill(&d[..4], |_, _| Some((PAPER, 0.9)));
                stroke(&mut c, &d, 1.8, AMBER, 1.0);
                c.disc(x, y, 1.8, AMBER, 1.0);
            }
        }
    }
    // Last-seen markers: fainter and vaguer the longer ago it was.
    for m in k.markers.values() {
        marker(&mut c, m, v, now);
    }
    scheme(&mut c, plan, v);
    // You are here.
    let (x, y) = v.px(k.you);
    c.ring(x, y, 7.0, 1.6, INK, 1.0, false);
    c.disc(x, y, 2.6, INK, 1.0);
    for (dx, dy) in [(1.0, 0.0), (-1.0, 0.0), (0.0, 1.0), (0.0, -1.0)] {
        c.line((x + dx * 9.0, y + dy * 9.0), (x + dx * 13.0, y + dy * 13.0), 1.6, INK, 1.0);
    }

    // Sheet border (double ruled line), compass and scale bar.
    for inset in [0.0, 4.0] {
        let e = [(a.0 + inset, a.1 - inset), (b.0 - inset, a.1 - inset), (b.0 - inset, b.1 + inset), (a.0 + inset, b.1 + inset), (a.0 + inset, a.1 - inset)];
        stroke(&mut c, &e, 1.2, INK, 0.8);
    }
    compass(&mut c, (b.0 - 36.0).min(v.w as f32 - 40.0), (b.1 + 90.0).max(60.0));
    scale_bar(&mut c, v, (a.0 + 20.0).max(10.0), (b.1 + 90.0).max(60.0));

    let mut out = Vec::with_capacity(v.w * v.h * 4);
    for p in &c.px {
        out.extend_from_slice(&[(p[0] * 255.0) as u8, (p[1] * 255.0) as u8, (p[2] * 255.0) as u8, 255]);
    }
    out
}

fn fog(c: &mut Canvas, map: &MapData, k: &Knowledge, v: &View) {
    if k.explored_cells() == k.cols * k.rows {
        return;
    }
    for y in 0..c.h as i32 {
        for x in 0..c.w as i32 {
            let p = v.world(x as f32 + 0.5, y as f32 + 0.5);
            if p.x < 0.0 || p.y < 0.0 || p.x > map.width || p.y > map.height {
                continue;
            }
            let known = known_at(k, p, x, y);
            if known >= 0.999 {
                continue;
            }
            let hatch = (x - y).rem_euclid(10) == 0 || (x + y).rem_euclid(34) == 0;
            let col = if hatch { FOG_HATCH } else { FOG };
            c.blend(x, y, col, 1.0 - known);
        }
    }
}

fn marker(c: &mut Canvas, m: &Marker, v: &View, now: u64) {
    let age_s = now.saturating_sub(m.seen_tick) as f32 / TICKS_PER_SECOND as f32;
    let (x, y) = v.px(m.pos);
    let fade = (1.0 - age_s / 120.0).clamp(0.45, 1.0);
    let col = match m.alert {
        Alert::Unaware => AMBER,
        Alert::Curious => [1.0, 0.93, 0.45],
        Alert::Searching => [1.0, 0.65, 0.30],
        Alert::Chasing => [1.0, 0.42, 0.36],
    };
    // Where they might have wandered since: a dashed ring that grows with time.
    let wander = (3.0 + age_s * 0.8).min(14.0) * v.scale;
    if age_s > 1.0 {
        c.ring(x, y, wander.max(10.0), 1.0, col, 0.55 * fade, true);
    }
    match m.kind {
        FigureKind::Human => {
            c.disc(x, y, 5.0, PAPER, 1.0);
            c.ring(x, y, 5.0, 1.8, col, fade, false);
            c.disc(x, y, 1.8, col, fade);
        }
        FigureKind::Dog => {
            let sq = [(x - 4.5, y - 4.5), (x + 4.5, y - 4.5), (x + 4.5, y + 4.5), (x - 4.5, y + 4.5), (x - 4.5, y - 4.5)];
            c.fill(&sq[..4], |_, _| Some((PAPER, 1.0)));
            stroke(c, &sq, 1.8, col, fade);
        }
        FigureKind::Cat => {
            let tri = [(x, y - 5.5), (x + 5.0, y + 4.0), (x - 5.0, y + 4.0), (x, y - 5.5)];
            c.fill(&tri[..3], |_, _| Some((PAPER, 1.0)));
            stroke(c, &tri, 1.8, col, fade);
        }
    }
}

/// The pitched scheme: target double ring, how far people notice, planned posts, escape arrow.
fn scheme(c: &mut Canvas, plan: &Overlay, v: &View) {
    let Some(t) = plan.target else { return };
    let (tx, ty) = v.px(t);
    let heat = plan.heat.unwrap_or(0.0).clamp(0.0, 1.0);
    let col = [AMBER[0] + (HOT[0] - AMBER[0]) * heat, AMBER[1] + (HOT[1] - AMBER[1]) * heat, AMBER[2] + (HOT[2] - AMBER[2]) * heat];
    c.ring(tx, ty, sim::schemes::SIGHT_M * v.scale, 1.2, col, 0.35 + 0.4 * heat, true);
    c.ring(tx, ty, 9.0, 1.8, col, 1.0, false);
    c.ring(tx, ty, 13.0, 1.2, col, 0.8, false);
    for (dx, dy) in [(1.0, 0.0), (-1.0, 0.0), (0.0, 1.0), (0.0, -1.0)] {
        c.line((tx + dx * 6.0, ty + dy * 6.0), (tx + dx * 16.0, ty + dy * 16.0), 1.4, col, 1.0);
    }
    if let Some(e) = plan.escape {
        let (ex, ey) = v.px(e);
        let pts = [(tx, ty), (ex, ey)];
        dashed(c, &pts, 2.0, col, 0.95, 6.0);
        // Arrow head and a flag at the escape point.
        let (dx, dy) = (ex - tx, ey - ty);
        let len = (dx * dx + dy * dy).sqrt().max(1.0);
        let (ux, uy) = (dx / len, dy / len);
        for sgn in [-1.0f32, 1.0] {
            c.line((ex, ey), (ex - ux * 11.0 - uy * 6.0 * sgn, ey - uy * 11.0 + ux * 6.0 * sgn), 1.8, col, 1.0);
        }
        c.line((ex, ey), (ex, ey - 16.0), 1.6, col, 1.0);
        c.fill(&[(ex, ey - 16.0), (ex + 10.0, ey - 12.0), (ex, ey - 8.0)], |_, _| Some((col, 0.95)));
    }
    for (p, role) in &plan.posts {
        let (x, y) = v.px(*p);
        match role {
            'R' => c.fill(&[(x - 4.0, y - 4.0), (x + 4.0, y - 4.0), (x + 4.0, y + 4.0), (x - 4.0, y + 4.0)], |_, _| Some((INK, 0.95))),
            'L' => c.ring(x, y, 5.0, 1.6, INK, 1.0, false),
            'C' => c.fill(&[(x, y - 5.0), (x + 5.0, y + 4.0), (x - 5.0, y + 4.0)], |_, _| Some((INK, 0.95))),
            _ => {
                c.line((x - 4.0, y - 4.0), (x + 4.0, y + 4.0), 1.6, INK, 1.0);
                c.line((x - 4.0, y + 4.0), (x + 4.0, y - 4.0), 1.6, INK, 1.0);
            }
        }
    }
}

fn compass(c: &mut Canvas, x: f32, y: f32) {
    c.line((x, y + 18.0), (x, y - 18.0), 1.6, INK, 0.9);
    c.line((x, y - 18.0), (x - 5.0, y - 9.0), 1.6, INK, 0.9);
    c.line((x, y - 18.0), (x + 5.0, y - 9.0), 1.6, INK, 0.9);
    // A hand-drawn N above the arrow.
    let (nx, ny) = (x, y - 32.0);
    for (p, q) in [((-4.0, 6.0), (-4.0, -6.0)), ((-4.0, -6.0), (4.0, 6.0)), ((4.0, 6.0), (4.0, -6.0))] {
        c.line((nx + p.0, ny + p.1), (nx + q.0, ny + q.1), 1.6, INK, 0.9);
    }
}

/// A ruled bar for a round number of metres; its length is printed in the legend.
pub fn scale_bar_metres(v: &View) -> f32 {
    [5.0, 10.0, 20.0, 50.0, 100.0, 200.0].into_iter().find(|m| m * v.scale >= 80.0).unwrap_or(200.0)
}

fn scale_bar(c: &mut Canvas, v: &View, x: f32, y: f32) {
    let len = scale_bar_metres(v) * v.scale;
    c.line((x, y), (x + len, y), 1.6, INK, 0.9);
    for i in 0..=4 {
        let tx = x + len * i as f32 / 4.0;
        c.line((tx, y - 5.0), (tx, y + 5.0), 1.4, INK, 0.9);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::humans::FigureView;
    use sim::map::test_map;
    use sim::{humans::Tell, EntityId};

    fn pixel(img: &[u8], v: &View, p: MapVec2) -> [u8; 3] {
        let (x, y) = v.px(p);
        let i = (y as usize * v.w + x as usize) * 4;
        [img[i], img[i + 1], img[i + 2]]
    }

    #[test]
    fn unknown_ground_is_fogged_and_known_ground_is_drawn() {
        let map = test_map();
        let v = View::fit(&map, 800, 600);
        let mut k = Knowledge::new(&map);
        k.observe(&map, MapVec2::new(100.0, 60.0), &[], 0);
        let img = draw(&map, &k, &v, 0, &[], &Overlay::default());
        // The house at (130..144, 70..84) is 30+ m from the player and unseen: fog, no ink.
        let fogged = pixel(&img, &v, MapVec2::new(137.0, 77.0));
        assert!(fogged[0] < 40 && fogged[2] < 90, "unknown house should not be drawn: {fogged:?}");
        // The park pond right beside the player's start is known and drawn lighter.
        let known = pixel(&img, &v, MapVec2::new(100.0, 70.0));
        assert!(known[2] > 90, "known ground is drawn: {known:?}");
    }

    #[test]
    fn territory_is_washed_in_den_green() {
        let map = test_map();
        let v = View::fit(&map, 800, 600);
        let mut k = Knowledge::new(&map);
        k.observe(&map, MapVec2::new(100.0, 60.0), &[], 0);
        let at = MapVec2::new(108.0, 56.0);
        let plain = pixel(&draw(&map, &k, &v, 0, &[], &Overlay::default()), &v, at);
        let cell = TerritoryCell { cx: (at.x / CELL_M) as i32, cy: (at.y / CELL_M) as i32, strength: 255 };
        let washed = pixel(&draw(&map, &k, &v, 0, &[cell], &Overlay::default()), &v, at);
        assert!(washed[1] > plain[1] + 15, "territory shows on the map: {plain:?} -> {washed:?}");
    }

    #[test]
    fn a_scheme_plan_is_drawn_on_the_blueprint() {
        let map = test_map();
        let v = View::fit(&map, 1600, 900);
        let mut k = Knowledge::new(&map);
        k.observe(&map, MapVec2::new(100.0, 60.0), &[], 0);
        let target = MapVec2::new(100.0, 50.0);
        let escape = MapVec2::new(100.0, 36.0);
        let plan = Overlay { target: Some(target), escape: Some(escape), posts: vec![(MapVec2::new(104.0, 50.0), 'R')], heat: Some(0.9) };
        let plain = draw(&map, &k, &v, 0, &[], &Overlay::default());
        let drawn = draw(&map, &k, &v, 0, &[], &plan);
        assert_ne!(plain, drawn);
        // The double ring around the target is amber-ish where the plain sheet is paper blue.
        let (tx, ty) = v.px(target);
        let at = |img: &[u8], x: f32, y: f32| {
            let i = (y as usize * v.w + x as usize) * 4;
            [img[i], img[i + 1], img[i + 2]]
        };
        let ring_before = at(&plain, tx + 9.0, ty);
        let ring_after = at(&drawn, tx + 9.0, ty);
        assert!(ring_after[0] > ring_before[0] + 40, "target ring drawn: {ring_before:?} -> {ring_after:?}");
        // The escape arrow reaches its flag.
        let (ex, ey) = v.px(escape);
        assert_ne!(at(&plain, ex, ey - 12.0), at(&drawn, ex, ey - 12.0), "escape flag drawn");
        // A plan without a target draws nothing extra.
        assert_eq!(draw(&map, &k, &v, 0, &[], &Overlay { posts: vec![(target, 'R')], ..Default::default() }), plain);
    }

    #[test]
    fn marker_is_drawn_where_last_seen() {
        let map = test_map();
        let v = View::fit(&map, 800, 600);
        let mut k = Knowledge::new(&map);
        let f = FigureView {
            id: EntityId(5),
            kind: FigureKind::Human,
            pos: MapVec2::new(106.0, 62.0),
            heading: MapVec2::new(0.0, 1.0),
            tell: Tell::None,
            alert: Alert::Unaware,
            visible: true,
        };
        k.observe(&map, MapVec2::new(100.0, 60.0), &[f], 0);
        let img = draw(&map, &k, &v, 0, &[], &Overlay::default());
        let at = pixel(&img, &v, MapVec2::new(106.0, 62.0));
        assert!(at[0] > 200 && at[2] < 160, "amber marker centre: {at:?}");
    }
}
