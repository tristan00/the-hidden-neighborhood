use crate::{pos, read_map};
use anyhow::Result;
use map::ledger::Ledger;
use std::path::Path;

pub fn game(args: &[String]) -> Result<()> {
    let dir = Path::new(pos(args, 1, "map directory")?);
    let m = read_map(dir)?;
    let mut ledger = Ledger::default();
    let layer = game::build(&m, &mut ledger)?;
    std::fs::write(dir.join("game.json"), serde_json::to_vec(&layer)?)?;
    std::fs::write(dir.join("game_ledger.json"), serde_json::to_vec_pretty(&ledger)?)?;
    eprintln!(
        "game layer: {} homes, {} things, {} cars, {} dens, {} animals, {} kingdoms, {} notes",
        layer.homes.len(),
        layer.things.len(),
        layer.cars.len(),
        layer.dens.len(),
        layer.animals.len(),
        layer.kingdoms.len(),
        layer.notes.len()
    );
    Ok(())
}

pub fn check(args: &[String]) -> Result<()> {
    verify::game::run(Path::new(pos(args, 1, "map directory")?))
}
