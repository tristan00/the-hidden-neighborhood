//! A figure: its kind's template filled in with the individual's proportions, the skeleton, the
//! parts its look asks for, its clothes, and the skinned mesh at a level of detail. People and
//! animals are the same mechanism; a kind is a row in defs/render/figures_kinds.toml.

use crate::clothing;
use crate::defs::{kinds, motion, plans, poses, Level, PartDef};
use crate::identity::{self, Look};
use crate::math::{add, len, mul, sub, unit, V3};
use crate::mesh::{self, Part, Shape, SkinPiece, Strands};
use crate::skeleton::{flip, twin, Skeleton};
use crate::term::{eval3, Params};
use crate::{Spec, Weather};
use anyhow::{bail, Context, Result};
use render_kit::Rgb;
use std::collections::BTreeMap;

/// a leg the gait moves: its two bones and the foot, resolved to bone indices
#[derive(Clone, Debug)]
pub struct Leg {
    pub upper: usize,
    pub lower: usize,
    pub foot: usize,
    pub key: String,
    pub bend: f64,
}

#[derive(Clone, Debug)]
pub struct Figure {
    pub kind: String,
    pub template: String,
    pub seed: u64,
    pub age: f64,
    /// a person's height or an animal's head-body length (m)
    pub scale: f64,
    pub mass: f64,
    pub params: Params,
    pub look: Look,
    pub skeleton: Skeleton,
    pub parts: Vec<Part>,
    pub legs: Vec<Leg>,
    /// the mean rest height of the walking legs' top joints (m): the length gait scales by
    pub leg_height: f64,
    pub gaits: Vec<String>,
    /// carried when the activity names no prop
    pub carry: String,
    pub level: Level,
    pub pieces: Vec<SkinPiece>,
}

fn colour(look: &Look, key: &str, garment: Option<Rgb>) -> Result<Rgb> {
    if key == "garment" {
        return garment.context("only a garment's part can be coloured \"garment\"");
    }
    look.colours.get(key).copied().with_context(|| format!("no colour {key:?} for this figure"))
}

fn optional(look: &Look, key: &str, cut: f64) -> Result<Option<(Rgb, f64)>> {
    if key.is_empty() {
        return Ok(None);
    }
    Ok(Some((colour(look, key, None)?, cut)))
}

/// whether a part's `when` holds for a look (empty always; `!flag` when the flag is absent)
fn holds(look: &Look, when: &str) -> bool {
    match when.strip_prefix('!') {
        _ if when.is_empty() => true,
        Some(f) => !look.flags.contains(f),
        None => look.flags.contains(when),
    }
}

