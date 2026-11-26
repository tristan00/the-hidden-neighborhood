//! The people's two grids (see `sim::humans::grid`): where a person can walk and how high the cover stands. Walls,
//! water, fences (except where a gate, which people open, or a missing panel lets them through), hedges, shrubs, beds, pools, sheds, parked cars
//! and the things in the yards block walking; walls, solid fences, hedges, shrubs, cars and the like are cover for
//! their height (chain link and railings are not: they are seen through).

use sim::map::{FenceMaterial, MapData, OpeningKind, PropKind, Vec2, YardKind};
use sim::humans::{Thing, ThingKind, WalkGrid, CELL_M};

use super::homes::centroid;

fn bbox(poly: &[Vec2]) -> (f32, f32, f32, f32) {
    let (mut x0, mut y0, mut x1, mut y1) = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
    for p in poly {
        x0 = x0.min(p.x);
        y0 = y0.min(p.y);
        x1 = x1.max(p.x);
        y1 = y1.max(p.y);
    }
    (x0, y0, x1, y1)
}

/// Mark every cell whose centre is inside `poly` (grown by `grow` m: a person's half-width) as blocked and/or cover.
fn fill_poly(g: &mut WalkGrid, poly: &[Vec2], grow: f32, block: bool, cover: f32) {
    let (x0, y0, x1, y1) = bbox(poly);
    let c = centroid(poly);
    let grown: Vec<Vec2> = if grow > 0.0 {
        poly.iter()
            .map(|p| {
                let (dx, dy) = (p.x - c.x, p.y - c.y);
                let l = dx.hypot(dy).max(1e-3);
                Vec2::new(p.x + dx / l * grow, p.y + dy / l * grow)
            })
            .collect()
    } else {
        poly.to_vec()
    };
    let (cx0, cy0) = (((x0 - grow) / CELL_M).floor().max(0.0) as u32, ((y0 - grow) / CELL_M).floor().max(0.0) as u32);
    let (cx1, cy1) = ((((x1 + grow) / CELL_M).ceil() as u32).min(g.w.saturating_sub(1)), (((y1 + grow) / CELL_M).ceil() as u32).min(g.h.saturating_sub(1)));
    for y in cy0..=cy1 {
        for x in cx0..=cx1 {
            let p = g.centre((x, y));
            if sim::map::point_in_polygon(p, &grown) {
                if block {
                    g.set_blocked((x, y), true);
                }
                if cover > 0.0 {
                    g.raise_cover((x, y), cover);
                }
            }
        }
    }
}

/// A disc.
fn fill_disc(g: &mut WalkGrid, c: Vec2, r: f32, block: bool, cover: f32) {
    let k = (r / CELL_M).ceil() as i64 + 1;
    let Some(cc) = g.cell_of(c) else { return };
    for dy in -k..=k {
        for dx in -k..=k {
            let (x, y) = (cc.0 as i64 + dx, cc.1 as i64 + dy);
            if x < 0 || y < 0 || x >= g.w as i64 || y >= g.h as i64 {
                continue;
            }
            let p = g.centre((x as u32, y as u32));
            if (p.x - c.x).hypot(p.y - c.y) <= r + CELL_M * 0.5 {
                if block {
                    g.set_blocked((x as u32, y as u32), true);
                }
                if cover > 0.0 {
                    g.raise_cover((x as u32, y as u32), cover);
                }
            }
        }
    }
}

/// A line: every cell it passes through.
fn fill_line(g: &mut WalkGrid, a: Vec2, b: Vec2, block: bool, cover: f32) {
    let d = (b.x - a.x).hypot(b.y - a.y);
    let n = (d / (CELL_M * 0.4)).ceil().max(1.0) as u32;
    for i in 0..=n {
        let t = i as f32 / n as f32;
        if let Some(c) = g.cell_of(Vec2::new(a.x + (b.x - a.x) * t, a.y + (b.y - a.y) * t)) {
            if block {
                g.set_blocked(c, true);
            }
            if cover > 0.0 {
                g.raise_cover(c, cover);
            }
        }
    }
}

