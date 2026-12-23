mod beyond;
mod skyline;
pub use terrain::backdrop_ground;
pub use beyond::BackdropGround;
mod bridge;
mod kerb;
mod layers;
mod marking;
mod retaining;
mod palette;
mod rail;
mod structures;
mod surface;
mod terrain;

use anyhow::Result;
use map::schema::Map;
use render_kit::{Builder, Grid, Piece};

pub use bridge::bridge_deck_z;
pub use surface::surface_cap_z;

pub const MATERIALS: &[&str] = &["ground", "asphalt", "paving", "concrete", "sidewalk", "wall/concrete", "wall/brick", "wall/plaster", "wall/stone", "wall/metal", "wall/wood", "wall/siding", "roof/tile", "roof/slate", "roof/asphalt", "roof/metal", "roof/concrete", "roof/gravel", "glass", "frame", "trim", "sett", "gravel", "soil", "mulch", "litter", "grass", "water", "water/pool", "water/stream", "deck", "track", "curb", "marking", "rail", "sleeper", "ballast", "bridge", "foliage", "foliage/oval", "bark"];

pub fn pieces(map: &Map, ground: Option<&Grid>) -> Result<Vec<Piece>> {
    pieces_in(map, ground, false)
}

pub fn pieces_in(map: &Map, ground: Option<&Grid>, dry: bool) -> Result<Vec<Piece>> {
    let mut pal = palette::load()?;
    if dry {
        let d = std::mem::take(&mut pal.dry);
        pal.surface.extend(d);
    }
    let lay = layers::Layers::new(&pal)?;
    let banks = ground.filter(|_| map.barriers.iter().any(|b| b.kind == map::ground::RETAINING))
        .and_then(|_| map::ground::Ground::new(map));
    let graded = banks.as_ref().zip(ground).map(|(g, grid)| Grid {
        z: std::sync::Arc::from(g.terrain.z.as_slice()),
        ..grid.clone()
    });
    let ground = graded.as_ref().or(ground);
    let carved = ground.map(|g| surface::carve_streams(g, map));
    let mut b_terrain = Builder::new(carved.as_ref().or(ground).cloned());
    terrain::draw(&mut b_terrain, map, &pal)?;
    surface::draw_with_orig(&mut b_terrain, map, &pal, &lay, ground)?;
    let mut b = Builder::new(ground.cloned());
    let mut terrain = b_terrain.finish();
    if let Some(banks) = banks {
        for piece in &mut terrain {
            if !piece.material.starts_with("water") {
                retaining::split(&mut piece.mesh, &banks);
            }
        }
    }
    for piece in terrain {
        b.add(piece);
    }
    bridge::draw(&mut b, map, &lay)?;
    structures::draw(&mut b, map);
    kerb::draw(&mut b, map)?;
    let lift = marking::draw(&mut b, map, &pal, &lay)?;
    rail::draw(&mut b, map, &lay, lift)?;
    Ok(b.finish())
}
