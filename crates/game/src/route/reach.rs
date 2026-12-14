//! Reach for one body: the walk grid's parts joined through the route links the body can use.
//! `Reach::joined(a, b)` is then a lookup, for a hundred animals asking every step.

use crate::body::Body;
use crate::grid::pass::Walker;
use crate::path;
use map::game::{Link, Route};

/// whether a body can use a link (from a to b, or both ways when the link says so)
pub fn usable(l: &Link, r: &Route, b: &Body) -> bool {
    let fits = l.width <= 0.0 || b.width <= l.width;
    let to_slope = |n: usize| r.nodes[n].slope <= b.roof_pitch || r.nodes[n].kind != "roof";
    match l.kind.as_str() {
        "enter" => b.human && fits,
        "door" | "stairs" | "deck" => fits,
        "climb_wall" => b.climbs("wall") && to_slope(l.b),
        "climb_pipe" => b.climbs("pipe") && to_slope(l.b),
        "climb_tree" => b.climbs("tree"),
        "climb_pole" => b.climbs("pole"),
        "wire" => b.climbs("wire"),
        "climb_fence" | "along_top" => b.climbs("fence") && fits,
        "branch" | "jump" => l.length <= b.jump && to_slope(l.a) && to_slope(l.b),
        "pipe" | "portal" => !b.human && fits,
        _ => false,
    }
}

/// union-find with path halving
pub struct Sets(Vec<usize>);
impl Sets {
    pub fn new(n: usize) -> Sets {
        Sets((0..n).collect())
    }
    pub fn find(&mut self, mut x: usize) -> usize {
        while self.0[x] != x {
            self.0[x] = self.0[self.0[x]];
            x = self.0[x];
        }
        x
    }
    pub fn join(&mut self, a: usize, b: usize) {
        let (ra, rb) = (self.find(a), self.find(b));
        if ra != rb {
            let (lo, hi) = if ra < rb { (ra, rb) } else { (rb, ra) };
            self.0[hi] = lo;
        }
    }
}

/// a body's reach: set ids over grid parts (first `parts` ids) and route nodes (after them)
pub struct Reach {
    pub part: Vec<u32>,
    pub nparts: usize,
    pub sets: Sets,
    /// the grid cell each ground-standing route node resolves to, for this body
    pub node_cell: Vec<Option<usize>>,
}

impl Reach {
    pub fn new(w: &Walker, r: &Route, snap: f64) -> Reach {
        let part = path::parts(w);
        let nparts = part.iter().filter(|p| **p != u32::MAX).map(|p| *p as usize + 1).max().unwrap_or(0);
        let mut sets = Sets::new(nparts + r.nodes.len());
        let mut node_cell = vec![None; r.nodes.len()];
        for (i, n) in r.nodes.iter().enumerate() {
            if matches!(n.kind.as_str(), "ground" | "door" | "deck" | "kerb") {
                if let Some(k) = path::nearest(w, n.p, snap) {
                    node_cell[i] = Some(k);
                    sets.join(part[k] as usize, nparts + i);
                }
            }
        }
        for l in &r.links {
            if usable(l, r, w.b) {
                sets.join(nparts + l.a, nparts + l.b);
            }
        }
        Reach { part, nparts, sets, node_cell }
    }
    /// the set a cell belongs to (None where the body cannot stand)
    pub fn of_cell(&mut self, k: usize) -> Option<usize> {
        let p = *self.part.get(k)?;
        (p != u32::MAX).then(|| self.sets.find(p as usize))
    }
    pub fn of_node(&mut self, n: usize) -> usize {
        self.sets.find(self.nparts + n)
    }
}
