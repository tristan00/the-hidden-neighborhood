//! The starting kingdoms. Road wards (the default): the ground between the carriageways of
//! through roads, each road cell given to the nearest ward, the smallest wards merged into the
//! neighbour they share most border with until there is one kingdom per `ha_per_kingdom`; a ward is
//! named after the street that bounds it longest, and seated at a sett, else a nursery of its least
//! common species. Neighbourhoods (the other method): farthest-point seeds and k-means rounds over
//! the animals' core dens, each cell to its nearest centre.

use super::{KingdomDef, WildlifeDef, M2_PER_HA};
use crate::grid::raster::cells_in;
use crate::grid::Grid;
use crate::Ctx;
use anyhow::{bail, Result};
use map::game::Kingdom;
use map::grid::Mask;
use map::gx;
use std::collections::{BTreeMap, VecDeque};

/// ward id per cell (u32::MAX: none), and the street index of each carriageway cell of a ward road
fn wards(map: &map::schema::Map, g: &Grid, d: &KingdomDef) -> (Vec<u32>, Vec<Option<usize>>) {
    let f = &g.f;
    let mut street: Vec<Option<usize>> = vec![None; f.len()];
    for (si, s) in map.streets.iter().enumerate() {
        if !d.ward_roads.contains(&s.class) || s.half[0] + s.half[1] <= 0.0 {
            continue;
        }
        let line: Vec<gx::P> = s.line.iter().map(|p| gx::P { x: p[0], y: p[1] }).collect();
        cells_in(f, &gx::rings_of(&gx::strip(&line, s.half[0], s.half[1])), |k| street[k] = Some(si));
    }
    let mut ward = vec![u32::MAX; f.len()];
    let min_cells = (d.min_ward_m2 / (f.cell * f.cell)).ceil() as usize;
    let mut next = 0u32;
    for st in 0..f.len() {
        if ward[st] != u32::MAX || street[st].is_some() {
            continue;
        }
        let mut part = vec![st];
        ward[st] = next;
        let mut i = 0;
        while i < part.len() {
            let (x, y) = f.ij(part[i]);
            for (dx, dy) in [(1, 0), (-1, 0), (0, 1), (0, -1)] {
                if let Some(m) = f.k(x + dx, y + dy) {
                    if ward[m] == u32::MAX && street[m].is_none() {
                        ward[m] = next;
                        part.push(m);
                    }
                }
            }
            i += 1;
        }
        if part.len() < min_cells {
            for k in part {
                ward[k] = u32::MAX - 1;
            }
        } else {
            next += 1;
        }
    }
    for w in ward.iter_mut() {
        if *w == u32::MAX - 1 {
            *w = u32::MAX;
        }
    }
    // every other cell (roads, islands) goes to the nearest ward, breadth first
    let mut q: VecDeque<usize> = (0..f.len()).filter(|k| ward[*k] != u32::MAX).collect();
    while let Some(k) = q.pop_front() {
        let (x, y) = f.ij(k);
        for (dx, dy) in [(1, 0), (-1, 0), (0, 1), (0, -1)] {
            if let Some(m) = f.k(x + dx, y + dy) {
                if ward[m] == u32::MAX {
                    ward[m] = ward[k];
                    q.push_back(m);
                }
            }
        }
    }
    (ward, street)
}

/// merge the smallest ward into the neighbour it shares the longest border with, until `target`
fn merge(ward: &mut [u32], g: &Grid, target: usize) {
    let mut size: BTreeMap<u32, usize> = BTreeMap::new();
    let mut adj: BTreeMap<u32, BTreeMap<u32, usize>> = BTreeMap::new();
    let nx = g.f.nx;
    let ny = g.f.ny;
    for j in 0..ny {
        let row = j * nx;
        for i in 0..nx {
            let w = ward[row + i];
            if w == u32::MAX {
                continue;
            }
            *size.entry(w).or_default() += 1;
            if i + 1 < nx {
                let r = ward[row + i + 1];
                if r != w && r != u32::MAX {
                    *adj.entry(w).or_default().entry(r).or_default() += 1;
                    *adj.entry(r).or_default().entry(w).or_default() += 1;
                }
            }
            if j + 1 < ny {
                let u = ward[row + nx + i];
                if u != w && u != u32::MAX {
                    *adj.entry(w).or_default().entry(u).or_default() += 1;
                    *adj.entry(u).or_default().entry(w).or_default() += 1;
                }
            }
        }
    }
    let mut remap: BTreeMap<u32, u32> = size.keys().map(|&k| (k, k)).collect();
    while size.len() > target.max(1) {
        let Some((&small, &small_sz)) = size.iter().min_by(|a, b| a.1.cmp(b.1).then(a.0.cmp(b.0))) else { break };
        let Some(nbrs) = adj.remove(&small) else { break };
        let Some((&into, _)) = nbrs.iter().max_by(|a, b| a.1.cmp(b.1).then(b.0.cmp(a.0))) else { break };
        size.remove(&small);
        *size.entry(into).or_default() += small_sz;
        for (nbr, cnt) in nbrs {
            if let Some(m) = adj.get_mut(&nbr) {
                m.remove(&small);
                if nbr != into {
                    *m.entry(into).or_default() += cnt;
                }
            }
            if nbr != into {
                *adj.entry(into).or_default().entry(nbr).or_default() += cnt;
            }
        }
        remap.insert(small, into);
    }
    let resolve = |mut w: u32| -> u32 {
        while let Some(&p) = remap.get(&w) {
            if p == w {
                break;
            }
            w = p;
        }
        w
    };
    let final_map: BTreeMap<u32, u32> = remap.keys().map(|&k| (k, resolve(k))).collect();
    for w in ward.iter_mut() {
        if *w != u32::MAX {
            if let Some(&r) = final_map.get(w) {
                *w = r;
            }
        }
    }
}