/// a part as drawn, and its mirror where it has one
fn resolve(d: &PartDef, sk: &Skeleton, p: &Params, scale: f64, look: &Look, garment: Option<Rgb>) -> Result<Vec<Part>> {
    let bone = sk.index(&d.bone).with_context(|| format!("a part names bone {} which the template does not have", d.bone))?;
    let b = &sk.bones[bone];
    let m = |t: &Option<crate::term::T3>, or: V3| -> Result<V3> { Ok(match t { Some(t) => mul(eval3(t, p)?, scale), None => or }) };
    let full_bone = d.from.is_none() && d.to.is_none();
    let tip = add(b.head, b.tail);
    let tol = 1e-4 * scale.max(1.0);
    // the chain child whose head sits at this bone's tail (e.g. spine on root, forearm on upperarm)
    let chain_child = sk.children(bone).find(|&c| len(sub(sk.bones[c].head, tip)) < tol);
    let bisector = |u: V3, v: V3| -> Option<V3> {
        if len(u) <= 1e-6 || len(v) <= 1e-6 {
            return None;
        }
        let s = add(unit(u), unit(v));
        (len(s) > 1e-4).then(|| unit(s))
    };
    let end_dir = if full_bone {
        let d0 = b.parent.filter(|&p| len(sub(b.head, add(sk.bones[p].head, sk.bones[p].tail))) < tol).and_then(|p| bisector(sk.bones[p].tail, b.tail));
        let d1 = chain_child.and_then(|c| bisector(b.tail, sk.bones[c].tail));
        [d0, d1]
    } else {
        [None, None]
    };
    let shape = match d.shape.as_str() {
        "" | "tube" => {
            let r = d.r.as_ref().with_context(|| format!("a tube on {} has no radii", d.bone))?;
            let asp = d.aspect.as_ref().map(|a| a.eval(p)).transpose()?.unwrap_or(1.0);
            Shape::Tube {
                a: add(b.head, m(&d.from, [0.0; 3])?),
                b: add(b.head, m(&d.to, b.tail)?),
                r: [r[0].eval(p)? * scale, r[1].eval(p)? * scale],
                aspect: [asp, asp],
                n: d.squareness.unwrap_or(2.0),
                cap: d.cap.unwrap_or([1.0, 1.0]),
                end_dir,
            }
        }
        "ellipsoid" | "box" => {
            let c = add(b.head, m(&d.at, [0.0; 3])?);
            let radii = mul(eval3(d.radii.as_ref().with_context(|| format!("a blob on {} has no radii", d.bone))?, p)?, scale);
            if radii.iter().any(|&v| v <= 0.0) {
                return Ok(vec![]);
            }
            if d.shape == "box" {
                Shape::Block { c, size: mul(radii, 2.0) }
            } else {
                Shape::Ellipsoid { c, radii }
            }
        }
        other => bail!("part shape {other} is not tube, ellipsoid or box"),
    };
    let base = colour(look, &d.colour, garment)?;
    let mut part = Part::plain(bone, shape, &d.material, base);
    part.tag = d.tag.clone();
    part.over = optional(look, &d.paint.over, d.paint.over_cut.eval(p)?)?;
    part.under = optional(look, &d.paint.under, d.paint.under_cut.eval(p)?)?;
    part.tip = optional(look, &d.paint.tip, d.paint.tip_len.eval(p)?)?;
    part.bands = optional(look, &d.paint.band, d.paint.bands.eval(p)?)?;
    if let Some(t) = &d.tuft {
        let c = if t.colour.is_empty() { base } else { colour(look, &t.colour, garment)? };
        let len = t.len.eval(p)? * scale;
        if len > 0.0 {
            part.strands = Some(Strands { len, width: t.width, lean: t.lean, cut: t.cut, colour: c });
        }
    }
    // a tube along its whole bone bends smoothly into its parent and connected chain child
    if full_bone && matches!(part.shape, Shape::Tube { .. }) {
        part.blend = [b.parent, chain_child];
    }
    let mut out = vec![part.clone()];
    let twin_bone = twin(&d.bone).and_then(|n| sk.index(&n));
    if twin_bone.is_some() || d.mirror {
        let mut q = part;
        q.bone = twin_bone.unwrap_or(bone);
        q.shape = match q.shape {
            Shape::Tube { a, b, r, aspect, n, cap, end_dir } => Shape::Tube { a: flip(a), b: flip(b), r, aspect, n, cap, end_dir: [end_dir[0].map(flip), end_dir[1].map(flip)] },
            Shape::Ellipsoid { c, radii } => Shape::Ellipsoid { c: flip(c), radii },
            Shape::Block { c, size } => Shape::Block { c: flip(c), size },
        };
        let mirror_of = |o: Option<usize>| o.map(|i| twin(&sk.bones[i].name).and_then(|n| sk.index(&n)).unwrap_or(i));
        q.blend = [mirror_of(q.blend[0]), mirror_of(q.blend[1])];
        out.push(q);
    }
    Ok(out)
}

