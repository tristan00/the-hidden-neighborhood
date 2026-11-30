use crate::Vec2;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Terrain {
    pub origin: Vec2,
    pub spacing_m: f32,
    pub width: u32,
    pub height: u32,
    pub elevations_m: Vec<Option<f32>>,
    pub reference_m: f32,
}

impl Terrain {
    pub fn valid(&self) -> bool {
        self.width >= 2 && self.height >= 2
            && self.width as u64 * self.height as u64 == self.elevations_m.len() as u64
            && self.spacing_m.is_finite() && self.spacing_m > 0.0
            && self.origin.x.is_finite() && self.origin.y.is_finite() && self.reference_m.is_finite()
            && self.elevations_m.iter().flatten().all(|v| v.is_finite())
    }

    pub fn cell(&self, p: Vec2) -> (i32, i32) {
        (((p.x - self.origin.x) / self.spacing_m).floor() as i32, ((p.y - self.origin.y) / self.spacing_m).floor() as i32)
    }

    pub fn sample(&self, p: Vec2) -> Option<f32> {
        if self.width < 2 || self.height < 2 || self.spacing_m <= 0.0 { return None }
        let x = ((p.x - self.origin.x) / self.spacing_m).clamp(0.0, (self.width - 1) as f32);
        let y = ((p.y - self.origin.y) / self.spacing_m).clamp(0.0, (self.height - 1) as f32);
        let (ix, iy) = ((x as u32).min(self.width - 2), (y as u32).min(self.height - 2));
        let (tx, ty) = (x - ix as f32, y - iy as f32);
        let mut sum = 0.0;
        let mut weight = 0.0;
        let corners = if tx + ty <= 1.0 { [(0, 0, 1.0-tx-ty), (1, 0, tx), (0, 1, ty)] }
            else { [(1, 1, tx+ty-1.0), (0, 1, 1.0-tx), (1, 0, 1.0-ty)] };
        for (dx, dy, w) in corners {
            if let Some(Some(z)) = self.elevations_m.get(((iy + dy) * self.width + ix + dx) as usize) {
                sum += z * w;
                weight += w;
            }
        }
        (weight > 1e-6).then(|| sum / weight - self.reference_m)
    }
}
