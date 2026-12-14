//! Text on a plate: the letters of a dot-matrix font (defs/render/font.toml), laid out in as many
//! lines as make them largest within the plate's margins, each lit run of dots one rectangle.

use serde::Deserialize;
use std::collections::BTreeMap;

#[derive(Deserialize, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct Font {
    /// dots a glyph is wide and tall
    pub cols: usize,
    pub rows: usize,
    /// blank dots between letters and between lines
    pub gap: usize,
    pub line_gap: usize,
    /// the share of the plate's width and height left clear at each edge
    pub margin: f64,
    /// the most lines text is broken into
    pub max_lines: usize,
    /// each glyph's rows, top first: '#' a lit dot
    pub glyph: BTreeMap<String, Vec<String>>,
    /// letters drawn as others (accented letters as their base letter)
    #[serde(default)]
    pub fold: BTreeMap<String, String>,
}

impl Font {
    /// the text as the glyphs it is drawn with (upper case, folded; a letter the font lacks is a
    /// blank)
    fn letters(&self, text: &str) -> Vec<String> {
        let mut out = vec![];
        for c in text.chars().flat_map(char::to_uppercase) {
            let s = c.to_string();
            match self.fold.get(&s) {
                Some(f) => out.extend(f.chars().map(|x| x.to_string())),
                None => out.push(s),
            }
        }
        out
    }

    /// words broken into `n` lines of about equal length
    fn wrap(words: &[Vec<String>], n: usize) -> Vec<Vec<String>> {
        let total: usize = words.iter().map(|w| w.len() + 1).sum::<usize>().saturating_sub(1);
        let target = total.div_ceil(n.max(1));
        let mut lines: Vec<Vec<String>> = vec![vec![]];
        for w in words {
            let room = lines.len() < n;
            let cur = lines.last_mut().unwrap();
            if !cur.is_empty() && cur.len() + 1 + w.len() > target && room {
                lines.push(w.clone());
            } else {
                if !cur.is_empty() {
                    cur.push(" ".into());
                }
                cur.extend(w.iter().cloned());
            }
        }
        lines
    }

    /// the lit rectangles [x0, y0, x1, y1] of the text set in a plate w wide and h tall, centred on
    /// it (x to the right as read, y up)
    pub fn layout(&self, text: &str, w: f64, h: f64) -> Vec<[f64; 4]> {
        let letters = self.letters(text.trim());
        let words: Vec<Vec<String>> = letters.split(|l| l == " ").filter(|w| !w.is_empty()).map(|w| w.to_vec()).collect();
        if words.is_empty() || self.cols == 0 || self.rows == 0 {
            return vec![];
        }
        let (aw, ah) = (w * (1.0 - 2.0 * self.margin), h * (1.0 - 2.0 * self.margin));
        let (pitch, lpitch) = ((self.cols + self.gap) as f64, (self.rows + self.line_gap) as f64);
        // the line count that sets the letters largest
        let mut best: Option<(f64, Vec<Vec<String>>)> = None;
        for n in 1..=self.max_lines.max(1).min(words.len()) {
            let lines = Font::wrap(&words, n);
            let longest = lines.iter().map(Vec::len).max().unwrap_or(1) as f64;
            let dot = (aw / (longest * pitch - self.gap as f64)).min(ah / (lines.len() as f64 * lpitch - self.line_gap as f64));
            if best.as_ref().is_none_or(|(d, _)| dot > *d) {
                best = Some((dot, lines));
            }
        }
        let Some((dot, lines)) = best else { return vec![] };
        let mut out = vec![];
        let block = lines.len() as f64 * lpitch - self.line_gap as f64;
        for (li, line) in lines.iter().enumerate() {
            let x0 = -(line.len() as f64 * pitch - self.gap as f64) * dot / 2.0;
            let top = block * dot / 2.0 - li as f64 * lpitch * dot;
            for (ci, l) in line.iter().enumerate() {
                let Some(rows) = self.glyph.get(l) else { continue };
                for (ri, row) in rows.iter().enumerate() {
                    let y1 = top - ri as f64 * dot;
                    // runs of lit dots in the row
                    let cells: Vec<bool> = row.chars().map(|c| c == '#').collect();
                    let mut k = 0;
                    while k < cells.len() {
                        if !cells[k] {
                            k += 1;
                            continue;
                        }
                        let s = k;
                        while k < cells.len() && cells[k] {
                            k += 1;
                        }
                        let gx = x0 + (ci as f64 * pitch) * dot;
                        out.push([gx + s as f64 * dot, y1 - dot, gx + k as f64 * dot, y1]);
                    }
                }
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn font() -> Font {
        let mut glyph = BTreeMap::new();
        glyph.insert("A".to_string(), vec!["##".to_string(), "#.".to_string()]);
        glyph.insert("E".to_string(), vec!["##".to_string(), "##".to_string()]);
        let mut fold = BTreeMap::new();
        fold.insert("É".to_string(), "E".to_string());
        Font { cols: 2, rows: 2, gap: 1, line_gap: 1, margin: 0.0, max_lines: 3, glyph, fold }
    }

    #[test]
    fn letters_fit_the_plate() {
        let f = font();
        // "a": the top row one run, the bottom one dot; within the plate
        let r = f.layout("a", 2.0, 2.0);
        assert_eq!(r.len(), 2);
        for q in &r {
            assert!(q[0] >= -1.0 - 1e-9 && q[2] <= 1.0 + 1e-9 && q[1] >= -1.0 - 1e-9 && q[3] <= 1.0 + 1e-9);
        }
        // accented letters fold to their base
        assert_eq!(f.layout("é", 2.0, 2.0).len(), 2);
        // a tall plate breaks two words into two lines
        let two = f.layout("a a", 1.0, 4.0);
        let ys: std::collections::BTreeSet<i64> = two.iter().map(|q| (q[1] * 1000.0) as i64).collect();
        assert_eq!(ys.len(), 4, "two lines of two dot rows");
        assert!(f.layout("  ", 1.0, 1.0).is_empty());
    }
}
