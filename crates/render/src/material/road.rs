use bevy::asset::RenderAssetUsages;
use bevy::image::ImageSampler;
use bevy::prelude::*;
use bevy::render::render_resource::{Extent3d, TextureDimension, TextureFormat};
use map::schema::{Map, Pt};

struct Mask {
    side: usize,
    scale: f64,
    data: Vec<u8>,
}

impl Mask {
    fn new(half: f64, limit: u32) -> Self {
        let side = ((half * 16.0).ceil() as usize).clamp(32, limit.clamp(32, 4096) as usize);
        Self { side, scale: side as f64 / (2.0 * half), data: vec![0; side * side * 4] }
    }

    fn stroke(&mut self, line: &[Pt], channel: usize, radius: f64, strength: f64) {
        let center = self.side as f64 * 0.5 - 0.5;
        let bound = |p: f64| ((p * self.scale + center).round() as isize).clamp(0, self.side as isize - 1) as usize;
        let blur = radius.hypot(0.55 / self.scale);
        for s in line.windows(2) {
            let [dx, dy] = [s[1][0] - s[0][0], s[1][1] - s[0][1]];
            let len = dx.hypot(dy);
            if len < 0.001 {
                continue;
            }
            let (ux, uy) = (dx / len, dy / len);
            let pieces = (len / 4.0).ceil() as usize;
            for k in 0..pieces {
                let a = k as f64 * len / pieces as f64;
                let b = (k + 1) as f64 * len / pieces as f64;
                let x = |t| s[0][0] + ux * t;
                let y = |t| s[0][1] + uy * t;
                for j in bound(y(a).min(y(b)) - blur)..=bound(y(a).max(y(b)) + blur) {
                    let py = (j as f64 - center) / self.scale - s[0][1];
                    for i in bound(x(a).min(x(b)) - blur)..=bound(x(a).max(x(b)) + blur) {
                        let px = (i as f64 - center) / self.scale - s[0][0];
                        let t = (px * ux + py * uy).clamp(0.0, len);
                        let r2 = ((px - ux * t).powi(2) + (py - uy * t).powi(2)) / (blur * blur);
                        let v = (255.0 * strength * radius / blur * (1.0 - r2).max(0.0).powi(2)) as u8;
                        let dst = &mut self.data[4 * (j * self.side + i) + channel];
                        *dst = (*dst).max(v);
                    }
                }
            }
        }
    }
}

pub(super) fn bake(map: &Map, limit: u32) -> Option<(Image, f32)> {
    let half = map.meta.half_size;
    if half <= 0.0 || (map.streets.is_empty() && map.curbs.is_empty()) {
        return None;
    }
    let drive = game::grid::gd().ok()?.drive_streets;
    let mut mask = Mask::new(half, limit);
    for s in &map.streets {
        if s.bridge || s.line.len() < 2 || !drive.contains(&s.class) {
            continue;
        }
        let intensity = match s.class.as_str() {
            "service" | "driveway" | "parking_aisle" | "alley" => 0.42,
            "living_street" | "residential" => 0.76,
            _ => 1.0,
        };
        let (_, mut offsets) = game::roads::lane_offsets(s, false);
        offsets.dedup();
        for lane in offsets {
            for tire in [-0.77, 0.77] {
                mask.stroke(&game::roads::offset(&s.line, lane + tire), 0, 0.48, intensity);
            }
        }
    }
    for c in &map.curbs {
        mask.stroke(&c.line, 1, 0.64, if c.lowered { 0.45 } else { 1.0 });
    }
    let n = mask.side as u32;
    let mut image = Image::new(
        Extent3d { width: n, height: n, depth_or_array_layers: 1 },
        TextureDimension::D2,
        mask.data,
        TextureFormat::Rgba8Unorm,
        RenderAssetUsages::all(),
    );
    image.sampler = ImageSampler::linear();
    Some((image, (0.5 / half) as f32))
}

impl super::Table {
    pub(crate) fn parked_shade(&self, images: &mut Assets<Image>, p: Pt, yaw: f64, length: f64, width: f64) {
        let Some((handle, scale)) = self.ctx.as_ref().and_then(|ctx| ctx.pavement.as_ref()) else { return };
        let Some(mut image) = images.get_mut(handle) else { return };
        let side = image.width() as usize;
        if let Some(data) = &mut image.data {
            stamp(data, side, side as f64 * *scale as f64, p, yaw, length, width);
        }
    }
}

fn stamp(data: &mut [u8], side: usize, scale: f64, p: Pt, yaw: f64, length: f64, width: f64) {
    let (sn, cs) = yaw.sin_cos();
    let center = side as f64 * 0.5 - 0.5;
    let bound = |v: f64| ((v * scale + center).round() as isize).clamp(0, side as isize - 1) as usize;
    let radius = 0.5 * length.hypot(width) + 0.65;
    for j in bound(p[1] - radius)..=bound(p[1] + radius) {
        for i in bound(p[0] - radius)..=bound(p[0] + radius) {
            let x = (i as f64 - center) / scale - p[0];
            let y = (j as f64 - center) / scale - p[1];
            let u = (x * sn + y * cs).abs();
            let v = (x * cs - y * sn).abs();
            let edge = (u - length * 0.36).max(0.0).hypot((v - width * 0.27).max(0.0));
            let axle = ((u - length * 0.31) / 0.41).hypot((v - width * 0.42) / 0.33);
            let k = 4 * (j * side + i);
            let strength = (1.0 - (edge / 1.05).powi(2)).max(0.0).powi(3);
            data[k + 2] = data[k + 2].max((255.0 * strength) as u8);
            data[k + 3] = data[k + 3].max((255.0 * (1.0 - axle * axle).max(0.0).powi(2)) as u8);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parked_shade_rotates_with_the_chassis_and_preserves_road_wear() {
        let mut mask = Mask::new(5.0, 256);
        mask.data.fill(7);
        stamp(&mut mask.data, mask.side, mask.scale, [0.0, 0.0], std::f64::consts::FRAC_PI_2, 4.5, 1.8);
        let at = |x, y| mask.data[4 * (y * mask.side + x) + 2];
        assert!(at(55, 40) > 120);
        assert_eq!(at(40, 55), 7);
        assert!(mask.data.chunks_exact(4).all(|v| v[..2] == [7, 7]));
        assert!(mask.data.chunks_exact(4).any(|v| v[3] > 180));
    }

    #[test]
    fn tracks_are_continuous_at_bends_and_independent_of_gutters() {
        let mut mask = Mask::new(5.0, 256);
        let line = [[-6.0, 0.0], [0.0, 0.0], [0.0, 4.0]];
        mask.stroke(&line, 0, 0.48, 1.0);
        mask.stroke(&[[2.0, -6.0], [2.0, 6.0]], 1, 0.64, 1.0);
        let pair = |x, y| {
            let k = 4 * (y * mask.side + x);
            [mask.data[k], mask.data[k + 1]]
        };
        assert!(pair(40, 40)[0] > 220 && pair(40, 40)[1] == 0);
        assert!(pair(56, 40)[1] > 220 && pair(56, 40)[0] == 0);
        assert_eq!(pair(70, 70), [0, 0]);
        let old = mask.data.clone();
        mask.stroke(&line, 0, 0.48, 1.0);
        assert_eq!(mask.data, old);
    }
}
