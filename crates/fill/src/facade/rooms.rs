//! Windows that agree with the rooms behind them (run after fill/interior has laid the rooms): a
//! filled window whose room needs none (defs/fill/facade.toml [rooms] blank: rooms that are not
//! habitable and need no glazing) is left out, and one lighting a room the table gives a small
//! window (a bathroom's) is cut down to that size under the same head. Observed openings stay.

use super::spec::Spec;
use super::walls::{self, add, len, mul, open, sub};
use super::FILLED_BY;
use anyhow::Result;
use map::layers::Opening;
use map::ledger::Ledger;
use map::schema::{Building, Map, Pt};

pub const NAME: &str = "facade/rooms";

/// the opening's point on its wall and the unit direction into the building
fn place(b: &Building, o: &Opening, probe: f64) -> Option<(Pt, Pt, f64)> {
    let (rings, base) = match o.part {
        Some(k) => (&b.parts.get(k)?.rings, b.parts[k].base),
        None => (&b.rings, b.base),
    };
    let r = open(rings.get(o.ring)?);
    let (a, c) = (*r.get(o.edge)?, r[(o.edge + 1) % r.len()]);
    let l = len(sub(c, a));
    if l <= 0.0 {
        return None;
    }
    let u = mul(sub(c, a), 1.0 / l);
    let p = add(a, mul(u, o.along));
    let n = [-u[1], u[0]];
    // into the building: the side whose point lies inside the outline
    let inward = if walls::inside(rings, add(p, mul(n, probe))) { n } else { mul(n, -1.0) };
    Some((p, inward, base - b.base))
}

enum Act {
    Keep,
    Drop,
    Resize(f64, f64),
}

pub fn run(map: &mut Map, ledger: &mut Ledger) -> Result<()> {
    let spec = Spec::load()?;
    let rs = &spec.rooms;
    let (mut blank, mut small) = (0usize, 0usize);
    for it in &map.interiors {
        let Some(b) = map.buildings.get_mut(it.building) else { continue };
        let acts: Vec<Act> = b
            .openings
            .iter()
            .map(|o| {
                if o.kind != "window" || o.filled_by != FILLED_BY {
                    return Act::Keep;
                }
                let Some((p, inward, lift)) = place(b, o, rs.probe) else { return Act::Keep };
                let q = add(p, mul(inward, rs.probe));
                let h = lift + o.sill + o.height * 0.5;
                let lvl = it.levels.iter().find(|l| l.z <= h && h <= l.z + l.height);
                let room = lvl.and_then(|l| l.rooms.iter().find(|r| walls::inside(&r.rings, q)));
                match (lvl, room) {
                    (_, Some(r)) if rs.blank.contains(&r.kind) => Act::Drop,
                    (_, Some(r)) => match rs.small.get(&r.kind) {
                        Some(s) if s.width < o.width || s.height < o.height => Act::Resize(s.width.min(o.width), s.height.min(o.height)),
                        _ => Act::Keep,
                    },
                    // filled window on a solid narrow stub with no interior room behind it
                    (Some(l), None) if l.kind == "storey" => Act::Drop,
                    _ => Act::Keep,
                }
            })
            .collect();
        for (o, a) in b.openings.iter_mut().zip(&acts) {
            if let Act::Resize(w, h) = a {
                // the same head, a smaller sash
                o.sill += o.height - h;
                (o.width, o.height) = (*w, *h);
                small += 1;
            }
        }
        let mut k = 0;
        b.openings.retain(|_| {
            k += 1;
            let drop = matches!(acts[k - 1], Act::Drop);
            blank += usize::from(drop);
            !drop
        });
    }
    ledger.infer("filled/facade/rooms/windows_left_out", blank);
    ledger.infer("filled/facade/rooms/windows_made_small", small);
    Ok(())
}
