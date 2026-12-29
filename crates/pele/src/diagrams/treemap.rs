use super::common::fit_text::fit_text;
use super::common::fit_width::{cap_width, title_room};
use super::common::tokens::{ACC_DESCR, ACC_TITLE, END, Reader, Titles, TokenType, literal, title_before};
use crate::core::{Diagram, Model, Source};
use crate::error::Result;
use crate::js;
use crate::regex;
use crate::svg::builder::{esc, esc_text, label_svg, num};
use crate::svg::ink::ink_fill;
use crate::svg::palette::series_ink_fill;
use crate::svg::root::{Accessible, svg_document};
use crate::svg::theme::{class_names, resolve_style, rounded, series_color, sets_fill};
use crate::svg::title::TITLE_ATTRS;
use crate::text::entities::decode_entities;
use crate::text::label::layout_label;
use crate::text::measurer::style;
use crate::types::{RenderOptions, Rendered};
use crate::value::{Config, Value};

pub static DIAGRAM: Diagram = Diagram { section: "treemap", keep_comments: false, math: false, parse };

const T_ACC_DESCR: usize = 0;
const T_ACC_TITLE: usize = 1;
const T_TITLE: usize = 2;
const T_KEYWORD: usize = 3;
const T_CLASS_DEF: usize = 4;
const T_STYLE_SEPARATOR: usize = 5;
const T_SEPARATOR: usize = 6;
const T_COMMA: usize = 7;
const T_INDENTATION: usize = 8;
const T_ID: usize = 11;
const T_NUMBER: usize = 12;
const T_STRING: usize = 13;

// Mermaid's treemap grammar has its own terminals. Every run of spaces or tabs is an INDENTATION
// token, since that comes before WS, and line breaks are hidden, so rows are told apart by their
// tokens alone and the indentation of a row is whatever whitespace precedes it.
static TOKENS: [TokenType; 14] = [
    ACC_DESCR,
    ACC_TITLE,
    TokenType::scan("TITLE", |src, at, _| title_before(src, at, |rest| !rest.starts_with(js::is_word))),
    TokenType::scan("TREEMAP_KEYWORD", |src, at, _| literal(src, at, "treemap-beta").or_else(|| literal(src, at, "treemap"))),
    TokenType::scan("CLASS_DEF", |src, at, _| class_def(src, at).map(|found| found.end)),
    TokenType::text(":::"),
    TokenType::text(":"),
    TokenType::text(","),
    TokenType::scan("INDENTATION", |src, at, _| run(src, at, |c| c == ' ' || c == '\t')),
    TokenType::scan("ML_COMMENT", |src, at, _| literal(src, at, "%%").map(|from| run(src, from, |c| c != '\n').unwrap_or(from))).hidden(),
    TokenType::scan("NL", |src, at, _| literal(src, at, "\n").or_else(|| literal(src, at, "\r\n"))).hidden(),
    TokenType::scan("ID2", id),
    TokenType::scan("NUMBER2", |src, at, _| run(src, at, |c| c.is_ascii_digit() || matches!(c, '_' | '.' | ','))),
    TokenType::scan("STRING2", string),
];

// The end of a nonempty run of characters that `keep` accepts.
fn run(src: &str, at: usize, keep: impl Fn(char) -> bool) -> Option<usize> {
    let end = src.len() - src[at..].trim_start_matches(keep).len();
    (end > at).then_some(end)
}

// `[a-zA-Z_][a-zA-Z0-9_]*`
fn id(src: &str, at: usize, _: &mut super::common::tokens::Memo) -> Option<usize> {
    let first = js::char_at(src, at).filter(|&c| c.is_ascii_alphabetic() || c == '_')?;
    Some(run(src, at + first.len_utf8(), js::is_word).unwrap_or(at + 1))
}

