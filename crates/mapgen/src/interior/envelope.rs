use area::geom::nearest_on_segment;
use super::{
    centroid, inside, pitched_roof, roof_height, signed_area, BuildingKind, Found, Furniture, FurnitureKind, Habits, InnerWall, MapData, Passage,
    PassageKind, Rect, RoomKind, Stash, StashKind, Window, B, DOOR_W, OUTER_WALL_M, R, ROOF_THICK_M, SLAB_M,
};
use sim::map::{dist_to_boundary, dist_to_way, Vec2, WallKind};

impl<'a> B<'a> {
    fn emit_open_level(&mut self, li: usize, kind: RoomKind) -> Vec<Rect> {
        let m = self.mask_for(if li == self.attic().unwrap_or(usize::MAX) { self.top_storey() } else { li });
        let d = m.decompose(1.2, 0.8);
        let rects = if d.is_empty() { vec![self.inner] } else { d };
        let mut kept = Vec::new();
        for rc in rects {
            if self.room(li, kind, rc) {
                kept.push(rc);
            }
        }
        for i in 0..kept.len() {
            for j in i + 1..kept.len() {
                if let Some((a, b)) = kept[i].shared(&kept[j]) {
                    let len = (b.0 - a.0).hypot(b.1 - a.1);
                    self.door(li, a, b, len * 0.5, true, (len - 0.2).clamp(DOOR_W, 2.0));
                }
            }
        }
        kept
    }

    pub(super) fn below_and_above(&mut self, found: Found, r: &mut R) {
        if let Some(bl) = self.below() {
            match found {
                Found::Basement => {
                    let rects = self.emit_open_level(bl, RoomKind::Basement);
                    if let Some(&first) = rects.first() {
                        self.furnish(bl, RoomKind::Basement, first, r);
                        if r.chance(0.3) {
                            let p = self.w((first.s0 + first.s1).min(first.s0 + 0.5), (first.t0 + first.t1).min(first.t0 + 0.5));
                            if self.level_contains(bl, p, OUTER_WALL_M) {
                                self.it.stashes.push(Stash { kind: StashKind::Pantry, level: bl as u8, pos: p, z: self.level(bl).floor_z });
                            }
                        }
                    }
                }
                _ => {
                    self.emit_open_level(bl, RoomKind::Crawlspace);
                }
            }
        }
        if let Some(at) = self.attic() {
            let rects = self.emit_open_level(at, RoomKind::Attic);
            if let Some(&first) = rects.first() {
                let (cs, ct) = first.centre();
                let piece = Furniture { kind: FurnitureKind::Boxes, level: at as u8, centre: self.w(cs + r.range(-0.6, 0.6), ct + r.range(-0.4, 0.4)), along: self.f.u, half: Vec2::new(0.5, 0.35) };
                let top = self.level(at).floor_z + piece.kind.top_m();
                if piece.corners().iter().all(|q| self.level_contains(self.top_storey(), *q, OUTER_WALL_M) && self.local_roof_height(*q) - ROOF_THICK_M > top + 0.1) && !self.blocks_way(&piece) {
                    self.it.furniture.push(piece);
                }
            }
        }
    }

    fn local_roof_height(&self, p: Vec2) -> f32 {
        roof_height(self.b, p) - self.b.base_m
    }

    fn on_edge(&self, e: usize, s: f32, inward: f32) -> (Vec2, Vec2, Vec2) {
        let poly = &self.b.footprint;
        let (a, bq) = (poly[e], poly[(e + 1) % poly.len()]);
        let u = (bq - a) / a.dist(bq).max(1e-6);
        let into = u.perp() * if signed_area(poly) > 0.0 { 1.0 } else { -1.0 };
        (a + u * s + into * inward, u, into)
    }

    fn through_wall(&mut self, kind: PassageKind, e: usize, s: f32, w_m: f32, bottom: f32, h_m: f32) {
        let p_out = self.on_edge(e, s, -0.15).0;
        let p_in = self.on_edge(e, s, OUTER_WALL_M + 0.12).0;
        self.it.passages.push(Passage { kind, a: p_out, b: p_in, half_width_m: (w_m * 0.5).max(0.02), bottom_z: bottom, rise_m: 0.0, headroom_m: h_m.max(0.02), gap_w_cm: w_m * 100.0, gap_h_cm: h_m * 100.0 });
    }

    fn edges(&self) -> Vec<(usize, f32)> {
        let poly = &self.b.footprint;
        (0..poly.len()).map(|i| (i, poly[i].dist(poly[(i + 1) % poly.len()]))).collect()
    }

