use super::common::fit_width::title_room;
use super::common::outline::{Decoration, NodeType, OutlineDb, parse_outline};
use crate::core::{Diagram, Model, Source};
use crate::error::{PeleError, Result};
use crate::js;
use crate::svg::builder::{esc, esc_text, icon_svg, label_svg, num, text_style};
use crate::svg::root::{Accessible, svg_document};
use crate::svg::theme::{CRITICAL, ROUNDED, class_names};
use crate::svg::title::{TITLE_ATTRS, title_label};
use crate::text::icons::has_icon;
use crate::text::label::{Label, Span, label_line, layout_label, line_middle, with_heights};
use crate::text::measurer::{TextMeasurer, style};
use crate::types::{IconResolver, LinkInfo, RenderOptions, Rendered};
use crate::util::url::{link_url, rel_attr, safe_url};
use crate::util::yaml::parse_yaml;
use crate::value::{Config, Value};

pub static DIAGRAM: Diagram = Diagram { section: "kanban", keep_comments: false, math: true, parse };

#[derive(Default)]
struct Node {
    id: String,
    label: String,
    icon: Option<String>,
    assigned: Option<String>,
    ticket: Option<String>,
    priority: Option<String>,
    css_classes: Option<String>,
}

struct Section {
    node: Node,
    items: Vec<Node>,
}

#[derive(Default)]
struct Kanban {
    title: Option<String>,
    sections: Vec<Section>,
    section_level: usize,
    // Whether the last node added is a card rather than a column, once there is one.
    last_is_item: Option<bool>,
    misplaced: Option<String>,
}

impl OutlineDb for Kanban {
    fn add_node(&mut self, level: usize, id: &str, descr: &str, _: NodeType, shape_data: Option<&str>) -> Result<()> {
        let mut node = Node { id: id.into(), label: descr.into(), ..Node::default() };
        if let Some(data) = shape_data {
            let yaml = if data.contains('\n') { text!("{data}\n") } else { text!("{{\n{data}\n}}") };
            let doc = parse_yaml(&yaml)
                .map_err(|message| PeleError::syntax(text!("Metadata of \"{}\" is not valid YAML. {message}", node.id)))?;
            // Mermaid throws a TypeError on metadata that is empty or not a mapping. Here it is ignored.
            if let Value::Object(doc) = doc {
                let field = |key: &str| doc.get(key).filter(|v| v.truthy()).map(Value::string);
                let shape = field("shape").unwrap_or_default();
                if shape != shape.to_lowercase() || shape.contains('_') {
                    return Err(PeleError::semantic(text!("No such shape: {shape}. Shape names should be lowercase.")));
                }
                if let Some(label) = field("label") {
                    node.label = label;
                }
                node.icon = field("icon");
                node.assigned = field("assigned");
                node.ticket = field("ticket");
                node.priority = field("priority");
            }
        }

        // A node indented less than the first column becomes a card, and Mermaid rejects whatever follows it.
        if let Some(label) = &self.misplaced {
            return Err(PeleError::semantic(text!("Items without section detected, found section (\"{label}\")")));
        }
        if self.sections.is_empty() {
            self.section_level = level;
        }
        match self.sections.last_mut() {
            Some(section) if level != self.section_level => {
                if level < self.section_level {
                    self.misplaced = Some(node.label.clone());
                }
                section.items.push(node);
                self.last_is_item = Some(true);
            }
            _ => {
                self.sections.push(Section { node, items: Vec::new() });
                self.last_is_item = Some(false);
            }
        }
        Ok(())
    }

    // Mermaid throws a TypeError when a decoration comes before any node. Here it is ignored.
    fn decorate_node(&mut self, decoration: Decoration) {
        let Some(section) = self.sections.last_mut() else { return };
        let node = match self.last_is_item {
            Some(true) => match section.items.last_mut() {
                Some(item) => item,
                None => return,
            },
            _ => &mut section.node,
        };
        match decoration {
            Decoration::Icon(icon) if !icon.is_empty() => node.icon = Some(icon.into()),
            Decoration::Class(class) if !class.is_empty() => node.css_classes = Some(class.into()),
            _ => {}
        }
    }
}