// `"[^"]*"|'[^']*'`
fn string(src: &str, at: usize, _: &mut super::common::tokens::Memo) -> Option<usize> {
    let quote = js::char_at(src, at).filter(|c| matches!(c, '"' | '\''))?;
    js::index_of(src, if quote == '"' { "\"" } else { "'" }, at + 1).map(|close| close + 1)
}

struct ClassDef {
    end: usize,
    name: (usize, usize),
    style: Option<(usize, usize)>,
}

// `classDef\s+([a-zA-Z_][a-zA-Z0-9_]+)(?:\s+([^;\r\n]*))?(?:;)?`. The spaces before the style can
// be line breaks, so the style can be the next line.
fn class_def(src: &str, at: usize) -> Option<ClassDef> {
    let start = run(src, literal(src, at, "classDef")?, js::is_space)?;
    let first = js::char_at(src, start).filter(|&c| c.is_ascii_alphabetic() || c == '_')?;
    let name_end = run(src, start + first.len_utf8(), js::is_word)?;
    let mut end = name_end;
    let mut style = None;
    if let Some(from) = run(src, name_end, js::is_space) {
        end = run(src, from, |c| !matches!(c, ';' | '\r' | '\n')).unwrap_or(from);
        style = Some((from, end));
    }
    end += usize::from(src[end..].starts_with(';'));
    Some(ClassDef { end, name: (start, name_end), style })
}

struct Node {
    name: String,
    // Sections have a list, which may be empty. Leaves have none.
    children: Option<Vec<usize>>,
    value: Option<f64>,
    class_selector: Option<String>,
    styles: Vec<String>,
}

struct Treemap {
    title: Option<String>,
    acc: Accessible,
    nodes: Vec<Node>,
    roots: Vec<usize>,
}

enum Row<'a> {
    Item { indent: usize, name: &'a str, value: Option<f64>, class_selector: Option<&'a str> },
    ClassDef { name: &'a str, style: &'a str },
}

fn parse(source: Source) -> Result<Box<dyn Model>> {
    let src = source.text;
    let mut r = Reader::new(src, &TOKENS)?;
    let mut titles = Titles::default();
    let mut rows = Vec::new();

    r.expect(T_KEYWORD)?;
    while r.kind() != END {
        let kind = r.kind();
        match kind {
            T_ACC_DESCR => {
                titles.set_acc_descr(r.take());
                continue;
            }
            T_ACC_TITLE => {
                titles.set_acc_title(r.take());
                continue;
            }
            T_TITLE => {
                titles.set_title(r.take());
                continue;
            }
            T_INDENTATION | T_STRING | T_CLASS_DEF => {}
            _ => return Err(r.fail("a node, a class definition, or a title")),
        }

        let indent = if kind == T_INDENTATION { r.take().len() } else { 0 };
        if r.kind() == T_CLASS_DEF {
            let at = r.starts[r.i];
            r.i += 1;
            if let Some(found) = class_def(src, at) {
                let style = found.style.map_or("", |(from, to)| &src[from..to]);
                rows.push(Row::ClassDef { name: &src[found.name.0..found.name.1], style });
            }
            continue;
        }

        let token = r.expect(T_STRING)?;
        let name = &token[1..token.len() - 1];
        // A leaf is a name followed by a colon or comma, with or without whitespace before it.
        let after = if r.kind() == T_INDENTATION { r.i + 1 } else { r.i };
        let mut value = None;
        if matches!(r.kinds.get(after), Some(&(T_SEPARATOR | T_COMMA))) {
            r.i = after + 1;
            r.accept(T_INDENTATION);
            value = Some(js::parse_float(&r.expect(T_NUMBER)?.replace(',', "")));
        }
        let class_selector = if r.accept(T_STYLE_SEPARATOR) { Some(r.expect(T_ID)?) } else { None };
        rows.push(Row::Item { indent, name, value, class_selector });
    }

    let mut classes: Vec<(&str, Vec<String>)> = Vec::new();
    for row in &rows {
        let Row::ClassDef { name, style } = row else { continue };
        let at = match classes.iter().position(|(class, _)| class == name) {
            Some(at) => at,
            None => {
                classes.push((name, Vec::new()));
                classes.len() - 1
            }
        };
        // An escaped comma stays in the value; the others separate declarations.
        let text = style.replace("\\,", "§§§").replace(',', ";").replace("§§§", ",");
        classes[at].1.extend(text.split(';').map(String::from));
    }

    // A row belongs to the nearest section above it that is indented less.
    let mut nodes: Vec<Node> = Vec::new();
    let mut roots = Vec::new();
    let mut stack: Vec<(usize, usize)> = Vec::new();
    for row in rows {
        let Row::Item { indent, name, value, class_selector } = row else { continue };
        let styles = class_selector.and_then(|class| classes.iter().find(|(name, _)| *name == class)).map(|(_, styles)| styles.clone());
        let leaf = value.is_some();
        let index = nodes.len();
        nodes.push(Node {
            name: name.into(),
            children: if leaf { None } else { Some(Vec::new()) },
            value,
            class_selector: class_selector.map(String::from),
            styles: styles.unwrap_or_default(),
        });
        while stack.last().is_some_and(|&(_, level)| level >= indent) {
            stack.pop();
        }
        match stack.last() {
            None => roots.push(index),
            Some(&(parent, _)) => nodes[parent].children.get_or_insert_default().push(index),
        }
        if !leaf {
            stack.push((index, indent));
        }
    }

    let (title, acc) = titles.finish(source.title);
    Ok(Box::new(Treemap { title, acc, nodes, roots }))
}

