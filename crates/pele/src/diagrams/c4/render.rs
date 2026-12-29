use super::db::C4Db;
use super::layout::{HEAD_LEFT, HEAD_TOP, layout_c4};
use super::route::{Form, HEAD, LABEL_PAD, LANE, Lanes, Rect, Route, crosses, cyl_ry, queue_rx, route};
use crate::diagrams::common::fit_width::{tighten, title_room};
use crate::diagrams::common::literal_label::left_label_svg;
use crate::error::{PeleError, Result};
use crate::js;
use crate::regex;
use crate::svg::builder::{esc, esc_text, label_svg, num};
use crate::svg::edges::{ARROW, EdgePath, Fill, Over, casings_svg, edge_casing, marker, marker_trim, over_fills};
use crate::svg::ink::{ink_fill, paints};
use crate::svg::root::{Accessible, svg_document};
use crate::svg::shapes::draw_shape;
use crate::svg::theme::{ResolvedStyle, resolve_style, rounded};
use crate::text::label::layout_label;
use crate::text::measurer::style;
use crate::types::{LinkInfo, RenderOptions, Rendered};
use crate::util::url::{linked, sanitize_url};
use crate::util::hash::HashSet;

const PAIR_SHIFT: f64 = 7.0;
const NARROW_GAP: f64 = 36.0;
const WIDEN: f64 = 24.0;
const MAX_OFFSET: f64 = 2000.0;
// A label may cover this much of a shape's edge, where there is no text.
const EDGE: f64 = 8.0;
// Places along a relation to try for its label, nearest the middle first.
const SLIDE: [f64; 7] = [0.5, 0.4, 0.6, 0.3, 0.7, 0.2, 0.8];
// Above this many box comparisons, labels stay at the middle and lines are not steered around shapes.
const CARE_BUDGET: usize = 2_000_000;

fn user_style(fill: Option<&str>, stroke: Option<&str>, color: Option<&str>) -> ResolvedStyle {
    let mut declarations = Vec::new();
    if let Some(fill) = fill.filter(|f| !f.is_empty()) {
        declarations.push(text!("fill:{fill}"));
    }
    if let Some(stroke) = stroke.filter(|s| !s.is_empty()) {
        declarations.push(text!("stroke:{stroke}"));
    }
    if let Some(color) = color.filter(|c| !c.is_empty()) {
        declarations.push(text!("color:{color}"));
    }
    resolve_style(&declarations)
}

fn link(body: String, url: Option<&str>, id: &str, links: &mut Vec<LinkInfo>, options: &RenderOptions) -> String {
    let Some(url) = url.filter(|u| !u.is_empty()) else { return body };
    // Entity encoding has hidden any `#name;` in the address. Put it back, so that the check sees what a browser would.
    let url = if url.contains("\u{b6}\u{df}") {
        regex!("\u{fb02}\u{b0}\u{b0}?").replace_all(url, "#").replace("\u{b6}\u{df}", ";")
    } else {
        url.to_string()
    };
    linked(body, &sanitize_url(&url), id, links, options, "")
}

pub fn render_c4(db: &C4Db, options: &RenderOptions) -> Result<Rendered> {
    tighten(options, |tight| {
        if !tight {
            return Ok(draw(db, options, false, NARROW_GAP)?.0);
        }
        let (mut best, mut squeezed) = draw(db, options, true, NARROW_GAP)?;
        let mut gap = NARROW_GAP + WIDEN;
        while squeezed > 0 && gap <= NARROW_GAP + 3.0 * WIDEN {
            let (wider, left) = draw(db, options, true, gap)?;
            if left < squeezed {
                (best, squeezed) = (wider, left);
            }
            gap += WIDEN;
        }
        Ok(best)
    })
}

fn edge_path(r: &Route) -> EdgePath {
    EdgePath { d: r.d.clone(), sx: r.sx, sy: r.sy, sdx: r.sdx, sdy: r.sdy, ex: r.ex, ey: r.ey, edx: r.edx, edy: r.edy }
}

