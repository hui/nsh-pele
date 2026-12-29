use crate::error::{PeleError, Result};
use crate::js;

#[derive(Default)]
pub struct Cell {
    /// Indexes of the children, which come after their parent.
    pub children: Vec<usize>,
    /// Grid width of this container: a positive count, or -1 to put every child on one row.
    pub columns: f64,
    pub span: f64,
    pub space: bool,
    /// Height reserved above a container's grid for its title.
    pub head: f64,
    /// Size the content needs. Set by the caller for leaves, computed here for containers.
    pub nw: f64,
    pub nh: f64,
    // Placement: grid position, then center and size in pixels.
    pub col: usize,
    pub row: usize,
    pub cols: usize,
    pub heights: Vec<f64>,
    /// Extra space after each row or column.
    pub row_gaps: Vec<f64>,
    pub col_gaps: Vec<f64>,
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
}

const MAX_SPAN: f64 = 1000.0;

fn block_position(columns: f64, position: f64) -> Result<(f64, f64)> {
    if columns == 0.0 || columns.fract() != 0.0 {
        return Err(PeleError::semantic("Columns must be an integer !== 0."));
    }
    if columns < 0.0 {
        return Ok((position, 0.0));
    }
    Ok((position % columns, (position / columns).floor()))
}

fn total(gaps: &[f64]) -> f64 {
    gaps.iter().sum()
}

// Puts each child in its grid cell and sizes the container. Every column is as wide as the widest
// block needs. Every row that holds a plain block is as tall as the tallest block in the container,
// as in Mermaid; a row of nothing but containers is only as tall as they need.
fn measure(cells: &mut [Cell], at: usize, gap: f64, inset: f64) -> Result<()> {
    let columns = cells[at].columns;
    let mut heights: Vec<f64> = Vec::new();
    let mut position = 0.0;
    let mut cols = 0.0;
    let mut cw = 0.0;
    let mut tallest = 0.0;
    for k in 0..cells[at].children.len() {
        let c = cells[at].children[k];
        let child = &mut cells[c];
        let (px, py) = block_position(columns, position)?;
        // Mermaid lets a block wider than the rest of its row stick out of the grid. Here it stops at the last column.
        let mut span = if child.span >= 1.0 { js::min(child.span, MAX_SPAN) } else { 1.0 };
        if columns > 0.0 && span > columns - px {
            span = columns - px;
        }
        child.span = span;
        child.col = px as usize;
        child.row = py as usize;
        position += span;
        if px + span > cols {
            cols = px + span;
        }
        let row = py as usize;
        if row >= heights.len() {
            heights.resize(row + 1, 0.0);
        }
        if child.children.is_empty() {
            heights[row] = -1.0;
        } else if heights[row] >= 0.0 && child.nh > heights[row] {
            heights[row] = child.nh;
        }
        if child.space {
            continue;
        }
        let width = (child.nw - gap * (span - 1.0)) / span;
        if width > cw {
            cw = width;
        }
        if child.nh > tallest {
            tallest = child.nh;
        }
    }
    let cell = &mut cells[at];
    let mut height = (heights.len() as f64 - 1.0) * gap + total(&cell.row_gaps);
    for h in &mut heights {
        if *h < 0.0 {
            *h = tallest;
        }
        height += *h;
    }
    cell.cols = cols as usize;
    cell.heights = heights;
    cell.nw = js::max(cell.nw, cols * cw + (cols - 1.0) * gap + total(&cell.col_gaps) + 2.0 * inset);
    cell.nh = height + 2.0 * inset + cell.head;
    Ok(())
}

// Gives each child its cell, sharing out any room the container has beyond what it needs.
fn arrange(cells: &mut [Cell], at: usize, gap: f64, inset: f64) {
    let cell = &cells[at];
    let cols = cell.cols as f64;
    let rows = cell.heights.len() as f64;
    let cw = (cell.w - 2.0 * inset - (cols - 1.0) * gap - total(&cell.col_gaps)) / cols;
    let room = cell.h - 2.0 * inset - cell.head - (rows - 1.0) * gap - total(&cell.row_gaps);
    let mut offsets = Vec::new();
    if !cell.col_gaps.is_empty() {
        let mut sum = 0.0;
        for col in 0..cell.cols {
            offsets.push(sum);
            sum += cell.col_gaps.get(col).copied().unwrap_or(0.0);
        }
    }
    let needed: f64 = cell.heights.iter().sum();
    let scale = if needed > 0.0 { room / needed } else { 0.0 };
    let share = if needed > 0.0 { 0.0 } else { room / rows };
    let left = cell.x - cell.w / 2.0 + inset;
    let mut top = cell.y - cell.h / 2.0 + inset + cell.head;
    let heights = cell.heights.clone();
    let row_gaps = cell.row_gaps.clone();
    let mut row = 0;
    for k in 0..cells[at].children.len() {
        let c = cells[at].children[k];
        let child = &mut cells[c];
        while row < child.row {
            top += heights[row] * scale + share + gap + row_gaps.get(row).copied().unwrap_or(0.0);
            row += 1;
        }
        let offset = |col: usize| offsets.get(col).copied().unwrap_or(0.0);
        let before = offset(child.col);
        let last = (child.col as f64 + child.span - 1.0) as usize;
        child.w = cw * child.span + gap * (child.span - 1.0) + offset(last) - before;
        child.h = heights[row] * scale + share;
        child.x = left + child.col as f64 * (cw + gap) + before + child.w / 2.0;
        child.y = top + child.h / 2.0;
    }
}

/// Lays out a tree of cells in place, the root first and every child after its parent. The root
/// has no border, so its grid starts at the origin.
pub fn layout(cells: &mut [Cell], gap: f64) -> Result<(f64, f64)> {
    for i in (0..cells.len()).rev() {
        if !cells[i].children.is_empty() {
            measure(cells, i, gap, if i == 0 { 0.0 } else { gap })?;
        }
    }
    let root = &mut cells[0];
    root.w = root.nw;
    root.h = root.nh;
    root.x = root.w / 2.0;
    root.y = root.h / 2.0;
    for i in 0..cells.len() {
        if !cells[i].children.is_empty() {
            arrange(cells, i, gap, if i == 0 { 0.0 } else { gap });
        }
    }
    Ok((cells[0].w, cells[0].h))
}
