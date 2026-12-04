use area::grid::SpatialGrid;
use super::{bbox, dist_to_way, surface, AreaKind, MapData, Vec2, WATER_RISE};

const GRID_CELL_M: f32 = 4.0;
const LAKE_BIT: u32 = 1 << 31;

#[derive(Debug)]
pub struct ObstacleGrid {
    grid: SpatialGrid<u32>,
    buildings: usize,
    areas: usize,
    other_counts: [usize; 13],
    surf: surface::SurfaceGrid,
    solids: std::sync::OnceLock<surface::SolidGrid>,
}

impl ObstacleGrid {
    fn build(map: &MapData) -> ObstacleGrid {
        let mut grid = SpatialGrid::from_size(map.width, map.height, GRID_CELL_M);
        let mut add = |id: u32, poly: &[Vec2]| {
            if !poly.is_empty() {
                let (lo, hi) = bbox(poly);
                grid.insert_rect(lo, hi, id);
            }
        };
        for (i, b) in map.buildings.iter().enumerate() {
            add(i as u32, &b.footprint);
        }
        for (i, a) in map.areas.iter().enumerate() {
            if a.kind == AreaKind::Water {
                add(LAKE_BIT | i as u32, &a.polygon);
            }
        }
        ObstacleGrid {
            grid,
            buildings: map.buildings.len(),
            areas: map.areas.len(),
            other_counts: Self::counts(map),
            surf: surface::SurfaceGrid::build(map, GRID_CELL_M),
            solids: Default::default(),
        }
    }

    fn counts(map: &MapData) -> [usize; 13] {
        [
            map.roads.len(),
            map.paths.len(),
            map.alleys.len(),
            map.railways.len(),
            map.fences.len(),
            map.props.len(),
            map.yard_objects.len(),
            map.things.len(),
            map.crossings.len(),
            map.walls.len(),
            map.drain_nodes.len(),
            map.drain_pipes.len(),
            map.underpasses.len(),
        ]
    }

    fn matches(&self, map: &MapData) -> bool {
        self.buildings == map.buildings.len() && self.areas == map.areas.len() && self.other_counts == Self::counts(map)
    }

    fn blocked(&self, map: &MapData, p: Vec2) -> bool {
        self.grid.cells[self.grid.bounds.slot(p)].iter().any(|&id| {
            if id & LAKE_BIT != 0 {
                map.areas[(id & !LAKE_BIT) as usize].contains(p) && !map.on_bridge(p) && !map.underpass_footprint(p)
            } else {
                map.buildings[id as usize].contains(p)
            }
        })
    }
}

#[derive(Clone, Debug, Default)]
pub struct ObstacleIndex(Option<std::sync::Arc<ObstacleGrid>>);

impl ObstacleIndex {
    pub(super) fn surface_grid(&self, map: &MapData) -> Option<&surface::SurfaceGrid> {
        self.0.as_ref().filter(|g| g.matches(map)).map(|g| &g.surf)
    }

    pub(super) fn solid_grid(&self, map: &MapData) -> Option<&surface::SolidGrid> {
        self.0.as_ref().filter(|g| g.matches(map)).map(|g| g.solids.get_or_init(|| surface::SolidGrid::build(map)))
    }
}

impl PartialEq for ObstacleIndex {
    fn eq(&self, _: &ObstacleIndex) -> bool {
        true
    }
}

impl MapData {
    pub fn in_bounds(&self, p: Vec2) -> bool {
        p.x >= 0.0 && p.y >= 0.0 && p.x <= self.width && p.y <= self.height
    }

    pub fn is_blocked(&self, p: Vec2) -> bool {
        if !self.in_bounds(p) {
            return true;
        }
        if let Some(grid) = self.index.0.as_ref().filter(|g| g.matches(self)) {
            return grid.blocked(self, p);
        }
        self.is_blocked_scan(p)
    }

    pub fn is_blocked_scan(&self, p: Vec2) -> bool {
        !self.in_bounds(p)
            || self.buildings.iter().any(|b| b.contains(p))
            || self.areas.iter().any(|a| a.kind == AreaKind::Water && a.contains(p)) && !self.on_bridge(p) && !self.underpass_footprint(p)
    }

    pub fn water_at(&self, p: Vec2) -> Option<f32> {
        let a = self.areas.iter().find(|a| a.kind == AreaKind::Water && a.contains(p))?;
        (!self.on_bridge(p) && !self.underpass_footprint(p) && !self.is_pool(&a.polygon)).then(|| self.water_level(&a.polygon, p) + WATER_RISE)
    }

    pub fn on_bridge(&self, p: Vec2) -> bool {
        self.paths.iter().chain(&self.roads).chain(&self.alleys).any(|w| w.is_bridge() && dist_to_way(p, w) <= w.width * 0.5)
    }

    pub fn index_ready(&self) -> bool {
        self.index.0.as_ref().is_some_and(|g| g.matches(self))
    }

    pub fn build_index(&mut self) {
        self.index = ObstacleIndex(Some(std::sync::Arc::new(ObstacleGrid::build(self))));
    }
}