fn draw(db: &C4Db, options: &RenderOptions, tight: bool, gap: f64) -> Result<(Rendered, usize)> {
    let size = options.font_size.unwrap_or(16.0);
    let small = js::round(size * 0.8125);
    let measurer = options.measurer();
    let pad = options.padding.unwrap_or(8.0);
    let mut links = Vec::new();
    let room = tight.then(|| js::max(80.0, options.max_width.unwrap_or(320.0) - 2.0 * pad));
    let mut layout = layout_c4(db, &*measurer, size, small, room, gap);
    let order = layout.order.clone();
    let root = &layout.groups[0];

    let mut min_x: f64 = 0.0;
    let mut min_y: f64 = 0.0;
    let mut max_x = root.rect.w;
    let mut max_y = root.rect.h;
    let mut grow = |x0: f64, y0: f64, x1: f64, y1: f64| {
        min_x = js::min(min_x, x0);
        min_y = js::min(min_y, y0);
        max_x = js::max(max_x, x1);
        max_y = js::max(max_y, y1);
    };

    let mut ends: Vec<(Rect, Rect)> = Vec::with_capacity(db.rels.len());
    let mut pairs: HashSet<(usize, usize)> = HashSet::default();
    for rel in &db.rels {
        let find = |named: bool, alias: &str| if named { None } else { db.element(alias).and_then(|el| layout.boxes.get(&el)).copied() };
        let (Some(a), Some(b)) = (find(rel.from_named, &rel.from), find(rel.to_named, &rel.to)) else {
            return Err(PeleError::semantic(text!("C4 rel \"{}\" -> \"{}\" references an unknown shape or boundary", rel.from, rel.to)));
        };
        ends.push((a, b));
        pairs.insert((a.id, b.id));
    }

    // What a relation's label should not cover: shapes, arrowheads, boundary headings, and the labels placed before it.
    let mut nodes: Vec<Rect> = Vec::new();
    let mut taken: Vec<f64> = Vec::new();
    for &g in &order {
        for node in &layout.groups[g].nodes {
            let r = node.rect;
            nodes.push(r);
            taken.extend([r.x + EDGE, r.y + EDGE, r.x + r.w - EDGE, r.y + r.h - EDGE]);
        }
    }
    let careful = db.rels.len() * (nodes.len() + order.len() + 3 * db.rels.len()) <= CARE_BUDGET;
    let covered = |taken: &[f64], x0: f64, y0: f64, x1: f64, y1: f64| {
        let mut area = 0.0;
        for t in taken.as_chunks::<4>().0 {
            let w = js::min(x1, t[2]) - js::max(x0, t[0]);
            if w <= 0.0 {
                continue;
            }
            let h = js::min(y1, t[3]) - js::max(y0, t[1]);
            if h > 0.0 {
                area += w * h;
            }
        }
        area
    };
    let offset = |value: Option<f64>| match value.filter(|v| *v != 0.0 && !v.is_nan()) {
        Some(v) => js::max(-MAX_OFFSET, js::min(MAX_OFFSET, v)),
        None => 0.0,
    };

    // Every line is drawn before any label is placed, so that labels can keep off the arrowheads.
    let mut casings = String::new();
    let mut edges_out = String::new();
    let trim = marker_trim("arrow_point");
    let mut fills: Vec<Fill> = Vec::new();
    for &g in order.iter().skip(1) {
        let group = &layout.groups[g];
        let shape = user_style(db.boundaries[group.boundary].bg_color.as_deref(), None, None).shape;
        if paints(&shape) {
            let r = group.rect;
            fills.push(Fill { area: [r.x, r.y, r.x + r.w, r.y + r.h], shape });
        }
    }
    let mut lanes = Lanes::default();
    for &g in order.iter().skip(1) {
        lanes.frame(&layout.groups[g].rect);
    }
    let mut routes: Vec<Route> = Vec::with_capacity(db.rels.len());
    for (rel, (a, b)) in db.rels.iter().zip(&ends) {
        let st = user_style(None, rel.line_color.as_deref(), None);
        let start_arrow = rel.kind == "birel" || rel.kind == "rel_b";
        let end_arrow = rel.kind != "rel_b";
        let reverse = a.id != b.id && pairs.contains(&(b.id, a.id));
        let r = route(
            a,
            b,
            if reverse { PAIR_SHIFT } else { 0.0 },
            careful.then_some(nodes.as_slice()),
            &mut lanes,
            if start_arrow { trim } else { 0.0 },
            if end_arrow { trim } else { 0.0 },
        );
        grow(js::min(r.x0, r.x1), js::min(r.y0, r.y1), js::max(r.x0, r.x1), js::max(r.y0, r.y1));
        if start_arrow && careful {
            taken.extend([r.sx - ARROW, r.sy - ARROW, r.sx + ARROW, r.sy + ARROW]);
        }
        if end_arrow && careful {
            taken.extend([r.ex - ARROW, r.ey - ARROW, r.ex + ARROW, r.ey + ARROW]);
        }
        let over = over_fills(&r.d, &[[r.sx, r.sy], [r.ex, r.ey]], &fills, &st.line);
        let color = match over {
            Over::Ink(ink) => ink.to_string(),
            _ => st.stroke.as_deref().map_or("var(--_l)".to_string(), |s| esc(s).into_owned()),
        };
        if over == Over::Casing {
            casings += &edge_casing(
                &edge_path(&r),
                if start_arrow { "arrow_point" } else { "none" },
                if end_arrow { "arrow_point" } else { "none" },
                &st.line,
                false,
            );
        }
        let stroke = if let Over::Ink(ink) = over { text!(r#" stroke="{ink}""#) } else { String::new() };
        edges_out += &text!(
            r#"<g class="pele-edge" data-id="{}"{stroke}{}><path d="{}"/>{}{}</g>"#,
            esc_text(&text!("{}-{}", rel.from, rel.to)),
            st.line,
            r.d,
            if start_arrow { marker("arrow_point", (r.sx, r.sy), (r.sdx, r.sdy), &color, "none") } else { String::new() },
            if end_arrow { marker("arrow_point", (r.ex, r.ey), (r.edx, r.edy), &color, "none") } else { String::new() },
        );
        routes.push(r);
    }

    // A boundary's heading goes at the left, the middle or the right of its top edge: the first of them no line crosses.
    for &g in &order {
        let group = &mut layout.groups[g];
        if !careful || group.head_w == 0.0 {
            continue;
        }
        let r = group.rect;
        let top = r.y + HEAD_TOP;
        let bottom = r.y + group.head - LANE;
        let mut fewest = usize::MAX;
        for x in [HEAD_LEFT, (r.w - group.head_w) / 2.0, r.w - HEAD_LEFT - group.head_w] {
            let count = routes.iter().filter(|route| crosses(&route.points, r.x + x - 4.0, top, r.x + x + group.head_w + 4.0, bottom)).count();
            if count < fewest {
                fewest = count;
                group.head_x = x;
            }
            if count == 0 {
                break;
            }
        }
        taken.extend([r.x + group.head_x - 4.0, top, r.x + group.head_x + group.head_w + 4.0, bottom]);
    }

    let mut labels_out = String::new();
    for (index, (rel, r)) in db.rels.iter().zip(&routes).enumerate() {
        let id = text!("{}-{}", rel.from, rel.to);
        let st = user_style(None, None, rel.text_color.as_deref());
        let number = if db.c4_type.as_deref() == Some("C4Dynamic") { text!("{}: ", index + 1) } else { String::new() };
        let label = layout_label(&text!("{number}{}", rel.label), false, &*measurer, small, r.room, 0);
        let techn_text = rel.techn.as_deref().filter(|t| !t.is_empty()).map(|t| text!("[{t}]")).unwrap_or_default();
        let techn = layout_label(&techn_text, false, &*measurer, small, r.room, style::ITALIC);
        let lw = js::max(label.width, techn.width) + LABEL_PAD;
        let lh = label.height + techn.height;
        if lh == 0.0 {
            continue;
        }

        // The label sits on the line, or just beside it when another relation runs the opposite way.
        let beside = r.nx.abs() * (lw / 2.0) + r.ny.abs() * (lh / 2.0) + 2.0;
        let aside = if r.lean != 0.0 && !r.lean.is_nan() { js::max(0.0, js::min(r.lean, beside - 14.0)) } else { beside };
        // Manual offsets are tuned to the original spacing. Reposition compact labels beside
        // their routed arrows so an offset cannot leave them floating outside a boundary.
        let mut dx = r.nx * aside + if tight { 0.0 } else { offset(rel.offset_x) };
        let mut dy = r.ny * aside + if tight { 0.0 } else { offset(rel.offset_y) };
        let mut at = 0.5;
        if careful {
            // Slide along the line to the spot that covers least. Offsets from the diagram are kept unless a spot
            // on the line itself covers less than any they lead to: they are often tuned for Mermaid's spacing.
            let mut least = f64::INFINITY;
            let moved = dx != r.nx * aside || dy != r.ny * aside;
            let mut pass = 0;
            while pass < if moved { 2 } else { 1 } && least > 0.0 {
                let px = if pass > 0 { r.nx * aside } else { dx };
                let py = if pass > 0 { r.ny * aside } else { dy };
                for t in SLIDE {
                    let cx = r.x0 + (r.x1 - r.x0) * t + px;
                    let cy = r.y0 + (r.y1 - r.y0) * t + py;
                    let area = covered(&taken, cx - lw / 2.0, cy - lh / 2.0, cx + lw / 2.0, cy + lh / 2.0);
                    if area < least {
                        least = area;
                        at = t;
                        dx = px;
                        dy = py;
                    }
                    if area == 0.0 {
                        break;
                    }
                }
                pass += 1;
            }
        }
        let cx = r.x0 + (r.x1 - r.x0) * at + dx;
        let top = r.y0 + (r.y1 - r.y0) * at + dy - lh / 2.0;
        if careful {
            taken.extend([cx - lw / 2.0, top, cx + lw / 2.0, top + lh]);
        }
        grow(cx - lw / 2.0, top, cx + lw / 2.0, top + lh);
        let title = rel.descr.as_deref().filter(|d| !d.is_empty()).map_or(String::new(), |d| text!("<title>{}</title>", esc_text(d)));
        let body = label_svg(&label, cx, top + label.height / 2.0, &st.text, None)
            + &label_svg(&techn, cx, top + label.height + techn.height / 2.0, &text!(r#" class="pele-c4-techn" fill="var(--_m)"{}"#, st.text), None);
        labels_out += &text!(
            r#"<g class="pele-edge-label" data-id="{}">{title}<rect x="{}" y="{}" width="{}" height="{}" rx="3" fill="var(--_bg)"/>{}</g>"#,
            esc_text(&id),
            num(cx - lw / 2.0),
            num(top),
            num(lw),
            num(lh),
            link(body, rel.link.as_deref(), &id, &mut links, options)
        );
    }

    let mut clusters = String::new();
    let mut nodes_out = String::new();
    for &g in &order {
        let group = &layout.groups[g];
        if g != 0 {
            let boundary = &db.boundaries[group.boundary];
            let st = user_style(boundary.bg_color.as_deref(), boundary.border_color.as_deref(), boundary.font_color.as_deref());
            let r = group.rect;
            let x = r.x + group.head_x;
            let mut y = r.y + HEAD_TOP;
            let color = ink_fill(&st.shape, &st.text, None) + &st.text;
            let muted = ink_fill(&st.shape, &st.text, Some("var(--_m)")) + &st.text;
            let mut text = left_label_svg(&group.labels[0], x, y, &text!(r#" class="pele-cluster-label" font-weight="var(--_hw)"{color}"#));
            y += group.labels[0].height;
            text += &left_label_svg(&group.labels[1], x, y, &text!(r#" class="pele-c4-type" font-size="{}"{muted}"#, js::string(small)));
            y += group.labels[1].height;
            text += &left_label_svg(&group.labels[2], x, y, &text!(r#" class="pele-c4-descr" font-size="{}"{muted}"#, js::string(small)));
            clusters += &text!(
                r#"<g class="pele-cluster pele-c4-{}" data-id="{}"><rect x="{}" y="{}" width="{}" height="{}" fill="none" stroke="var(--_b)"{}{}/>{}</g>"#,
                if boundary.node_type.is_some() { "node" } else { "boundary" },
                esc_text(&boundary.alias),
                num(r.x),
                num(r.y),
                num(r.w),
                num(r.h),
                if boundary.node_type.is_some() { "" } else { r#" stroke-dasharray="6 4""# },
                rounded(&st.shape),
                link(text, boundary.link.as_deref(), &boundary.alias, &mut links, options)
            );
        }
        for node in &group.nodes {
            let shape = &db.shapes[node.shape];
            let external = shape.kind.starts_with("external");
            let st = user_style(shape.bg_color.as_deref(), shape.border_color.as_deref(), shape.font_color.as_deref());
            let stroke = text!(r#" stroke="var(--_b)"{}"#, if external { r#" stroke-dasharray="4 3""# } else { "" });
            let Rect { w, h, form, .. } = node.rect;
            let labels = &node.labels;
            let dx = if form == Form::HCyl { -queue_rx(h) / 2.0 } else { 0.0 };
            let dy = match form {
                Form::Person => HEAD / 2.0,
                Form::Cyl => cyl_ry(w) / 2.0,
                _ => 0.0,
            };
            let color = ink_fill(&st.shape, &st.text, None) + &st.text;
            let muted = ink_fill(&st.shape, &st.text, Some("var(--_m)")) + &st.text;
            let mut y = dy - node.text_h / 2.0;
            let mut text = label_svg(&labels[0], dx, y + labels[0].height / 2.0, &text!(r#" class="pele-c4-type" font-size="{}"{muted}"#, js::string(small - 1.0)), None);
            y += labels[0].height;
            text += &label_svg(&labels[1], dx, y + labels[1].height / 2.0, &text!(r#" class="pele-label" font-weight="var(--_hw)"{color}"#), None);
            y += labels[1].height;
            text += &label_svg(&labels[2], dx, y + labels[2].height / 2.0, &text!(r#" class="pele-c4-techn" font-size="{}"{muted}"#, js::string(small)), None);
            y += labels[2].height + 4.0;
            text += &label_svg(&labels[3], dx, y + labels[3].height / 2.0, &text!(r#" class="pele-c4-descr" font-size="{}"{color}"#, js::string(small)), None);
            let fill = if external { "--_bg" } else { "--_s" };
            let body = draw_shape(form.name(), w, h, &text!(r#" fill="var({fill})"{stroke}{}"#, st.shape), &text!("{stroke}{}", st.line)) + &text;
            nodes_out += &text!(
                r#"<g class="pele-node pele-shape-{} pele-c4-{}{}" data-id="{}" transform="translate({},{})">{}</g>"#,
                form.name(),
                shape.kind,
                if external { " pele-c4-external" } else { "" },
                esc_text(&shape.alias),
                num(node.rect.x + w / 2.0),
                num(node.rect.y + h / 2.0),
                link(body, shape.link.as_deref(), &shape.alias, &mut links, options)
            );
        }
    }

    let title = layout_label(db.title.as_deref().unwrap_or_default(), false, &*measurer, size, if tight { title_room(options) } else { 4000.0 }, style::BOLD);
    let title_height = if title.height > 0.0 { title.height + 12.0 } else { 0.0 };
    let inner = js::max(max_x - min_x, title.width);
    let width = (inner + 2.0 * pad).ceil();
    let height = (max_y - min_y + title_height + 2.0 * pad).ceil();
    let ox = pad - min_x + (inner - (max_x - min_x)) / 2.0;
    let oy = pad + title_height - min_y;

    let group = |class: &str, attrs: &str, content: &str| {
        if content.is_empty() { String::new() } else { text!(r#"<g class="{class}"{attrs}>{content}</g>"#) }
    };
    let content = text!(
        r#"{}<g transform="translate({},{})">{}{}{}{}{}</g>"#,
        label_svg(&title, width / 2.0, pad + title.height / 2.0, r#" class="pele-title" font-weight="var(--_tw)""#, None),
        num(ox),
        num(oy),
        group("pele-clusters", "", &clusters),
        casings_svg(&casings),
        group("pele-edges", r#" fill="none" stroke="var(--_l)" stroke-linecap="round""#, &edges_out),
        group("pele-nodes", "", &nodes_out),
        group("pele-edge-labels", &text!(r#" font-size="{}""#, js::string(small)), &labels_out),
    );
    let acc = Accessible { title: None, descr: db.acc_descr.clone() };
    let svg = svg_document("c4", width, height, size, options, &acc, &content);
    Ok((Rendered { svg, width, height, links }, lanes.squeezed))
}
