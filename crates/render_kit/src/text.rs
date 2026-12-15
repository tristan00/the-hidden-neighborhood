use serde::Deserialize;
use std::collections::BTreeMap;

#[derive(Deserialize, Clone, Debug, Default)]
#[serde(deny_unknown_fields)]
pub struct Font {
    pub cols: usize,
    pub rows: usize,
    pub gap: usize,
    pub line_gap: usize,
    pub margin: f64,
    pub max_lines: usize,
    pub glyph: BTreeMap<String, Vec<String>>,
    #[serde(default)]
    pub fold: BTreeMap<String, String>,
}

impl Font {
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

    pub fn layout(&self, text: &str, w: f64, h: f64) -> Vec<[f64; 4]> {
        let letters = self.letters(text.trim());
        let words: Vec<Vec<String>> = letters.split(|l| l == " ").filter(|w| !w.is_empty()).map(|w| w.to_vec()).collect();
        if words.is_empty() || self.cols == 0 || self.rows == 0 {
            return vec![];
        }
        let (aw, ah) = (w * (1.0 - 2.0 * self.margin), h * (1.0 - 2.0 * self.margin));
        let (pitch, lpitch) = ((self.cols + self.gap) as f64, (self.rows + self.line_gap) as f64);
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
