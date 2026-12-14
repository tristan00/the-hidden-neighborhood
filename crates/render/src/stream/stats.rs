//! What drawing the map costs and whether a frame is exposed sanely: the triangles and draw calls
//! the chunks make (against the budget in defs/render/stream.toml), frame-time statistics of a
//! benchmark, and the share of clipped pixels in an offline frame. A report, never compared with a
//! photo.

use super::StreamDef;
use bevy::prelude::*;

#[derive(Resource, Default, Clone, Debug)]
pub struct Stats {
    pub triangles: usize,
    pub draws: usize,
    /// seconds the map took to build into chunks
    pub build_s: f64,
}

impl Stats {
    pub fn add(&mut self, triangles: usize) {
        self.triangles += triangles;
        self.draws += 1;
    }

    pub fn line(&self, s: &StreamDef) -> String {
        let over = if self.draws > s.draw_call_budget { format!(" (over the budget of {})", s.draw_call_budget) } else { String::new() };
        format!("{} triangles in {} chunk meshes{over}; built in {:.2} s", self.triangles, self.draws, self.build_s)
    }
}

/// frame times (s) summarised: mean, median, the percentile line, the worst
pub fn frame_times(t: &[f64], percentile: f64) -> Option<[f64; 4]> {
    if t.is_empty() {
        return None;
    }
    let mut v = t.to_vec();
    v.sort_by(f64::total_cmp);
    let at = |q: f64| v[((v.len() - 1) as f64 * q).round() as usize];
    Some([v.iter().sum::<f64>() / v.len() as f64, at(0.5), at(percentile), v[v.len() - 1]])
}

/// the share of pixels (sRGB, 8 bits) whose luma is over the clip line
pub fn clipped(rgb: &[u8], s: &StreamDef) -> f64 {
    let n = rgb.len() / 3;
    if n == 0 {
        return 0.0;
    }
    let over = rgb.chunks(3).filter(|p| (0..3).map(|k| s.luma[k] * p[k] as f64 / u8::MAX as f64).sum::<f64>() > s.clip_luma).count();
    over as f64 / n as f64
}
