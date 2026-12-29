use super::db::{C4Db, Elem, Element};
use super::route::{Form, HEAD, LABEL_PAD, LANE, NARROW, Rect};
use crate::js;
use crate::svg::edges::ARROW;
use crate::text::label::{Label, layout_label};
use crate::text::measurer::{TextMeasurer, style};
use crate::util::hash::HashMap;

const SHAPE_W: f64 = 216.0;
const SHAPE_MIN_H: f64 = 64.0;
const PAD_X: f64 = 14.0;
const PAD_Y: f64 = 12.0;
// Room between two columns for the label of a line across them, clear of an arrowhead on either side,
// with an arrowhead's length to spare for a word a little wider than the label room.
const GAP_X: f64 = NARROW + LABEL_PAD + 3.0 * ARROW;
const GAP_Y: f64 = 88.0;
// Room for a relation to run along the inside of a boundary.
pub const GROUP_PAD: f64 = LANE + 8.0;
const GROUP_GAP: f64 = 48.0;
// Where a boundary's heading starts, from its top-left corner.
pub const HEAD_LEFT: f64 = 16.0;
pub const HEAD_TOP: f64 = 10.0;

pub struct Node {
    pub shape: usize,
    // Type, name, technology, description.
    pub labels: [Label; 4],
    pub text_h: f64,
    pub rect: Rect,
}

pub struct Group {
    pub boundary: usize,
    kids: Vec<usize>,
    pub nodes: Vec<Node>,
    // Name, type, description.
    pub labels: Vec<Label>,
    pub head: f64,
    pub head_w: f64,
    pub head_x: f64,
    pub rect: Rect,
}

pub struct Layout {
    pub groups: Vec<Group>,
    // The boundaries that are drawn, parents before children. The first is the unnamed top level.
    pub order: Vec<usize>,
    pub boxes: HashMap<Elem, Rect>,
}

// Shape keywords Mermaid accepts in $shape, $sprite or $tags, as names of the shared shapes.
fn form_named(name: &str) -> Option<Form> {
    Some(match name.to_lowercase().as_str() {
        "person" => Form::Person,
        "box" | "rounded" | "component" => Form::Rect,
        "cylinder" | "database" | "db" => Form::Cyl,
        "queue" | "pipe" => Form::HCyl,
        _ => return None,
    })
}

fn form_of(shape: &Element) -> Form {
    let explicit = form_named(shape.shape.as_deref().unwrap_or_default()).or_else(|| form_named(shape.sprite.as_deref().unwrap_or_default()));
    if let Some(form) = explicit {
        return form;
    }
    if let Some(tags) = shape.tags.as_deref().filter(|t| !t.is_empty())
        && let Some(form) = tags.split(',').find_map(|tag| form_named(js::trim(tag)))
    {
        return form;
    }
    let kind = &shape.kind;
    if kind.ends_with("person") {
        Form::Person
    } else if kind.ends_with("_db") {
        Form::Cyl
    } else if kind.ends_with("_queue") {
        Form::HCyl
    } else {
        Form::Rect
    }
}

fn measure(db: &C4Db, at: usize, id: usize, measurer: &dyn TextMeasurer, size: f64, small: f64, width: f64) -> Node {
    let shape = &db.shapes[at];
    let form = form_of(shape);
    let cap_w = if form == Form::HCyl { 36.0 } else { 0.0 };
    let cap_h = match form {
        Form::Person => HEAD,
        Form::Cyl => 24.0,
        _ => 0.0,
    };
    let inner = width - 2.0 * PAD_X - cap_w;
    let techn = shape.techn.as_deref().filter(|t| !t.is_empty()).map(|t| text!("[{t}]")).unwrap_or_default();
    let labels = [
        layout_label(&text!("«{}»", shape.kind.replace('_', " ")), false, measurer, small - 1.0, inner, 0),
        layout_label(&shape.label, false, measurer, size, inner, style::BOLD),
        layout_label(&techn, false, measurer, small, inner, 0),
        layout_label(shape.descr.as_deref().unwrap_or_default(), false, measurer, small, inner, 0),
    ];
    let mut tw: f64 = 0.0;
    let mut text_h = if labels[3].height > 0.0 { 4.0 } else { 0.0 };
    for label in &labels {
        tw = js::max(tw, label.width);
        text_h += label.height;
    }
    let rect = Rect {
        id,
        x: 0.0,
        y: 0.0,
        w: js::max(width, tw + 2.0 * PAD_X + cap_w),
        h: js::max(SHAPE_MIN_H, text_h + 2.0 * PAD_Y + cap_h),
        form,
    };
    Node { shape: at, labels, text_h, rect }
}

// Places boxes left to right in rows of `per_row`, from (0, 0), and returns the width and height the rows take.
// Shapes are stretched to the height of their row; boundaries keep their own.
fn rows(boxes: &mut [Rect], per_row: f64, gap_x: f64, gap_y: f64, stretch: bool) -> (f64, f64) {
    let mut width: f64 = 0.0;
    let mut y = 0.0;
    let mut from = 0usize;
    while from < boxes.len() {
        let to = js::min(boxes.len() as f64, from as f64 + per_row) as usize;
        let mut x = 0.0;
        let mut row_h: f64 = 0.0;
        for b in &boxes[from..to] {
            row_h = js::max(row_h, b.h);
        }
        for b in &mut boxes[from..to] {
            b.x = x;
            b.y = y;
            if stretch {
                b.h = row_h;
            }
            x += b.w + gap_x;
        }
        width = js::max(width, x - gap_x);
        y += row_h + gap_y;
        from = to;
    }
    (width, if boxes.is_empty() { 0.0 } else { y - gap_y })
}

