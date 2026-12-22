//! The pointer shapes, drawn in `assets/atlas/cursors-table-16-16.png`: one row of 16 x 16 cells,
//! left to right as `Kind` lists them. A cell with nothing drawn in it (all transparent) is not
//! used: that shape falls back to the arrow, and the arrow to the pixel art in `chrome`.
//! The hot spot of every shape is its top-left pixel (0, 0).

use std::sync::OnceLock;

use crate::gfx::{Canvas, Color};

/// Side of one cell.
pub const CELL: usize = 16;

/// The shapes, in atlas order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Arrow,
    Text,
    Hand,
    Resize,
    Busy,
    Move,
}

const COUNT: usize = 6;

/// One drawn cell: `CELL * CELL` RGBA pixels.
pub struct Cell {
    rgba: Vec<u8>,
}

impl Cell {
    /// The cell's pixel (x, y) as (r, g, b, a).
    pub fn pixel(&self, x: usize, y: usize) -> [u8; 4] {
        let i = (y * CELL + x) * 4;
        [self.rgba[i], self.rgba[i + 1], self.rgba[i + 2], self.rgba[i + 3]]
    }
}

static ATLAS: &[u8] = include_bytes!("../assets/atlas/cursors-table-16-16.png");

/// The drawn cells of an atlas picture (RGBA, `w` x `h`); an empty one is None.
fn split(rgba: &[u8], w: usize, h: usize) -> Vec<Option<Cell>> {
    (0..COUNT)
        .map(|n| {
            if h < CELL || w < (n + 1) * CELL {
                return None;
            }
            let mut px = Vec::with_capacity(CELL * CELL * 4);
            for y in 0..CELL {
                let from = (y * w + n * CELL) * 4;
                px.extend_from_slice(&rgba[from..from + CELL * 4]);
            }
            px.chunks(4).any(|p| p[3] > 0).then_some(Cell { rgba: px })
        })
        .collect()
}

fn cells() -> &'static [Option<Cell>] {
    static CELLS: OnceLock<Vec<Option<Cell>>> = OnceLock::new();
    CELLS.get_or_init(|| match crate::imgload::decode_rgba(ATLAS) {
        Ok((rgba, w, h)) => split(&rgba, w, h),
        Err(e) => {
            eprintln!("[cursors] atlas: {e}");
            Vec::new()
        }
    })
}

/// The drawn cell of `kind`, or the arrow's when that one is empty; None when neither is drawn.
pub fn cell(kind: Kind) -> Option<&'static Cell> {
    let cells = cells();
    cells.get(kind as usize).and_then(|c| c.as_ref()).or_else(|| cells.first().and_then(|c| c.as_ref()))
}

/// Draw `kind` with its hot spot at (x, y). False when no cell is drawn (draw the pixel art).
pub fn draw(c: &mut Canvas, kind: Kind, x: i32, y: i32) -> bool {
    let Some(cell) = cell(kind) else { return false };
    for row in 0..CELL {
        for col in 0..CELL {
            let [r, g, b, a] = cell.pixel(col, row);
            if a >= 128 {
                c.set_draw_color(Color::RGB(r, g, b));
                let _ = c.draw_point((x + col as i32, y + row as i32));
            }
        }
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_empty_cell_falls_back_to_the_arrow() {
        let arrow = cell(Kind::Arrow).expect("the arrow is drawn in the atlas");
        assert_eq!(arrow.pixel(0, 0)[3], 255, "the hot spot is the arrow's tip");
        let n = cells().iter().flatten().count();
        if n == 1 {
            assert!(std::ptr::eq(cell(Kind::Move).unwrap(), arrow));
        }
    }

    #[test]
    fn split_skips_transparent_cells_and_short_pictures() {
        let mut rgba = vec![0u8; 3 * CELL * CELL * 4];
        rgba[(5 * 3 * CELL + CELL + 2) * 4 + 3] = 255; // cell 1, (2, 5)
        let v = split(&rgba, 3 * CELL, CELL);
        assert!(v[0].is_none() && v[1].is_some() && v[2].is_none());
        assert_eq!(v[1].as_ref().unwrap().pixel(2, 5)[3], 255);
        assert!(v[3].is_none(), "past the picture's width");
    }
}
