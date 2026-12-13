//! Street surfaces: carriageway, verge and sidewalk from the street zones; curbs along the
//! carriageway where the street class is curbed, lowered where drives and crossings meet it. A
//! verge is planted unless the imagery shows it paved: each piece (a block side between
//! junctions) takes the surface most of its visible cells show (cells under a crown do not vote).

use crate::core::gx::{self, P};
use crate::core::map::Curb;
use crate::core::world::World;
use anyhow::Result;
use geo::Intersects;

use serde::Deserialize;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Def {
    carriage: String,
    carriage_by_surface: Vec<(String, String)>,
    verge: String,
    /// a verge the imagery shows paved: its surface, and the cover classes that are paving and
    /// that are open ground
    verge_paved: String,
    paved_cover: String,
    open_cover: String,
    sidewalk: String,
    /// curb pieces shorter than this are dropped
    min_curb: f64,
    /// a curb point is attributed to the nearest edge within this distance
    curb_reach: f64,
    /// a curb segment this close to a cut is lowered
    cut_reach: f64,
}

pub fn run(w: &mut World) -> Result<()> {
    let d: Def = w.def("street_surface")?;
    let carriage = w.net.carriage.clone();
    let verge = gx::clean(gx::minus(&w.net.kerbside, &carriage));
    let walk = gx::clean(gx::minus(&w.net.outer, &w.net.kerbside));
    // a street stating its surface has its own carriageway drawn in it (junctions keep `carriage`)
    let mut by_kind: std::collections::BTreeMap<String, Vec<geo::MultiPolygon>> = Default::default();
    let mut unread: std::collections::BTreeSet<String> = Default::default();
    for e in &w.net.edges {
        let stated = w.map.streets.get(e.street).map(|s| s.surface.clone()).unwrap_or_default();
        if stated.is_empty() {
            continue;
        }
        match d.carriage_by_surface.iter().find(|(p, _)| crate::core::claims::matches(Some(&stated), p)) {
            Some((_, k)) if *k != d.carriage => by_kind.entry(k.clone()).or_default().push(gx::inter(&gx::strip(&e.pts, e.hw[0], e.hw[1]), &carriage)),
            Some(_) => {}
            None => {
                unread.insert(stated);
            }
        }
    }
    if !unread.is_empty() {
        w.ledger.gap("street surfaces no pattern names (street_surface.carriage_by_surface)", format!("{unread:?}"));
    }
    let mut rest = carriage.clone();
    for (k, parts) in by_kind {
        let m = gx::union_all(&parts);
        w.ledger.observe(&format!("carriageway drawn as its stated surface: {k}"), parts.len());
        rest = gx::minus(&rest, &m);
        w.surface(&k, &m, None, false, "street");
    }
    w.surface(&d.carriage, &rest, None, false, "street");
    let (mut planted, mut paved) = (vec![], vec![]);
    for part in verge.0 {
        let part = geo::MultiPolygon::new(vec![part]);
        let seen = w.cover.as_ref().map(|c| c.shares(&part).0).unwrap_or_default();
        let share = |pat: &str| seen.iter().filter(|(k, _)| crate::core::claims::matches(Some(k), pat)).map(|(_, v)| v).sum::<f64>();
        if share(&d.paved_cover) > share(&d.open_cover) {
            paved.push(part);
        } else {
            planted.push(part);
        }
    }
    w.ledger.observe("verge pieces the imagery shows paved", paved.len());
    w.surface(&d.verge, &gx::union_all(&planted), None, false, "street");
    w.surface(&d.verge_paved, &gx::union_all(&paved), None, false, "street");
    w.surface(&d.sidewalk, &walk, None, false, "street");
    // curbs: carriageway boundary pieces whose nearest edge is of a curbed class
    let mut idx = gx::SegIndex::new();
    for (ei, e) in w.net.edges.iter().enumerate() {
        idx.add_line(&e.pts, ei);
    }
    let mut curbs = vec![];
    let cuts: Vec<geo::MultiPolygon> = w.cuts.iter().map(|c| geo::Buffer::buffer(c, d.cut_reach)).collect();
    let clip = gx::inter(&carriage, &w.bounds);
    for p in &clip.0 {
        for ring in std::iter::once(p.exterior()).chain(p.interiors()) {
            let pts: Vec<P> = ring.0.clone();
            let mut cur: Vec<P> = vec![];
            let mut cur_low = false;
            let flush = |cur: &mut Vec<P>, low: bool, curbs: &mut Vec<Curb>| {
                if cur.len() >= 2 && gx::length(cur) >= d.min_curb {
                    curbs.push(Curb { line: gx::line_of(cur), height: w.map.meta.curb_height, lowered: low });
                }
                cur.clear();
            };
            for s in pts.windows(2) {
                let m = gx::lerp(s[0], s[1], 0.5);
                // the map edge is not a curb
                let on_edge = (m.x.abs() - w.half).abs() < gx::gd().eps_len.sqrt() || (m.y.abs() - w.half).abs() < gx::gd().eps_len.sqrt();
                let curbed = !on_edge && idx.near(m, d.curb_reach).is_some_and(|(_, _, ei)| w.net.edges[ei].curbed);
                let low = curbed && cuts.iter().any(|c| c.intersects(&geo::Point(m)));
                if curbed && (cur.is_empty() || low == cur_low) {
                    if cur.is_empty() {
                        cur.push(s[0]);
                        cur_low = low;
                    }
                    cur.push(s[1]);
                } else if curbed {
                    flush(&mut cur, cur_low, &mut curbs);
                    cur.push(s[0]);
                    cur.push(s[1]);
                    cur_low = low;
                } else {
                    flush(&mut cur, cur_low, &mut curbs);
                }
            }
            flush(&mut cur, cur_low, &mut curbs);
        }
    }
    w.ledger.observe("curb pieces along curbed streets", curbs.len());
    w.map.curbs = curbs;
    Ok(())
}
