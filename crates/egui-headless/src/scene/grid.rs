//! A coarse grid over the window, so "which boxes hold this point" skips a full scan.

use egui::{Pos2, Rect};

const CELL: f32 = 32.0;

pub struct Grid {
    screen: Rect,
    cols: usize,
    rows: usize,
    cells: Vec<Vec<u32>>,
}

impl Grid {
    /// Index the part of each box inside `screen`; each cell keeps indices in the order given.
    /// A box wholly outside the screen is left out, so a point outside it finds nothing.
    pub fn new(screen: Rect, boxes: impl Iterator<Item = Rect>) -> Self {
        let cols = (screen.width() / CELL).ceil().max(1.0) as usize;
        let rows = (screen.height() / CELL).ceil().max(1.0) as usize;
        let mut grid = Self {
            screen,
            cols,
            rows,
            cells: vec![Vec::new(); cols * rows],
        };
        for (i, r) in boxes.enumerate() {
            grid.insert(i as u32, r.intersect(screen));
        }
        grid
    }

    fn insert(&mut self, index: u32, r: Rect) {
        if r.is_negative() {
            return;
        }
        let (c0, r0) = self.cell_of(r.min);
        let (c1, r1) = self.cell_of(r.max);
        for row in r0..=r1 {
            for col in c0..=c1 {
                self.cells[row * self.cols + col].push(index);
            }
        }
    }

    fn cell_of(&self, p: Pos2) -> (usize, usize) {
        let col = ((p.x - self.screen.min.x) / CELL)
            .floor()
            .clamp(0.0, (self.cols - 1) as f32) as usize;
        let row = ((p.y - self.screen.min.y) / CELL)
            .floor()
            .clamp(0.0, (self.rows - 1) as f32) as usize;
        (col, row)
    }

    /// Indices of boxes that may hold `p`, in the order given; the caller checks each.
    pub fn near(&self, p: Pos2) -> &[u32] {
        if !self.screen.contains(p) {
            return &[];
        }
        let (col, row) = self.cell_of(p);
        &self.cells[row * self.cols + col]
    }

    /// Indices of boxes that may meet `r`; a box spanning several cells comes once a cell.
    pub fn over(&self, r: Rect) -> impl Iterator<Item = usize> + '_ {
        let r = r.intersect(self.screen);
        let empty = r.is_negative();
        let (c0, r0) = self.cell_of(r.min);
        let (c1, r1) = self.cell_of(r.max);
        (r0..=r1).filter(move |_| !empty).flat_map(move |row| {
            (c0..=c1).flat_map(move |col| {
                self.cells[row * self.cols + col]
                    .iter()
                    .map(|i| *i as usize)
            })
        })
    }
}
