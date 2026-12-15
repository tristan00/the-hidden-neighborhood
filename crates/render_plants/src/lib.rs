mod litter;
mod shrub;
mod tree;

pub use tree::{Def as TreeDef, Detail, Season};

use anyhow::Result;
use map::schema::Map;
use render_kit::{Builder, Grid, Piece};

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

pub const MATERIALS: &[&str] = &["bark", "foliage", "foliage/oval", "foliage/lobed", "foliage/heart", "foliage/palmate", "foliage/wedge", "foliage/needle"];

pub fn pieces(map: &Map, ground: Option<&Grid>) -> Result<Vec<Piece>> {
    pieces_in_season(map, ground, Season::SUMMER)
}

pub fn pieces_in_season(map: &Map, ground: Option<&Grid>, season: Season) -> Result<Vec<Piece>> {
    let mut b = Builder::new(ground.cloned());
    tree::draw(&mut b, map, season)?;
    shrubs(&mut b, map, season)?;
    litter::draw(&mut b, map, season)?;
    Ok(b.finish())
}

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

pub fn tree_pieces(d: &TreeDef, t: &map::schema::Tree, season: Season, detail: Detail) -> Vec<Piece> {
    let mut b = Builder::new(None);
    let at_origin = map::schema::Tree { p: [0.0, 0.0], ..t.clone() };
    tree::one(&mut b, &at_origin, d, season, detail);
    b.finish()
}