// The parts of d3-format's specifier that treemap values use: an optional `$`, `,` for thousands
// separators, a precision, and a type of `f`, `%`, `d`, `e` or none. Fill, alignment and width are
// read and ignored. Anything else falls back to the default, `,`.
struct Format {
    plus: bool,
    currency: bool,
    comma: bool,
    precision: Option<usize>,
    trim: bool,
    kind: char,
}

impl Format {
    fn new(spec: &str) -> Format {
        // The fill is one UTF-16 unit that is not a line break.
        let re = regex!(r"^(?:[\x00-\x09\x0b\x0c\x0e-\x{2027}\x{202a}-\x{ffff}]?[<>=^])?([-+( ])?(\$)?0?[0-9]*(,)?(?:\.([0-9]+))?(~)?([a-zA-Z%])?$");
        // Mermaid documents `$0,0` for a dollar amount with thousands separators.
        let spec = if spec == "$0,0" { "$," } else { spec };
        let Some(m) = re.captures(spec).or_else(|| re.captures(",")) else {
            return Format { plus: false, currency: false, comma: true, precision: None, trim: false, kind: ' ' };
        };
        Format {
            plus: m.get(1).is_some_and(|sign| sign.as_str() == "+"),
            currency: m.get(2).is_some(),
            comma: m.get(3).is_some(),
            precision: m.get(4).map(|digits| js::number(digits.as_str()).min(20.0) as usize),
            trim: m.get(5).is_some(),
            kind: m.get(6).and_then(|kind| kind.as_str().chars().next()).unwrap_or(' '),
        }
    }

    fn format(&self, value: f64) -> String {
        let abs = value.abs();
        let mut suffix = "";
        let mut body = match self.kind {
            'f' => js::to_fixed(abs, self.precision.unwrap_or(6) as i32),
            '%' => {
                suffix = "%";
                js::to_fixed(abs * 100.0, self.precision.unwrap_or(6) as i32)
            }
            'd' => js::to_fixed(js::round(abs), 0),
            'e' => to_exponential(abs, self.precision.unwrap_or(6)),
            _ => js::string(to_precision(abs, self.precision.unwrap_or(12).max(1))),
        };
        if self.trim && body.contains('.') && !body.contains('e') {
            let kept = body.trim_end_matches('0');
            if kept.len() < body.len() {
                body = kept.strip_suffix('.').unwrap_or(kept).to_string();
            }
        }
        if self.comma && !body.contains('e') {
            body = match body.find('.') {
                None => group(&body),
                Some(dot) => group(&body[..dot]) + &body[dot..],
            };
        }
        let sign = if value < 0.0 {
            "-"
        } else if self.plus {
            "+"
        } else {
            ""
        };
        text!("{sign}{}{body}{suffix}", if self.currency { "$" } else { "" })
    }
}