/// Mermaid's grid: in each boundary, its shapes in rows of c4ShapeInRow, then the boundaries inside it
/// in rows of c4BoundaryInRow, each sized around its own content.
pub fn layout_c4(db: &C4Db, measurer: &dyn TextMeasurer, size: f64, small: f64, room: Option<f64>, gap: f64) -> Layout {
    let group_pad = if room.is_none() { GROUP_PAD } else { 12.0 };
    let mut groups: Vec<Group> = Vec::with_capacity(db.boundaries.len());
    for (at, boundary) in db.boundaries.iter().enumerate() {
        let label_room = room.map_or(4000.0, |room| js::max(80.0, room - 2.0 * HEAD_LEFT - 2.0 * GROUP_PAD * 2.0));
        let labels = if boundary.parent.is_some() {
            let kind = boundary.type_.as_deref().filter(|t| !t.is_empty()).map(|t| text!("[{t}]")).unwrap_or_default();
            vec![
                layout_label(&boundary.label, false, measurer, size, label_room, style::BOLD),
                layout_label(&kind, false, measurer, small, label_room, 0),
                layout_label(boundary.descr.as_deref().unwrap_or_default(), false, measurer, small, label_room, 0),
            ]
        } else {
            Vec::new()
        };
        let mut head = 0.0;
        let mut head_w: f64 = 0.0;
        for label in &labels {
            head += label.height;
            head_w = js::max(head_w, label.width);
        }
        groups.push(Group {
            boundary: at,
            kids: Vec::new(),
            nodes: Vec::new(),
            labels,
            head: if head > 0.0 { head + HEAD_TOP + 6.0 + LANE } else { group_pad },
            head_w,
            head_x: HEAD_LEFT,
            rect: Rect { id: at, x: 0.0, y: 0.0, w: 0.0, h: 0.0, form: Form::Rect },
        });
    }
    for (at, boundary) in db.boundaries.iter().enumerate() {
        if let Some(parent) = boundary.parent {
            groups[parent].kids.push(at);
        }
    }
    // A boundary that ends up inside itself is not reachable from the top, as in Mermaid.
    let mut order = vec![0];
    let mut depths = vec![None; groups.len()];
    depths[0] = Some(0usize);
    let mut i = 0;
    while i < order.len() {
        let group = order[i];
        for kid in groups[group].kids.clone() {
            depths[kid] = depths[group].map(|d| d + 1);
            order.push(kid);
        }
        i += 1;
    }
    for (at, shape) in db.shapes.iter().enumerate() {
        let Some(parent) = shape.parent else { continue };
        let depth = depths[parent].unwrap_or(0) as f64;
        let node_width = room.map_or(SHAPE_W, |room| js::max(100.0, js::min(SHAPE_W, room - 2.0 * depth * group_pad - 32.0)));
        let node = measure(db, at, db.boundaries.len() + at, measurer, size, small, node_width);
        groups[parent].nodes.push(node);
    }

    let per_row = js::max(1.0, db.shape_in_row);
    let groups_per_row = js::max(1.0, db.boundary_in_row);
    let mut kids_top = vec![0.0; groups.len()];
    for &g in order.iter().rev() {
        let gap_x = if room.is_none() { GAP_X } else { gap };
        let count = |boxes: &[Rect], limit: f64, gap: f64| -> f64 {
            let Some(room) = room else { return limit };
            let mut widest: f64 = 1.0;
            for b in boxes {
                widest = js::max(widest, b.w);
            }
            js::max(1.0, js::min(limit, ((room + gap - 2.0 * group_pad) / (widest + gap)).floor()))
        };
        let mut node_rects: Vec<Rect> = groups[g].nodes.iter().map(|n| n.rect).collect();
        let per = count(&node_rects, per_row, gap_x);
        let (grid_w, grid_h) = rows(&mut node_rects, per, gap_x, GAP_Y, true);
        for (node, rect) in groups[g].nodes.iter_mut().zip(node_rects) {
            node.rect = rect;
        }
        let mut kid_rects: Vec<Rect> = groups[g].kids.iter().map(|&k| groups[k].rect).collect();
        let per = count(&kid_rects, groups_per_row, GROUP_GAP);
        let (kids_w, kids_h) = rows(&mut kid_rects, per, GROUP_GAP, GROUP_GAP, false);
        for (k, rect) in groups[g].kids.clone().into_iter().zip(kid_rects) {
            groups[k].rect = rect;
        }
        let between = if grid_h > 0.0 && kids_h > 0.0 { GROUP_GAP } else { 0.0 };
        let frame = if g == 0 { 0.0 } else { group_pad };
        kids_top[g] = grid_h + between;
        let group = &mut groups[g];
        group.rect.w = js::max(js::max(grid_w, kids_w), group.head_w + 2.0 * HEAD_LEFT - 2.0 * frame) + 2.0 * frame;
        group.rect.h = (if frame != 0.0 { group.head } else { frame }) + grid_h + between + kids_h + frame;
    }

    let mut boxes = HashMap::default();
    for &g in &order {
        let root = g == 0;
        let left = groups[g].rect.x + if root { 0.0 } else { group_pad };
        let top = groups[g].rect.y + if root { 0.0 } else { groups[g].head };
        for node in &mut groups[g].nodes {
            node.rect.x += left;
            node.rect.y += top;
            boxes.insert(Elem::Shape(node.shape), node.rect);
        }
        for k in groups[g].kids.clone() {
            groups[k].rect.x += left;
            groups[k].rect.y += top + kids_top[g];
        }
        if !root {
            boxes.insert(Elem::Boundary(groups[g].boundary), groups[g].rect);
        }
    }
    Layout { groups, order, boxes }
}
