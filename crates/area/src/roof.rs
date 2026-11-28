use crate::{RoofFace, Vec2};

impl RoofFace {
    pub fn plane(&self) -> Option<[f32; 3]> {
        let a = *self.vertices.first()?;
        let mut best = (1e-5_f32, None);
        for (i, b) in self.vertices.iter().enumerate().skip(1) {
            for c in self.vertices.iter().skip(i + 1) {
                let (ux, uy, uz) = (b[0] - a[0], b[1] - a[1], b[2] - a[2]);
                let (vx, vy, vz) = (c[0] - a[0], c[1] - a[1], c[2] - a[2]);
                let det = ux * vy - uy * vx;
                if det.abs() <= best.0 { continue }
                let (x, y) = ((uz * vy - uy * vz) / det, (ux * vz - uz * vx) / det);
                best = (det.abs(), Some([x, y, a[2] - x * a[0] - y * a[1]]));
            }
        }
        best.1
    }

    pub fn height_at(&self, p: Vec2) -> Option<f32> {
        let [x, y, z] = self.plane()?;
        let mut inside = false;
        for i in 0..self.vertices.len() {
            let (a, b) = (self.vertices[i], self.vertices[(i + 1) % self.vertices.len()]);
            if geom_near(p, a, b) { return Some(x * p.x + y * p.y + z) }
            if (a[1] > p.y) != (b[1] > p.y) && p.x < (b[0] - a[0]) * (p.y - a[1]) / (b[1] - a[1]) + a[0] { inside = !inside; }
        }
        inside.then_some(x * p.x + y * p.y + z)
    }
}

fn geom_near(p: Vec2, a: [f32; 3], b: [f32; 3]) -> bool {
    let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
    let t = (((p.x - a[0]) * dx + (p.y - a[1]) * dy) / (dx * dx + dy * dy).max(1e-12)).clamp(0.0, 1.0);
    (p.x - a[0] - t * dx).hypot(p.y - a[1] - t * dy) <= 0.01
}
