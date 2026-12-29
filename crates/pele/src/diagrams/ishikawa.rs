use super::common::fit_width::{title_room, turn_to_fit};
use super::common::literal_label::break_label;
use crate::core::{Diagram, Model, Source};
use crate::error::{Result, syntax_error};
use crate::js;
use crate::svg::builder::{esc_text, label_svg, num};
use crate::svg::edges::{ARROW, marker};
use crate::svg::root::{Accessible, svg_document};
use crate::svg::theme::ROUNDED;
use crate::svg::title::TITLE_ATTRS;
use crate::text::label::{Label, layout_label};
use crate::text::measurer::{TextMeasurer, style};
use crate::types::{RenderOptions, Rendered};
use crate::value::Config;

pub static DIAGRAM: Diagram = Diagram { section: "ishikawa", keep_comments: false, math: false, parse };

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum T {
    End,
    Eof,
    SpaceLine,
    Nl,
    Ishikawa,
    SpaceList,
    Text,
}

impl T {
    fn name(self) -> &'static str {
        match self {
            T::End => "$end",
            T::Eof => "EOF",
            T::SpaceLine => "SPACELINE",
            T::Nl => "NL",
            T::Ishikawa => "ISHIKAWA",
            T::SpaceList => "SPACELIST",
            T::Text => "TEXT",
        }
    }
}

struct Token {
    kind: T,
    start: usize,
    end: usize,
}

fn word_after(src: &str, at: usize) -> bool {
    js::char_at(src, at).is_some_and(js::is_word)
}

// `ishikawa-beta`, or failing that `ishikawa`, either one ending at a word boundary.
fn keyword(src: &str, at: usize) -> usize {
    let lower = |word: &str| {
        src.as_bytes().get(at..at + word.len()).is_some_and(|found| found.iter().zip(word.bytes()).all(|(&c, w)| c == w || c.to_ascii_lowercase() == w && c.is_ascii_uppercase()))
    };
    if lower("ishikawa-beta") && !word_after(src, at + 13) {
        return 13;
    }
    if lower("ishikawa") && !word_after(src, at + 8) { 8 } else { 0 }
}

// Produces the tokens of Mermaid's Jison lexer for Ishikawa diagrams, where the first rule that
// matches wins: white space up to a comment or up to the last line break in it is a blank line,
// a single line break before text is a new line, other white space is indentation, and the rest
// of a line is text.
fn tokenize(src: &str) -> Vec<Token> {
    let n = src.len();
    let mut tokens = Vec::new();
    let mut i = 0;
    while i < n {
        let mut j = i;
        let mut last_break = None;
        while let Some(c) = js::char_at(src, j).filter(|&c| js::is_space(c)) {
            if c == '\n' {
                last_break = Some(j);
            }
            j += c.len_utf8();
        }
        let (kind, end) = if src[j..].starts_with("%%") {
            let end = src[j + 2..].find(js::is_line_end).map_or(n, |at| j + 2 + at);
            (T::SpaceLine, end)
        } else if j == i {
            match keyword(src, i) {
                0 => (T::Text, js::index_of(src, "\n", i).unwrap_or(n)),
                length => (T::Ishikawa, i + length),
            }
        } else {
            match last_break {
                Some(at) if at > i => (T::SpaceLine, at + 1),
                Some(at) if at == i => (T::Nl, i + 1),
                _ => (T::SpaceList, j),
            }
        };
        tokens.push(Token { kind, start: i, end });
        i = end;
    }
    tokens.push(Token { kind: T::Eof, start: n, end: n });
    tokens.push(Token { kind: T::End, start: n, end: n });
    tokens
}

struct Node {
    text: String,
    children: Vec<usize>,
}

struct Ishikawa {
    title: Option<String>,
    // The first node, when there is one, is the effect; its children are the categories of
    // causes, theirs the causes, and so on.
    nodes: Vec<Node>,
}

