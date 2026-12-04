use super::{blocks_door, centroid, inside, signed_area, Furniture, FurnitureKind, PassageKind, Rect, RoomKind, Stash, StashKind, B, OUTER_WALL_M, R};
use sim::map::Vec2;

impl<'a> B<'a> {
    pub(super) fn furnish(&mut self, li: usize, kind: RoomKind, rc: Rect, r: &mut R) {
        use FurnitureKind as F;
        let floor = self.level(li).floor_z;
        let room = self.room_outline(li, rc);
        let turn = signed_area(&room).signum();
        let walls: Vec<(Vec2, Vec2, Vec2, f32, bool, f32)> = (0..room.len())
            .map(|i| (room[i], room[(i + 1) % room.len()]))
            .filter(|(a, b)| a.dist(*b) >= 0.8)
            .map(|(a, b)| {
                let d = a.dist(b);
                let u = (b - a) / d;
                let into = Vec2::new(-u.y * turn, u.x * turn);
                let mid = a.lerp(b, 0.5);
                let inner_w = self.it.walls.iter().any(|w| w.level as usize == li && sim::map::dist_seg(mid, w.a, w.b) < 0.2);
                let outer_w = sim::map::dist_to_boundary(&self.b.footprint, mid) <= OUTER_WALL_M + 0.15;
                let pad = if inner_w { sim::map::INNER_WALL_HALF_M } else { 0.0 };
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
        let fits = |p: &Furniture, placed: &[Furniture]| p.corners().iter().all(|q| inside(*q, &room)) && self.fits(p, placed);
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
        let run = (walls[long].3 - 3.4).clamp(0.8, 2.4);
        let items: Vec<(F, f32, f32)> = match kind {
            RoomKind::Kitchen => vec![(F::Fridge, 0.7, 0.7), (F::Fridge, 0.6, 0.6), (F::Stove, 0.6, 0.6), (F::Sink, 0.9, 0.6), (F::Sink, 0.6, 0.6), (F::Counter, 0.8, 0.6), (F::Counter, run, 0.6), (F::Pantry, 0.6, 0.6), (F::KitchenBin, 0.4, 0.4)],
            RoomKind::Living => vec![(F::Sofa, 2.0, 0.9), (F::Sofa, 1.5, 0.85), (F::Sofa, 1.2, 0.8), (F::TvUnit, 1.4, 0.45), (F::Armchair, 0.9, 0.9), (F::Bookcase, 0.9, 0.35)],
            RoomKind::Dining => vec![(F::Dresser, 1.4, 0.45)],
            RoomKind::Bedroom => vec![(F::Bed, bed_w, 2.0), (F::Bed, 0.95, 2.0), (F::Bed, 2.0, 0.95), (F::Bed, 1.9, 0.9), (F::Wardrobe, 1.2, 0.6), (F::Dresser, 0.9, 0.45)].into_iter().chain(r.chance(0.3).then_some((F::Desk, 1.2, 0.6))).collect(),
            RoomKind::Bathroom => vec![(F::Toilet, 0.45, 0.7), (F::Basin, 0.6, 0.45)].into_iter().chain(if area >= 4.4 { vec![(F::Bath, 1.7, 0.75), (F::Shower, 0.9, 0.9)] } else if area >= 3.4 { vec![(F::Shower, 0.9, 0.9)] } else { Vec::new() }).collect(),
            RoomKind::Office => vec![(F::Desk, 1.4, 0.7), (F::Bookcase, 0.9, 0.35), (F::Bookcase, 0.9, 0.35)],
            RoomKind::Utility => vec![(F::Washer, 0.6, 0.6), (F::Sink, 0.6, 0.6), (F::Washer, 0.6, 0.6), (F::Shelving, 1.2, 0.45)],
            RoomKind::Basement => vec![(F::Furnace, 0.8, 0.8), (F::WaterHeater, 0.6, 0.6), (F::Washer, 0.6, 0.6), (F::Shelving, 1.8, 0.45), (F::Boxes, 1.2, 0.8)],
            RoomKind::Attic => vec![(F::Boxes, 1.2, 0.8)],
            RoomKind::GarageBay => vec![(F::Shelving, 1.8, 0.45), (F::Workbench, 1.6, 0.6), (F::Boxes, 1.0, 0.8)],
            RoomKind::Storage => vec![(F::Shelving, 1.2, 0.45), (F::Shelving, 0.9, 0.4), (F::Boxes, 0.9, 0.7), (F::Boxes, 0.7, 0.55), (F::Workbench, 1.2, 0.55)],
            RoomKind::Public | RoomKind::Back | RoomKind::Hall | RoomKind::Crawlspace => Vec::new(),
        };
        for (k, len, depth) in items {
            if matches!(k, F::TvUnit | F::Sofa | F::Bed | F::Sink | F::Fridge) && placed.iter().any(|p| p.kind == k) || k == F::Shower && placed.iter().any(|p| p.kind == F::Bath) {
                continue;
            }
            let walls = &walls;
            let wall_order = &wall_order;
            let along = |off: f32| wall_order.iter().copied().flat_map(move |wi| (0..((walls[wi].3 - len - 0.1) / 0.1).max(-1.0) as i32 + 1).map(move |i| (wi, 0.05 + len * 0.5 + i as f32 * 0.1, off)));
            let spot = [0.0, 0.15, 0.3].into_iter().flat_map(along).find(|(wi, mid, off)| fits(&piece(k, *wi, *mid, len, depth, *off), &placed));
            if let Some((wi, mid, off)) = spot {
                placed.push(piece(k, wi, mid, len, depth, off));
                if k == F::Desk {
                    let chair = piece(F::Chair, wi, mid, 0.44, 0.44, depth + 0.1 + off);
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
        let relax = |p: &Furniture, placed: &[Furniture]| {
            p.corners().iter().all(|q| inside(*q, &room) && self.level_contains(li, *q, OUTER_WALL_M - 0.02))
                && !self.hits_inner_wall(p)
                && !self.it.furniture.iter().chain(placed).any(|o| overlaps(o, p))
                && !blocks_door(&self.it.passages, floor, p)
        };
        for &(k, len, depth) in essential {
            if placed.iter().any(|p| p.kind == k) { continue }
            let spot = wall_order.iter().copied().flat_map(|wi| {
                let wlen = walls[wi].3;
                [0.5, 0.25, 0.75].into_iter().filter(move |_| wlen >= len + 0.05).map(move |x| (wi, wlen * x))
            }).find(|(wi, mid)| relax(&piece(k, *wi, *mid, len, depth, 0.0), &placed));
            if let Some((wi, mid)) = spot {
                placed.push(piece(k, wi, mid, len, depth, 0.0));
            } else {
                let c = centroid(&room);
                let cand = Furniture { kind: k, level: li as u8, centre: c, along: walls[long].1, half: Vec2::new(len * 0.5, depth * 0.5) };
                if relax(&cand, &placed) { placed.push(cand); }
            }
        }
        let table = match kind {
            RoomKind::Dining if rc.w().min(rc.d()) > 2.6 && area >= 7.0 => Some((0.8, 0.45, &[(0.0, -0.75), (0.0, 0.75), (-1.15, 0.0), (1.15, 0.0), (-0.45, -0.75), (0.45, 0.75)][..])),
            RoomKind::Kitchen if rc.w().min(rc.d()) > 3.2 && area >= 11.0 => Some((0.6, 0.4, &[(0.0, -0.7), (0.0, 0.7), (-0.95, 0.0), (0.95, 0.0)][..])),
            _ => None,
        };
        if let Some((hs, ht, seats)) = table {
            let (c, (_, us, ut, _, _, _)) = (centroid(&room), walls[long]);
            let free = |kind: F, a: f32, b: f32, half: Vec2| Furniture { kind, level: li as u8, centre: c + us * a + ut * b, along: us, half };
            let top = free(F::Table, 0.0, 0.0, Vec2::new(hs, ht));
            if fits(&top, &placed) {
                placed.push(top);
                for (a, b) in seats {
                    let chair = free(F::Chair, *a, *b, Vec2::new(0.22, 0.22));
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
                F::Table if kind == RoomKind::Kitchen && r.chance(0.5) => Some((StashKind::Worktop, top)),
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

    fn hits_inner_wall(&self, piece: &Furniture) -> bool {
        let cs = piece.corners();
        self.it.walls.iter().any(|w| {
            w.level == piece.level
                && (cs.iter().any(|q| sim::map::dist_seg(*q, w.a, w.b) < sim::map::INNER_WALL_HALF_M)
                    || sim::map::dist_seg(piece.centre, w.a, w.b) < sim::map::INNER_WALL_HALF_M
                    || (0..4).any(|i| area::geom::seg_intersect(cs[i], cs[(i + 1) % 4], w.a, w.b).is_some()))
        })
    }

    fn fits(&self, piece: &Furniture, placed: &[Furniture]) -> bool {
        let reach = Furniture { half: Vec2::new(piece.half.x, piece.half.y + 0.5), ..*piece };
        let hides = piece.kind.top_m() >= 1.4 && self.it.windows.iter().any(|w| w.level == piece.level && [w.a, w.b].iter().any(|q| reach.covers(*q)));
        !hides
            && piece.corners().iter().all(|q| self.level_contains(piece.level as usize, *q, OUTER_WALL_M - 0.01))
            && !self.hits_inner_wall(piece)
            && !self.blocks_way(piece)
            && !self.it.furniture.iter().chain(placed).any(|p| overlaps(p, piece))
    }

    pub(super) fn blocks_way(&self, piece: &Furniture) -> bool {
        let floor = self.level(piece.level as usize).floor_z;
        self.it.passages.iter().any(|ps| {
            let near_level = (ps.bottom_z - floor).abs() < 0.3 || (ps.kind == PassageKind::Stair && (ps.floor_at(1.0) - floor).abs() < 0.3);
            if !near_level {
                return false;
            }
            let grow = if matches!(ps.kind, PassageKind::Doorway | PassageKind::InnerDoorGap | PassageKind::DoorGap | PassageKind::OpenDoor | PassageKind::CatFlap) { 0.75 } else { 0.25 };
            let (c, len) = (ps.centre(), ps.length().max(1e-6));
            let u = (ps.b - ps.a) / len;
            let reach = len * 0.5 + grow;
            let zone = Furniture { centre: c, along: u, half: Vec2::new(reach, ps.half_width_m + grow.min(0.25)), ..*piece };
            overlaps(&zone, piece) || (-4..=4).any(|i| piece.covers(c + u * (reach * i as f32 * 0.25)))
        })
    }
}

pub(super) fn overlaps(a: &Furniture, b: &Furniture) -> bool {
    a.level == b.level && super::obb_hits(a.centre, a.along, a.half, b.centre, b.along, b.half)
}