fn group(digits: &str) -> String {
    let mut out = String::new();
    let mut i = digits.len();
    while i > 0 {
        let part = &digits[i.saturating_sub(3)..i];
        out = if out.is_empty() { part.to_string() } else { text!("{part},{out}") };
        i = i.saturating_sub(3);
    }
    out
}

// The first `count` significant digits of a finite number, rounded as JavaScript rounds them,
// halves up, and the exponent of the first.
fn significant(x: f64, count: usize) -> (Vec<u8>, i32) {
    // Every double has an exact decimal expansion shorter than this.
    let exact = text!("{x:.1100e}");
    let (mantissa, exponent) = exact.split_once('e').unwrap_or((&exact, "0"));
    let mut exponent: i32 = exponent.parse().unwrap_or(0);
    let all: Vec<u8> = mantissa.bytes().filter(u8::is_ascii_digit).collect();
    let mut digits = all[..count].to_vec();
    if all.get(count).is_some_and(|&d| d >= b'5') {
        let mut k = count;
        loop {
            if k == 0 {
                digits.insert(0, b'1');
                digits.pop();
                exponent += 1;
                break;
            }
            k -= 1;
            if digits[k] == b'9' {
                digits[k] = b'0';
            } else {
                digits[k] += 1;
                break;
            }
        }
    }
    (digits, if x == 0.0 { 0 } else { exponent })
}

fn exponent_suffix(exponent: i32) -> String {
    text!("e{}{}", if exponent < 0 { "-" } else { "+" }, exponent.abs())
}

/// `x.toExponential(fraction)`, for a finite `x` that is not negative.
fn to_exponential(x: f64, fraction: usize) -> String {
    if !x.is_finite() {
        return js::string(x);
    }
    let (digits, exponent) = significant(x, fraction + 1);
    let digits = String::from_utf8(digits).unwrap_or_default();
    let point = if fraction > 0 { text!("{}.{}", &digits[..1], &digits[1..]) } else { digits };
    point + &exponent_suffix(exponent)
}

/// `Number(x.toPrecision(precision))`, for a finite `x` that is not negative.
fn to_precision(x: f64, precision: usize) -> f64 {
    if !x.is_finite() {
        return x;
    }
    let (digits, exponent) = significant(x, precision);
    let digits = String::from_utf8(digits).unwrap_or_default();
    text!("0.{digits}e{}", exponent + 1).parse().unwrap_or(f64::NAN)
}

#[derive(Clone, Copy)]
struct Insets {
    gap: f64,
    // Space a section keeps for its header, and around its children on the other three sides.
    header: f64,
    short: f64,
    side: f64,
}

#[derive(Clone)]
struct Area {
    node: usize,
    parent: Option<usize>,
    // Position among the top-level nodes of the branch this box belongs to, which picks its color.
    series: usize,
    // A leaf's own value, or the sum of the leaves under a section.
    value: f64,
    children: Vec<usize>,
    // Small sections give their header space to their children.
    headed: bool,
    header: f64,
    x: f64,
    y: f64,
    w: f64,
    h: f64,
}

fn clamp(v: f64, low: f64, high: f64) -> f64 {
    if v >= low { js::min(v, high) } else { low }
}