const STOP: &str = "'SPACELINE', 'NL', 'EOF'";

// Follows the parser Jison builds from Mermaid's grammar: blank lines and comments may come first,
// then the keyword and at most one line break, then statements. A statement is a line of text,
// with or without indentation, or a blank line; each is ended by a blank line, a line break or
// the end of the text, and any number of line breaks after that.
fn parse(source: Source) -> Result<Box<dyn Model>> {
    let src = source.text;
    let tokens = tokenize(src);
    let kind = |i: usize| tokens[i].kind;
    let fail = |i: usize, expected: &str| {
        syntax_error(src, tokens[i].start, &text!("Expecting {expected}, got '{}'", tokens[i].kind.name()))
    };
    let mut i = 0;
    if kind(i) == T::SpaceLine {
        i += 1;
        while matches!(kind(i), T::SpaceLine | T::Nl) {
            i += 1;
        }
        if kind(i) != T::Ishikawa {
            return Err(fail(i, "'SPACELINE', 'NL', 'ISHIKAWA'"));
        }
    } else if kind(i) != T::Ishikawa {
        return Err(fail(i, "'SPACELINE', 'ISHIKAWA'"));
    }
    i += 1;
    if kind(i) == T::Nl {
        i += 1;
    }

    let mut model = Ishikawa { title: source.title, nodes: Vec::new() };
    // The line of ancestors of the last node, each with its level.
    let mut stack: Vec<(usize, usize)> = Vec::new();
    let mut base_level = None;
    let ends = |kind: T| matches!(kind, T::SpaceLine | T::Nl | T::Eof);
    loop {
        let here = kind(i);
        if here == T::Text || (here == T::SpaceList && kind(i + 1) == T::Text) {
            let text = if here == T::Text { i } else { i + 1 };
            i = text + 1;
            if !ends(kind(i)) {
                return Err(fail(i, STOP));
            }
            let raw_level = if here == T::Text { 0 } else { js::len16(&src[tokens[text - 1].start..tokens[text - 1].end]) };
            let token = &tokens[text];
            // The first line is the effect. Every later line is a cause, nested by its indentation relative
            // to the first cause, so the effect itself may be indented more than the causes.
            let node = model.nodes.len();
            model.nodes.push(Node { text: js::trim(&src[token.start..token.end]).to_string(), children: Vec::new() });
            if node == 0 {
                stack = vec![(0, node)];
            } else {
                let base = *base_level.get_or_insert(raw_level);
                let level = (raw_level as isize - base as isize + 1).max(1) as usize;
                while stack.len() > 1 && stack.last().is_some_and(|&(top, _)| top >= level) {
                    stack.pop();
                }
                if let Some(&(_, parent)) = stack.last() {
                    model.nodes[parent].children.push(node);
                }
                stack.push((level, node));
            }
        } else if here == T::SpaceLine || here == T::SpaceList {
            i += 1;
            if !ends(kind(i)) {
                return Err(fail(i, if here == T::SpaceList { "'SPACELINE', 'NL', 'EOF', 'TEXT'" } else { STOP }));
            }
        } else {
            return Err(fail(i, "'SPACELINE', 'SPACELIST', 'TEXT'"));
        }
        i += 1;
        while matches!(kind(i), T::Nl | T::Eof) {
            i += 1;
        }
        if kind(i) == T::End {
            return Ok(Box::new(model));
        }
    }
}

// How far a bone moves toward the tail for each unit it rises from the spine.
const SLANT: f64 = 0.5;
const FIRST_ROW: f64 = 14.0;
const ROW_GAP: f64 = 6.0;
const BONE_END: f64 = 8.0;
const TWIG_STEP: f64 = 22.0;
const STUB: f64 = 18.0;
const TEXT_GAP: f64 = 5.0;
const PAIR_GAP: f64 = 26.0;
const HEAD_GAP: f64 = 34.0;
const TAIL: f64 = 28.0;
const BOX_PAD_X: f64 = 10.0;
const BOX_PAD_Y: f64 = 5.0;

