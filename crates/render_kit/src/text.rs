use ab_glyph::{Font as AbFont, FontArc, FontVec, GlyphId, PxScale, ScaleFont};
use std::path::{Path, PathBuf};
use std::sync::Arc;

const RASTER_PX: f32 = 24.0;
const COVERAGE_THRESHOLD: f32 = 0.45;
const MARGIN: f64 = 0.10;
const LINE_GAP: f32 = 0.18;
const MAX_LINES: usize = 2;

#[derive(Clone, Debug, Default)]
pub struct Font {
    sans: Option<Arc<FontArc>>,
    serif: Option<Arc<FontArc>>,
    fallback: Vec<Arc<FontArc>>,
}

impl Font {
    pub fn from_root(root: &Path) -> Result<Font, String> {
        let sans = load_face(&root.join("assets/fonts/ui_bold.ttf"))?;
        let serif = load_face(&root.join("assets/fonts/sign_serif.ttf")).ok().map(Arc::new);
        let fallback = load_fallbacks();
        Ok(Font { sans: Some(Arc::new(sans)), serif, fallback })
    }

    pub fn load() -> Result<Font, String> {
        if let Some(root) = find_assets_root() {
            return Font::from_root(&root);
        }
        Err("assets/fonts/ui_bold.ttf not found".into())
    }

    pub fn layout(&self, text: &str, w: f64, h: f64) -> Vec<[f64; 4]> {
        self.layout_face(text, w, h, false)
    }

    pub fn layout_serif(&self, text: &str, w: f64, h: f64) -> Vec<[f64; 4]> {
        self.layout_face(text, w, h, true)
    }

    pub fn panel(&self, text: &str, w: f64, h: f64, serif: bool) -> Vec<[f64; 4]> {
        self.layout_face(text, w, h, serif)
    }