// Lays out the boxes in the rectangle as one squarified treemap: rows are added along the
// shorter side, and a row stops growing when another box would make its boxes less square.
#[allow(clippy::too_many_arguments)]
fn squarify(all: &mut [Area], boxes: &[usize], total: f64, mut x: f64, mut y: f64, mut w: f64, mut h: f64, gap: f64) {
    let mut rest = total;
    let mut from = 0;
    while from < boxes.len() {
        let scale = (w * h) / rest;
        let side = js::min(w, h);
        let mut sum = all[boxes[from]].value * scale;
        let largest = sum;
        let mut worst = js::max((side * side * largest) / (sum * sum), (sum * sum) / (side * side * largest));
        let mut to = from + 1;
        while to < boxes.len() {
            let smallest = all[boxes[to]].value * scale;
            let next = sum + smallest;
            let ratio = js::max((side * side * largest) / (next * next), (next * next) / (side * side * smallest));
            if ratio > worst {
                break;
            }
            worst = ratio;
            sum = next;
            to += 1;
        }

        let thickness = sum / side;
        let mut offset = 0.0;
        for i in from..to {
            let b = &mut all[boxes[i]];
            let length = if i == to - 1 { side - offset } else { (b.value * scale) / thickness };
            let across = w >= h;
            let bx = if across { x } else { x + offset };
            let by = if across { y + offset } else { y };
            let bw = if across { thickness } else { length };
            let bh = if across { length } else { thickness };
            // Omit the gap if it would erase the box.
            let gx = if js::round(bx + bw - gap / 2.0) > js::round(bx + gap / 2.0) { gap / 2.0 } else { 0.0 };
            let gy = if js::round(by + bh - gap / 2.0) > js::round(by + gap / 2.0) { gap / 2.0 } else { 0.0 };
            b.x = js::round(bx + gx);
            b.y = js::round(by + gy);
            b.w = js::round(bx + bw - gx) - b.x;
            b.h = js::round(by + bh - gy) - b.y;
            offset += length;
            rest -= b.value;
        }
        if w >= h {
            x += thickness;
            w -= thickness;
        } else {
            y += thickness;
            h -= thickness;
        }
        from = to;
    }
}

#[allow(clippy::too_many_arguments)]
fn place(all: &mut [Area], placed: &mut Vec<usize>, children: &[usize], x: f64, y: f64, w: f64, h: f64, gap: f64) {
    let mut shown: Vec<usize> = children.iter().copied().filter(|&b| all[b].value > 0.0).collect();
    shown.sort_by(|&a, &b| all[b].value.partial_cmp(&all[a].value).unwrap_or(std::cmp::Ordering::Equal));
    let total = shown.iter().fold(0.0, |total, &b| total + all[b].value);
    if shown.is_empty() || !total.is_finite() {
        return;
    }
    let w = js::max(0.0, w);
    let h = js::max(0.0, h);
    if w > 0.0 && h > 0.0 {
        squarify(all, &shown, total, x - gap / 2.0, y - gap / 2.0, w + gap, h + gap, gap);
    }
    for &k in &shown {
        let b = &mut all[k];
        let x0 = clamp(b.x, x, x + w);
        let y0 = clamp(b.y, y, y + h);
        b.w = clamp(b.x + b.w, x0, x + w) - x0;
        b.h = clamp(b.y + b.h, y0, y + h) - y0;
        b.x = x0;
        b.y = y0;
        placed.push(k);
    }
}