// A cause below a category. Bones at even depths run level, from the slanted bone above them
// toward the tail; bones at odd depths slant away from the spine, from the level bone above them.
struct Bone {
    label: Label,
    depth: usize,
    parent: Option<usize>,
    // Its place among its siblings, counted from the spine outward.
    slot: usize,
    kids: usize,
    // How far its row is from the spine.
    rise: f64,
    // Where it meets its parent, measured level from the category's bone: 0 on it, negative toward the tail.
    at: f64,
    // Where its text ends.
    text_end: f64,
}

struct Category {
    node: usize,
    label: Label,
    box_w: f64,
    box_h: f64,
    bones: Vec<Bone>,
    // The length of its bone, as distance from the spine.
    rise: f64,
    // How far its causes reach toward the tail, measured level from its bone.
    reach: f64,
}

struct Frame {
    node: usize,
    depth: usize,
    parent: Option<usize>,
    slot: usize,
    // Set when the bone was made and only its row is still to come.
    bone: Option<usize>,
}

impl Ishikawa {
    // Gives every cause of a category a row of its own, so that no two texts can meet, and measures
    // how far the whole of it reaches. A level bone takes the row nearest the spine and its twigs the
    // rows beyond; a slanted twig takes the row beyond everything that hangs off it. The outline may
    // be nested as deep as its indentation goes, so the walk keeps a stack of its own.
    fn arrange(&self, node: usize, up: bool, measurer: &dyn TextMeasurer, size: f64, small: f64) -> Category {
        let label = layout_label(&self.nodes[node].text, false, measurer, size, 180.0, 0);
        let line_height = js::round(small * 1.5);
        let mut bones: Vec<Bone> = Vec::new();
        let mut rows: Vec<usize> = Vec::new();
        let mut stack: Vec<Frame> = Vec::new();
        // Above the spine the first cause goes farthest out, so that the causes read from the top down.
        let push = |stack: &mut Vec<Frame>, children: &[usize], depth: usize, parent: Option<usize>| {
            let n = children.len();
            for slot in (0..n).rev() {
                stack.push(Frame { node: children[if up { n - 1 - slot } else { slot }], depth, parent, slot, bone: None });
            }
        };
        push(&mut stack, &self.nodes[node].children, 2, None);
        while let Some(mut frame) = stack.pop() {
            if let Some(bone) = frame.bone {
                rows.push(bone);
                continue;
            }
            let index = bones.len();
            let item = &self.nodes[frame.node];
            bones.push(Bone {
                label: layout_label(&item.text, false, measurer, small, 200.0, 0),
                depth: frame.depth,
                parent: frame.parent,
                slot: frame.slot,
                kids: item.children.len(),
                rise: 0.0,
                at: 0.0,
                text_end: 0.0,
            });
            let depth = frame.depth;
            if depth % 2 == 0 {
                rows.push(index);
            } else {
                frame.bone = Some(index);
                stack.push(frame);
            }
            push(&mut stack, &item.children, depth + 1, Some(index));
        }

        let mut rise = FIRST_ROW;
        for &index in &rows {
            let height = js::max(bones[index].label.height, line_height) + ROW_GAP;
            bones[index].rise = rise + height / 2.0;
            rise += height;
        }
        let box_w = label.width + 2.0 * BOX_PAD_X;
        let mut reach = box_w / 2.0;
        for index in 0..bones.len() {
            let parent = bones[index].parent.map(|parent| (bones[parent].at, bones[parent].kids));
            let bone = &mut bones[index];
            match parent {
                // Twigs stand along their level bone, the one nearest the spine nearest the tail.
                Some((at, kids)) if bone.depth % 2 == 1 => {
                    bone.at = at - (kids as f64 - bone.slot as f64) * TWIG_STEP;
                    bone.text_end = bone.at - TEXT_GAP;
                }
                _ => {
                    bone.at = parent.map_or(0.0, |(at, _)| at);
                    bone.text_end = bone.at - (if bone.kids > 0 { (bone.kids + 1) as f64 * TWIG_STEP } else { STUB }) - TEXT_GAP;
                }
            }
            reach = js::max(reach, bone.label.width - bone.text_end);
        }
        Category { node, box_h: label.height + 2.0 * BOX_PAD_Y, label, box_w, bones, rise: rise + BONE_END, reach }
    }

