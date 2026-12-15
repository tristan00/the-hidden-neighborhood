use super::FloraDef;
use crate::defs::Defs;
use crate::light::occlusion;
use map::schema::Tree;
use rayon::prelude::*;
use render_plants::{Detail, Season, TreeDef};
use std::collections::BTreeMap;
use std::sync::mpsc::{channel, Receiver};

#[derive(Clone, PartialEq, Eq, PartialOrd, Ord, Debug, Hash)]
pub struct Key {
    pub name: std::sync::Arc<str>,
    pub bins: [i64; 4],
    pub tone: usize,
}

pub fn place_hash(p: [f64; 2], salt: f64) -> f64 {
    let v = (p[0] + p[1] * salt).sin() * salt.powi(4);
    v - v.floor()
}

pub fn key(t: &Tree, d: &FloraDef) -> Key {
    let bin = |v: f64, step: f64| (v / step).round() as i64;
    let b = &d.bins;
    let tone = (place_hash(t.p, d.hash_salt) * d.tones.len() as f64) as usize % d.tones.len().max(1);
    Key { name: format!("{}|{}|{}|{}|{}", t.genus, t.species, t.leaf, t.leaf_cycle, t.form).into(), bins: [bin(t.height, b[0]), bin(t.crown, b[1]), bin(t.crown_base, b[2]), bin(t.trunk, b[3])], tone }
}

pub fn model_tree(t: &Tree, k: &Key, d: &FloraDef) -> Tree {
    let b = &d.bins;
    Tree { p: [0.0, 0.0], height: k.bins[0] as f64 * b[0], crown: k.bins[1] as f64 * b[1], crown_base: k.bins[2] as f64 * b[2], trunk: k.bins[3] as f64 * b[3], ..t.clone() }
}

pub struct Model {
    pub key: Key,
    pub detail: Detail,
    pub meshes: Vec<(String, bevy::prelude::Mesh)>,
}

pub fn build(defs: &Defs, td: &TreeDef, fd: &FloraDef, t: &Tree, k: &Key, season: Season, detail: Detail) -> Model {
    let mut pieces = render_plants::tree_pieces(td, &model_tree(t, k, fd), season, detail);
    let tone = fd.tones.get(k.tone).copied().unwrap_or(1.0);
    for p in &mut pieces {
        for c in &mut p.mesh.colours {
            *c = c.map(|v| (v as f64 * tone).clamp(0.0, u8::MAX as f64) as u8);
        }
    }
    let rows: Vec<String> = pieces.iter().map(|p| defs.materials.row(&p.material).map(|(r, _)| r.to_string()).unwrap_or_default()).collect();
    let solid = vec![true; pieces.len()];
    let sky_map = {
        let meshes: Vec<&render_kit::Mesh> = pieces.iter().map(|p| &p.mesh).collect();
        occlusion::bake_map(&meshes, &solid, &defs.light.occlusion, None)
    };
    let mut by_row: BTreeMap<String, (render_kit::Mesh, Vec<f32>)> = BTreeMap::new();
    for (mut p, row) in pieces.into_iter().zip(rows) {
        let e = by_row.entry(row).or_default();
        e.1.extend(p.mesh.positions.iter().zip(&p.mesh.normals).map(|(pos, nrm)| sky_map.at(pos, nrm)));
        e.0.append(&mut p.mesh);
    }
    let meshes = by_row.into_iter().filter(|(r, _)| !r.is_empty()).map(|(r, (m, s))| (r, crate::stream::mesh(m, Some(&s)))).collect();
    Model { key: k.clone(), detail, meshes }
}

pub struct Builder {
    pub ready: std::sync::Mutex<Receiver<Model>>,
}

static TREE_DEF: std::sync::OnceLock<Option<TreeDef>> = std::sync::OnceLock::new();

fn tree_def() -> Option<&'static TreeDef> {
    TREE_DEF.get_or_init(|| TreeDef::load().ok()).as_ref()
}

pub fn spawn(defs: Defs, fd: FloraDef, season: Season, jobs: Vec<(Tree, Key, Detail)>) -> Builder {
    let (tx, rx) = channel();
    rayon::spawn(move || {
        let Some(td) = tree_def() else { return };
        jobs.par_iter().for_each_with(tx, |tx, (t, k, detail)| {
            let _ = tx.send(build(&defs, td, &fd, t, k, season, *detail));
        });
    });
    Builder { ready: std::sync::Mutex::new(rx) }
}
