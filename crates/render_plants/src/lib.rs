//! Plants as pieces: trees from one generator driven by a habit table (`tree`), shrubs and hedges
//! as plants (`shrub`). Values in defs/render/trees.toml and shrubs.toml; the shrub colour comes
//! from defs/render/palette.toml, shared with the plan.

mod litter;
mod shrub;
mod tree;

pub use tree::{Def as TreeDef, Detail, Season};

use anyhow::Result;
use map::schema::Map;
use render_kit::{Builder, Grid, Piece};

/// 8 symmetry orientations (4 rotations x mirror) of the 0.5 m x 0.5 m sprig-cluster tile so
/// repeated leaf cards on trees, shrubs, and hedges never form visible wallpaper stamps
pub(crate) fn sprig_uv(variant: usize) -> [[f32; 2]; 4] {
    const BASE: [[f32; 2]; 4] = [[0.0, 0.0], [0.5, 0.0], [0.5, 0.5], [0.0, 0.5]];
    let r = variant & 3;
    let u = [BASE[r], BASE[(r + 1) & 3], BASE[(r + 2) & 3], BASE[(r + 3) & 3]];
    if (variant & 4) != 0 {
        [u[1], u[0], u[3], u[2]]
    } else {
        u
    }
}

/// material keys (defs/render/materials.toml)
pub const MATERIALS: &[&str] = &["bark", "foliage", "foliage/oval", "foliage/lobed", "foliage/heart", "foliage/palmate", "foliage/wedge", "foliage/needle"];

/// every tree, shrub and hedge the map holds in full leaf, set on `ground` where the map has
/// terrain
pub fn pieces(map: &Map, ground: Option<&Grid>) -> Result<Vec<Piece>> {
    pieces_in_season(map, ground, Season::SUMMER)
}

/// the same in a season (the render date's): deciduous trees carry its share of their leaves,
/// turned or in blossom by its shares
pub fn pieces_in_season(map: &Map, ground: Option<&Grid>, season: Season) -> Result<Vec<Piece>> {
    let mut b = Builder::new(ground.cloned());
    tree::draw(&mut b, map, season)?;
    shrubs(&mut b, map, season)?;
    litter::draw(&mut b, map, season)?;
    Ok(b.finish())
}

/// the shrubs, hedges and fallen leaves alone (where the trees are drawn one by one: render/flora)
pub fn shrub_pieces(map: &Map, ground: Option<&Grid>, season: Season) -> Result<Vec<Piece>> {
    let mut b = Builder::new(ground.cloned());
    shrubs(&mut b, map, season)?;
    litter::draw(&mut b, map, season)?;
    Ok(b.finish())
}

fn shrubs(b: &mut Builder, map: &Map, season: Season) -> Result<()> {
    let barriers = map::defs::raw("render/barriers")?;
    let plant = |form: &str| barriers.get("form").and_then(|f| f.get(form)).and_then(|f| f.get("plant")).and_then(|p| p.as_bool()).unwrap_or(false);
    shrub::draw(b, map, &plant, season)
}

/// one tree at a level of detail, its foot at the origin (the tree's own place is left to whoever
/// draws it there)
/// (`d`: TreeDef::load)
pub fn tree_pieces(d: &TreeDef, t: &map::schema::Tree, season: Season, detail: Detail) -> Vec<Piece> {
    let mut b = Builder::new(None);
    let at_origin = map::schema::Tree { p: [0.0, 0.0], ..t.clone() };
    tree::one(&mut b, &at_origin, d, season, detail);
    b.finish()
}
