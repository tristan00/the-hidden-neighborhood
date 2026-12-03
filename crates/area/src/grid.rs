use crate::geom::Vec2;

#[derive(Clone, Debug, PartialEq)]
pub struct GridBounds {
    pub origin: Vec2,
    pub cell: f32,
    pub cols: usize,
    pub rows: usize,
}

impl GridBounds {
    pub fn new(origin: Vec2, width: f32, height: f32, cell: f32) -> Self {
        let cols = (width / cell).ceil().max(1.0) as usize;
        let rows = (height / cell).ceil().max(1.0) as usize;
        Self { origin, cell, cols, rows }
    }

    pub fn from_size(width: f32, height: f32, cell: f32) -> Self {
        Self::new(Vec2::ZERO, width, height, cell)
    }

    pub fn len(&self) -> usize {
        self.cols * self.rows
    }

    pub fn is_empty(&self) -> bool {
        self.cols == 0 || self.rows == 0
    }

    pub fn cell_of(&self, p: Vec2) -> (usize, usize) {
        let cx = (((p.x - self.origin.x) / self.cell).floor() as isize).clamp(0, self.cols as isize - 1) as usize;
        let cy = (((p.y - self.origin.y) / self.cell).floor() as isize).clamp(0, self.rows as isize - 1) as usize;
        (cx, cy)
    }

    pub fn idx(&self, cx: usize, cy: usize) -> usize {
        cy * self.cols + cx
    }

    pub fn slot(&self, p: Vec2) -> usize {
        let (cx, cy) = self.cell_of(p);
        self.idx(cx, cy)
    }

    pub fn rect_range(&self, lo: Vec2, hi: Vec2) -> (usize, usize, usize, usize) {
        let (x0, y0) = self.cell_of(lo);
        let (x1, y1) = self.cell_of(hi);
        (x0, x1, y0, y1)
    }

    pub fn for_rect(&self, lo: Vec2, hi: Vec2, mut f: impl FnMut(usize, usize, usize)) {
        let (x0, x1, y0, y1) = self.rect_range(lo, hi);
        for cy in y0..=y1 {
            let row = cy * self.cols;
            for cx in x0..=x1 {
                f(cx, cy, row + cx);
            }
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct SpatialGrid<T> {
    pub bounds: GridBounds,
    pub cells: Vec<Vec<T>>,
}

impl Default for GridBounds {
    fn default() -> Self {
        Self { origin: Vec2::ZERO, cell: 1.0, cols: 0, rows: 0 }
    }
}

impl<T: Copy> SpatialGrid<T> {
    pub fn new(origin: Vec2, width: f32, height: f32, cell: f32) -> Self {
        let bounds = GridBounds::new(origin, width, height, cell);
        let cells = vec![Vec::new(); bounds.len()];
        Self { bounds, cells }
    }

    pub fn from_size(width: f32, height: f32, cell: f32) -> Self {
        Self::new(Vec2::ZERO, width, height, cell)
    }

    pub fn is_empty(&self) -> bool {
        self.cells.is_empty()
    }

    pub fn insert_point(&mut self, p: Vec2, item: T) {
        if self.cells.is_empty() {
            return;
        }
        let i = self.bounds.slot(p);
        self.cells[i].push(item);
    }

    pub fn insert_rect(&mut self, lo: Vec2, hi: Vec2, item: T) {
        if self.cells.is_empty() {
            return;
        }
        let (x0, x1, y0, y1) = self.bounds.rect_range(lo, hi);
        for cy in y0..=y1 {
            let row = cy * self.bounds.cols;
            for cx in x0..=x1 {
                self.cells[row + cx].push(item);
            }
        }
    }

    pub fn insert_segment(&mut self, a: Vec2, b: Vec2, pad: f32, item: T) {
        let lo = Vec2::new(a.x.min(b.x) - pad, a.y.min(b.y) - pad);
        let hi = Vec2::new(a.x.max(b.x) + pad, a.y.max(b.y) + pad);
        self.insert_rect(lo, hi, item);
    }

    pub fn query_rect(&self, lo: Vec2, hi: Vec2, mut f: impl FnMut(T)) {
        if self.cells.is_empty() {
            return;
        }
        let (x0, x1, y0, y1) = self.bounds.rect_range(lo, hi);
        for cy in y0..=y1 {
            let row = cy * self.bounds.cols;
            for cx in x0..=x1 {
                for &item in &self.cells[row + cx] {
                    f(item);
                }
            }
        }
    }

    pub fn query_radius(&self, p: Vec2, r: f32, f: impl FnMut(T)) {
        self.query_rect(Vec2::new(p.x - r, p.y - r), Vec2::new(p.x + r, p.y + r), f);
    }

    pub fn query_rect_dedup(&self, lo: Vec2, hi: Vec2, mut f: impl FnMut(T))
    where
        T: PartialEq,
    {
        if self.cells.is_empty() {
            return;
        }
        let (x0, x1, y0, y1) = self.bounds.rect_range(lo, hi);
        if x0 == x1 && y0 == y1 {
            for &item in &self.cells[y0 * self.bounds.cols + x0] {
                f(item);
            }
            return;
        }
        let mut seen: Vec<T> = Vec::new();
        for cy in y0..=y1 {
            let row = cy * self.bounds.cols;
            for cx in x0..=x1 {
                for &item in &self.cells[row + cx] {
                    if !seen.contains(&item) {
                        seen.push(item);
                        f(item);
                    }
                }
            }
        }
    }
}