/// k-means over points: farthest-point seeds, then rounds; each cell to its nearest centre
fn neighbourhoods(g: &Grid, pts: &[map::schema::Pt], n: usize, rounds: usize) -> Vec<u32> {
    let mut centres: Vec<map::schema::Pt> = vec![];
    if let Some(p) = pts.first() {
        centres.push(*p);
    }
    let d2 = |a: map::schema::Pt, b: map::schema::Pt| (a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2);
    while centres.len() < n.min(pts.len()) {
        let far = pts.iter().max_by(|a, b| {
            let da = centres.iter().map(|c| d2(**a, *c)).fold(f64::INFINITY, f64::min);
            let db = centres.iter().map(|c| d2(**b, *c)).fold(f64::INFINITY, f64::min);
            da.total_cmp(&db)
        });
        match far {
            Some(p) => centres.push(*p),
            None => break,
        }
    }
    for _ in 0..rounds {
        let mut sum = vec![[0.0, 0.0, 0.0]; centres.len()];
        for p in pts {
            let i = (0..centres.len()).min_by(|a, b| d2(*p, centres[*a]).total_cmp(&d2(*p, centres[*b]))).unwrap_or(0);
            sum[i] = [sum[i][0] + p[0], sum[i][1] + p[1], sum[i][2] + 1.0];
        }
        for (c, s) in centres.iter_mut().zip(&sum) {
            if s[2] > 0.0 {
                *c = [s[0] / s[2], s[1] / s[2]];
            }
        }
    }
    (0..g.f.len())
        .map(|k| {
            let p = g.f.centre(k);
            (0..centres.len()).min_by(|a, b| d2(p, centres[*a]).total_cmp(&d2(p, centres[*b]))).map(|i| i as u32).unwrap_or(u32::MAX)
        })
        .collect()
}

pub fn run(c: &mut Ctx, w: &WildlifeDef) -> Result<()> {
    if c.layer.animals.is_empty() {
        return Ok(());
    }
    let d = &w.kingdom;
    c.grid()?;
    let g = c.grid.as_ref().expect("checked above");
    let map = c.map;
    let target = ((2.0 * map.meta.half_size).powi(2) / M2_PER_HA / d.ha_per_kingdom).round().max(1.0) as usize;
    let (mut ward, street) = match d.method.as_str() {
        "road_wards" => {
            let (mut wd, st) = wards(map, g, d);
            merge(&mut wd, g, target);
            (wd, st)
        }
        "neighbourhoods" => {
            let pts: Vec<_> = c.layer.animals.iter().map(|a| c.layer.dens[a.core].p).collect();
            (neighbourhoods(g, &pts, target, d.rounds), vec![None; g.f.len()])
        }
        m => bail!("defs/game/wildlife.toml [kingdom] method {m} is not road_wards or neighbourhoods"),
    };
    // renumber in cell order, so ids follow the map, not the merge history
    let mut ids: BTreeMap<u32, usize> = BTreeMap::new();
    for w in ward.iter().filter(|w| **w != u32::MAX) {
        let n = ids.len();
        ids.entry(*w).or_insert(n);
    }
    for w in ward.iter_mut().filter(|w| **w != u32::MAX) {
        *w = ids[w] as u32;
    }
    let mut kingdoms: Vec<Kingdom> = vec![Kingdom::default(); ids.len()];
    for a in c.layer.animals.iter_mut() {
        let p = c.layer.dens[a.core].p;
        a.kingdom = g.f.at(p).map(|k| ward[k]).filter(|w| *w != u32::MAX).map(|w| w as usize);
        if let Some(k) = a.kingdom {
            kingdoms[k].members += 1;
            *kingdoms[k].makeup.entry(a.species.clone()).or_default() += 1;
        }
    }
    let mut taken: Vec<String> = vec![];
    for (ki, kg) in kingdoms.iter_mut().enumerate() {
        let cells: Vec<usize> = (0..g.f.len()).filter(|k| ward[*k] == ki as u32).collect();
        let template = Mask::empty(g.f.nx, g.f.ny, g.f.x0, g.f.y0, g.f.cell);
        kg.rings = gx::rings_of(&Mask::cells_polys(&template, &cells, d.simplify_m));
        let mut bound: BTreeMap<usize, usize> = BTreeMap::new();
        for k in &cells {
            if let Some(s) = street[*k] {
                *bound.entry(s).or_default() += 1;
            }
        }
        // named by its longest bounding street whose name no kingdom before took, else numbered
        let mut named: Vec<(&usize, &usize)> = bound.iter().filter(|(s, _)| !map.streets[**s].name.is_empty()).collect();
        named.sort_by(|a, b| b.1.cmp(a.1).then(a.0.cmp(b.0)));
        kg.name = named.iter().map(|(s, _)| map.streets[**s].name.clone()).find(|n| !taken.contains(n)).unwrap_or_else(|| format!("ward {}", ki + 1));
        taken.push(kg.name.clone());
        let mine: Vec<usize> = c.layer.dens.iter().enumerate().filter(|(_, dn)| g.f.at(dn.p).is_some_and(|k| ward[k] == ki as u32)).map(|(i, _)| i).collect();
        let rarest = kg.makeup.iter().min_by(|a, b| a.1.cmp(b.1).then(a.0.cmp(b.0))).map(|x| x.0.clone());
        kg.seat = mine.iter().copied().find(|i| c.layer.dens[*i].kind == "sett").or_else(|| mine.iter().copied().find(|i| c.layer.dens[*i].nursery && Some(&c.layer.dens[*i].species) == rarest.as_ref()));
    }
    c.layer.kingdoms = kingdoms;
    Ok(())
}