    fn resolve<'a>(&'a self, primary: &'a FontArc, ch: char) -> Option<(&'a FontArc, GlyphId)> {
        let id = primary.glyph_id(ch);
        if id.0 != 0 || ch.is_whitespace() {
            return Some((primary, id));
        }
        for fb in &self.fallback {
            let fid = fb.glyph_id(ch);
            if fid.0 != 0 {
                return Some((fb.as_ref(), fid));
            }
        }
        None
    }

    fn measure_with(&self, primary: &FontArc, text: &str) -> f32 {
        let mut x = 0.0;
        let mut prev: Option<(*const FontArc, GlyphId)> = None;
        for ch in text.chars() {
            let Some((f, id)) = self.resolve(primary, ch) else {
                x += RASTER_PX * 0.4;
                prev = None;
                continue;
            };
            let sc = f.as_scaled(PxScale::from(RASTER_PX));
            if let Some((pf, pid)) = prev {
                if std::ptr::eq(pf, f) {
                    x += sc.kern(pid, id);
                }
            }
            x += sc.h_advance(id);
            prev = Some((f as *const FontArc, id));
        }
        x
    }

    fn wrap_words_with(&self, primary: &FontArc, words: &[&str], n: usize) -> Vec<String> {
        if n <= 1 || words.len() <= 1 {
            return vec![words.join(" ")];
        }
        let sc = primary.as_scaled(PxScale::from(RASTER_PX));
        let space_w = sc.h_advance(primary.glyph_id(' '));
        let widths: Vec<f32> = words.iter().map(|w| self.measure_with(primary, w)).collect();
        let total: f32 = widths.iter().sum::<f32>() + space_w * (words.len().saturating_sub(1) as f32);
        let target = total / (n as f32);
        let mut lines: Vec<String> = vec![String::new()];
        let mut cur_w = 0.0_f32;
        for (i, w) in words.iter().enumerate() {
            let ww = widths[i];
            let room = lines.len() < n;
            let cur = lines.last_mut().unwrap();
            if !cur.is_empty() && cur_w + space_w + ww > target && room {
                lines.push((*w).to_string());
                cur_w = ww;
            } else {
                if !cur.is_empty() {
                    cur.push(' ');
                    cur_w += space_w;
                }
                cur.push_str(w);
                cur_w += ww;
            }
        }
        lines
    }

    fn layout_face(&self, text: &str, w: f64, h: f64, use_serif: bool) -> Vec<[f64; 4]> {
        let face = if use_serif {
            self.serif.as_ref().or(self.sans.as_ref())
        } else {
            self.sans.as_ref().or(self.serif.as_ref())
        };
        let Some(face) = face else { return vec![] };
        let clean = text.trim();
        if clean.is_empty() || w <= 0.0 || h <= 0.0 {
            return vec![];
        }
        let words: Vec<&str> = clean.split_whitespace().collect();
        if words.is_empty() {
            return vec![];
        }
        let scaled = face.as_scaled(PxScale::from(RASTER_PX));
        let ascent = scaled.ascent();
        let descent = scaled.descent();
        let line_h = (ascent - descent).max(1.0);
        let line_step = line_h * (1.0 + LINE_GAP);
        let aw = w * (1.0 - 2.0 * MARGIN);
        let ah = h * (1.0 - 2.0 * MARGIN);

        let mut best: Option<(f64, Vec<String>)> = None;
        for n in 1..=MAX_LINES.min(words.len()) {
            let lines = self.wrap_words_with(face, &words, n);
            let max_w = lines.iter().map(|l| self.measure_with(face, l)).fold(0.0_f32, f32::max).max(1.0) as f64;
            let total_h = (line_h + (lines.len().saturating_sub(1) as f32) * line_step) as f64;
            let unit = (aw / max_w).min(ah / total_h);
            if best.as_ref().is_none_or(|(u, _)| unit > *u) {
                best = Some((unit, lines));
            }
        }
        let Some((unit, lines)) = best else { return vec![] };
        let total_h = line_h + (lines.len().saturating_sub(1) as f32) * line_step;
        let top_px = total_h * 0.5;
        let mut out = Vec::new();

        for (li, line) in lines.iter().enumerate() {
            let lw = self.measure_with(face, line);
            let mut pen_x = -lw * 0.5;
            let baseline = top_px - ascent - (li as f32) * line_step;
            let mut prev: Option<(*const FontArc, GlyphId)> = None;
            for ch in line.chars() {
                let Some((gface, id)) = self.resolve(face, ch) else {
                    pen_x += RASTER_PX * 0.4;
                    prev = None;
                    continue;
                };
                let gscaled = gface.as_scaled(PxScale::from(RASTER_PX));
                if let Some((pf, pid)) = prev {
                    if std::ptr::eq(pf, gface) {
                        pen_x += gscaled.kern(pid, id);
                    }
                }
                let glyph = id.with_scale_and_position(PxScale::from(RASTER_PX), ab_glyph::point(pen_x, 0.0));
                if let Some(og) = gface.outline_glyph(glyph) {
                    let bb = og.px_bounds();
                    let gw = bb.width().ceil().max(0.0) as usize;
                    let gh = bb.height().ceil().max(0.0) as usize;
                    if gw > 0 && gh > 0 {
                        let mut grid = vec![false; gw * gh];
                        og.draw(|x, y, cov| {
                            let (xi, yi) = (x as usize, y as usize);
                            if xi < gw && yi < gh && cov >= COVERAGE_THRESHOLD {
                                grid[yi * gw + xi] = true;
                            }
                        });
                        emit_merged_spans(&grid, gw, gh, bb.min.x as f64, (baseline - bb.min.y) as f64, unit, &mut out);
                    }
                }
                pen_x += gscaled.h_advance(id);
                prev = Some((gface as *const FontArc, id));
            }
        }
        if !out.is_empty() {
            let mut min_x = f64::INFINITY;
            let mut max_x = f64::NEG_INFINITY;
            let mut min_y = f64::INFINITY;
            let mut max_y = f64::NEG_INFINITY;
            for q in &out {
                min_x = min_x.min(q[0]).min(q[2]);
                max_x = max_x.max(q[0]).max(q[2]);
                min_y = min_y.min(q[1]).min(q[3]);
                max_y = max_y.max(q[1]).max(q[3]);
            }
            let bw = max_x - min_x;
            let bh = max_y - min_y;
            if bw > 0.0 && bh > 0.0 && (bw > aw || bh > ah || min_x < -aw * 0.5 || max_x > aw * 0.5 || min_y < -ah * 0.5 || max_y > ah * 0.5) {
                let s = (aw / bw).min(ah / bh).min(1.0);
                let cx = (min_x + max_x) * 0.5;
                let cy = (min_y + max_y) * 0.5;
                for q in &mut out {
                    q[0] = (q[0] - cx) * s;
                    q[2] = (q[2] - cx) * s;
                    q[1] = (q[1] - cy) * s;
                    q[3] = (q[3] - cy) * s;
                }
            }
        }
        out
    }
}