// Returns boxes with positive values, including zero-size boxes, parents before children.
fn layout_treemap(nodes: &[Node], roots: &[usize], width: f64, height: f64, insets: &Insets) -> (Vec<Area>, Vec<usize>) {
    let area = |node: usize, parent: Option<usize>, series: usize| {
        let n = &nodes[node];
        let value = match n.value {
            Some(value) if n.children.is_none() && value.is_finite() && value > 0.0 => value,
            _ => 0.0,
        };
        Area { node, parent, series, value, children: Vec::new(), headed: false, header: 0.0, x: 0.0, y: 0.0, w: 0.0, h: 0.0 }
    };
    let mut all: Vec<Area> = roots.iter().enumerate().map(|(index, &node)| area(node, None, index)).collect();
    let top: Vec<usize> = (0..all.len()).collect();
    let mut i = 0;
    while i < all.len() {
        for &node in nodes[all[i].node].children.iter().flatten() {
            let child = area(node, Some(i), all[i].series);
            let at = all.len();
            all[i].children.push(at);
            all.push(child);
        }
        i += 1;
    }
    for i in (0..all.len()).rev() {
        if let Some(parent) = all[i].parent {
            all[parent].value += all[i].value;
        }
    }

    let Insets { gap, header, short, side } = *insets;
    let mut placed = Vec::new();
    place(&mut all, &mut placed, &top, 0.0, 0.0, width, height, gap);
    let mut i = 0;
    while i < placed.len() {
        let k = placed[i];
        i += 1;
        if all[k].children.is_empty() {
            continue;
        }
        let b = &mut all[k];
        let top = if b.h - header - side >= 12.0 { header } else { short };
        b.headed = b.w > js::max(24.0, 2.0 * side) && b.h - top - side >= 8.0;
        b.header = if b.headed { top } else { 0.0 };
        let (x, y, w, h) = (b.x, b.y, b.w, b.h);
        let children = b.children.clone();
        if b.headed {
            place(&mut all, &mut placed, &children, x + side, y + top, w - 2.0 * side, h - top - side, gap);
        } else {
            place(&mut all, &mut placed, &children, x, y, w, h, gap);
        }
    }
    (all, placed)
}

const HEADER: f64 = 28.0;
const SHORT_HEADER: f64 = 18.0;
const SIDE: f64 = 6.0;
const LINE: f64 = 1.25;

fn title_part(raw: &str) -> String {
    js::trim(&esc(js::trim(&decode_entities(raw)))).to_string()
}

// Caps corners at a quarter of a small box's shorter side; 4px is the default radius.
fn corners(attrs: &str, b: &Area) -> String {
    let cap = js::min(b.w, b.h) / 4.0;
    let attrs = rounded(attrs);
    if cap < 4.0 { attrs.replacen("rx:var(--_r)", &text!("rx:min(var(--_r),{}px)", num(cap)), 1) } else { attrs }
}

fn option(config: &Config, key: &str, fallback: f64, min: f64, max: f64) -> f64 {
    let value = config.object("treemap").and_then(|c| c.number(key));
    value.filter(|&v| v >= min).map_or(fallback, |v| js::min(v, max))
}