    pub(super) fn door_inward(&self, p: Vec2) -> Vec2 {
        let (e, s) = self.edge_of(p);
        self.on_edge(e, s, OUTER_WALL_M + 0.12).0
    }

    fn edge_of(&self, p: Vec2) -> (usize, f32) {
        let poly = &self.b.footprint;
        (0..poly.len())
            .map(|i| {
                let (a, bq) = (poly[i], poly[(i + 1) % poly.len()]);
                let q = nearest_on_segment(p, a, bq);
                (i, q.dist(a), p.dist(q))
            })
            .min_by(|a, b| a.2.total_cmp(&b.2))
            .map_or((0, 0.0), |(i, s, _)| (i, s))
    }

    fn edge_facing(&self, out: Vec2) -> Option<(usize, f32)> {
        self.edges()
            .into_iter()
            .filter(|(_, l)| *l >= 1.6)
            .max_by(|&(i, li), &(j, lj)| {
                let face = |k: usize, l: f32| (-self.on_edge(k, 0.0, 0.0).2).dot(out) + l * 0.01;
                face(i, li).total_cmp(&face(j, lj))
            })
    }

    fn try_place_window(&mut self, map: &MapData, li: usize, p: Vec2, u: Vec2, into: Vec2, span: f32, width: f32, height: f32) -> Option<(f32, f32)> {
        let floor = self.level(li).floor_z;
        let inner = p + into * (OUTER_WALL_M + 0.5);
        let room = self.it.rooms.iter().find(|r| r.level as usize == li && inside(inner, &r.outline)).map(|r| r.kind);
        if room.is_none() || (self.b.kind != BuildingKind::Other && matches!(room, Some(RoomKind::Storage | RoomKind::GarageBay))) {
            return None;
        }
        let service = matches!(room, Some(RoomKind::Bathroom | RoomKind::Utility));
        let ww = (if service { 0.7 } else { width }).min(span - 0.3).max(0.45);
        if map.buildings.iter().any(|b| {
            b.footprint != self.b.footprint
                && b.base_m + b.height > floor + 0.5
                && [0.35f32, 1.0, 1.6].into_iter().any(|d| {
                    let outside = p - into * d;
                    [-0.5, 0.0, 0.5].iter().any(|t| inside(outside + u * (ww * t), &b.footprint))
                })
        }) {
            return None;
        }
        let wh = if service { 0.65 } else { height.min(self.level(li).ceiling_z - floor - 0.65) };
        let sill = floor + if service { 1.35 } else { ((self.level(li).ceiling_z - floor - wh) * 0.5).max(0.5) };
        let top = sill + wh;
        if top > self.level(li).ceiling_z + 0.05 {
            return None;
        }
        self.it.windows.push(Window { level: li as u8, a: p - u * (ww * 0.5), b: p + u * (ww * 0.5), sill_z: sill, top_z: top });
        Some((ww, sill))
    }