/// The grids for the map as it stands (before the things are added).
pub fn base_grid(map: &MapData) -> WalkGrid {
    let mut g = WalkGrid::open(map.width, map.height);
    for b in &map.buildings {
        fill_poly(&mut g, &b.footprint, 0.2, true, b.height.max(2.5));
    }
    for a in &map.areas {
        if a.kind == sim::map::AreaKind::Water {
            fill_poly(&mut g, &a.polygon, 0.0, true, 0.0);
        }
    }
    for (fi, f) in map.fences.iter().enumerate() {
        let solid = f.see_through_cm <= 0.0 || f.material == FenceMaterial::Hedge;
        let cover = if solid { f.height } else { 0.0 };
        // The stretches a person walks through along the line, metres from its start: a gate (opened, whatever state
        // it stands in) or a missing panel.
        let gaps: Vec<(f32, f32)> = map
            .openings
            .iter()
            .filter(|o| o.fence == fi as u32 && (o.kind == OpeningKind::Gate || (o.kind == OpeningKind::Gap && o.bottom_cm < 10.0 && (o.top_cm > 150.0 || o.top_cm >= f.height * 100.0 - 5.0))))
            .map(|o| (o.s0, o.s1))
            .collect();
        let mut s = 0.0;
        for w in f.points.windows(2) {
            let len = (w[1].x - w[0].x).hypot(w[1].y - w[0].y);
            let n = (len / (CELL_M * 0.4)).ceil().max(1.0) as u32;
            for i in 0..=n {
                let t = i as f32 / n as f32;
                let at = s + len * t;
                let open = gaps.iter().any(|&(a, b)| at >= a - 0.05 && at <= b + 0.05);
                let p = Vec2::new(w[0].x + (w[1].x - w[0].x) * t, w[0].y + (w[1].y - w[0].y) * t);
                if let Some(c) = g.cell_of(p) {
                    if !open {
                        g.set_blocked(c, true);
                        if cover > 0.0 {
                            g.raise_cover(c, cover);
                        }
                    }
                }
            }
            s += len;
        }
    }
    for y in &map.yard_objects {
        let h = y.height_m;
        let (block, cover) = match y.kind {
            YardKind::Patio | YardKind::Driveway | YardKind::Deck | YardKind::Porch => (false, 0.0),
            YardKind::GardenBed => (true, 0.0),
            YardKind::Pool => (true, 0.0),
            YardKind::Car => (true, h.max(1.4)),
            YardKind::Shrub | YardKind::Greenhouse | YardKind::Woodpile | YardKind::Bay | YardKind::HotTub => (true, h),
            YardKind::RaisedBed => (true, h),
            YardKind::Trampoline | YardKind::PlaySet => (true, 0.0),
        };
        fill_poly(&mut g, &y.outline, 0.15, block, cover);
    }
    for p in &map.props {
        match p.kind {
            PropKind::Tree => fill_disc(&mut g, p.pos, 0.3, true, 0.0),
            PropKind::Hedge => fill_disc(&mut g, p.pos, 0.9, true, 1.6),
            PropKind::Bin | PropKind::Compost => fill_disc(&mut g, p.pos, 0.4, true, 1.1),
            PropKind::Dumpster => fill_disc(&mut g, p.pos, 1.1, true, 1.4),
            PropKind::Hydrant | PropKind::Mailbox | PropKind::PostBox | PropKind::UtilityPole | PropKind::Streetlamp => fill_disc(&mut g, p.pos, 0.2, true, 0.0),
            _ => {}
        }
    }
    let _ = fill_line;
    g
}

/// Add the things to the grids: pots, chairs, tables and bins block a person's way and hide what is low behind them.
pub fn add_things(g: &mut WalkGrid, things: &[Thing]) {
    for t in things {
        if t.from_yard.is_some() || t.from_prop.is_some() {
            // Already in the grid as the map object it came from.
            continue;
        }
        match t.kind {
            ThingKind::GardenChair => {}
            _ => fill_disc(g, t.pos, t.radius_m, true, t.height_m),
        }
    }
}
