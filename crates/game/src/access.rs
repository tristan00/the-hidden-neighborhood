use crate::def;
use crate::grid::pass::Walker;
use anyhow::Result;
use map::schema::Map;
use serde::Deserialize;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AccessDef {
    pub public_use: Vec<String>,
    pub flood_cells: usize,
}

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