    pub(super) fn windows_and_entries(&mut self, map: &MapData, door_at: Option<Vec2>, h: &Habits, year: u16, found: Found, r: &mut R) {
        let old = year > 0 && year < 1950;
        let home = matches!(self.b.kind, BuildingKind::House | BuildingKind::Terrace | BuildingKind::Apartments);
        let edges = self.edges();
        let historic = year > 0 && year < 1919;
        let (bay, width, height): (f32, f32, f32) = if historic {
            (2.6, 1.0, 1.7)
        } else if year >= 1986 {
            (3.5, 1.75, 1.85)
        } else if year >= 1946 {
            (3.4, 1.9, 1.3)
        } else {
            (3.0, 1.25, 1.4)
        };
        let industrial = self.b.kind == BuildingKind::Other
            && (self.b.wall == WallKind::Metal
                || self.b.purpose.as_deref().is_some_and(|p| {
                    let lo = p.to_ascii_lowercase();
                    ["industrial", "warehouse", "manufactur", "storage", "hangar", "factory", "parking", "garage"]
                        .iter()
                        .any(|k| lo.contains(k))
                }));
        let commercial = matches!(self.b.kind, BuildingKind::Shop | BuildingKind::Restaurant);
        let wall_spacing = |k: usize, len: f32, street_face: bool, side: bool| -> Option<f32> {
            if industrial {
                return (street_face && (k > 0 || len >= 5.0)).then_some(bay * 2.5);
            }
            if commercial {
                return (!(side || (k == 0 && !street_face))).then_some(bay * if street_face { 1.0 } else { 2.5 });
            }
            match self.b.kind {
                BuildingKind::Terrace if side => None,
                BuildingKind::Other | BuildingKind::Apartments if side => (len >= 8.0).then_some(bay * 3.0),
                _ if side => Some(bay * 2.4),
                BuildingKind::Other => Some(bay * if street_face { 1.25 } else { 2.2 }),
                _ => Some(bay * if street_face { 1.0 } else { 1.45 }),
            }
        };
        let front = door_at.map(|p| self.edge_of(p).0);
        let back = if matches!(self.b.kind, BuildingKind::Shed | BuildingKind::Garage) {
            None
        } else {
            self.back_door
                .map(|p| self.edge_of(p))
                .or_else(|| self.edge_facing(self.f.v).map(|(e, len)| (e, len * r.range(0.25, 0.75))))
                .filter(|&(e, s)| {
                    let p = self.on_edge(e, s, 0.0).0;
                    self.garage_door.is_none_or(|g| g.mid.dist(p) > g.width * 0.5 + 0.8)
                        && door_at.is_none_or(|d| d.dist(p) > 1.2)
                })
        };
        let garage_cut = self.garage_door.map(|g| {
            let (e, s) = self.edge_of(g.mid);
            (e, s, g.width)
        });
        let doors: Vec<(usize, f32)> = door_at.map(|p| self.edge_of(p)).into_iter().chain(back).collect();
        let front_normal = front.map(|e| -self.on_edge(e, 0.0, 0.0).2);
        for k in 0..self.storeys {
            let li = self.storey(k);
            if matches!(self.b.kind, BuildingKind::Shed | BuildingKind::Garage) && r.chance(0.6) {
                continue;
            }
            for &(e, len) in &edges {
                if len < 2.4 {
                    continue;
                }
                let (mid, _, into_e) = self.on_edge(e, len * 0.5, 0.0);
                let out = -into_e;
                let street_face = front == Some(e) || map.roads.iter().any(|w| !w.service && dist_to_way(mid + out * 3.0, w) < w.outer_half() + 5.0);
                let side = !street_face && front_normal.is_some_and(|f| f.dot(out).abs() < 0.35);
                let Some(spacing) = wall_spacing(k, len, street_face, side) else {
                    continue;
                };
                let mut cuts: Vec<f32> = doors.iter().filter(|(de, _)| k == 0 && *de == e).map(|(_, s)| *s).collect();
                cuts.sort_by(f32::total_cmp);
                let spans: Vec<(f32, f32)> = std::iter::once(0.35 - 0.75).chain(cuts.iter().copied()).zip(cuts.iter().copied().chain(std::iter::once(len - 0.35 + 0.75))).map(|(a, b)| (a + 0.75, b - 0.75)).collect();
                let slots: Vec<_> = spans.into_iter().filter(|(a, b)| b - a >= 0.8).flat_map(|(a, b)| {
                    let raw = ((b - a) / spacing).floor() as usize;
                    let cols = if raw > 0 { raw } else if !side || b - a >= spacing * 0.55 { 1 } else { 0 };
                    (0..cols).map(move |c| (a + (b - a) * (c as f32 + 0.5) / cols as f32, (b - a) / cols as f32))
                }).collect();
                for (s, span) in slots {
                    if k == 0 && garage_cut.is_some_and(|(ge, gs, gw)| ge == e && (s - gs).abs() < gw * 0.5 + 0.6) {
                        continue;
                    }
                    let (p, u, into) = self.on_edge(e, s, 0.0);
                    if let Some((ww, sill)) = self.try_place_window(map, li, p, u, into, span, width, height) {
                        let p_open = if home { 0.035 } else { 0.015 };
                        if r.chance(p_open) {
                            self.through_wall(PassageKind::OpenWindow, e, s, r.range(0.25, ww * 0.9), sill, r.range(0.15, 0.5));
                        } else if r.chance(if old { 0.012 } else { 0.004 }) {
                            self.through_wall(PassageKind::BrokenWindow, e, s, r.range(0.12, 0.3), sill + r.range(0.1, 0.8), r.range(0.1, 0.3));
                        }
                    }
                }
            }
            if k > 0 && !self.b.parts.is_empty() {
                for pt in &self.b.parts {
                    let n_pts = pt.outline.len();
                    if n_pts < 3 {
                        continue;
                    }
                    let sign = if signed_area(&pt.outline) > 0.0 { 1.0 } else { -1.0 };
                    for ei in 0..n_pts {
                        let (pa, pb) = (pt.outline[ei], pt.outline[(ei + 1) % n_pts]);
                        let len = pa.dist(pb);
                        if len < 1.2 {
                            continue;
                        }
                        let u = (pb - pa) / len;
                        let n_in = u.perp() * sign;
                        let steps = (len / 0.25).ceil().max(2.0) as usize;
                        for flip in [1.0f32, -1.0f32] {
                            let into = n_in * flip;
                            let out = -into;
                            let mut runs = Vec::new();
                            let mut start: Option<usize> = None;
                            for si in 0..=steps {
                                let p = pa + u * (len * si as f32 / steps as f32);
                                let ok = dist_to_boundary(&self.b.footprint, p) > 0.35
                                    && self.level_contains(li, p + into * (OUTER_WALL_M + 0.4), 0.05)
                                    && !self.level_contains(li, p + out * 0.4, 0.05);
                                match (ok, start) {
                                    (true, None) => start = Some(si),
                                    (false, Some(st)) => {
                                        runs.push((st, si - 1));
                                        start = None;
                                    }
                                    _ => {}
                                }
                            }
                            if let Some(st) = start {
                                runs.push((st, steps));
                            }
                            for (i0, i1) in runs {
                                let (s0, s1) = (len * i0 as f32 / steps as f32, len * i1 as f32 / steps as f32);
                                let rlen = s1 - s0;
                                if rlen < 0.8 {
                                    continue;
                                }
                                let (wa, wb) = (pa + u * s0, pa + u * s1);
                                let dup = self.it.walls.iter().any(|w| {
                                    w.level as usize == li
                                        && (w.b - w.a).cross(u).abs() / w.a.dist(w.b).max(1e-4) < 0.1
                                        && (w.a - wa).cross(u).abs() < 0.12
                                        && {
                                            let (t0, t1) = ((w.a - wa).dot(u), (w.b - wa).dot(u));
                                            t0.min(t1).max(0.0) < t0.max(t1).min(rlen) - 0.15
                                        }
                                });
                                if !dup {
                                    self.it.walls.push(InnerWall { level: li as u8, a: wa, b: wb });
                                }
                                if rlen < 1.6 {
                                    continue;
                                }
                                let mid = wa.lerp(wb, 0.5);
                                let street_face = map.roads.iter().any(|w| !w.service && dist_to_way(mid + out * 3.0, w) < w.outer_half() + 5.0);
                                let side = !street_face && front_normal.is_some_and(|f| f.dot(out).abs() < 0.35);
                                if industrial && !street_face {
                                    continue;
                                }
                                let spacing = bay * if side { 2.4 } else if street_face { 1.0 } else { 1.45 };
                                let (a_s, b_s) = (s0 + 0.45, s1 - 0.45);
                                if b_s - a_s < 0.8 {
                                    continue;
                                }
                                let cols = ((b_s - a_s) / spacing).floor().max(1.0) as usize;
                                let span = (b_s - a_s) / cols as f32;
                                for c in 0..cols {
                                    let p = pa + u * (a_s + span * (c as f32 + 0.5));
                                    self.try_place_window(map, li, p, u, into, span, width, height);
                                }
                            }
                        }
                    }
                }
            }
        }
        let g = self.g;
        let gfloor = self.level(g).floor_z;
        match self.b.kind {
            BuildingKind::Garage => {
                let wall = match door_at {
                    Some(p) => {
                        let (e, s) = self.edge_of(p);
                        let fp = &self.b.footprint;
                        Some((e, s, fp[e].dist(fp[(e + 1) % fp.len()])))
                    }
                    None => self.edge_facing(-self.f.v).map(|(e, len)| (e, len * 0.5, len)),
                };
                if let Some((e, s, len)) = wall {
                    let gap = if r.chance(0.25) { r.range(6.0, 12.0) } else { r.range(1.0, 4.0) };
                    let w = (len - 0.8).clamp(1.0, 4.8);
                    let at = s.clamp(w * 0.5 + 0.1, (len - w * 0.5 - 0.1).max(w * 0.5 + 0.1));
                    self.through_wall(PassageKind::GarageDoorGap, e, at, w, gfloor, gap / 100.0);
                }
            }
            BuildingKind::Shed => {
                let wall = match door_at {
                    Some(p) => Some(self.edge_of(p)),
                    None => self.edge_facing(-self.f.v).map(|(e, len)| (e, len * 0.5)),
                };
                if let Some((e, s)) = wall {
                    let gap = if r.chance(0.4) { r.range(5.0, 12.0) } else { r.range(1.0, 4.0) };
                    self.through_wall(PassageKind::DoorGap, e, s, 0.8, gfloor, gap / 100.0);
                }
            }
            _ => {
                if let Some(d) = door_at {
                    let (e, s) = self.edge_of(d);
                    if r.chance(0.015) {
                        self.through_wall(PassageKind::OpenDoor, e, s, 0.85, gfloor, 2.0);
                    } else {
                        self.through_wall(PassageKind::DoorGap, e, s, 0.85, gfloor, r.range(0.6, 2.4) / 100.0);
                    }
                }
                if let Some((e, s)) = back {
                    self.through_wall(PassageKind::DoorGap, e, s, 0.85, gfloor, r.range(0.8, 3.0) / 100.0);
                    if home && r.chance(h.cat_flap) {
                        self.through_wall(PassageKind::CatFlap, e, s, 0.18, gfloor + 0.1, 0.19);
                    }
                }
                if let Some(gp) = self.garage_door {
                    let (e, s) = self.edge_of(gp.mid);
                    let fp = &self.b.footprint;
                    let len = fp[e].dist(fp[(e + 1) % fp.len()]);
                    let w = gp.width.clamp(2.3, (len - 0.4).clamp(2.3, 4.9));
                    let at = s.clamp(w * 0.5 + 0.15, (len - w * 0.5 - 0.15).max(w * 0.5 + 0.15));
                    let gap = if r.chance(0.2) { r.range(4.0, 9.0) } else { r.range(1.0, 3.5) };
                    self.through_wall(PassageKind::GarageDoorGap, e, at, w, gfloor, gap / 100.0);
                }
            }
        }
        if let Some(bl) = self.below() {
            let l = self.level(bl);
            for &(e, len) in &edges {
                if len < 2.0 {
                    continue;
                }
                let n = (len / 4.0).floor().max(1.0) as usize;
                for c in 0..n {
                    let s = len * (c as f32 + 0.5) / n as f32;
                    match found {
                        Found::Crawl if h.air_bricks => {
                            if r.chance(0.12) {
                                self.through_wall(PassageKind::AirBrick, e, s, r.range(0.08, 0.2), (l.ceiling_z - 0.25).max(0.05), r.range(0.05, 0.075));
                            }
                        }
                        Found::Crawl => {
                            if r.chance(0.07) {
                                let (w, hh) = if r.chance(0.25) { (r.range(0.3, 0.45), r.range(0.15, 0.2)) } else { (r.range(0.06, 0.2), r.range(0.05, 0.15)) };
                                self.through_wall(PassageKind::CrawlVent, e, s, w, (l.ceiling_z - 0.22).max(0.05), hh);
                            }
                        }
                        Found::Skids => {
                            if r.chance(0.5) {
                                let gap = (l.ceiling_z - 0.02).max(0.05);
                                self.through_wall(PassageKind::CrawlVent, e, s, r.range(0.2, (len - 0.3).max(0.3)), 0.0, gap * r.range(0.5, 1.0));
                            }
                        }
                        Found::Basement => {
                            if c == 0 && r.chance(0.012) {
                                let (w, hh) = if r.chance(0.35) { (r.range(0.35, 0.6), r.range(0.18, 0.32)) } else { (r.range(0.08, 0.2), r.range(0.06, 0.14)) };
                                self.through_wall(PassageKind::BasementWindow, e, s, w, 0.05, hh);
                            }
                        }
                        Found::Slab => {}
                    }
                }
            }
        }
        if home || matches!(self.b.kind, BuildingKind::Restaurant | BuildingKind::Shop) {
            let walls: Vec<(usize, f32)> = edges.iter().copied().filter(|(_, l)| *l >= 2.0).collect();
            if !walls.is_empty() {
                if r.chance(0.3) {
                    let (e, len) = r.pick(&walls);
                    let z = if found == Found::Basement { 0.35 } else { gfloor + 0.5 };
                    self.through_wall(PassageKind::Vent, e, len * r.range(0.2, 0.8), 0.1, z, 0.1);
                }
                if r.chance(0.38) {
                    let (e, len) = r.pick(&walls);
                    let gap = r.range(0.025, 0.06);
                    self.through_wall(PassageKind::PipeHole, e, len * r.range(0.2, 0.8), gap, (gfloor + 0.1).min(0.6), gap);
                }
            }
        }
        if let Some(at) = self.attic() {
            let l = self.level(at);
            if let Some(roof) = pitched_roof(self.b) {
                if r.chance(0.08) {
                    let (e, len) = edges.iter().copied().max_by(|a, b| a.1.total_cmp(&b.1)).unwrap_or((0, 1.0));
                    let (p, u, _) = self.on_edge(e, len * r.range(0.2, 0.8), 0.35);
                    let w = r.range(0.1, 0.35);
                    let top = self.local_roof_height(p) + 0.05;
                    self.it.passages.push(Passage { kind: PassageKind::SoffitGap, a: p - u * 0.15, b: p + u * 0.15, half_width_m: 0.12, bottom_z: l.floor_z, rise_m: 0.0, headroom_m: top - l.floor_z, gap_w_cm: w * 100.0, gap_h_cm: r.range(0.08, 0.2) * 100.0 });
                }
                if roof.form == sim::map::RoofForm::Gable && r.chance(0.07) {
                    if let Some((e, len)) = self.edge_facing(self.f.u) {
                        let z = l.floor_z + 0.4;
                        self.through_wall(PassageKind::GableVent, e, len * 0.5, r.range(0.12, 0.3), z, r.range(0.1, 0.25));
                    }
                }
                if r.chance(0.04) {
                    let c = centroid(&self.b.footprint);
                    let top = self.local_roof_height(c) + 0.05;
                    if top - l.floor_z > 0.3 && self.level_contains(self.top_storey(), c, OUTER_WALL_M) {
                        let w = r.range(0.1, 0.25);
                        self.it.passages.push(Passage { kind: PassageKind::RoofVent, a: c - self.f.u * 0.12, b: c + self.f.u * 0.12, half_width_m: 0.1, bottom_z: l.floor_z, rise_m: 0.0, headroom_m: top - l.floor_z, gap_w_cm: w * 100.0, gap_h_cm: w * 100.0 });
                    }
                }
            }
        }
    }

