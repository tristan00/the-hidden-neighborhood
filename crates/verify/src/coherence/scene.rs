use super::grid::{self, Grid};
use super::Def;
use map::claims::matches;
use map::game::GameLayer;
use map::gx::{self, P};
use map::schema::{Map, Street};
use geo::{Contains, MultiPolygon};
use serde::Deserialize;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct CommonDef {
    pub cell: f64,
    pub sample: f64,
    pub carriageway_surfaces: String,
    pub walk_surfaces: String,
    pub walk_classes: String,
    pub drivable_surfaces: String,
    pub drive_through: String,
    pub water_surfaces: String,
    pub home_classes: String,
    pub garage_doors: String,
    pub touch: f64,
    pub overlap_area: f64,
    pub overlap_len: f64,
    pub stand_slack: f64,
}

pub(crate) struct Scene<'a> {
    pub map: &'a Map,
    pub game: Option<&'a GameLayer>,
    pub half: f64,
    pub strips: Vec<MultiPolygon>,
    pub street_ground: MultiPolygon,
    pub carriage: MultiPolygon,
    pub deep: MultiPolygon,
    pub outer: MultiPolygon,
    pub road_surf: MultiPolygon,
    pub decks: MultiPolygon,
    pub bpolys: Vec<MultiPolygon>,
    pub blds: MultiPolygon,
    pub lot_polys: Vec<MultiPolygon>,
    pub parents: Vec<bool>,
    pub sidewalks: Vec<(usize, usize, MultiPolygon)>,
    pub grid: Grid,
}

pub(crate) fn pts(l: &[[f64; 2]]) -> Vec<P> {
    l.iter().map(|q| P { x: q[0], y: q[1] }).collect()
}

pub(crate) fn pt(q: [f64; 2]) -> P {
    P { x: q[0], y: q[1] }
}

pub(crate) fn at(p: P) -> String {
    format!("({:.0}, {:.0})", p.x, p.y)
}

pub(crate) fn at_poly(m: &MultiPolygon) -> String {
    geo::InteriorPoint::interior_point(m).map(|q| at(q.0)).unwrap_or_default()
}

pub(crate) fn band(s: &Street, side: usize, from: f64, to: f64) -> MultiPolygon {
    let l = pts(&s.line);
    if side == 0 {
        gx::strip(&l, to, -from)
    } else {
        gx::strip(&l, -from, to)
    }
}