impl Figure {
    pub fn new(spec: &Spec, weather: &Weather, level: &Level) -> Result<Figure> {
        let kind = kinds().kind.get(&spec.kind).with_context(|| format!("no figure kind {:?} in defs/render/figures_kinds.toml", spec.kind))?;
        let t = plans().template.get(&kind.template).with_context(|| format!("no template {} in defs/render/figures_plans.toml", kind.template))?;
        let person = kind.length <= 0.0;
        let body = if person { identity::person(spec)? } else { identity::animal(&spec.kind, kind, spec)? };
        let mut params = t.defaults.clone();
        params.extend(body.params);
        for (name, term) in &t.derive {
            let v = term.eval(&params).with_context(|| format!("deriving {name} for {}", spec.kind))?;
            params.insert(name.clone(), v);
        }
        let skeleton = Skeleton::build(t, &params, body.scale)?;
        let mut parts = vec![];
        for d in t.parts.iter().filter(|d| holds(&body.look, &d.when)) {
            parts.extend(resolve(d, &skeleton, &params, body.scale, &body.look, None)?);
        }
        // skin lined with age (figures_people.toml [aged])
        let aged = &crate::defs::people().aged;
        if person && spec.age_years >= aged.from_age {
            for p in parts.iter_mut().filter(|p| p.material == aged.skin) {
                p.material = aged.material.clone();
            }
        }
        let mut carry = String::new();
        if person {
            let dressing = clothing::dress(spec.seed, spec.age_years, weather)?;
            let naked = parts.clone();
            for (name, g, c) in &dressing.garments {
                parts.extend(clothing::cover(&naked, g, *c));
                for d in &g.parts {
                    parts.extend(resolve(d, &skeleton, &params, body.scale, &body.look, Some(*c)).with_context(|| format!("garment {name}"))?);
                }
            }
            carry = dressing.carry;
        }
        let mut legs = vec![];
        for l in &t.legs {
            let ix = |n: &str| skeleton.index(n).with_context(|| format!("leg bone {n} is not in the template"));
            legs.push(Leg { upper: ix(&l.upper)?, lower: ix(&l.lower)?, foot: ix(&l.foot)?, key: l.key.clone(), bend: l.bend });
        }
        if legs.is_empty() {
            bail!("template {} has no legs", kind.template);
        }
        let leg_height = legs.iter().map(|l| skeleton.bones[l.upper].head[2]).sum::<f64>() / legs.len() as f64;
        let pieces = mesh::build(&parts, level, motion().skin_blend);
        Ok(Figure {
            kind: spec.kind.clone(),
            template: kind.template.clone(),
            seed: spec.seed,
            age: spec.age_years,
            scale: body.scale,
            mass: body.mass,
            params,
            look: body.look,
            skeleton,
            parts,
            legs,
            leg_height,
            gaits: kind.gaits.clone().unwrap_or(t.gaits.clone()),
            carry,
            level: level.clone(),
            pieces,
        })
    }

    /// the same figure meshed at another level of detail
    pub fn at_level(&self, level: &Level) -> Figure {
        let mut f = self.clone();
        f.pieces = mesh::build(&self.parts, level, motion().skin_blend);
        f.level = level.clone();
        f
    }

    /// a prop's pieces, rigid on the bone it is held by
    pub fn prop(&self, key: &str) -> Result<Vec<SkinPiece>> {
        let d = poses().prop.get(key).with_context(|| format!("no prop {key:?} in defs/render/figures_poses.toml"))?;
        let bone = self.skeleton.index(&d.bone).with_context(|| format!("prop {key} is held by {}, which a {} does not have", d.bone, self.kind))?;
        let head = self.skeleton.bones[bone].head;
        let mut parts = vec![];
        for p in &d.parts {
            let shape = match p.shape.as_str() {
                "box" => Shape::Block { c: add(head, p.at), size: p.size },
                "tube" => Shape::Tube { a: add(head, p.at), b: add(head, p.to), r: p.r, aspect: [1.0, 1.0], n: 2.0, cap: p.cap.unwrap_or([1.0, 1.0]), end_dir: [None, None] },
                "ellipsoid" => Shape::Ellipsoid { c: add(head, p.at), radii: p.size },
                other => bail!("prop {key}: part shape {other} is not box, tube or ellipsoid"),
            };
            parts.push(Part::plain(bone, shape, &p.material, p.colour));
        }
        Ok(mesh::build(&parts, &self.level, motion().skin_blend))
    }

