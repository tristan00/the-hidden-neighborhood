//! The skeleton: bones in a parent-first list, each with its rest head and tail in the figure's
//! frame (rest rotations are all the identity, so a pose is each bone's turn from rest). A bone
//! named `_l` gets a mirrored `_r` twin.

use crate::defs::{BoneDef, Template};
use crate::math::{add, mul, sub, Frame, Quat, V3};
use crate::term::{eval3, Params};
use anyhow::{bail, Result};

#[derive(Clone, Debug)]
pub struct Bone {
    pub name: String,
    pub parent: Option<usize>,
    /// rest head in the figure's frame (m)
    pub head: V3,
    /// head to tail at rest (m)
    pub tail: V3,
}

#[derive(Clone, Debug, Default)]
pub struct Skeleton {
    pub bones: Vec<Bone>,
}

/// the `_r` twin of a `_l` name
pub fn twin(name: &str) -> Option<String> {
    name.strip_suffix("_l").map(|s| format!("{s}_r"))
}

/// a vector mirrored across the body's middle (y to -y)
pub fn flip(v: V3) -> V3 {
    [v[0], -v[1], v[2]]
}

/// the template's bones with every `_l` bone followed by its `_r` twin
pub fn expand(t: &Template) -> Vec<BoneDef> {
    let mut out = vec![];
    for b in &t.bones {
        out.push(b.clone());
        if let Some(name) = twin(&b.name) {
            out.push(BoneDef { name, parent: twin(&b.parent).unwrap_or(b.parent.clone()), ..b.clone() });
        }
    }
    out
}

impl Skeleton {
    pub fn build(t: &Template, p: &Params, scale: f64) -> Result<Skeleton> {
        let defs = expand(t);
        let mut bones: Vec<Bone> = vec![];
        let mut rel: Vec<V3> = vec![];
        for d in &defs {
            let mirrored = twin(&d.name).is_none() && d.name.ends_with("_r");
            let fix = |v: V3| if mirrored { flip(v) } else { v };
            let at = fix(mul(eval3(&d.at, p)?, scale));
            let parent = if d.parent.is_empty() {
                None
            } else {
                match bones.iter().position(|b| b.name == d.parent) {
                    Some(i) => Some(i),
                    None => bail!("bone {} names parent {} before it is defined", d.name, d.parent),
                }
            };
            let head = parent.map_or(at, |i| add(bones[i].head, at));
            let tail = match &d.tail {
                Some(t) => fix(mul(eval3(t, p)?, scale)),
                None => [0.0; 3],
            };
            bones.push(Bone { name: d.name.clone(), parent, head, tail });
            rel.push(at);
        }
        // a bone without a stated tail points at its first child
        for (i, d) in defs.iter().enumerate() {
            if d.tail.is_none() {
                if let Some(c) = bones.iter().position(|b| b.parent == Some(i)) {
                    bones[i].tail = rel[c];
                }
            }
        }
        Ok(Skeleton { bones })
    }

    pub fn index(&self, name: &str) -> Option<usize> {
        self.bones.iter().position(|b| b.name == name)
    }

    pub fn children(&self, i: usize) -> impl Iterator<Item = usize> + '_ {
        self.bones.iter().enumerate().filter(move |(_, b)| b.parent == Some(i)).map(|(j, _)| j)
    }

    /// each bone's placement in the world: `body` places the figure, `shift` moves the root bones
    /// in the figure's frame, `local` turns each bone from rest. A bone's frame maps a point given
    /// from its rest head (rest-aligned) into the world.
    pub fn world(&self, local: &[Quat], shift: V3, body: &Frame) -> Vec<Frame> {
        let mut out: Vec<Frame> = Vec::with_capacity(self.bones.len());
        for (i, b) in self.bones.iter().enumerate() {
            let f = match b.parent {
                None => Frame { at: body.apply(add(b.head, shift)), rot: body.rot.mul(local[i]) },
                Some(p) => {
                    let pf = out[p];
                    Frame { at: pf.apply(sub(b.head, self.bones[p].head)), rot: pf.rot.mul(local[i]) }
                }
            };
            out.push(f);
        }
        out
    }

    /// the skinning frames: each maps a rest point in the figure's frame to where the bone has
    /// carried it
    pub fn skinning(&self, world: &[Frame]) -> Vec<Frame> {
        world.iter().zip(&self.bones).map(|(w, b)| Frame { at: sub(w.at, w.rot.rotate(b.head)), rot: w.rot }).collect()
    }
}