impl Model for Treemap {
    fn render(&self, config: &Config, options: &RenderOptions) -> Result<Rendered> {
        let size = options.font_size.unwrap_or(16.0);
        let small = js::round(size * 0.875);
        let tiny = js::round(size * 0.75);
        let least = js::round(size * 0.5625);
        let measurer = options.measurer();
        let measurer = &*measurer;
        let treemap = config.object("treemap");
        let pad = options.padding.unwrap_or_else(|| option(config, "diagramPadding", 8.0, 0.0, 2000.0));

        // Mermaid sizes the diagram as ten times `nodeWidth` by ten times `nodeHeight`.
        let width = js::round(cap_width(options, option(config, "nodeWidth", 64.0, 1.0, 400.0) * 10.0, 200.0, 2.0 * pad));
        let height = js::round(option(config, "nodeHeight", 40.0, 1.0, 400.0) * 10.0);
        let show_values = treemap.and_then(|t| t.get("showValues")) != Some(&Value::Bool(false));
        let format = Format::new(treemap.and_then(|t| t.str("valueFormat")).unwrap_or(","));
        // Reduce gaps and insets as average leaf area shrinks.
        let leaves = self.nodes.iter().filter(|n| n.children.is_none() && n.value.is_some_and(|v| v.is_finite() && v > 0.0)).count();
        let crowd = js::min(1.0, js::max(0.0, ((width * height) / js::max(1.0, leaves as f64) / 800.0).log10()));
        let insets = Insets {
            gap: option(config, "padding", js::round(2.0 + 2.0 * crowd), 0.0, 200.0),
            header: HEADER,
            short: SHORT_HEADER,
            side: js::round(3.0 + 3.0 * crowd),
        };
        let (all, placed) = layout_treemap(&self.nodes, &self.roots, width, height, &insets);

        let title = layout_label(self.title.as_deref().unwrap_or_default(), false, measurer, size, title_room(options), style::BOLD);
        let title_height = if title.height > 0.0 { title.height + 8.0 } else { 0.0 };
        let left = pad + js::max(0.0, (title.width - width) / 2.0);
        let top = pad + title_height;

        let mut sections = String::new();
        let mut leaves = String::new();
        for &k in &placed {
            let b = &all[k];
            let node = &self.nodes[b.node];
            let style = resolve_style(&node.styles);
            let color = series_color(b.series);
            let x = left + b.x;
            let y = top + b.y;
            let decoded = decode_entities(&node.name);
            let name = js::trim(&decoded);
            let value = if show_values { format.format(b.value) } else { String::new() };
            let group = text!(r#"data-id="{}">"#, esc_text(&node.name));
            // Include headerless ancestors in tooltips because their children cover them.
            let own = title_part(&node.name);
            let mut path = Vec::new();
            let mut p = b.parent;
            while let Some(parent) = p.map(|p| &all[p]).filter(|p| !p.headed) {
                let section = title_part(&self.nodes[parent.node].name);
                if !section.is_empty() {
                    path.push(section);
                }
                p = parent.parent;
            }
            path.reverse();
            if !own.is_empty() {
                path.push(own.clone());
            }
            let full = path.join(" › ");
            let tooltip = |drawn: Option<&str>| {
                if full.is_empty() || (drawn == Some(name) && full == own) { String::new() } else { text!("<title>{full}</title>") }
            };
            let rect = text!(r#"<rect x="{}" y="{}" width="{}" height="{}" fill="{color}""#, num(x), num(y), num(b.w), num(b.h));
            // Inline font sizes override SVG attributes, so truncate instead of shrinking.
            let fixed = style.font_size;
            let text_style = (if style.bold { style::BOLD } else { 0 }) | (if style.italic { style::ITALIC } else { 0 });
            let ink = if sets_fill(&style.shape) { ink_fill(&style.shape, &style.text, None) } else { series_ink_fill(b.series) };
            let classes = class_names(node.class_selector.as_deref().unwrap_or_default());

            if node.children.is_some() {
                let mut text = String::new();
                let mut drawn = None;
                if b.headed {
                    let short = b.header < HEADER;
                    let label_size = fixed.unwrap_or(if short { tiny } else { small });
                    let value_size = fixed.unwrap_or(tiny);
                    let room = b.w - 2.0 * SIDE - 4.0;
                    let value_width = if value.is_empty() { 0.0 } else { measurer.width(&value, value_size, text_style) };
                    let with_value = !short && value_width > 0.0 && room - value_width - 12.0 >= 3.0 * label_size;
                    let label = if label_size * LINE < b.header {
                        let max = if with_value { room - value_width - 12.0 } else { room };
                        fit_text(name, max, label_size, label_size, measurer, text_style | style::BOLD)
                    } else {
                        None
                    };
                    let baseline = y + b.header / 2.0 + 1.0;
                    if let Some(label) = &label {
                        let own_size = if short { text!(r#" font-size="{}""#, js::string(label_size)) } else { String::new() };
                        put!(
                            text,
                            r#"<text x="{}" y="{}" font-weight="var(--_hw)"{own_size}{ink}{}>{}</text>"#,
                            num(x + SIDE + 2.0),
                            num(baseline + label_size * 0.35),
                            style.text,
                            esc(&label.text)
                        );
                    }
                    drawn = label.map(|label| label.text);
                    if with_value && value_size * LINE <= HEADER {
                        put!(
                            text,
                            r#"<text class="pele-value" x="{}" y="{}" font-size="{}" text-anchor="end"{}{}>{}</text>"#,
                            num(x + b.w - SIDE - 2.0),
                            num(baseline + value_size * 0.35),
                            js::string(tiny),
                            if ink.is_empty() { r#" fill="var(--_m)""# } else { &ink },
                            style.text,
                            esc(&value)
                        );
                    }
                }
                // A section is a tint of its color, unless a class gives it a fill of its own. Headerless
                // sections draw no box, so their children blend into the grid.
                let tint = if sets_fill(&style.shape) { "" } else { r#" fill-opacity="0.12""# };
                let shape = if b.headed {
                    text!("{rect}{}/>", corners(&text!(r#"{tint} stroke="{color}"{}"#, style.shape), b))
                } else {
                    text!(r#"<rect x="{}" y="{}" width="{}" height="{}" fill="none"/>"#, num(x), num(y), num(b.w), num(b.h))
                };
                put!(sections, r#"<g class="pele-node pele-section{classes}" {group}{}{shape}{text}</g>"#, tooltip(drawn.as_deref()));
                continue;
            }

            let mut text = String::new();
            let room = b.w - 8.0;
            let smallest = fixed.unwrap_or(least);
            let tallest = match fixed {
                None => js::min(size, ((b.h - 4.0) / LINE).floor()),
                Some(fixed) if fixed * LINE <= b.h - 4.0 => fixed,
                Some(_) => 0.0,
            };
            let label = if tallest >= smallest { fit_text(name, room, tallest, smallest, measurer, text_style) } else { None };
            if let Some(label) = &label {
                let cx = num(x + b.w / 2.0);
                let cy = y + b.h / 2.0;
                let value_size = fixed.unwrap_or_else(|| js::max(least, js::round(label.size * 0.8)));
                let lines = (label.size + value_size) * LINE;
                let line = |y: f64, size: f64, class: &str, body: &str| {
                    text!(r#"<text{class} x="{cx}" y="{}" font-size="{}"{ink}{}>{}</text>"#, num(y + size * 0.35), num(size), style.text, esc(body))
                };
                if !value.is_empty() && lines <= b.h - 4.0 && measurer.width(&value, value_size, text_style) <= room {
                    let first = cy - lines / 2.0 + (label.size * LINE) / 2.0;
                    let second = cy + lines / 2.0 - (value_size * LINE) / 2.0;
                    text = line(first, label.size, "", &label.text) + &line(second, value_size, r#" class="pele-value""#, &value);
                } else {
                    text = line(cy, label.size, "", &label.text);
                }
            }
            put!(
                leaves,
                r#"<g class="pele-node pele-leaf{classes}" {group}{}{rect}{}/>{text}</g>"#,
                tooltip(label.as_ref().map(|label| label.text.as_str())),
                corners(&style.shape, b)
            );
        }

        let total_width = (js::max(width, title.width) + 2.0 * pad).ceil();
        let total_height = (height + title_height + 2.0 * pad).ceil();
        let mut content = label_svg(&title, total_width / 2.0, pad + title.height / 2.0, TITLE_ATTRS, None);
        if !sections.is_empty() {
            put!(content, r#"<g class="pele-sections" font-size="{}">{sections}</g>"#, js::string(small));
        }
        if !leaves.is_empty() {
            put!(content, r#"<g class="pele-leaves" text-anchor="middle" fill="var(--_bg)">{leaves}</g>"#);
        }
        let svg = svg_document("treemap", total_width, total_height, size, options, &self.acc, &content);
        Ok(Rendered { svg, width: total_width, height: total_height, links: Vec::new() })
    }
}