    /// triangles in the mesh
    pub fn triangles(&self) -> usize {
        self.pieces.iter().map(|p| p.indices.len() / 3).sum()
    }

    /// the material keys the figure's pieces use
    pub fn materials(&self) -> BTreeMap<String, usize> {
        self.pieces.iter().map(|p| (p.material.clone(), p.indices.len() / 3)).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lod;

    #[test]
    fn all_figure_kinds_build_and_ground_cleanly() {
        let root = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
        map::defs::init(&root);
        let lv = lod::level(0.0);
        let w = Weather { air_c: 15.0, rain: false };
        for kind in kinds().kind.keys() {
            let spec = Spec { kind: kind.clone(), seed: 23, age_years: 30.0, height_m: 0.0, mass_kg: 0.0 };
            let fig = Figure::new(&spec, &w, lv).unwrap_or_else(|e| panic!("{kind}: {e:#}"));
            assert!(fig.triangles() > 0, "{kind} produced no triangles");
            // rest foot tips should sit cleanly on the ground plane z = 0
            for leg in &fig.legs {
                let bf = &fig.skeleton.bones[leg.foot];
                let toe_z = bf.head[2] + bf.tail[2];
                assert!(toe_z.abs() < 0.02, "{kind} foot {} rests at z={toe_z:.4}", bf.name);
            }
        }
    }

    #[test]
    fn open_joint_chain_tubes_share_watertight_blend_and_bisector() {
        let root = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
        map::defs::init(&root);
        let lv = lod::level(0.0);
        let w = Weather { air_c: 15.0, rain: false };
        // quadruped root->spine must share blend weights even though root has 4 children
        let fox = Figure::new(&Spec { kind: "red_fox".into(), seed: 1, age_years: 3.0, height_m: 0.0, mass_kg: 0.0 }, &w, lv).unwrap();
        let root_i = fox.skeleton.index("root").unwrap();
        let spine_i = fox.skeleton.index("spine").unwrap();
        let root_tube = fox.parts.iter().find(|p| p.bone == root_i && matches!(p.shape, Shape::Tube { .. })).unwrap();
        let spine_tube = fox.parts.iter().find(|p| p.bone == spine_i && matches!(p.shape, Shape::Tube { .. })).unwrap();
        assert_eq!(root_tube.blend[1], Some(spine_i), "quadruped root tube must blend into spine");
        assert_eq!(spine_tube.blend[0], Some(root_i), "quadruped spine tube must blend into root");
        // biped upperarm->forearm must share the exact same bisector end_dir at the elbow
        let person = Figure::new(&Spec { kind: "person".into(), seed: 7, age_years: 30.0, height_m: 0.0, mass_kg: 0.0 }, &w, lv).unwrap();
        let ua_i = person.skeleton.index("upperarm_l").unwrap();
        let fa_i = person.skeleton.index("forearm_l").unwrap();
        let ua = person.parts.iter().find(|p| p.bone == ua_i && matches!(p.shape, Shape::Tube { .. })).unwrap();
        let fa = person.parts.iter().find(|p| p.bone == fa_i && matches!(p.shape, Shape::Tube { .. })).unwrap();
        if let (Shape::Tube { end_dir: ued, .. }, Shape::Tube { end_dir: fed, .. }) = (&ua.shape, &fa.shape) {
            let a = ued[1].expect("upperarm end bisector");
            let b = fed[0].expect("forearm start bisector");
            assert!(len(sub(a, b)) < 1e-6, "elbow bisector mismatch: {a:?} vs {b:?}");
        } else {
            panic!("expected tube shapes");
        }
    }
}