    pub(super) fn hidden(&mut self, h: &Habits, year: u16, found: Found, r: &mut R) {
        let lowest = self.it.levels[0];
        let g = self.g;
        let gfloor = self.level(g).floor_z;
        let top_ceiling = self.level(self.top_storey()).ceiling_z;
        let attic = self.attic();
        let roof_space_floor = attic.map(|a| self.level(a).floor_z);
        let small = matches!(self.b.kind, BuildingKind::Shed | BuildingKind::Garage);
        let frame = r.chance(h.frame_walls) || self.b.wall == sim::map::WallKind::Wood;
        let brick_cavity = !frame && year >= 1930 && matches!(self.b.wall, sim::map::WallKind::Brick) && r.chance(0.6);
        if (frame || brick_cavity) && !small {
            let depth = if frame { 0.089 } else { 0.05 };
            let bottom = gfloor - 0.05;
            let top = roof_space_floor.map_or(top_ceiling + SLAB_M - 0.02, |f| f + 0.02);
            for (e, len) in self.edges() {
                if len < 1.5 {
                    continue;
                }
                let (a, _, _) = self.on_edge(e, 0.3, OUTER_WALL_M * 0.5);
                let (bq, _, _) = self.on_edge(e, len - 0.3, OUTER_WALL_M * 0.5);
                self.it.passages.push(Passage { kind: PassageKind::WallCavity, a, b: bq, half_width_m: depth * 0.5, bottom_z: bottom, rise_m: 0.0, headroom_m: top - bottom, gap_w_cm: depth * 100.0, gap_h_cm: 36.0 });
                for k in 0..self.storeys {
                    if r.chance(0.3) {
                        let li = self.storey(k);
                        let s = len * r.range(0.25, 0.75);
                        let fz = self.level(li).floor_z;
                        let w = r.range(0.04, 0.12);
                        let (p0, _, _) = self.on_edge(e, s, OUTER_WALL_M * 0.5);
                        let (p1, _, _) = self.on_edge(e, s, OUTER_WALL_M + 0.15);
                        self.it.passages.push(Passage { kind: PassageKind::CavityHole, a: p0, b: p1, half_width_m: w * 0.5, bottom_z: fz, rise_m: 0.0, headroom_m: w, gap_w_cm: w * 100.0, gap_h_cm: w * 100.0 });
                    }
                }
                if let Some(f) = roof_space_floor {
                    let s = len * 0.5;
                    let (p0, _, _) = self.on_edge(e, s, OUTER_WALL_M * 0.5);
                    let (p1, _, _) = self.on_edge(e, s, OUTER_WALL_M + 0.4);
                    self.it.passages.push(Passage { kind: PassageKind::CavityHole, a: p0, b: p1, half_width_m: 0.15, bottom_z: f, rise_m: 0.0, headroom_m: 0.12, gap_w_cm: depth * 100.0, gap_h_cm: 36.0 });
                }
            }
        }
        if !small {
            let kitchen = self.it.rooms.iter().find(|rm| rm.kind == RoomKind::Kitchen).or_else(|| self.it.rooms.iter().find(|rm| rm.level as usize == g)).map(|rm| rm.outline.clone());
            if let Some(o) = kitchen {
                let far = o[3 % o.len()];
                let c = o[2] + (o[1] - o[2]) * 0.15 + (far - o[2]) * 0.08;
                if self.level_contains(g, c, OUTER_WALL_M + 0.05) {
                    let w = r.range(0.05, 0.12);
                    let top = roof_space_floor.map_or(top_ceiling, |f| f + 0.1);
                    self.it.passages.push(Passage { kind: PassageKind::PipeChase, a: c - self.f.u * 0.15, b: c + self.f.u * 0.15, half_width_m: 0.06, bottom_z: lowest.floor_z, rise_m: 0.0, headroom_m: top - lowest.floor_z, gap_w_cm: w * 100.0, gap_h_cm: w * 100.0 });
                }
            }
        }
        let home = matches!(self.b.kind, BuildingKind::House | BuildingKind::Terrace);
        let inn = self.inner;
        let tmid = (inn.t0 + inn.t1) * 0.5;
        if let Some(((s0, _), (s1, _))) = (home && r.chance(h.ducts)).then(|| self.kept((inn.s0 + 0.4, tmid), (inn.s1 - 0.4, tmid))).flatten() {
            let (zb, zt, rooms_level, up) = match (found, attic) {
                (Found::Basement | Found::Crawl, _) => (self.level(0).ceiling_z, gfloor - 0.02, g, true),
                (_, Some(a)) => (self.level(a).floor_z, self.level(a).floor_z + 0.3, self.top_storey(), false),
                _ => (top_ceiling, top_ceiling + SLAB_M - 0.02, self.top_storey(), false),
            };
            let (a, bq) = (self.w(s0, tmid), self.w(s1, tmid));
            let (dw, dh) = (r.range(0.2, 0.3), (zt - zb).clamp(0.12, 0.25));
            self.it.passages.push(Passage { kind: PassageKind::Duct, a, b: bq, half_width_m: dw * 0.5, bottom_z: zb, rise_m: 0.0, headroom_m: dh, gap_w_cm: dw * 100.0, gap_h_cm: dh * 100.0 });
            let rooms: Vec<Vec<Vec2>> = self.it.rooms.iter().filter(|rm| rm.level as usize == rooms_level && rm.kind != RoomKind::Hall).map(|rm| rm.outline.clone()).collect();
            let fz = self.level(rooms_level).floor_z;
            let cz = self.level(rooms_level).ceiling_z;
            for o in rooms {
                let c = centroid(&o);
                let lp = self.f.to_local(c);
                let (sc, tc) = (lp.x, lp.y);
                let from = (sc.clamp(s0, s1), tmid);
                let p_trunk = self.w(from.0, from.1);
                let reg = c;
                if self.kept(from, (sc, tc)).is_none_or(|(start, end)| (start.0 - from.0).hypot(start.1 - from.1) + (end.0 - sc).hypot(end.1 - tc) > 0.3) {
                    continue;
                }
                if p_trunk.dist(reg) > 0.3 {
                    self.it.passages.push(Passage { kind: PassageKind::Duct, a: p_trunk, b: reg, half_width_m: 0.08, bottom_z: zb, rise_m: 0.0, headroom_m: dh.min(0.15), gap_w_cm: 15.0, gap_h_cm: dh.min(0.15) * 100.0 });
                }
                let open = r.chance(0.3);
                let (gw, gh) = if open { (25.0, 10.0) } else { (1.2, 25.0) };
                let (ra, rb) = (reg - self.f.u * 0.12, reg + self.f.u * 0.12);
                if up {
                    self.it.passages.push(Passage { kind: PassageKind::Register, a: ra, b: rb, half_width_m: 0.06, bottom_z: zb, rise_m: 0.0, headroom_m: fz + 0.1 - zb, gap_w_cm: gw, gap_h_cm: gh });
                } else {
                    self.it.passages.push(Passage { kind: PassageKind::Register, a: ra, b: rb, half_width_m: 0.06, bottom_z: cz - 0.3, rise_m: 0.0, headroom_m: zt - (cz - 0.3), gap_w_cm: gw, gap_h_cm: gh });
                }
            }
            if found == Found::Basement {
                let a = self.w(s0, tmid - 0.12);
                let bq = self.w(s0, tmid + 0.12);
                let open = r.chance(0.4);
                let (gw, gh) = if open { (30.0, 20.0) } else { (1.2, 30.0) };
                self.it.passages.push(Passage { kind: PassageKind::Register, a, b: bq, half_width_m: 0.12, bottom_z: self.level(0).floor_z, rise_m: 0.0, headroom_m: zt - self.level(0).floor_z, gap_w_cm: gw, gap_h_cm: gh });
            }
        }
        let joist = inn.s0 + inn.w() * if found == Found::Crawl { r.range(0.2, 0.8) } else { 0.5 };
        if let Some((a, bq)) = (found == Found::Crawl).then(|| self.kept((joist, inn.t0 + 0.2), (joist, inn.t1 - 0.2))).flatten() {
            let l0 = self.level(0);
            let (a, bq) = (self.w(a.0, a.1), self.w(bq.0, bq.1));
            let hh = (gfloor - 0.02 - l0.ceiling_z).max(0.1);
            self.it.passages.push(Passage { kind: PassageKind::JoistGap, a, b: bq, half_width_m: 0.18, bottom_z: l0.ceiling_z, rise_m: 0.0, headroom_m: hh, gap_w_cm: 36.0, gap_h_cm: hh * 100.0 });
        }
        if let Some(at) = attic {
            let top_li = self.top_storey();
            let top_rooms: Vec<&sim::map::Room> = self.it.rooms.iter().filter(|rm| rm.level as usize == top_li).collect();
            let at_rooms: Vec<&sim::map::Room> = self.it.rooms.iter().filter(|rm| rm.level as usize == at).collect();
            let in_both = |p: Vec2| {
                let pa = p - self.f.v * 0.15;
                let pb = p + self.f.v * 0.15;
                top_rooms.iter().any(|r| inside(pa, &r.outline)) && at_rooms.iter().any(|r| inside(pb, &r.outline))
            };
            let hatch_at = top_rooms
                .iter()
                .filter(|rm| rm.kind == RoomKind::Hall)
                .chain(top_rooms.iter().filter(|rm| rm.kind != RoomKind::Hall))
                .map(|rm| centroid(&rm.outline))
                .find(|&c| in_both(c))
                .or_else(|| at_rooms.iter().map(|rm| centroid(&rm.outline)).find(|&c| in_both(c)));
            if let Some(c) = hatch_at {
                let top_f = self.level(top_li).floor_z;
                let hh = self.level(at).floor_z + 0.3 - top_f;
                self.it.passages.push(Passage { kind: PassageKind::Hatch, a: c - self.f.v * 0.15, b: c + self.f.v * 0.15, half_width_m: 0.3, bottom_z: top_f, rise_m: 0.0, headroom_m: hh, gap_w_cm: 60.0, gap_h_cm: 60.0 });
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use sim::map::{Building, BuildingKind, MapData, Vec2, WallKind, Way};

    fn box_fp(x: f32, y: f32, w: f32, d: f32) -> Vec<Vec2> {
        vec![Vec2::new(x, y), Vec2::new(x + w, y), Vec2::new(x + w, y + d), Vec2::new(x, y + d)]
    }

    #[test]
    fn thins_side_party_and_industrial_windows_while_keeping_street_fronts() {
        let mut m = MapData { width: 120.0, height: 100.0, ..Default::default() };
        m.roads.push(Way::new(vec![Vec2::new(5.0, 20.0), Vec2::new(115.0, 20.0)], 8.0));
        let mut t1 = Building::new(BuildingKind::Terrace, box_fp(15.0, 30.0, 8.0, 12.0), 6.4);
        t1.storeys = 2.0;
        let mut t2 = Building::new(BuildingKind::Terrace, box_fp(24.0, 30.0, 8.0, 12.0), 6.4);
        t2.storeys = 2.0;
        let mut ind = Building::new(BuildingKind::Other, box_fp(50.0, 30.0, 18.0, 14.0), 6.4);
        ind.storeys = 2.0;
        ind.wall = WallKind::Metal;
        ind.purpose = Some("warehouse".into());
        m.buildings = vec![t1, t2, ind];
        m.build_index();

        crate::interior::add_interiors(&mut m, 11);

        let it0 = m.interior_of(0).unwrap();
        assert!(!it0.windows.iter().any(|w| (w.a.x - 15.0).abs() < 0.1 || (w.a.x - 23.0).abs() < 0.1));
        assert!(it0.windows.iter().any(|w| (w.a.y - 30.0).abs() < 0.1));

        let it_ind = m.interior_of(2).unwrap();
        assert!(!it_ind.windows.iter().any(|w| (w.a.y - 44.0).abs() < 0.1 || (w.a.x - 50.0).abs() < 0.1 || (w.a.x - 68.0).abs() < 0.1));
    }
}
