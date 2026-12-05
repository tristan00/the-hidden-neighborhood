use super::{centroid, inside, signed_area, Furniture, FurnitureKind, PassageKind, Rect, RoomKind, Stash, StashKind, B, OUTER_WALL_M, R};
use sim::map::Vec2;

const OUTER_TRIM_M: f32 = 0.04;
const CHAIR_CLEAR_M: f32 = 0.15;
const CURTAIN_PAD_M: f32 = 0.20;
const RUN_DEPTH_M: f32 = 0.60;
const RUN_GAP_M: f32 = 0.002;
const ISLAND_CLEAR_M: f32 = 1.0;

pub(super) fn check_box(p: &Furniture) -> Furniture {
    if p.kind == FurnitureKind::Chair {
        Furniture { half: Vec2::new(p.half.x + CHAIR_CLEAR_M, p.half.y + CHAIR_CLEAR_M), ..*p }
    } else {
        *p
    }
}

fn seg_in_box(a: Vec2, b: Vec2, lo: Vec2, hi: Vec2, pad: f32) -> bool {
    a.x.max(b.x) >= lo.x - pad
        && a.x.min(b.x) <= hi.x + pad
        && a.y.max(b.y) >= lo.y - pad
        && a.y.min(b.y) <= hi.y + pad
}

fn passage_zone(ps: &sim::map::Passage) -> (Vec2, Vec2, f32, f32) {
    let (grow, lat) = if matches!(ps.kind, PassageKind::Doorway | PassageKind::InnerDoorGap | PassageKind::DoorGap | PassageKind::OpenDoor | PassageKind::CatFlap) { (0.55, 0.10) } else { (0.25, 0.15) };
    let (c, len) = (ps.centre(), ps.length().max(1e-6));
    let u = (ps.b - ps.a) / len;
    (c, u, len * 0.5 + grow, ps.half_width_m + lat)
}

fn zone_blocks(c: Vec2, u: Vec2, reach: f32, half_w: f32, piece: &Furniture) -> bool {
    let zone = Furniture { centre: c, along: u, half: Vec2::new(reach, half_w), ..*piece };
    overlaps(&zone, piece) || (-4..=4).any(|i| piece.covers(c + u * (reach * i as f32 * 0.25)))
}

pub(super) struct RoomScope {
    walls: Vec<(Vec2, Vec2)>,
    windows: Vec<(Vec2, Vec2, f32)>,
    passages: Vec<(Vec2, Vec2, f32, f32)>,
    pub(super) furniture: Vec<Furniture>,
}

impl RoomScope {
    pub(super) fn for_box(b: &B, li: usize, lo: Vec2, hi: Vec2) -> Self {
        let floor = b.level(li).floor_z;
        let win_pad = OUTER_WALL_M + 0.50 + CURTAIN_PAD_M + 0.05;
        let walls = b.it.walls.iter()
            .filter(|w| w.level as usize == li && seg_in_box(w.a, w.b, lo, hi, 0.3))
            .map(|w| (w.a, w.b))
            .collect();
        let windows = b.it.windows.iter()
            .filter(|w| w.level as usize == li && seg_in_box(w.a, w.b, lo, hi, win_pad))
            .filter_map(|w| {
                let d = w.b - w.a;
                let len = d.len();
                (len >= 1e-4).then(|| (w.a, d / len, len))
            })
            .collect();
        let passages = b.it.passages.iter()
            .filter(|ps| (ps.bottom_z - floor).abs() < 0.3 || (ps.kind == PassageKind::Stair && (ps.floor_at(1.0) - floor).abs() < 0.3))
            .filter_map(|ps| {
                let (c, u, reach, half_w) = passage_zone(ps);
                let pad = reach + half_w + 0.05;
                (c.x + pad >= lo.x && c.x - pad <= hi.x && c.y + pad >= lo.y && c.y - pad <= hi.y).then_some((c, u, reach, half_w))
            })
            .collect();
        let furniture = b.it.furniture.iter()
            .filter(|f| {
                if f.level as usize != li { return false; }
                let r = f.half.x + f.half.y;
                f.centre.x + r >= lo.x && f.centre.x - r <= hi.x && f.centre.y + r >= lo.y && f.centre.y - r <= hi.y
            })
            .copied()
            .collect();
        Self { walls, windows, passages, furniture }
    }

