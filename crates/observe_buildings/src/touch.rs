//! Buildings that share walls: each outline sampled along its walls, a sample lying on another
//! building's outline (within a gap) is a shared wall; two buildings sharing at least a length of
//! wall touch, and touching buildings form attached groups (a terrace, a house and its garage).

use map::gx::{self, P};
use observe::world::Bld;
use serde::Deserialize;
use std::collections::BTreeMap;

#[derive(Deserialize, Clone)]
#[serde(deny_unknown_fields)]
pub struct Touch {
    /// walls sampled every `step` m; a sample within `gap` m of another outline is on it
    pub step: f64,
    pub gap: f64,
    /// two buildings touch when they share at least this length (m) of wall
    pub min_shared: f64,
}

/// for each building, the buildings it touches and the shared wall length (m)
pub fn touching(bld: &[Bld], t: &Touch) -> Vec<BTreeMap<usize, f64>> {
    let mut idx = gx::SegIndex::new();
    for (i, b) in bld.iter().enumerate() {
        idx.add_mp(&b.poly, i);
    }
    let mut out = vec![BTreeMap::new(); bld.len()];
    for (i, b) in bld.iter().enumerate() {
        let mut shared: BTreeMap<usize, usize> = BTreeMap::new();
        for pg in &b.poly.0 {
            for s in pg.exterior().0.windows(2) {
                let l = gx::dist(s[0], s[1]);
                let n = (l / t.step).floor() as usize;
                for k in 0..n {
                    let p: P = gx::lerp(s[0], s[1], (k as f64 + 0.5) / n as f64);
                    let mut seen: Vec<usize> = idx.tags_near(p, t.gap).into_iter().filter(|&o| o != i).collect();
                    seen.sort_unstable();
                    seen.dedup();
                    for o in seen {
                        *shared.entry(o).or_default() += 1;
                    }
                }
            }
        }
        for (o, n) in shared {
            let len = n as f64 * t.step;
            if len >= t.min_shared {
                out[i].insert(o, len);
            }
        }
    }
    // touching is mutual: keep a pair when either side measured enough
    for i in 0..out.len() {
        let mine: Vec<(usize, f64)> = out[i].iter().map(|(o, l)| (*o, *l)).collect();
        for (o, l) in mine {
            out[o].entry(i).or_insert(l);
        }
    }
    out
}

/// attached groups: connected components of the touching graph (a lone building is its own group)
pub fn groups(touch: &[BTreeMap<usize, f64>]) -> Vec<usize> {
    let mut g: Vec<usize> = (0..touch.len()).collect();
    fn root(g: &mut [usize], mut i: usize) -> usize {
        while g[i] != i {
            g[i] = g[g[i]];
            i = g[i];
        }
        i
    }
    for (i, t) in touch.iter().enumerate() {
        for &o in t.keys() {
            let (a, b) = (root(&mut g, i), root(&mut g, o));
            if a != b {
                g[a.max(b)] = a.min(b);
            }
        }
    }
    (0..touch.len()).map(|i| root(&mut g, i)).collect()
}