    fn draw(&self, options: &RenderOptions) -> Rendered {
        let size = options.font_size.unwrap_or(16.0);
        let small = js::round(size * 0.875);
        let measurer = options.measurer();
        let measurer = &*measurer;
        let pad = options.padding.unwrap_or(8.0);
        let length = js::hypot(SLANT, 1.0);
        let title = layout_label(self.title.as_deref().unwrap_or_default(), false, measurer, size, 4000.0, style::BOLD);
        let title_height = if title.height > 0.0 { title.height + 12.0 } else { 0.0 };

        let mut body = String::new();
        let mut min_x: f64 = 0.0;
        let mut max_x: f64 = 0.0;
        let mut min_y: f64 = 0.0;
        let mut max_y: f64 = 0.0;
        if let Some(root) = self.nodes.first() {
            let head = layout_label(&root.text, false, measurer, size, 200.0, style::BOLD);
            let head_h = js::max(head.height + 24.0, 48.0);
            let head_w = head.width + 24.0 + head_h / 2.0;
            let mut categories: Vec<Category> =
                root.children.iter().enumerate().map(|(i, &node)| self.arrange(node, i % 2 == 0, measurer, size, small)).collect();
            // Even a category without causes has a bone long enough to carry its name clear of the head.
            for category in &mut categories {
                category.rise = js::max(category.rise, head_h / 2.0 + 14.0);
            }

            // Categories meet the spine in pairs, one above and one below, each pair as far toward the
            // tail from the one before as the wider of the two needs.
            let mut xs: Vec<f64> = Vec::new();
            let mut x = -HEAD_GAP;
            for i in (0..categories.len()).step_by(2) {
                if i > 0 {
                    let mut room: f64 = 0.0;
                    for side in 0..2 {
                        if let Some(before) = categories.get(i - 2 + side) {
                            room = js::max(room, before.reach + categories.get(i + side).map_or(0.0, |next| next.box_w / 2.0));
                        }
                    }
                    x -= room + PAIR_GAP;
                }
                xs.push(x);
                xs.push(x);
            }
            let tail = if categories.is_empty() { -HEAD_GAP } else { x - TAIL };

            max_x = head_w;
            min_x = tail;
            min_y = -head_h / 2.0;
            max_y = head_h / 2.0;
            let mut groups = String::new();
            for (i, category) in categories.iter().enumerate() {
                let sign = if i % 2 == 0 { -1.0 } else { 1.0 };
                let ax = xs[i];
                let px = |at: f64, rise: f64| ax + at - rise * SLANT;
                let end_x = px(0.0, category.rise);
                let end_y = sign * category.rise;
                // The bone stops short of the spine to leave its arrowhead a clean point.
                let trim = ARROW - 1.0;
                let mut d = text!("M{},{}L{},{}", num(ax - (SLANT / length) * trim), num((sign * trim) / length), num(end_x), num(end_y));
                let mut texts = String::new();
                for bone in &category.bones {
                    let y = sign * bone.rise;
                    match bone.parent {
                        Some(parent) if bone.depth % 2 == 1 => {
                            let from = category.bones[parent].rise;
                            put!(d, "M{},{}L{},{}", num(px(bone.at, from)), num(sign * from), num(px(bone.at, bone.rise)), num(y));
                        }
                        _ => put!(d, "M{},{}H{}", num(px(bone.at, bone.rise)), num(y), num(px(bone.text_end + TEXT_GAP, bone.rise))),
                    }
                    let right = px(bone.text_end, bone.rise);
                    texts += &label_svg(&bone.label, right - bone.label.width / 2.0, y, if bone.depth > 2 { r#" fill="var(--_m)""# } else { "" }, None);
                    min_x = js::min(min_x, right - bone.label.width);
                }
                let box_y = end_y + sign * (category.box_h / 2.0);
                min_x = js::min(min_x, end_x - category.box_w / 2.0);
                max_x = js::max(max_x, end_x + category.box_w / 2.0);
                min_y = js::min(min_y, box_y - category.box_h / 2.0);
                max_y = js::max(max_y, box_y + category.box_h / 2.0);
                put!(
                    groups,
                    r#"<g class="pele-ishikawa-category" data-id="{}"><path class="pele-ishikawa-bones" d="{d}" fill="none" stroke="var(--_l)"/>{}<rect x="{}" y="{}" width="{}" height="{}" fill="var(--_s)" stroke="var(--_b)"{ROUNDED}/>{}"#,
                    esc_text(&self.nodes[category.node].text),
                    marker("arrow_point", (ax, 0.0), (SLANT / length, -sign / length), "var(--_l)", "none"),
                    num(end_x - category.box_w / 2.0),
                    num(box_y - category.box_h / 2.0),
                    num(category.box_w),
                    num(category.box_h),
                    label_svg(&category.label, end_x, box_y, r#" class="pele-label""#, None)
                );
                if !texts.is_empty() {
                    put!(groups, r#"<g class="pele-ishikawa-causes" font-size="{}">{texts}</g>"#, js::string(small));
                }
                groups += "</g>";
            }

            let r = head_h / 2.0;
            body = text!(
                r#"<path class="pele-ishikawa-spine" d="M{},0H{}" fill="none" stroke="var(--_l)"/>{}{groups}<g class="pele-ishikawa-head" data-id="{}"><path d="M0,{}H{}A{},{} 0 0 1 {},{}H0Z" fill="var(--_s)" stroke="var(--_b)" stroke-linejoin="round"/>{}</g>"#,
                num(tail),
                num(-(ARROW - 1.0)),
                marker("arrow_point", (0.0, 0.0), (1.0, 0.0), "var(--_l)", "none"),
                esc_text(&root.text),
                num(-r),
                num(head_w - r),
                num(r),
                num(r),
                num(head_w - r),
                num(r),
                label_svg(&head, 12.0 + head.width / 2.0, 0.0, r#" class="pele-label" font-weight="var(--_hw)""#, None)
            );
        }

        let inner = js::max(max_x - min_x, title.width);
        let width = (inner + 2.0 * pad).ceil();
        let height = (max_y - min_y + title_height + 2.0 * pad).ceil();
        let ox = pad + (inner - (max_x - min_x)) / 2.0 - min_x;
        let oy = pad + title_height - min_y;
        let mut content = label_svg(&title, width / 2.0, pad + title.height / 2.0, TITLE_ATTRS, None);
        if !body.is_empty() {
            put!(content, r#"<g transform="translate({},{})">{body}</g>"#, num(ox), num(oy));
        }
        let svg = svg_document("ishikawa", width, height, size, options, &Accessible::default(), &content);
        Rendered { svg, width, height, links: Vec::new() }
    }

    fn vertical_causes(&self, options: &RenderOptions) -> Rendered {
        struct Entry {
            node: usize,
            depth: usize,
            parent: Option<usize>,
            x: f64,
            y: f64,
            h: f64,
        }
        let size = options.font_size.unwrap_or(16.0);
        let small = js::round(size * 0.875);
        let measurer = options.measurer();
        let measurer = &*measurer;
        let pad = options.padding.unwrap_or(8.0);
        let room = js::max(140.0, options.max_width.unwrap_or(320.0) - 2.0 * pad);
        let title = layout_label(self.title.as_deref().unwrap_or_default(), false, measurer, size, title_room(options), style::BOLD);
        let mut order: Vec<Entry> = Vec::new();
        let mut pending: Vec<(usize, usize, Option<usize>)> = if self.nodes.is_empty() { Vec::new() } else { vec![(0, 0, None)] };
        let mut depth = 0;
        while let Some((node, at, parent)) = pending.pop() {
            let index = order.len();
            order.push(Entry { node, depth: at, parent, x: 0.0, y: 0.0, h: 0.0 });
            depth = depth.max(at);
            for &child in self.nodes[node].children.iter().rev() {
                pending.push((child, at + 1, Some(index)));
            }
        }
        let indent = js::min(20.0, js::max(2.0, (room - 120.0) / depth.max(1) as f64));
        let mut y = pad + if title.height != 0.0 && !title.height.is_nan() { title.height + 12.0 } else { 0.0 };
        let mut width = title.width;
        let mut nodes = String::new();
        let mut edges = String::new();
        for index in 0..order.len() {
            let entry = &order[index];
            let depth = entry.depth;
            let text = &self.nodes[entry.node].text;
            let x = pad + depth as f64 * indent;
            let label_room = js::max(60.0, room - depth as f64 * indent - 20.0);
            let framed = depth < 2;
            let label = break_label(
                layout_label(text, false, measurer, if framed { size } else { small }, label_room, if framed { style::BOLD } else { 0 }),
                measurer,
                label_room,
            );
            let w = label.width + 20.0;
            let h = label.height + 12.0;
            let top = y;
            y += h + 12.0;
            width = js::max(width, x - pad + w);
            let class = match depth {
                0 => "pele-ishikawa-head",
                1 => "pele-ishikawa-category",
                _ => "pele-ishikawa-cause",
            };
            put!(nodes, r#"<g class="pele-node {class}" data-id="{}">"#, esc_text(text));
            if framed {
                put!(
                    nodes,
                    r#"<rect x="{}" y="{}" width="{}" height="{}" rx="{}" fill="var(--_s)" stroke="var(--_b)"/>"#,
                    num(x),
                    num(top),
                    num(w),
                    num(h),
                    if depth == 0 { 12 } else { 4 }
                );
            }
            let attrs = text!(
                r#" class="pele-label"{}{}"#,
                if framed { r#" font-weight="var(--_hw)""# } else { "" },
                if depth > 1 { text!(r#" font-size="{}""#, js::string(small)) } else { String::new() }
            );
            nodes += &label_svg(&label, x + w / 2.0, top + h / 2.0, &attrs, None);
            nodes += "</g>";
            if let Some(parent) = entry.parent {
                let parent = &order[parent];
                let gx = parent.x + indent / 2.0;
                put!(
                    edges,
                    r#"<path class="pele-edge" d="M{},{}V{}H{}" fill="none" stroke="var(--_b)"/>"#,
                    num(gx),
                    num(parent.y + parent.h),
                    num(top + h / 2.0),
                    num(x)
                );
            }
            let entry = &mut order[index];
            (entry.x, entry.y, entry.h) = (x, top, h);
        }
        let total_width = (width + 2.0 * pad).ceil();
        let height = (js::max(pad + title.height, y - 12.0) + pad).ceil();
        let content = label_svg(&title, total_width / 2.0, pad + title.height / 2.0, TITLE_ATTRS, None) + &edges + &nodes;
        let svg = svg_document("ishikawa", total_width, height, size, options, &Accessible::default(), &content);
        Rendered { svg, width: total_width, height, links: Vec::new() }
    }
}

impl Model for Ishikawa {
    fn render(&self, _: &Config, options: &RenderOptions) -> Result<Rendered> {
        turn_to_fit(options, |down| Ok(if down { self.vertical_causes(options) } else { self.draw(options) }))
    }
}