    pub(super) fn hits_inner_wall(&self, piece: &Furniture) -> bool {
        let cs = piece.corners();
        self.walls.iter().any(|&(a, b)| {
            cs.iter().any(|q| sim::map::dist_seg(*q, a, b) < sim::map::INNER_WALL_HALF_M)
                || sim::map::dist_seg(piece.centre, a, b) < sim::map::INNER_WALL_HALF_M
                || (0..4).any(|i| area::geom::seg_intersect(cs[i], cs[(i + 1) % 4], a, b).is_some())
        })
    }

    fn hides_window(&self, piece: &Furniture) -> bool {
        if piece.kind.top_m() < 1.4 {
            return false;
        }
        let cs = piece.corners();
        self.windows.iter().any(|&(wa, u, len)| {
            let n = u.perp();
            let (mut s_lo, mut s_hi) = (f32::INFINITY, f32::NEG_INFINITY);
            let (mut n_lo, mut n_hi) = (f32::INFINITY, f32::NEG_INFINITY);
            for q in cs {
                let rel = q - wa;
                let s = rel.dot(u);
                let lat = rel.dot(n);
                s_lo = s_lo.min(s);
                s_hi = s_hi.max(s);
                n_lo = n_lo.min(lat);
                n_hi = n_hi.max(lat);
            }
            let perp = if n_lo <= 0.0 && n_hi >= 0.0 { 0.0 } else { n_lo.abs().min(n_hi.abs()) };
            perp <= OUTER_WALL_M + 0.50 && s_hi > -CURTAIN_PAD_M && s_lo < len + CURTAIN_PAD_M
        })
    }

    pub(super) fn blocks_way(&self, piece: &Furniture) -> bool {
        self.passages.iter().any(|&(c, u, reach, half_w)| zone_blocks(c, u, reach, half_w, piece))
    }

    fn fits(&self, b: &B, piece: &Furniture, chk: &Furniture, placed: &[Furniture]) -> bool {
        !self.furniture.iter().chain(placed).any(|p| overlaps(p, chk))
            && !self.hides_window(piece)
            && !self.blocks_way(piece)
            && !self.hits_inner_wall(chk)
            && chk.corners().iter().all(|q| b.level_contains(piece.level as usize, *q, OUTER_WALL_M + OUTER_TRIM_M))
    }
}

