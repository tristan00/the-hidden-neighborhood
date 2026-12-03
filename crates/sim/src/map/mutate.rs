use area::geom::{polyline_at, polyline_locate, polyline_slice};
use super::{prop_yaw, Building, Fence, MapData, ObstacleIndex, Prop, Vec2, YardObject};

fn retain_with_remap<T>(items: &mut Vec<T>, mut keep: impl FnMut(usize, &mut T) -> bool) -> Vec<Option<u32>> {
    let mut remap = Vec::with_capacity(items.len());
    let (mut i, mut next) = (0usize, 0u32);
    items.retain_mut(|item| {
        let k = keep(i, item);
        i += 1;
        remap.push(k.then_some(next));
        next += u32::from(k);
        k
    });
    remap
}

fn remap_id(remap: &[Option<u32>], id: &mut u32) -> bool {
    let Some(ni) = remap.get(*id as usize).copied().flatten() else { return false };
    *id = ni;
    true
}

impl MapData {
    pub fn invalidate_index(&mut self) {
        self.index = ObstacleIndex::default();
    }

    pub fn retain_fences(&mut self, mut keep: impl FnMut(usize, &Fence) -> bool) -> Vec<Option<u32>> {
        let remap = retain_with_remap(&mut self.fences, |i, f| keep(i, f));
        self.openings.retain_mut(|o| remap_id(&remap, &mut o.fence));
        self.invalidate_index();
        remap
    }

    pub fn replace_fences(&mut self, fences: Vec<Fence>) {
        self.fences = fences;
        self.openings.clear();
        self.invalidate_index();
    }

    pub fn remap_fences(&mut self, fences: Vec<Fence>, old_to_new: &[Option<u32>]) {
        let old_fences = std::mem::replace(&mut self.fences, fences);
        if !self.openings.is_empty() {
            self.openings.retain_mut(|o| {
                let fi = o.fence as usize;
                if remap_id(old_to_new, &mut o.fence) {
                    return true;
                }
                let Some(old_f) = old_fences.get(fi).filter(|f| !f.points.is_empty()) else { return false };
                let half = (o.s1 - o.s0) * 0.5;
                let mid = polyline_at(&old_f.points, (o.s0 + o.s1) * 0.5);
                for (ni, nf) in self.fences.iter().enumerate() {
                    if o.top_cm > nf.height * 100.0 + 1e-3 {
                        continue;
                    }
                    let (at, d) = polyline_locate(&nf.points, mid);
                    if d < 0.15 && at - half >= 0.0 && at + half <= nf.length() {
                        (o.fence, o.s0, o.s1) = (ni as u32, at - half, at + half);
                        return true;
                    }
                }
                false
            });
        }
        self.invalidate_index();
    }

    pub fn cut_fence(&mut self, fi: usize, s0: f32, s1: f32, min_piece_m: f32) -> bool {
        let total = self.fences[fi].length();
        let (before, after) = (polyline_slice(&self.fences[fi].points, 0.0, s0), polyline_slice(&self.fences[fi].points, s1, total));
        if s0 < min_piece_m && total - s1 < min_piece_m {
            return false;
        }
        let keep_first = s0 >= min_piece_m;
        let moved = if keep_first { self.fences.len() as u32 } else { fi as u32 };
        let stays = total - s1 >= min_piece_m;
        self.openings.retain(|o| o.fence as usize != fi || (o.s1 <= s0 && keep_first) || (o.s0 >= s1 && stays));
        for o in self.openings.iter_mut().filter(|o| o.fence as usize == fi && o.s0 >= s1) {
            (o.fence, o.s0, o.s1) = (moved, o.s0 - s1, o.s1 - s1);
        }
        let second = Fence { points: after, ..self.fences[fi].clone() };
        if keep_first {
            self.fences[fi].points = before;
            if stays {
                self.fences.push(second);
            }
        } else {
            self.fences[fi] = second;
        }
        self.invalidate_index();
        true
    }

    pub fn retain_props(&mut self, mut keep: impl FnMut(usize, &Prop) -> bool) -> Vec<Option<u32>> {
        let mut removed = Vec::new();
        let remap = retain_with_remap(&mut self.props, |i, p| {
            let k = keep(i, p);
            if !k {
                removed.push(p.pos);
            }
            k
        });
        self.trees.retain_mut(|t| remap_id(&remap, &mut t.prop));
        self.fixture_details.retain_mut(|f| remap_id(&remap, &mut f.prop));
        for t in &mut self.things {
            t.from_prop = t.from_prop.and_then(|p| remap.get(p as usize).copied().flatten());
        }
        if !removed.is_empty() {
            let gone = |q: Vec2| removed.iter().any(|r| r.dist(q) < 0.05) && !self.props.iter().any(|p| p.pos.dist(q) < 0.05);
            self.prop_facing.retain(|(q, _)| !gone(*q));
            self.sign_names.retain(|(q, _, _)| !gone(*q));
        }
        self.invalidate_index();
        remap
    }

    pub fn move_prop(&mut self, i: usize, pos: Vec2) {
        let from = self.props[i].pos;
        let pos = Vec2::new(pos.x.clamp(0.0, self.width), pos.y.clamp(0.0, self.height));
        self.props[i].pos = pos;
        if self.facing_of(from).is_none() {
            let yaw = prop_yaw(from);
            self.prop_facing.push((from, Vec2::new(yaw.sin(), -yaw.cos())));
        }
        for (p, _) in self.prop_facing.iter_mut().filter(|(p, _)| p.dist(from) < 0.05) {
            *p = pos;
        }
        for (p, _, _) in self.sign_names.iter_mut().filter(|(p, _, _)| p.dist(from) < 0.05) {
            *p = pos;
        }
        self.invalidate_index();
    }

    pub fn retain_yard_objects(&mut self, keep: impl FnMut(usize, &mut YardObject) -> bool) -> Vec<Option<u32>> {
        let remap = retain_with_remap(&mut self.yard_objects, keep);
        for t in &mut self.things {
            t.from_yard = t.from_yard.and_then(|y| remap.get(y as usize).copied().flatten());
        }
        self.invalidate_index();
        remap
    }

    pub fn retain_buildings(&mut self, mut keep: impl FnMut(usize, &Building) -> bool) -> Vec<Option<u32>> {
        let remap = retain_with_remap(&mut self.buildings, |i, b| keep(i, b));
        self.drainpipes.retain_mut(|d| remap_id(&remap, &mut d.building));
        self.roof_links.retain_mut(|r| {
            let (Some(a), Some(b)) = (remap.get(r.a as usize).copied().flatten(), remap.get(r.b as usize).copied().flatten()) else { return false };
            (r.a, r.b) = (a, b);
            true
        });
        self.interiors.retain_mut(|it| remap_id(&remap, &mut it.building));
        self.stores.retain_mut(|st| remap_id(&remap, &mut st.building));
        self.invalidate_index();
        remap
    }

    pub fn clear_walls(&mut self) {
        self.walls.clear();
        self.wall_styles.clear();
        self.invalidate_index();
    }
}