fn emit_merged_spans(grid: &[bool], gw: usize, gh: usize, ox: f64, oy_top: f64, unit: f64, out: &mut Vec<[f64; 4]>) {
    let mut active: Vec<(usize, usize, usize, usize)> = Vec::new();
    for y in 0..gh {
        let mut row_spans: Vec<(usize, usize)> = Vec::new();
        let mut x = 0;
        while x < gw {
            if !grid[y * gw + x] {
                x += 1;
                continue;
            }
            let s = x;
            while x < gw && grid[y * gw + x] {
                x += 1;
            }
            row_spans.push((s, x));
        }
        let mut next_active = Vec::with_capacity(row_spans.len());
        let mut used = vec![false; row_spans.len()];
        for (ax0, ax1, ay0, ay1) in active.drain(..) {
            if let Some(idx) = row_spans.iter().enumerate().position(|(i, &(sx0, sx1))| !used[i] && sx0 == ax0 && sx1 == ax1) {
                used[idx] = true;
                next_active.push((ax0, ax1, ay0, y + 1));
            } else {
                push_rect(ax0, ax1, ay0, ay1, ox, oy_top, unit, out);
            }
        }
        for (i, &(sx0, sx1)) in row_spans.iter().enumerate() {
            if !used[i] {
                next_active.push((sx0, sx1, y, y + 1));
            }
        }
        active = next_active;
    }
    for (ax0, ax1, ay0, ay1) in active {
        push_rect(ax0, ax1, ay0, ay1, ox, oy_top, unit, out);
    }
}

fn push_rect(x0: usize, x1: usize, y0: usize, y1: usize, ox: f64, oy_top: f64, unit: f64, out: &mut Vec<[f64; 4]>) {
    let lx0 = (ox + x0 as f64) * unit;
    let lx1 = (ox + x1 as f64) * unit;
    let ly_top = (oy_top - y0 as f64) * unit;
    let ly_bot = (oy_top - y1 as f64) * unit;
    out.push([lx0, ly_bot, lx1, ly_top]);
}

fn load_face(path: &Path) -> Result<FontArc, String> {
    let bytes = std::fs::read(path).map_err(|e| format!("reading {}: {e}", path.display()))?;
    FontVec::try_from_vec_and_index(bytes, 0).map(FontArc::from).map_err(|_| format!("invalid font {}", path.display()))
}

fn load_fallbacks() -> Vec<Arc<FontArc>> {
    const CANDIDATES: &[&str] = &[
        "C:\\Windows\\Fonts\\YuGothB.ttc",
        "C:\\Windows\\Fonts\\YuGothM.ttc",
        "C:\\Windows\\Fonts\\msgothic.ttc",
        "C:\\Windows\\Fonts\\msyh.ttc",
        "C:\\Windows\\Fonts\\simsun.ttc",
        "/usr/share/fonts/opentype/noto/NotoSansCJK-Bold.ttc",
        "/usr/share/fonts/opentype/noto/NotoSansCJK-Regular.ttc",
        "/usr/share/fonts/truetype/noto/NotoSansJP-Regular.ttf",
    ];
    CANDIDATES.iter().filter_map(|p| load_face(Path::new(p)).ok().map(Arc::new)).collect()
}

fn find_assets_root() -> Option<PathBuf> {
    if let Ok(cwd) = std::env::current_dir() {
        for anc in cwd.ancestors() {
            if anc.join("assets/fonts/ui_bold.ttf").is_file() {
                return Some(anc.to_path_buf());
            }
        }
    }
    if let Ok(exe) = std::env::current_exe() {
        for anc in exe.ancestors() {
            if anc.join("assets/fonts/ui_bold.ttf").is_file() {
                return Some(anc.to_path_buf());
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn truetype_layout_emits_bounded_quads() {
        let font = Font::load().expect("assets/fonts/ui_bold.ttf should load");
        let quads = font.layout("Bakery & Cafe", 2.4, 0.5);
        assert!(!quads.is_empty());
        for q in &quads {
            assert!(q[0] < q[2] && q[1] < q[3]);
            assert!(q[0] >= -1.3 && q[2] <= 1.3);
            assert!(q[1] >= -0.3 && q[3] <= 0.3);
        }
        let cjk = font.layout("珈琲店 谷中", 2.4, 0.5);
        assert!(!cjk.is_empty() || font.fallback.is_empty());
        for q in &cjk {
            assert!(q[0] < q[2] && q[1] < q[3]);
        }
    }
}