impl<'a> B<'a> {
    pub(super) fn furnish(&mut self, li: usize, kind: RoomKind, rc: Rect, r: &mut R) {
        use FurnitureKind as F;
        let floor = self.level(li).floor_z;
        let room = self.room_outline(li, rc);
        let (r_lo, r_hi) = sim::map::bbox(&room);
        let scope = RoomScope::for_box(self, li, r_lo, r_hi);
        let turn = signed_area(&room).signum();
        let walls: Vec<(Vec2, Vec2, Vec2, f32, bool, f32)> = (0..room.len())
            .map(|i| (room[i], room[(i + 1) % room.len()]))
            .filter(|(a, b)| a.dist(*b) >= 0.8)
            .map(|(a, b)| {
                let d = a.dist(b);
                let u = (b - a) / d;
                let into = Vec2::new(-u.y * turn, u.x * turn);
                let mid = a.lerp(b, 0.5);
                let inner_w = scope.walls.iter().any(|&(wa, wb)| sim::map::dist_seg(mid, wa, wb) < 0.2);
                let outer_w = sim::map::dist_to_boundary(&self.b.footprint, mid) <= OUTER_WALL_M + 0.15;
                let pad = if inner_w { sim::map::INNER_WALL_HALF_M } else if outer_w { OUTER_TRIM_M } else { 0.0 };
                (a, u, into, d, inner_w || outer_w, pad)
            })
            .collect();
        if walls.is_empty() {
            return;
        }
        let n = walls.len();
        let piece = |kind: F, wi: usize, mid: f32, len: f32, depth: f32, off: f32| {
            let (o, along, into, _, _, pad) = walls[wi % n];
            let reach = depth * 0.5 + 0.02 + pad + off;
            Furniture { kind, level: li as u8, centre: o + along * mid + into * reach, along, half: Vec2::new(len * 0.5, depth * 0.5) }
        };
        let fits = |p: &Furniture, placed: &[Furniture]| {
            let chk = check_box(p);
            chk.corners().iter().all(|q| inside(*q, &room)) && scope.fits(self, p, &chk, placed)
        };
        let mut placed: Vec<Furniture> = Vec::new();
        let mut by_length: Vec<usize> = (0..n).collect();
        by_length.sort_by(|a, b| walls[*b].4.cmp(&walls[*a].4).then_with(|| walls[*b].3.total_cmp(&walls[*a].3)));
        let long = by_length[0];
        let start = r.0.below(n as u32) as usize;
        let wall_order: Vec<usize> = if kind == RoomKind::Kitchen {
            by_length.clone()
        } else {
            (0..n).map(|i| (start + i) % n).collect()
        };
        let area = signed_area(&room).abs();
        let bed_w = if rc.w().min(rc.d()) > 2.9 { 1.5 } else { 0.95 };
        let anchor: Option<(F, f32, f32)> = match kind {
            RoomKind::Living => Some((F::Sofa, 2.0, 0.9)),
            RoomKind::Bedroom => Some((F::Bed, bed_w, 2.0)),
            _ => None,
        };
        if let Some((k, len, depth)) = anchor {
            let spot = by_length.iter().flat_map(|wi| [0.5, 0.35, 0.65].map(|x| (*wi, walls[*wi].3 * x))).find(|(wi, mid)| fits(&piece(k, *wi, *mid, len, depth, 0.0), &placed));
            if let Some((wi, mid)) = spot {
                let seat = piece(k, wi, mid, len, depth, 0.0);
                placed.push(seat);
                let across = (0..n)
                    .filter(|j| walls[*j].2.dot(walls[wi].2) < -0.9)
                    .map(|j| (j, (seat.centre - walls[j].0).dot(walls[j].1)))
                    .find(|(j, m)| *m > 0.85 && *m < walls[*j].3 - 0.85);
                let extras = match k {
                    F::Sofa => std::iter::once(piece(F::CoffeeTable, wi, mid, 1.0, 0.55, 1.35)).chain(across.map(|(j, m)| piece(F::TvUnit, j, m, 1.4, 0.45, 0.0))).collect(),
                    _ => vec![piece(F::Nightstand, wi, mid - len * 0.5 - 0.3, 0.45, 0.4, 0.0), piece(F::Nightstand, wi, mid + len * 0.5 + 0.3, 0.45, 0.4, 0.0)],
                };
                for e in extras {
                    if fits(&e, &placed) {
                        placed.push(e);
                    }
                }
            }
        }
        let mut kitchen_main = long;
        if kind == RoomKind::Kitchen {
            let spans_on = |wi: usize, placed: &[Furniture]| -> Vec<(f32, f32)> {
                let wlen = walls[wi].3;
                let mut out = Vec::new();
                let mut run_s: Option<(f32, f32)> = None;
                let mut s = 0.04;
                while s <= wlen - 0.04 {
                    let ok = fits(&piece(F::Counter, wi, s, 0.04, RUN_DEPTH_M, 0.0), placed);
                    match (ok, run_s) {
                        (true, None) => run_s = Some((s - 0.02, s + 0.02)),
                        (true, Some((a, _))) => run_s = Some((a, s + 0.02)),
                        (false, Some((a, b))) => {
                            if b - a >= 0.55 {
                                out.push((a, b));
                            }
                            run_s = None;
                        }
                        (false, None) => {}
                    }
                    s += 0.05;
                }
                if let Some((a, b)) = run_s {
                    if b - a >= 0.55 {
                        out.push((a, b));
                    }
                }
                out
            };
            let wall_spans: Vec<Vec<(f32, f32)>> = (0..n).map(|wi| spans_on(wi, &placed)).collect();
            let (walls_ref, spans_ref) = (&walls, &wall_spans);
            let best_run = (0..n)
                .flat_map(move |wi| {
                    let solid = walls_ref[wi].4;
                    let wlen = walls_ref[wi].3;
                    let c_off = walls_ref[wi].5 + 0.02 + RUN_DEPTH_M + RUN_GAP_M;
                    let next = (wi + 1) % n;
                    let next_ok = n >= 2
                        && (walls_ref[wi].0 + walls_ref[wi].1 * wlen).dist(walls_ref[next].0) < 0.05
                        && walls_ref[wi].2.dot(walls_ref[next].2).abs() < 0.25;
                    let prev = (wi + n - 1) % n;
                    let prev_end = walls_ref[prev].3 - c_off;
                    let prev_ok = n >= 2
                        && (walls_ref[prev].0 + walls_ref[prev].1 * walls_ref[prev].3).dist(walls_ref[wi].0) < 0.05
                        && walls_ref[wi].2.dot(walls_ref[prev].2).abs() < 0.25;
                    spans_ref[wi].iter().map(move |&(a0, a1)| {
                        let next_leg = (next_ok && wlen - a1 <= 0.22)
                            .then(|| {
                                spans_ref[next]
                                    .iter()
                                    .filter_map(|&(b0, b1)| {
                                        let lo = b0.max(c_off);
                                        (b0 <= c_off + 0.14 && b1 - lo >= 0.65).then_some((next, lo, b1, false))
                                    })
                                    .max_by(|x, y| (x.2 - x.1).total_cmp(&(y.2 - y.1)))
                            })
                            .flatten();
                        let prev_leg = (prev_ok && a0 <= 0.22)
                            .then(|| {
                                spans_ref[prev]
                                    .iter()
                                    .filter_map(|&(b0, b1)| {
                                        let hi = b1.min(prev_end);
                                        (b1 >= prev_end - 0.14 && hi - b0 >= 0.65).then_some((prev, b0, hi, true))
                                    })
                                    .max_by(|x, y| (x.2 - x.1).total_cmp(&(y.2 - y.1)))
                            })
                            .flatten();
                        let leg2 = match (next_leg, prev_leg) {
                            (Some(a), Some(b)) => if a.2 - a.1 >= b.2 - b.1 { Some(a) } else { Some(b) },
                            (a, b) => a.or(b),
                        };
                        let tot = (a1 - a0) + leg2.map_or(0.0, |l| l.2 - l.1);
                        (solid, tot, wi, a0, a1, leg2)
                    })
                })
                .max_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.total_cmp(&b.1)));

