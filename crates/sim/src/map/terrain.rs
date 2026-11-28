use super::{dist_to_boundary, point_in_polygon, MapData, Vec2};
use std::collections::VecDeque;

impl MapData {
    pub fn ground_height(&self, p: Vec2) -> f32 {
        self.terrain.as_ref().and_then(|t| t.sample(area::Vec2::new(p.x, p.y))).unwrap_or(0.0)
    }

    pub fn yard_base(&self, outline: &[Vec2]) -> f32 {
        if outline.is_empty() { return 0.0 }
        self.ground_height(Vec2::new(outline.iter().map(|p| p.x).sum::<f32>() / outline.len() as f32, outline.iter().map(|p| p.y).sum::<f32>() / outline.len() as f32))
    }

    pub fn place_on_terrain(&mut self) {
        let Some(mut t) = self.terrain.take().filter(|t| t.valid()) else { return };
        let (w, h) = (t.width as usize, t.height as usize);
        let measured: Vec<bool> = t.elevations_m.iter().map(Option::is_some).collect();
        let mut queue: VecDeque<usize> = measured.iter().enumerate().filter_map(|(i, &known)| known.then_some(i)).collect();
        if queue.is_empty() { return }
        let neighbors = |i: usize| [i.checked_sub(w), (i + w < w * h).then_some(i + w), (i % w > 0).then(|| i - 1), (i % w + 1 < w).then_some(i + 1)];
        while let Some(i) = queue.pop_front() {
            for n in neighbors(i).into_iter().flatten() {
                if t.elevations_m[n].is_none() {
                    t.elevations_m[n] = t.elevations_m[i];
                    queue.push_back(n);
                }
            }
        }
        for _ in 0..64 {
            let mut change = 0.0_f32;
            for (i, &known) in measured.iter().enumerate() {
                if known { continue }
                let mut sum = 0.0;
                let mut count = 0;
                for n in neighbors(i).into_iter().flatten() { sum += t.elevations_m[n].unwrap(); count += 1; }
                let z = sum / count as f32;
                change = change.max((z - t.elevations_m[i].unwrap()).abs());
                t.elevations_m[i] = Some(z);
            }
            if change < 0.005 { break }
        }
        for (bi, b) in self.buildings.iter_mut().enumerate() {
            let p = area::Vec2::new(b.footprint.iter().map(|p| p.x).sum::<f32>() / b.footprint.len() as f32, b.footprint.iter().map(|p| p.y).sum::<f32>() / b.footprint.len() as f32);
            let base = b.ground_elevation_m.filter(|z| z.is_finite()).map_or_else(|| t.sample(p).unwrap_or(0.0), |z| z - t.reference_m);
            let delta = base - b.base_m;
            b.base_m = base;
            if let Some(it) = self.interiors.iter_mut().find(|it| it.building as usize == bi) {
                for l in &mut it.levels { l.floor_z += delta; l.ceiling_z += delta; }
                for p in &mut it.passages { p.bottom_z += delta; }
                for s in &mut it.stashes { s.z += delta; }
                for w in &mut it.windows { w.sill_z += delta; w.top_z += delta; }
            }
        }
        for b in &self.buildings {
            let (lo, hi) = super::bbox(&b.footprint);
            let x0 = (((lo.x - t.origin.x - 1.0) / t.spacing_m).floor().max(0.0) as usize).min(w - 1);
            let y0 = (((lo.y - t.origin.y - 1.0) / t.spacing_m).floor().max(0.0) as usize).min(h - 1);
            let x1 = (((hi.x - t.origin.x + 1.0) / t.spacing_m).ceil().max(0.0) as usize).min(w - 1);
            let y1 = (((hi.y - t.origin.y + 1.0) / t.spacing_m).ceil().max(0.0) as usize).min(h - 1);
            for y in y0..=y1 { for x in x0..=x1 {
                let p = Vec2::new(t.origin.x + x as f32 * t.spacing_m, t.origin.y + y as f32 * t.spacing_m);
                if point_in_polygon(p, &b.footprint) || dist_to_boundary(&b.footprint, p) <= 0.5 {
                    t.elevations_m[y * w + x] = Some(t.reference_m + b.base_m);
                }
            } }
        }
        self.terrain = Some(t);
        self.roof_links = super::derive_roof_links(self);
    }
}
