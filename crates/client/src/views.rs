//! Named sandbox views (`--view NAME`): where the camera stands to show one kind of route feature or place, found
//! from the map's own data, so the same name works on every preset and map size. Used by the style capture
//! (`tools/capture_neighbourhood.ps1`). A view only fills in `--at`, `--heading` and the camera flags that the
//! command line did not give.

use sim::map::{AreaKind, FenceMaterial, MapData, OpeningKind, Vec2};

/// Every name `--view` accepts.
pub const NAMES: [&str; 6] = ["gap", "hole", "pipe", "roofgap", "garden", "street"];

/// Where the animal stands and how the camera looks, in the sandbox's own terms.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pose {
    pub at: Vec2,
    /// Degrees, 0 = north (+y), 90 = east (+x).
    pub heading: f32,
    pub distance: f32,
    pub pitch: f32,
    pub eye: f32,
}

fn heading_of(d: Vec2) -> f32 {
    d.x.atan2(d.y).to_degrees()
}

fn unit(a: Vec2, b: Vec2) -> Option<Vec2> {
    let (dx, dy) = (b.x - a.x, b.y - a.y);
    let l = (dx * dx + dy * dy).sqrt();
    (l > 1e-4).then(|| Vec2::new(dx / l, dy / l))
}

fn at(p: Vec2, d: Vec2, k: f32) -> Vec2 {
    Vec2::new(p.x + d.x * k, p.y + d.y * k)
}

fn dist(a: Vec2, b: Vec2) -> f32 {
    ((a.x - b.x).powi(2) + (a.y - b.y).powi(2)).sqrt()
}

fn inside(poly: &[Vec2], p: Vec2) -> bool {
    let mut c = false;
    let mut j = poly.len() - 1;
    for i in 0..poly.len() {
        let (a, b) = (poly[i], poly[j]);
        if (a.y > p.y) != (b.y > p.y) && p.x < (b.x - a.x) * (p.y - a.y) / (b.y - a.y) + a.x {
            c = !c;
        }
        j = i;
    }
    c
}

/// Point and direction `s` metres along a polyline.
fn along(points: &[Vec2], s: f32) -> Option<(Vec2, Vec2)> {
    let mut left = s;
    for w in points.windows(2) {
        let l = dist(w[0], w[1]);
        if l > 1e-6 && left <= l {
            let d = unit(w[0], w[1])?;
            return Some((at(w[0], d, left), d));
        }
        left -= l;
    }
    None
}

/// Open ground a body can stand on, well inside the map.
fn free(map: &MapData, p: Vec2) -> bool {
    p.x > 6.0 && p.y > 6.0 && p.x < map.width - 6.0 && p.y < map.height - 6.0 && !map.is_blocked(p)
}

/// The pose for `name`, or `None` when the map has no such feature. Features nearest the spawn win, so the shot
/// is of the neighbourhood the player starts in.
pub fn resolve(map: &MapData, name: &str) -> Option<Pose> {
    let spawn = map.spawn;
    let mut best: Option<(f32, Pose)> = None;
    let mut offer = |near: Vec2, pose: Pose| {
        let d = dist(near, spawn);
        if best.map_or(true, |(b, _)| d < b) {
            best = Some((d, pose));
        }
    };
    match name {
        "gap" | "hole" => {
            let want = if name == "gap" { OpeningKind::Gap } else { OpeningKind::Hole };
            for o in map.openings.iter().filter(|o| {
                o.kind == want
                    && (want == OpeningKind::Gap || o.bottom_cm == 0.0)
                    && map.fences[o.fence as usize].material != FenceMaterial::Hedge
                    && o.width_cm() >= 8.0
            }) {
                let Some((c, d)) = along(&map.fences[o.fence as usize].points, (o.s0 + o.s1) / 2.0) else { continue };
                let side = Vec2::new(-d.y, d.x);
                'sides: for sign in [1.0_f32, -1.0] {
                    let n = Vec2::new(side.x * sign, side.y * sign);
                    // Stand off to one side of the line through the opening, so the body does not hide it.
                    for lateral in [0.9_f32, -0.9] {
                        let stand = at(at(c, n, if want == OpeningKind::Gap { 2.4 } else { 1.7 }), d, lateral);
                        if free(map, stand) && free(map, at(c, n, -1.2)) {
                            // Look past the opening, not straight at it: the animal stands between camera and target otherwise.
                            let h = unit(stand, c).map_or(0.0, heading_of) + 26.0 * lateral.signum();
                            let eye = if want == OpeningKind::Gap { 0.4 } else { 0.1 };
                            offer(c, Pose { at: stand, heading: h, distance: 1.7, pitch: 9.0, eye });
                            break 'sides;
                        }
                    }
                }
            }
        }
        "pipe" => {
            for p in &map.drainpipes {
                let b = &map.buildings[p.building as usize];
                let cen = Vec2::new(
                    b.footprint.iter().map(|v| v.x).sum::<f32>() / b.footprint.len() as f32,
                    b.footprint.iter().map(|v| v.y).sum::<f32>() / b.footprint.len() as f32,
                );
                let Some(out) = unit(cen, p.pos) else { continue };
                let stand = at(p.pos, out, 2.2);
                if free(map, stand) {
                    offer(p.pos, Pose { at: stand, heading: heading_of(Vec2::new(-out.x, -out.y)), distance: 3.0, pitch: 30.0, eye: (p.top_m * 0.45).min(1.8) });
                }
            }
        }
        "roofgap" => {
            for l in &map.roof_links {
                let Some(d) = unit(l.from, l.to) else { continue };
                let roof = &map.buildings[l.a as usize].footprint;
                for back in [2.5_f32, 1.8, 1.2] {
                    let stand = at(l.from, d, -back);
                    if inside(roof, stand) {
                        offer(l.from, Pose { at: stand, heading: heading_of(d), distance: 4.5, pitch: 24.0, eye: 0.45 });
                        break;
                    }
                }
            }
        }
        "garden" => {
            for (i, a) in map.areas.iter().enumerate() {
                if a.kind != AreaKind::Yard || a.polygon.len() < 3 {
                    continue;
                }
                let n = a.polygon.len() as f32;
                let cen = Vec2::new(a.polygon.iter().map(|v| v.x).sum::<f32>() / n, a.polygon.iter().map(|v| v.y).sum::<f32>() / n);
                let _ = i;
                for v in &a.polygon {
                    let Some(d) = unit(*v, cen) else { continue };
                    let stand = at(*v, d, 1.6);
                    if free(map, stand) && inside(&a.polygon, stand) {
                        offer(cen, Pose { at: stand, heading: heading_of(d), distance: 4.0, pitch: 14.0, eye: 0.35 });
                        break;
                    }
                }
            }
        }
        "street" => {
            for w in &map.roads {
                for s in w.points.windows(2) {
                    let Some(d) = unit(s[0], s[1]) else { continue };
                    let mid = Vec2::new((s[0].x + s[1].x) / 2.0, (s[0].y + s[1].y) / 2.0);
                    // Stand on the pavement, a little off the carriageway centre.
                    let side = Vec2::new(-d.y, d.x);
                    let stand = at(mid, side, w.width / 2.0 + 1.2);
                    if free(map, stand) && dist(stand, spawn) < 160.0 {
                        offer(stand, Pose { at: stand, heading: heading_of(d), distance: 3.2, pitch: 10.0, eye: 0.4 });
                    }
                }
            }
        }
        _ => return None,
    }
    best.map(|(_, p)| p)
}