            if let Some((_, _, wi, a0, a1, leg2)) = best_run {
                kitchen_main = wi;
                let rev = leg2.is_some_and(|l| l.3);
                let place_counters = |wi: usize, lo: f32, hi: f32, placed: &mut Vec<Furniture>| {
                    let span = hi - lo;
                    if span < 0.32 {
                        return;
                    }
                    let count = (span / 1.0).ceil().max(1.0) as usize;
                    let step = (span - RUN_GAP_M * (count - 1) as f32) / count as f32;
                    for i in 0..count {
                        let mid = lo + step * 0.5 + i as f32 * (step + RUN_GAP_M);
                        let p = piece(F::Counter, wi, mid, step, RUN_DEPTH_M, 0.0);
                        if fits(&p, placed) {
                            placed.push(p);
                        }
                    }
                };
                let place_seq = |wi: usize, mut s0: f32, mut s1: f32, rev: bool, seq: &[(F, f32)], placed: &mut Vec<Furniture>| {
                    for &(k, len) in seq {
                        if len < 0.30 || s1 - s0 < len - 0.005 {
                            continue;
                        }
                        let (lo, hi) = if rev {
                            let lo = s1 - len;
                            let hi = s1;
                            s1 = lo - RUN_GAP_M;
                            (lo, hi)
                        } else {
                            let lo = s0;
                            let hi = s0 + len;
                            s0 = hi + RUN_GAP_M;
                            (lo, hi)
                        };
                        if k == F::Counter {
                            place_counters(wi, lo, hi, placed);
                        } else {
                            let p = piece(k, wi, (lo + hi) * 0.5, hi - lo, RUN_DEPTH_M, 0.0);
                            if fits(&p, placed) {
                                placed.push(p);
                            }
                        }
                    }
                };
                let try_end = |wi: usize, lo: &mut f32, hi: &mut f32, at_hi: bool, k: F, len: f32, min_rem: f32, placed: &mut Vec<Furniture>| -> bool {
                    if *hi - *lo < len + min_rem {
                        return false;
                    }
                    let mid = if at_hi { *hi - len * 0.5 } else { *lo + len * 0.5 };
                    let p = piece(k, wi, mid, len, RUN_DEPTH_M, 0.0);
                    if fits(&p, placed) {
                        placed.push(p);
                        if at_hi { *hi -= len + RUN_GAP_M } else { *lo += len + RUN_GAP_M }
                        true
                    } else {
                        false
                    }
                };
                let (mut l1_0, mut l1_1) = (a0, a1);
                let mut l2 = leg2.map(|(w2, b0, b1, _)| (w2, b0, b1));
                if !try_end(wi, &mut l1_0, &mut l1_1, rev, F::Fridge, 0.68, 0.65, &mut placed) {
                    if let Some((w2, ref mut b0, ref mut b1)) = l2 {
                        try_end(w2, b0, b1, !rev, F::Fridge, 0.68, 0.35, &mut placed);
                    } else {
                        try_end(wi, &mut l1_0, &mut l1_1, !rev, F::Fridge, 0.68, 0.65, &mut placed);
                    }
                }
                let place_one = |wi: usize, s0: f32, s1: f32, k: F, len: f32, placed: &mut Vec<Furniture>| {
                    let cb = (s1 - s0 - len - 2.0 * RUN_GAP_M).max(0.0);
                    let pre = if cb >= 0.70 { cb * 0.45 } else { 0.0 };
                    place_seq(wi, s0, s1, rev, &[(F::Counter, pre), (k, len), (F::Counter, (cb - pre).max(0.0))], placed);
                };
                let rem1 = l1_1 - l1_0;
                let rem2 = l2.map_or(0.0, |(_, b0, b1)| (b1 - b0).max(0.0));
                if rem1 >= 2.15 {
                    let cb = (rem1 - 1.40 - 4.0 * RUN_GAP_M).max(0.0);
                    let c0 = if cb >= 1.05 { (cb * 0.3).clamp(0.35, 0.8) } else { 0.0 };
                    let c1 = ((cb - c0) * 0.55).clamp(0.35, 1.0).min((cb - c0).max(0.0));
                    let seq = [(F::Counter, c0), (F::Stove, 0.60), (F::Counter, c1), (F::Sink, 0.80), (F::Counter, (cb - c0 - c1).max(0.0))];
                    place_seq(wi, l1_0, l1_1, rev, &seq, &mut placed);
                    if let Some((w2, mut b0, mut b1)) = l2 {
                        try_end(w2, &mut b0, &mut b1, !rev, F::Pantry, 0.60, 0.85, &mut placed);
                        place_counters(w2, b0, b1, &mut placed);
                    }
                } else if rem1 >= 0.65 && rem2 >= 1.15 {
                    place_one(wi, l1_0, l1_1, F::Stove, 0.60, &mut placed);
                    if let Some((w2, b0, b1)) = l2 {
                        place_one(w2, b0, b1, F::Sink, 0.80, &mut placed);
                    }
                } else if rem1 >= 1.42 {
                    let mid = (rem1 - 1.40 - 2.0 * RUN_GAP_M).max(0.0);
                    place_seq(wi, l1_0, l1_1, rev, &[(F::Stove, 0.60), (F::Counter, mid), (F::Sink, 0.80)], &mut placed);
                } else if rem1 >= 0.62 {
                    place_one(wi, l1_0, l1_1, F::Stove, 0.60, &mut placed);
                }
            }
        }
        let items: Vec<(F, f32, f32)> = match kind {
            RoomKind::Kitchen => vec![(F::Fridge, 0.65, 0.6), (F::Stove, 0.6, 0.6), (F::Sink, 0.75, 0.6), (F::Pantry, 0.6, 0.6), (F::KitchenBin, 0.4, 0.4)],
            RoomKind::Living => vec![(F::Sofa, 2.0, 0.9), (F::Sofa, 1.5, 0.85), (F::Sofa, 1.2, 0.8), (F::TvUnit, 1.4, 0.45), (F::Armchair, 0.9, 0.9), (F::Bookcase, 0.9, 0.35)],
            RoomKind::Dining => vec![(F::Dresser, 1.4, 0.45)],
            RoomKind::Bedroom => vec![(F::Bed, bed_w, 2.0), (F::Bed, 0.95, 2.0), (F::Bed, 2.0, 0.95), (F::Bed, 1.9, 0.9), (F::Wardrobe, 1.2, 0.6), (F::Dresser, 0.9, 0.45)].into_iter().chain(r.chance(0.3).then_some((F::Desk, 1.2, 0.6))).collect(),
            RoomKind::Bathroom => vec![(F::Toilet, 0.45, 0.7), (F::Toilet, 0.42, 0.58), (F::Basin, 0.6, 0.45)].into_iter().chain(if area >= 4.4 { vec![(F::Bath, 1.7, 0.75), (F::Shower, 0.9, 0.9)] } else if area >= 3.4 { vec![(F::Shower, 0.9, 0.9)] } else { Vec::new() }).collect(),
            RoomKind::Office => vec![(F::Desk, 1.4, 0.7), (F::Bookcase, 0.9, 0.35), (F::Bookcase, 0.9, 0.35)],
            RoomKind::Utility => vec![(F::Washer, 0.6, 0.6), (F::Sink, 0.6, 0.6), (F::Washer, 0.6, 0.6), (F::Shelving, 1.2, 0.45)],
            RoomKind::Basement => vec![(F::Furnace, 0.8, 0.8), (F::WaterHeater, 0.6, 0.6), (F::Washer, 0.6, 0.6), (F::Shelving, 1.8, 0.45), (F::Boxes, 1.2, 0.8)],
            RoomKind::Attic => vec![(F::Boxes, 1.2, 0.8)],
            RoomKind::GarageBay => vec![(F::Shelving, 1.8, 0.45), (F::Workbench, 1.6, 0.6), (F::Boxes, 1.0, 0.8)],
            RoomKind::Storage => vec![(F::Shelving, 1.2, 0.45), (F::Shelving, 0.9, 0.4), (F::Boxes, 0.9, 0.7), (F::Boxes, 0.7, 0.55), (F::Workbench, 1.2, 0.55)],
            RoomKind::Public | RoomKind::Back | RoomKind::Hall | RoomKind::Crawlspace => Vec::new(),
        };
        for (k, len, depth) in items {
            if matches!(k, F::TvUnit | F::Sofa | F::Bed | F::Sink | F::Fridge | F::Stove | F::Pantry | F::Toilet) && placed.iter().any(|p| p.kind == k)
                || k == F::Shower && placed.iter().any(|p| p.kind == F::Bath)
            {
                continue;
            }
            let walls = &walls;
            let wall_order = &wall_order;
            let along = |off: f32| wall_order.iter().copied().flat_map(move |wi| (0..((walls[wi].3 - len - 0.1) / 0.1).max(-1.0) as i32 + 1).map(move |i| (wi, 0.05 + len * 0.5 + i as f32 * 0.1, off)));
            let spot = [0.0, 0.15, 0.3].into_iter().flat_map(along).find(|(wi, mid, off)| fits(&piece(k, *wi, *mid, len, depth, *off), &placed));
            if let Some((wi, mid, off)) = spot {
                placed.push(piece(k, wi, mid, len, depth, off));
                if k == F::Desk {
                    let chair = piece(F::Chair, wi, mid, 0.44, 0.44, depth + CHAIR_CLEAR_M + 0.01 + off);
                    if fits(&chair, &placed) {
                        placed.push(chair);
                    }
                }
            }
        }
        let essential: &[(F, f32, f32)] = match kind {
            RoomKind::Kitchen => &[(F::Fridge, 0.55, 0.55), (F::Stove, 0.55, 0.55), (F::Sink, 0.55, 0.5)],
            RoomKind::Bathroom => &[(F::Toilet, 0.42, 0.6), (F::Basin, 0.48, 0.4)],
            RoomKind::Living => &[(F::Sofa, 1.2, 0.75)],
            RoomKind::Bedroom => &[(F::Bed, 0.9, 1.85)],
            RoomKind::Storage => &[(F::Shelving, 0.85, 0.4), (F::Boxes, 0.65, 0.5)],
            _ => &[],
        };
        for &(k, len, depth) in essential {
            if placed.iter().any(|p| p.kind == k) {
                continue;
            }
            let walls = &walls;
            let wall_order = &wall_order;
            let spot = wall_order
                .iter()
                .copied()
                .flat_map(move |wi| (0..((walls[wi].3 - len - 0.08) / 0.1).max(-1.0) as i32 + 1).map(move |i| (wi, 0.04 + len * 0.5 + i as f32 * 0.1)))
                .find(|(wi, mid)| fits(&piece(k, *wi, *mid, len, depth, 0.0), &placed));
            if let Some((wi, mid)) = spot {
                placed.push(piece(k, wi, mid, len, depth, 0.0));
            } else {
                let c = centroid(&room);
                let cand = Furniture { kind: k, level: li as u8, centre: c, along: walls[long].1, half: Vec2::new(len * 0.5, depth * 0.5) };
                if fits(&cand, &placed) {
                    placed.push(cand);
                }
            }
        }
        if kind == RoomKind::Kitchen && area >= 14.0 {
            let (c, (_, us, ut, _, _, _)) = (centroid(&room), walls[kitchen_main]);
            let island_spot = [(0.90f32, 0.38f32), (0.75, 0.36), (0.60, 0.35)]
                .into_iter()
                .flat_map(|(hs, ht)| [0.35f32, 0.20, 0.0, -0.20].into_iter().flat_map(move |dt| [0.0f32, 0.30, -0.30].into_iter().map(move |ds| (hs, ht, ds, dt))))
                .find_map(|(hs, ht, ds, dt)| {
                    let isl = Furniture { kind: F::Counter, level: li as u8, centre: c + us * ds + ut * dt, along: us, half: Vec2::new(hs, ht) };
                    let clr = Furniture { half: Vec2::new(hs + ISLAND_CLEAR_M, ht + ISLAND_CLEAR_M), ..isl };
                    (clr.corners().iter().all(|q| inside(*q, &room)) && scope.fits(self, &isl, &clr, &placed)).then_some(isl)
                });
            if let Some(isl) = island_spot {
                placed.push(isl);
                let off_t = isl.half.y + 0.22 + CHAIR_CLEAR_M + 0.01;
                let s_offs: &[f32] = if isl.half.x >= 0.85 { &[-0.62, 0.0, 0.62] } else { &[-0.34, 0.34] };
                for &ds in s_offs {
                    let stool = Furniture { kind: F::Chair, level: li as u8, centre: isl.centre + us * ds + ut * off_t, along: us, half: Vec2::new(0.22, 0.22) };
                    if fits(&stool, &placed) {
                        placed.push(stool);
                    }
                }
            }
        } else if kind == RoomKind::Dining && rc.w().min(rc.d()) > 2.6 && area >= 7.0 {
            let (c, (_, us, ut, _, _, _)) = (centroid(&room), walls[long]);
            let free = |kind: F, a: f32, b: f32, half: Vec2| Furniture { kind, level: li as u8, centre: c + us * a + ut * b, along: us, half };
            let top = free(F::Table, 0.0, 0.0, Vec2::new(0.8, 0.45));
            if fits(&top, &placed) {
                placed.push(top);
                for (a, b) in [(-0.42f32, -0.83f32), (0.42, -0.83), (-0.42, 0.83), (0.42, 0.83), (-1.18, 0.0), (1.18, 0.0)] {
                    let chair = free(F::Chair, a, b, Vec2::new(0.22, 0.22));
                    if fits(&chair, &placed) {
                        placed.push(chair);
                    }
                }
            }
        }
        for p in &placed {
            let top = floor + p.kind.top_m();
            let st = match p.kind {
                F::Pantry => Some((StashKind::Pantry, floor)),
                F::Fridge => Some((StashKind::Fridge, floor)),
                F::KitchenBin => Some((StashKind::KitchenBin, top)),
                F::Counter if kind == RoomKind::Kitchen => Some((StashKind::Worktop, top)),
                F::Shelving if matches!(kind, RoomKind::GarageBay | RoomKind::Basement) && r.chance(0.35) => Some((StashKind::StoredFeed, floor)),
                _ => None,
            };
            if let Some((k, z)) = st {
                if !self.it.stashes.iter().any(|s| s.kind == k && s.level as usize == li && s.pos.dist(p.centre) < 0.5) {
                    self.it.stashes.push(Stash { kind: k, level: li as u8, pos: p.centre, z });
                }
            }
        }
        if kind == RoomKind::Kitchen && r.chance(0.35) {
            let pos = piece(F::KitchenBin, long, r.range(0.3, walls[long].3 - 0.3), 0.3, 0.3, 0.1).centre;
            if inside(pos, &room) && !placed.iter().any(|p| p.covers(pos)) {
                self.it.stashes.push(Stash { kind: StashKind::PetFood, level: li as u8, pos, z: floor });
            }
        }
        self.it.furniture.extend(placed);
    }

    pub(super) fn blocks_way(&self, piece: &Furniture) -> bool {
        let floor = self.level(piece.level as usize).floor_z;
        self.it.passages.iter().any(|ps| {
            let near_level = (ps.bottom_z - floor).abs() < 0.3 || (ps.kind == PassageKind::Stair && (ps.floor_at(1.0) - floor).abs() < 0.3);
            if !near_level {
                return false;
            }
            let (c, u, reach, half_w) = passage_zone(ps);
            zone_blocks(c, u, reach, half_w, piece)
        })
    }
}

pub(super) fn overlaps(a: &Furniture, b: &Furniture) -> bool {
    a.level == b.level && super::obb_hits(a.centre, a.along, a.half, b.centre, b.along, b.half)
}