fn parse(source: Source) -> Result<Box<dyn Model>> {
    let mut db = Kanban { title: source.title, ..Kanban::default() };
    parse_outline(source.text, &mut db, true)?;
    Ok(Box::new(db))
}

const COLUMN_GAP: f64 = 12.0;
const COLUMN_PAD: f64 = 8.0;
const CARD_PAD: f64 = 10.0;
const CARD_GAP: f64 = 8.0;
const META_GAP: f64 = 4.0;
const ICON_GAP: f64 = 6.0;

// Mermaid names five priorities and gives Medium no color. Matching here ignores case. The high
// ones are marked in the critical color and the low ones in the muted one, the nearer to Medium
// the fainter. They are not series colors, as a theme may put those in any order.
fn priority_stroke(priority: &str) -> Option<String> {
    Some(match priority {
        "very high" => text!(r#"stroke="{CRITICAL}""#),
        "high" => text!(r#"stroke="{CRITICAL}" opacity="0.5""#),
        "low" => r#"stroke="var(--_m)" opacity="0.5""#.into(),
        "very low" => r#"stroke="var(--_m)""#.into(),
        _ => return None,
    })
}

// Lays out text for a fixed width. A word too long for a line is broken between characters,
// because a card cannot grow sideways to hold it.
fn fit_label(raw: Option<&str>, markdown: bool, measurer: &dyn TextMeasurer, size: f64, max: f64, base: u32) -> Label {
    let label = layout_label(raw.unwrap_or_default(), markdown, measurer, size, max, base);
    if label.width <= max {
        return label;
    }
    let mut lines: Vec<Vec<Span>> = Vec::new();
    let mut widths = Vec::new();
    let mut widest = 0.0;
    let mut line: Vec<Span> = Vec::new();
    let mut width = 0.0;
    let mut commit = |line: &mut Vec<Span>, width: &mut f64| {
        lines.push(std::mem::take(line));
        widths.push(*width);
        widest = js::max(widest, *width);
        *width = 0.0;
    };
    for (i, spans) in label.lines.iter().enumerate() {
        if label.widths[i] <= max {
            line = spans.clone();
            width = label.widths[i];
            commit(&mut line, &mut width);
            continue;
        }
        for span in spans {
            if !span.is_text() {
                if width > 0.0 && width + span.width > max {
                    commit(&mut line, &mut width);
                }
                line.push(span.clone());
                width += span.width;
                continue;
            }
            let mut text = String::new();
            let mut from = width;
            for ch in span.text.chars() {
                let w = measurer.width(ch.encode_utf8(&mut [0; 4]), size, span.style);
                if width > 0.0 && width + w > max {
                    if !text.is_empty() {
                        line.push(Span { text: std::mem::take(&mut text), style: span.style, width: width - from, ..Span::default() });
                    }
                    commit(&mut line, &mut width);
                    from = 0.0;
                }
                text.push(ch);
                width += w;
            }
            if !text.is_empty() {
                line.push(Span { text, style: span.style, width: width - from, ..Span::default() });
            }
        }
        commit(&mut line, &mut width);
    }
    let height = lines.len() as f64 * label.line_height;
    let had_heights = label.heights.is_some();
    let fitted = Label { lines, widths, width: widest, height, ..label };
    if had_heights { with_heights(fitted) } else { fitted }
}

// Writes a label with every line starting at x, or ending there, and the first line's box starting at y.
fn text_block(label: &Label, x: f64, y: f64, attrs: &str, icons: Option<&IconResolver>, end: bool) -> String {
    let mut out = String::new();
    for (i, line) in label.lines.iter().enumerate() {
        let cy = y + line_middle(label, i);
        match line.as_slice() {
            [only] if only.is_text() && only.style & (style::SUB | style::SUP | style::UNDERLINE) == 0 => {
                put!(
                    out,
                    r#"<text{} x="{}" y="{}"{}>{}</text>"#,
                    text_style(attrs, only.style),
                    num(x),
                    num(cy + label.size * 0.35),
                    if end { r#" text-anchor="end""# } else { "" },
                    esc(&only.text)
                );
            }
            _ => {
                let width = label.widths[i];
                out.push_str(&label_svg(&label_line(label, i), x + (if end { -width } else { width }) / 2.0, cy, attrs, icons));
            }
        }
    }
    out
}

struct Card<'a> {
    item: &'a Node,
    label: Label,
    ticket: Label,
    assigned: Label,
    // Height of the rows under the text that hold the ticket and the assignee.
    meta: f64,
    height: f64,
}

fn has(name: Option<&str>) -> bool {
    name.is_some_and(|name| !name.is_empty() && has_icon(name))
}

impl Model for Kanban {
    fn render(&self, config: &Config, options: &RenderOptions) -> Result<Rendered> {
        let size = options.font_size.unwrap_or(16.0);
        let small = js::round(size * 0.875);
        let line = js::round(size * 1.5);
        let small_line = js::round(small * 1.5);
        let measurer = options.measurer();
        let measurer = &*measurer;
        let pad = options.padding.unwrap_or(8.0);
        let icons = options.icons.as_ref();
        let conf = config.object("kanban");
        let section_width = conf.and_then(|c| c.number("sectionWidth"));
        let glyph = small * 1.25;
        // Math can't break across lines, so columns widen to hold the widest expression.
        let mut math_width = 0.0;
        let mut holds = |raw: Option<&str>, font_size: f64, reserved: f64| {
            let Some(raw) = raw.filter(|raw| raw.contains("$$")) else { return };
            for spans in layout_label(raw, true, measurer, font_size, f64::INFINITY, 0).lines {
                for span in spans {
                    if let Some(math) = span.math {
                        math_width = js::max(math_width, math.width + reserved);
                    }
                }
            }
        };
        for section in &self.sections {
            let count = measurer.width(&section.items.len().to_string(), small, 0);
            let icon = if has(section.node.icon.as_deref()) { glyph + ICON_GAP } else { 0.0 };
            holds(Some(&section.node.label), size, 2.0 * COLUMN_PAD + 8.0 + count + 12.0 + icon);
            for item in &section.items {
                let reserved = 2.0 * (COLUMN_PAD + CARD_PAD);
                holds(Some(&item.label), small, reserved + if has(item.icon.as_deref()) { glyph + ICON_GAP } else { 0.0 });
                holds(item.ticket.as_deref(), small, reserved);
                holds(item.assigned.as_deref(), small, reserved);
            }
        }
        let own = section_width.filter(|&w| w > 0.0).map_or(200.0, |w| js::min(js::max(w, 80.0), 2000.0));
        let own_width = js::max(own, math_width.ceil());
        // A board wider than the width the host has is folded into rows of columns, which then
        // share the row between them.
        let room = options.max_width.filter(|&w| w > 0.0).map_or(f64::INFINITY, |w| w - 2.0 * pad);
        let count = self.sections.len();
        let fits = count as f64 * (own_width + COLUMN_GAP) - COLUMN_GAP <= room;
        let per_row =
            if fits { js::max(count as f64, 1.0) } else { js::max(1.0, ((room + COLUMN_GAP) / (own_width + COLUMN_GAP)).floor()) };
        let column_width = if fits {
            own_width
        } else {
            js::max(
                js::max(js::min(own_width, room), js::min(((room + COLUMN_GAP) / per_row).floor() - COLUMN_GAP, own_width * 2.0)),
                math_width.ceil(),
            )
        };
        let per_row = per_row as usize;
        let base_url = conf.and_then(|c| c.str("ticketBaseUrl")).unwrap_or_default();
        let card_width = column_width - 2.0 * COLUMN_PAD;
        let text_width = card_width - 2.0 * CARD_PAD;
        let mut links = Vec::new();

        let sections = &self.sections;
        let mut titles = Vec::new();
        let mut count_widths = Vec::new();
        let mut cards: Vec<Vec<Card>> = Vec::new();
        let mut head_height = line;
        let mut body_heights = Vec::new();
        for section in sections {
            let count_width = measurer.width(&section.items.len().to_string(), small, 0);
            let reserved = count_width + 12.0 + if has(section.node.icon.as_deref()) { glyph + ICON_GAP } else { 0.0 };
            let title = fit_label(Some(&section.node.label), true, measurer, size, card_width - 8.0 - reserved, style::BOLD);
            head_height = js::max(head_height, title.height);
            count_widths.push(count_width);
            titles.push(title);

            let mut list = Vec::new();
            let mut height = 0.0;
            for item in &section.items {
                let icon = if has(item.icon.as_deref()) { glyph + ICON_GAP } else { 0.0 };
                let label = fit_label(Some(&item.label), true, measurer, small, text_width - icon, 0);
                let ticket = fit_label(item.ticket.as_deref(), false, measurer, small, text_width, 0);
                let assigned = fit_label(item.assigned.as_deref(), false, measurer, small, text_width, 0);
                let meta = if ticket.width + assigned.width + 8.0 > text_width {
                    ticket.height + assigned.height
                } else {
                    js::max(ticket.height, assigned.height)
                };
                let extra = if meta != 0.0 && !meta.is_nan() { META_GAP + meta } else { 0.0 };
                let card_height = 2.0 * CARD_PAD + js::max(label.height, small_line) + extra;
                list.push(Card { item, label, ticket, assigned, meta, height: card_height });
                height += card_height + CARD_GAP;
            }
            cards.push(list);
            body_heights.push(height);
        }
        head_height += 2.0 * COLUMN_PAD;
        let mut row_heights = Vec::new();
        let mut row_tops = Vec::new();
        let mut y = 0.0;
        for first in (0..sections.len()).step_by(per_row) {
            let tallest = body_heights[first..(first + per_row).min(sections.len())].iter().fold(CARD_GAP, |t, &h| js::max(t, h));
            row_tops.push(y);
            row_heights.push(head_height + tallest);
            y += head_height + tallest + COLUMN_GAP;
        }
        let board_height = match (row_tops.last(), row_heights.last()) {
            (Some(top), Some(height)) => top + height,
            _ => 0.0,
        };

        let title = title_label(self.title.as_deref(), measurer, size, title_room(options));
        let title_height = if title.height > 0.0 { title.height + 16.0 } else { 0.0 };
        let board_width = js::max(sections.len().min(per_row) as f64 * (column_width + COLUMN_GAP) - COLUMN_GAP, 0.0);
        let width = js::max(board_width, title.width);
        let left = pad + (width - board_width) / 2.0;
        let edge = column_width - COLUMN_PAD - 4.0;
        let (small_text, column_text, card_text) = (js::string(small), js::string(column_width), js::string(card_width));

        let mut out = String::new();
        for (index, section) in sections.iter().enumerate() {
            let row = index / per_row;
            let mut body = text!(r#"<rect width="{column_text}" height="{}" fill="var(--_s)"{ROUNDED}/>"#, num(row_heights[row]));
            body += &text_block(
                &titles[index],
                COLUMN_PAD + 4.0,
                COLUMN_PAD,
                r#" class="pele-cluster-label" font-weight="var(--_hw)""#,
                icons,
                false,
            );
            put!(
                body,
                r#"<text class="pele-count" x="{}" y="{}" text-anchor="end" font-size="{small_text}" fill="var(--_m)">{}</text>"#,
                js::string(edge),
                num(COLUMN_PAD + line / 2.0 + small * 0.35),
                section.items.len()
            );
            if let Some(icon) = section.node.icon.as_deref().filter(|&icon| has(Some(icon))) {
                body += &icon_svg(icon, edge - count_widths[index] - ICON_GAP - glyph, COLUMN_PAD + (line - glyph) / 2.0, glyph, icons);
            }

            let mut y = head_height;
            for card in &cards[index] {
                let item = card.item;
                let priority = js::trim(item.priority.as_deref().unwrap_or_default()).to_lowercase();
                let color = priority_stroke(&priority);
                let mut inner =
                    text!(r#"<rect width="{card_text}" height="{}" fill="var(--_bg)" stroke="var(--_b)"{ROUNDED}/>"#, num(card.height));
                if let Some(color) = &color {
                    put!(
                        inner,
                        r#"<path class="pele-priority" d="M2.5,5V{}" fill="none" {color} stroke-width="3" stroke-linecap="round"/>"#,
                        num(card.height - 5.0)
                    );
                }
                inner += &text_block(&card.label, CARD_PAD, CARD_PAD, r#" class="pele-label""#, icons, false);
                if let Some(icon) = item.icon.as_deref().filter(|&icon| has(Some(icon))) {
                    inner += &icon_svg(icon, card_width - CARD_PAD - glyph, CARD_PAD + (small_line - glyph) / 2.0, glyph, icons);
                }
                let bottom = card.height - CARD_PAD;
                if let Some(ticket) = item.ticket.as_deref().filter(|t| !t.is_empty()) {
                    let top = bottom - card.meta;
                    let url = (!base_url.is_empty()).then(|| safe_url(&base_url.replacen("#TICKET#", ticket, 1)));
                    match url.as_deref().and_then(|url| link_url(url, options)) {
                        None => inner += &text_block(&card.ticket, CARD_PAD, top, r#" class="pele-ticket" fill="var(--_m)""#, icons, false),
                        Some(href) => {
                            put!(
                                inner,
                                r#"<a href="{}" target="_blank"{}>{}</a>"#,
                                esc(href),
                                rel_attr(options),
                                text_block(&card.ticket, CARD_PAD, top, r#" class="pele-ticket" fill="var(--_c)""#, icons, false)
                            );
                            links.push(LinkInfo { id: item.id.clone(), href: href.into(), internal: false });
                        }
                    }
                }
                if item.assigned.as_deref().is_some_and(|a| !a.is_empty()) {
                    inner += &text_block(
                        &card.assigned,
                        card_width - CARD_PAD,
                        bottom - card.assigned.height,
                        r#" class="pele-assigned" fill="var(--_m)""#,
                        icons,
                        true,
                    );
                }
                let marked = if color.is_some() { text!(" pele-priority-{}", priority.replacen(' ', "-", 1)) } else { String::new() };
                put!(
                    body,
                    r#"<g class="pele-node pele-card{marked}{}" data-id="{}" transform="translate({COLUMN_PAD},{})" font-size="{small_text}">{inner}</g>"#,
                    class_names(item.css_classes.as_deref().unwrap_or_default()),
                    esc_text(&item.id),
                    num(y)
                );
                y += card.height + CARD_GAP;
            }

            put!(
                out,
                r#"<g class="pele-cluster pele-column{}" data-id="{}" transform="translate({},{})">{body}</g>"#,
                class_names(section.node.css_classes.as_deref().unwrap_or_default()),
                esc_text(&section.node.id),
                num(left + (index % per_row) as f64 * (column_width + COLUMN_GAP)),
                num(pad + title_height + row_tops[row])
            );
        }

        let total_width = (width + 2.0 * pad).ceil();
        let total_height = (board_height + title_height + 2.0 * pad).ceil();
        let content = label_svg(&title, total_width / 2.0, pad + title.height / 2.0, TITLE_ATTRS, None) + &out;
        let svg = svg_document("kanban", total_width, total_height, size, options, &Accessible::default(), &content);
        Ok(Rendered { svg, width: total_width, height: total_height, links })
    }
}