impl<'a> Scene<'a> {
    pub fn new(map: &'a Map, game: Option<&'a GameLayer>, d: &Def) -> Scene<'a> {
        let c = &d.common;
        let half = map.meta.half_size;
        let strips: Vec<MultiPolygon> = map.streets.iter().map(|s| gx::strip(&pts(&s.line), s.half[0], s.half[1])).collect();
        let off_bridge = |f: &dyn Fn(&Street) -> bool| gx::union_all(&map.streets.iter().zip(&strips).filter(|(s, _)| !s.bridge && !s.context && f(s)).map(|(_, m)| m.clone()).collect::<Vec<_>>());
        let street_ground = off_bridge(&|_| true);
        let carriage = off_bridge(&|s| s.lanes > 0);
        let deep = gx::union_all(&map.streets.iter().zip(&strips).filter(|(s, _)| !s.bridge && !s.context && s.lanes > 0).map(|(_, m)| geo::Buffer::buffer(m, -c.stand_slack)).collect::<Vec<_>>());
        let outer = gx::union_all(&map.streets.iter().filter(|s| !s.context).map(|s| gx::strip(&pts(&s.line), s.half[0] + s.verge[0] + s.sidewalk[0], s.half[1] + s.verge[1] + s.sidewalk[1])).collect::<Vec<_>>());
        let road_surf = gx::union_all(&map.surfaces.iter().filter(|s| matches(Some(&s.kind), &c.carriageway_surfaces) || (s.source == "street" && s.kind == "bare")).map(|s| gx::poly_of(&s.rings)).collect::<Vec<_>>());
        let decks = gx::union_all(&map.bridges.iter().map(|b| gx::poly_of(&b.rings)).collect::<Vec<_>>());
        let bpolys: Vec<MultiPolygon> = map.buildings.iter().map(|b| gx::poly_of(&b.rings)).collect();
        let blds = gx::union_all(&bpolys);
        let lot_polys: Vec<MultiPolygon> = map.lots.iter().map(|l| gx::poly_of(&l.rings)).collect();
        let mut sidewalks = vec![];
        for (i, s) in map.streets.iter().enumerate().filter(|(_, s)| !s.bridge) {
            for side in 0..2 {
                if s.sidewalk[side] > 0.0 {
                    let from = s.half[side] + s.verge[side];
                    sidewalks.push((i, side, band(s, side, from, from + s.sidewalk[side])));
                }
            }
        }
        let inner: Vec<Option<P>> = lot_polys.iter().map(|m| geo::InteriorPoint::interior_point(m).map(|q| q.0)).collect();
        let parents = (0..lot_polys.len())
            .map(|j| {
                lot_polys[j].0.iter().flat_map(|p| p.interiors()).any(|h| {
                    let hole = geo::Polygon::new(h.clone(), vec![]);
                    inner.iter().enumerate().any(|(k, q)| k != j && q.is_some_and(|q| hole.contains(&geo::Point(q))))
                })
            })
            .collect();
        let mut sc = Scene { map, game, half, strips, street_ground, carriage, deep, outer, road_surf, decks, bpolys, blds, lot_polys, parents, sidewalks, grid: Grid::new(half, c.cell) };
        sc.fill_grid(d);
        sc
    }

    pub fn inside(&self, p: P) -> bool {
        p.x.abs() <= self.half && p.y.abs() <= self.half
    }

    pub fn cut_by_edge(&self, m: &MultiPolygon) -> bool {
        let e = 1.0 / map::units::decimal_scale(gx::gd().decimals);
        m.0.iter().any(|p| p.exterior().0.iter().any(|q| q.x.abs() >= self.half - e || q.y.abs() >= self.half - e))
    }

    pub fn lots_of(&self, b: usize) -> Vec<usize> {
        self.map.lots.iter().enumerate().filter(|(_, l)| l.buildings.contains(&b)).map(|(i, _)| i).collect()
    }

    fn fill_grid(&mut self, d: &Def) {
        let c = &d.common;
        let map = self.map;
        let rings = gx::rings_of(&self.street_ground);
        self.grid.mark(&rings, grid::STREET);
        let rings = gx::rings_of(&self.carriage);
        self.grid.mark(&rings, grid::CARR);
        for (_, _, m) in &self.sidewalks {
            self.grid.mark(&gx::rings_of(m), grid::WALK | grid::SIDEWALK);
        }
        for (s, m) in map.streets.iter().zip(&self.strips) {
            if !s.bridge && matches(Some(&s.class), &c.walk_classes) {
                self.grid.mark(&gx::rings_of(m), grid::WALK);
            }
        }
        for s in &map.surfaces {
            let mut b = 0;
            for (pat, bit) in [(&c.walk_surfaces, grid::WALK), (&c.drivable_surfaces, grid::DRIVE), (&c.drive_through, grid::THROUGH), (&c.water_surfaces, grid::WATER)] {
                if matches(Some(&s.kind), pat) {
                    b |= bit;
                }
            }
            if b != 0 {
                self.grid.mark(&s.rings, b);
            }
        }
        for j in 0..map.lots.len() {
            if !map.lots[j].buildings.is_empty() && !self.parents[j] {
                let mut ks = vec![];
                self.grid.cells(&map.lots[j].rings, |k| ks.push(k));
                for k in ks {
                    self.grid.lot[k] = j as u32;
                }
            }
        }
        for (bi, b) in map.buildings.iter().enumerate() {
            let mut ks = vec![];
            self.grid.cells(&b.rings, |k| ks.push(k));
            for k in ks {
                self.grid.bits[k] |= grid::BLD;
                self.grid.bits[k] &= !grid::THROUGH;
                self.grid.bld[k] = bi as u32;
            }
        }
        for b in &map.barriers {
            let l = pts(&b.line);
            let people = self.grid.line_cells(&l, |s| !b.gates.iter().any(|g| s >= g.from && s <= g.to));
            let cars = self.grid.line_cells(&l, |s| !b.gates.iter().any(|g| g.vehicle && s >= g.from && s <= g.to));
            for k in people {
                self.grid.bits[k] |= grid::BAR;
            }
            for k in cars {
                self.grid.bits[k] |= grid::BAR_CAR;
            }
        }
    }
}
