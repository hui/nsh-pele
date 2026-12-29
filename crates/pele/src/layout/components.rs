use super::compound::{CEdge, CNode, Size};

#[derive(Clone, Copy)]
struct Bounds {
    left: f64,
    top: f64,
    right: f64,
    bottom: f64,
}

impl Bounds {
    fn include(&mut self, x: f64, y: f64, w: f64, h: f64) {
        self.left = self.left.min(x - w / 2.0);
        self.top = self.top.min(y - h / 2.0);
        self.right = self.right.max(x + w / 2.0);
        self.bottom = self.bottom.max(y + h / 2.0);
    }
}

fn root(parent: &mut [usize], mut i: usize) -> usize {
    while parent[i] != i {
        parent[i] = parent[parent[i]];
        i = parent[i];
    }
    i
}

/// Moves disconnected parts into rows without changing the layout inside a part. Returns the new
/// size, or `None` when that would save no width.
pub fn wrap_components(nodes: &mut [CNode], edges: &mut [CEdge], width: f64, gap: f64) -> Option<Size> {
    let mut parent: Vec<usize> = (0..nodes.len()).collect();
    let holders = nodes.iter().enumerate().filter_map(|(i, node)| Some((i, node.parent?)));
    for (a, b) in holders.chain(edges.iter().map(|e| (e.src, e.dst))) {
        let (a, b) = (root(&mut parent, a), root(&mut parent, b));
        parent[a] = b;
    }

    // Parts are numbered in the order of their first nodes.
    let mut part_of_root = vec![None; nodes.len()];
    let mut parts: Vec<Bounds> = Vec::new();
    let mut part_of = Vec::with_capacity(nodes.len());
    for (i, c) in nodes.iter().enumerate() {
        let part = *part_of_root[root(&mut parent, i)].get_or_insert_with(|| {
            parts.push(Bounds { left: f64::INFINITY, top: f64::INFINITY, right: f64::NEG_INFINITY, bottom: f64::NEG_INFINITY });
            parts.len() - 1
        });
        part_of.push(part);
        parts[part].include(c.x, c.y, c.w, c.h);
    }
    if parts.len() < 2 {
        return None;
    }
    for e in edges.iter() {
        let part = &mut parts[part_of[e.src]];
        for &[x, y, _] in &e.route {
            part.include(x, y, 0.0, 0.0);
        }
        if e.label_w > 0.0 {
            part.include(e.label_x, e.label_y, e.label_w, e.label_h);
        }
    }

    let (mut x, mut y, mut row_height, mut right) = (0.0, 0.0, 0.0f64, 0.0f64);
    let mut shifts = Vec::with_capacity(parts.len());
    for part in &parts {
        let w = part.right - part.left;
        if x > 0.0 && x + w > width {
            y += row_height + gap;
            x = 0.0;
            row_height = 0.0;
        }
        shifts.push((x - part.left, y - part.top));
        right = right.max(x + w);
        row_height = row_height.max(part.bottom - part.top);
        x += w + gap;
    }
    let from = parts.iter().map(|part| part.left).fold(f64::INFINITY, f64::min);
    let to = parts.iter().map(|part| part.right).fold(f64::NEG_INFINITY, f64::max);
    if right >= to - from {
        return None;
    }
    for e in edges {
        let (ox, oy) = shifts[part_of[e.src]];
        e.shift(ox, oy);
    }
    for (c, part) in nodes.iter_mut().zip(part_of) {
        let (ox, oy) = shifts[part];
        c.shift(ox, oy);
    }
    Some(Size { width: right, height: y + row_height })
}
