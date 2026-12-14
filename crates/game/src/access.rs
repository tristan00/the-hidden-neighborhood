//! Who may go where: a lot is private when someone lives or works on it (it holds a building or
//! a mapped house) unless its stated use is public (`defs/game/access.toml`); streets, public lots
//! and unlotted ground are public; rail tracks off the street are closed to people. People walk
//! from public ground into a lot (to a door) but never from one private lot into another
//! (`grid::pass::Walker::may_enter`). `reach` floods a home's own lot plus public ground.

use crate::def;
use crate::grid::pass::Walker;
use anyhow::Result;
use map::schema::Map;
use serde::Deserialize;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AccessDef {
    /// words in a lot's stated use (lower case) that make it public land
    pub public_use: Vec<String>,
    /// most cells a reach flood visits before it stops (a bound on work, not on the answer for
    /// a home: the home's lot and the street in front fit well inside it)
    pub flood_cells: usize,
}

/// per lot: private (true) or public
pub fn private_lots(map: &Map) -> Result<Vec<bool>> {
    let d: AccessDef = def("access")?;
    Ok(map
        .lots
        .iter()
        .map(|l| {
            let u = l.land_use.to_lowercase();
            let public = d.public_use.iter().any(|w| u.contains(w.as_str()));
            !public && (l.house.is_some() || !l.buildings.is_empty())
        })
        .collect())
}

/// from cell `from`, the cells the walker reaches, and whether it reaches public ground (or the
/// map's edge): a home "leads out" when its door does
pub fn reach(w: &Walker, from: usize) -> Result<(Vec<usize>, bool)> {
    let d: AccessDef = def("access")?;
    let g = w.g;
    let mut seen = vec![false; g.f.len()];
    let mut stack = vec![from];
    seen[from] = true;
    let mut out = vec![];
    let mut public = false;
    let mut nb = vec![];
    while let Some(k) = stack.pop() {
        out.push(k);
        let (i, j) = g.f.ij(k);
        if g.lot[k] == 0 || !w.private.get(g.lot[k] as usize - 1).copied().unwrap_or(false) || i == 0 || j == 0 || i as usize + 1 == g.f.nx || j as usize + 1 == g.f.ny {
            public = true;
        }
        if out.len() >= d.flood_cells {
            break;
        }
        w.next(k, &mut nb);
        for (n, _, _) in &nb {
            if !seen[*n] {
                seen[*n] = true;
                stack.push(*n);
            }
        }
    }
    Ok((out, public))
}
