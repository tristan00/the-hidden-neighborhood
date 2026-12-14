//! A building drawn as its mapped parts (its own outline is not drawn): each part through the same
//! wall, roof-form and window routines as a building, its walls reaching the lowest ground only when
//! it stands on the ground; each door on the ground-standing part whose wall is nearest it; no window
//! where another part stands against the wall at its height.

use crate::Defs;
use map::schema::{Building, Door};
use render_kit::plane::{inside, seg_dist};
use render_kit::{Builder, Pt};

pub fn draw(b: &mut Builder, bl: &Building, d: &Defs, foot: f64, other: &dyn Fn(Pt) -> bool) {
    let ring_dist = |p: Pt, rings: &[Vec<Pt>]| rings.iter().flat_map(|r| r.windows(2)).map(|s| seg_dist(p, s[0], s[1])).fold(f64::INFINITY, f64::min);
    let grounded = |k: usize| bl.parts[k].base <= bl.base;
    let door_of: Vec<Option<usize>> = bl.doors.iter().map(|dr| (0..bl.parts.len()).filter(|&k| grounded(k)).min_by(|&x, &y| ring_dist(dr.p, &bl.parts[x].rings).total_cmp(&ring_dist(dr.p, &bl.parts[y].rings)))).collect();
    for (k, pt) in bl.parts.iter().enumerate() {
        let doors: Vec<Door> = bl.doors.iter().zip(&door_of).filter(|(_, o)| **o == Some(k)).map(|(dr, _)| dr.clone()).collect();
        let pb = Building {
            rings: pt.rings.clone(),
            base: pt.base,
            eave: pt.eave,
            ridge: pt.ridge,
            levels: pt.levels,
            roof: pt.roof.clone(),
            roof_dir: pt.roof_dir,
            roof_material: pt.roof_material.clone(),
            roof_colour: pt.roof_colour.clone(),
            wall_material: pt.wall_material.clone(),
            wall_colour: pt.wall_colour.clone(),
            shop: bl.shop && !doors.is_empty(),
            doors,
            ..Default::default()
        };
        crate::whole(b, &pb, d, if grounded(k) { foot } else { 0.0 });
        // another part against this one's wall at a window's height (its floor below the window's
        // head, its eave above the storey's floor), or another polygon of this part
        let beside = |p: Pt, z: f64| inside(&pt.rings, p) || bl.parts.iter().enumerate().any(|(j, o)| j != k && o.base < z && o.eave > z - d.windows.head && inside(&o.rings, p));
        crate::windows::draw(b, &pb, d, &|p, z| other(p) || beside(p, z));
    }
}
