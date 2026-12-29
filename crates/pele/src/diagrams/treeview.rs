use super::common::fit_width::{tighten, title_room};
use super::common::literal_label::{left_label_svg, literal_label};
use super::common::tokens::{ACC_DESCR, ACC_TITLE, END, Memo, Reader, Titles, TokenType, literal, title_before};
use crate::core::{Diagram, Model, Source};
use crate::error::{PeleError, Result, locate};
use crate::js;
use crate::regex;
use crate::svg::builder::{esc, esc_text, label_svg, num};
use crate::svg::root::{Accessible, svg_document};
use crate::svg::theme::{FONT_MONO, ROUNDED, class_names};
use crate::svg::title::TITLE_ATTRS;
use crate::text::entities::decode_entities;
use crate::text::label::{Label, layout_label};
use crate::text::measurer::style;
use crate::types::{MonospacePart, RenderOptions, Rendered};
use crate::value::{Config, Value};

pub static DIAGRAM: Diagram = Diagram { section: "treeView", keep_comments: false, math: false, parse };

const T_KEYWORD: usize = 0;
const T_ACC_DESCR: usize = 1;
const T_ACC_TITLE: usize = 2;
const T_TITLE: usize = 3;
const T_CLASS_ANNOTATION: usize = 4;
const T_ICON_ANNOTATION: usize = 5;
const T_DESC_ANNOTATION: usize = 6;
const T_INDENTATION: usize = 7;
const T_QUOTED_NAME: usize = 8;
const T_BARE_NAME: usize = 11;

static TOKENS: [TokenType; 12] = [
    TokenType::keyword("treeView-beta").or_longer(&[T_BARE_NAME]),
    ACC_DESCR,
    ACC_TITLE,
    TokenType::scan("TITLE", |src, at, _| {
        title_before(src, at, |rest| rest.is_empty() || rest.starts_with("%%") || rest.starts_with(['\n', '\r']))
    }),
    TokenType::scan("CLASS_ANNOTATION", class_annotation),
    TokenType::scan("ICON_ANNOTATION", icon_annotation),
    TokenType::scan("DESC_ANNOTATION", |src, at, _| {
        let from = literal(src, blanks(src, at)?, "##")?;
        Some(from + src[from..].find(['\n', '\r']).unwrap_or(src.len() - from))
    }),
    TokenType::scan("INDENTATION", |src, at, _| blanks(src, at)),
    TokenType::scan("QUOTED_NAME", |src, at, _| {
        let quote = js::char_at(src, at).filter(|c| matches!(c, '"' | '\''))?;
        js::index_of(src, if quote == '"' { "\"" } else { "'" }, at + 1).map(|close| close + 1)
    }),
    TokenType::scan("ML_COMMENT", |src, at, _| {
        literal(src, at, "%%").map(|from| from + src[from..].find('\n').unwrap_or(src.len() - from))
    })
    .hidden(),
    TokenType::scan("NL", |src, at, _| literal(src, at, "\n").or_else(|| literal(src, at, "\r\n"))).hidden(),
    TokenType::scan("BARE_NAME", bare_name),
];

fn is_blank(b: u8) -> bool {
    b == b' ' || b == b'\t'
}

fn skip_blanks(src: &str, at: usize) -> usize {
    src.len() - src[at..].trim_start_matches([' ', '\t']).len()
}

// `[ \t]+`
fn blanks(src: &str, at: usize) -> Option<usize> {
    let end = skip_blanks(src, at);
    (end > at).then_some(end)
}

// The end of `[\w-]*` at `at`.
fn name_chars(src: &str, at: usize) -> usize {
    src.len() - src[at..].trim_start_matches(|c: char| js::is_word(c) || c == '-').len()
}

// `[ \t]+:::[ \t]*[A-Za-z_][\w-]*`
fn class_annotation(src: &str, at: usize, _: &mut Memo) -> Option<usize> {
    let from = skip_blanks(src, literal(src, blanks(src, at)?, ":::")?);
    js::char_at(src, from).filter(|&c| c.is_ascii_alphabetic() || c == '_')?;
    Some(name_chars(src, from + 1))
}

// `[ \t]+icon\([\w-]*(?::[\w-]+)?\)`
fn icon_annotation(src: &str, at: usize, _: &mut Memo) -> Option<usize> {
    let mut end = name_chars(src, literal(src, blanks(src, at)?, "icon(")?);
    if let Some(pack) = literal(src, end, ":") {
        let name = name_chars(src, pack);
        if name > pack {
            end = name;
        }
    }
    literal(src, end, ")")
}

fn annotation_at(src: &str, at: usize) -> bool {
    let rest = &src[at..];
    if rest.starts_with("##") || rest.starts_with("icon(") {
        return true;
    }
    let Some(after) = rest.strip_prefix(":::") else { return false };
    after.trim_start_matches([' ', '\t']).starts_with(|c: char| c.is_ascii_alphabetic() || c == '_')
}

// The pattern looks ahead from every blank for an annotation, which rescans long runs of blanks.
// This looks once per run.
fn bare_name(src: &str, at: usize, _: &mut Memo) -> Option<usize> {
    let b = src.as_bytes();
    if is_blank(b[at]) || matches!(b[at], b'\n' | b'\r' | b'"' | b'\'') {
        return None;
    }
    let rest = &src[at..];
    if rest.starts_with(":::") || rest.starts_with("icon(") || rest.starts_with("##") {
        return None;
    }
    let mut i = at + 1;
    while i < b.len() {
        let c = b[i];
        if c == b'\n' || c == b'\r' {
            break;
        }
        if is_blank(c) {
            let j = skip_blanks(src, i + 1);
            if annotation_at(src, j) {
                break;
            }
            i = j;
        } else {
            i += 1;
        }
    }
    // A name ends only before an ASCII character or at the end.
    Some(i)
}

#[derive(Default)]
struct Entry {
    indent: usize,
    name: String,
    class: Option<String>,
    icon: Option<String>,
    description: Option<String>,
}

fn parse_tree(src: &str) -> Result<(Titles, Vec<Entry>)> {
    let mut r = Reader::new(src, &TOKENS)?;
    let mut titles = Titles::default();
    let mut entries = Vec::new();
    r.expect(T_KEYWORD)?;
    loop {
        match r.kind() {
            T_ACC_DESCR => titles.set_acc_descr(r.take()),
            T_ACC_TITLE => titles.set_acc_title(r.take()),
            T_TITLE => titles.set_title(r.take()),
            _ => break,
        }
    }
    while r.kind() != END {
        let mut entry = Entry::default();
        if r.kind() == T_INDENTATION {
            entry.indent = r.take().len();
        }
        match r.kind() {
            T_QUOTED_NAME => {
                let text = r.take();
                entry.name = text[1..text.len() - 1].into();
            }
            T_BARE_NAME => entry.name = r.take().trim_end_matches([' ', '\t']).into(),
            _ => return Err(r.fail("a name")),
        }
        loop {
            match r.kind() {
                T_CLASS_ANNOTATION => entry.class = Some(js::trim(&js::trim(r.take())[3..]).into()),
                T_ICON_ANNOTATION => {
                    let text = js::trim(r.take());
                    entry.icon = Some(text[5..text.len() - 1].into());
                }
                T_DESC_ANNOTATION => entry.description = Some(js::trim(&js::trim(r.take())[2..]).into()),
                _ => break,
            }
        }
        entries.push(entry);
    }
    Ok((titles, entries))
}

// Mermaid's box-drawing preprocessor: turns `├──`, `└──`, `│` (and the heavy variants) into the
// indentation the grammar reads.

fn is_box(c: char) -> bool {
    matches!(c, '─' | '━' | '│' | '┃' | '└' | '┗' | '├' | '┣')
}

fn is_branch(c: char) -> bool {
    matches!(c, '└' | '┗' | '├' | '┣')
}

fn is_dash(c: char) -> bool {
    matches!(c, '─' | '━')
}

// `^[\s│┃]+$`
fn decoration_only(line: &str) -> bool {
    !line.is_empty() && line.chars().all(|c| js::is_space(c) || matches!(c, '│' | '┃'))
}

// `^[\s─━│┃└┗├┣]+$`
fn box_only(line: &str) -> bool {
    !line.is_empty() && line.chars().all(|c| js::is_space(c) || is_box(c))
}

fn passes(line: &str) -> bool {
    let rest = js::trim_start(line);
    let metadata = || {
        if rest.strip_prefix("title").is_some_and(|r| r.starts_with([' ', '\t'])) {
            return true;
        }
        if let Some(r) = rest.strip_prefix("accTitle") {
            return r.trim_start_matches([' ', '\t']).starts_with(':');
        }
        rest.strip_prefix("accDescr").is_some_and(|r| r.trim_start_matches([' ', '\t']).starts_with([':', '{']))
    };
    rest.is_empty() || rest.starts_with("%%") || metadata()
}

const INDENT_UNIT: &str = "    ";

// A rewritten line: the line of the original it came from, from 0, and for a branch, where its
// content starts in the original with tabs expanded, in UTF-16 units, and the indent written for it.
struct Kept {
    line: usize,
    branch: Option<(usize, usize)>,
}

fn line_start(text: &str, line: usize) -> usize {
    let mut at = 0;
    for _ in 1..line {
        at = js::index_of(text, "\n", at).map_or(0, |n| n + 1);
    }
    at
}

// The byte `units` UTF-16 units after `from`.
fn after_units(text: &str, from: usize, units: usize) -> usize {
    let mut count = 0;
    for (n, c) in text[from..].char_indices() {
        if count >= units {
            return from + n;
        }
        count += c.len_utf16();
    }
    text.len()
}

// Undo four-space tab expansion.
fn before_tabs(line: &str, at: usize) -> usize {
    let (mut i, mut n) = (0, 0);
    for c in line.chars() {
        for _ in 0..c.len_utf16() {
            if n >= at {
                return i;
            }
            n += if c == '\t' { 4 } else { 1 };
            i += 1;
        }
    }
    i
}

fn box_fail(input: &str, index: usize, message: &str) -> PeleError {
    let line = locate(input, line_start(input, index + 1)).line;
    PeleError { line, ..PeleError::syntax(text!("Line {line}: {message}")) }
}

fn preprocess_box_drawing(input: &str) -> Result<Option<(String, Vec<Kept>)>> {
    if !input.contains(is_box) {
        return Ok(None);
    }
    let lines: Vec<&str> = input.split('\n').collect();
    let Some(keyword) = lines.iter().position(|line| js::trim(line) == "treeView-beta") else { return Ok(None) };

    let content: Vec<String> = lines[keyword + 1..]
        .iter()
        .filter(|line| !passes(line) && !decoration_only(line))
        .map(|line| line.replace('\t', INDENT_UNIT))
        .collect();
    if !content.iter().any(|line| line.contains(is_box)) {
        return Ok(None);
    }
    let segment_width = content
        .iter()
        .find_map(|line| line.find(is_branch).map(|at| js::len16(&line[..at])).filter(|&at| at > 0))
        .unwrap_or(4);

    let mut out: Vec<String> = Vec::new();
    let mut kept = Vec::new();
    for (i, line) in lines.iter().enumerate().take(keyword + 1) {
        out.push(line.to_string());
        kept.push(Kept { line: i, branch: None });
    }
    for (i, line) in lines.iter().enumerate().skip(keyword + 1) {
        if passes(line) {
            out.push(line.to_string());
            kept.push(Kept { line: i, branch: None });
            continue;
        }
        if decoration_only(line) {
            continue;
        }
        let normalized = line.replace('\t', INDENT_UNIT);
        if let Some(at) = normalized.find(is_branch) {
            let depth = js::round(js::len16(&normalized[..at]) as f64 / segment_width as f64) + 1.0;
            let mut pos = at + normalized[at..].chars().next().map_or(0, char::len_utf8);
            pos = normalized.len() - normalized[pos..].trim_start_matches(is_dash).len();
            pos = normalized.len() - normalized[pos..].trim_start_matches(' ').len();
            let content = js::trim_end(&normalized[pos..]);
            if content.is_empty() {
                return Err(box_fail(input, i, "Empty node — expected a filename or directory name after the box-drawing prefix"));
            }
            let indent = INDENT_UNIT.repeat(depth as usize);
            kept.push(Kept { line: i, branch: Some((js::len16(&normalized[..pos]), indent.len())) });
            out.push(indent + content);
        } else if box_only(&normalized) {
            continue;
        } else if normalized.contains(is_box) {
            // A name that happens to contain a box character, such as "Section ─ A.txt", is a root item.
            out.push(line.to_string());
            kept.push(Kept { line: i, branch: None });
        } else if normalized.starts_with(js::is_space) {
            return Err(box_fail(
                input,
                i,
                "Unexpected indentation without box-drawing characters. In box-drawing format, use ├── or └── prefixes for indented nodes.",
            ));
        } else {
            out.push(line.to_string());
            kept.push(Kept { line: i, branch: None });
        }
    }
    Ok(Some((out.join("\n"), kept)))
}

// Reads the source, accepting box-drawing input. Errors name lines of the original text.
fn read_tree(source: &str) -> Result<(Titles, Vec<Entry>)> {
    let Some((text, kept)) = preprocess_box_drawing(source)? else { return parse_tree(source) };
    let error = match parse_tree(&text) {
        Ok(tree) => return Ok(tree),
        Err(error) if text == source => return Err(error),
        Err(error) => error,
    };
    let Some(row) = error.line.checked_sub(1).and_then(|line| kept.get(line)) else { return Err(error) };
    let line = row.line + 1;
    let at = match (error.column, row.branch) {
        (0, _) => 0,
        (column, Some((pos, indent))) => before_tabs(source.split('\n').nth(row.line).unwrap_or_default(), pos + (column - 1).saturating_sub(indent)),
        (column, None) => column - 1,
    };
    let start = line_start(source, line);
    let written = locate(source, after_units(source, start, at));
    let head = error.message.find('\n').unwrap_or(error.message.len());
    let rest = &error.message[head..];
    let head = regex!(r"(?i)\bline\s+(\d+)\b").replace_all(&error.message[..head], |m: &regex_lite::Captures| {
        if m[1].parse::<usize>().ok() == Some(error.line) { text!("line {}", written.line) } else { m[0].to_string() }
    });
    let rest = if error.snippet.is_empty() { rest.to_string() } else { rest.replacen(&error.snippet, &written.snippet, 1) };
    Err(PeleError {
        message: head.into_owned() + &rest,
        line: written.line,
        column: if error.column > 0 { written.column } else { 0 },
        snippet: if error.snippet.is_empty() { String::new() } else { written.snippet },
        ..error
    })
}

struct Node {
    name: String,
    directory: bool,
    // An icon name as written (`pack:name`, `file`, `folder`), or `none` to hide the icon.
    icon: Option<String>,
    class: Option<String>,
    description: Option<String>,
    children: Vec<usize>,
}

struct TreeView {
    title: Option<String>,
    acc: Accessible,
    nodes: Vec<Node>,
    // The top-level entries.
    roots: Vec<usize>,
}

fn parse(source: Source) -> Result<Box<dyn Model>> {
    let (titles, entries) = read_tree(source.text)?;
    // Mermaid's treeView database: nodes arrive in source order with their indentation.
    let mut nodes: Vec<Node> = Vec::new();
    let mut roots = Vec::new();
    let mut stack: Vec<(usize, usize)> = Vec::new();
    for entry in entries {
        let directory = entry.name.ends_with('/');
        let name = if directory { entry.name[..entry.name.len() - 1].to_string() } else { entry.name };
        while stack.last().is_some_and(|&(_, level)| entry.indent <= level) {
            stack.pop();
        }
        let index = nodes.len();
        match stack.last() {
            None => roots.push(index),
            Some(&(parent, _)) => nodes[parent].children.push(index),
        }
        stack.push((index, entry.indent));
        nodes.push(Node {
            name,
            directory,
            icon: entry.icon.map(|icon| if icon.is_empty() { "none".into() } else { icon }),
            class: entry.class.filter(|class| !class.is_empty()),
            description: entry.description.filter(|description| !description.is_empty()),
            children: Vec::new(),
        });
    }
    let (title, acc) = titles.finish(source.title);
    Ok(Box::new(TreeView { title, acc, nodes, roots }))
}

// Mermaid's name for its built-in pack. Only `file` and `folder` are built in; every other icon
// name is offered to the host's icon resolver.
const BUILTIN_PACK: &str = "mermaid-treeview";

// Outlines on a 24 by 24 grid.
fn glyph(name: &str) -> Option<&'static str> {
    match name {
        "folder" => Some("M3 6.5A1.5 1.5 0 0 1 4.5 5h4.6l2.4 2.5h8A1.5 1.5 0 0 1 21 9v9a1.5 1.5 0 0 1-1.5 1.5h-15A1.5 1.5 0 0 1 3 18z"),
        "file" => Some("M6.5 3h7L19 8.5v11a1.5 1.5 0 0 1-1.5 1.5h-11A1.5 1.5 0 0 1 5 19.5v-15A1.5 1.5 0 0 1 6.5 3zM13.5 3v5.5H19"),
        _ => None,
    }
}

struct IconConfig<'a> {
    show_icons: bool,
    default_pack: &'a str,
    filename_icons: Option<&'a Config>,
    extension_icons: Option<&'a Config>,
}

fn icon_config(config: &Config) -> IconConfig<'_> {
    let c = config.object("treeView");
    IconConfig {
        show_icons: c.and_then(|c| c.get("showIcons")).is_some_and(Value::truthy),
        default_pack: c.and_then(|c| c.str("defaultIconPack")).unwrap_or_default(),
        filename_icons: c.and_then(|c| c.object("filenameIcons")),
        extension_icons: c.and_then(|c| c.object("extensionIcons")),
    }
}

// A file's icon from the configured maps. A file name wins over an extension, and extensions
// match in lower case with or without the leading dot.
fn detect_icon<'a>(name: &str, config: &IconConfig<'a>) -> Option<&'a str> {
    let own = |map: Option<&'a Config>, key: &str| map.and_then(|map| map.str(key));
    if let Some(by_name) = own(config.filename_icons, name).filter(|icon| !icon.is_empty()) {
        return Some(by_name);
    }
    let dot = name.rfind('.').filter(|&dot| dot > 0)?;
    let ext = name[dot..].to_lowercase();
    own(config.extension_icons, &ext).or_else(|| own(config.extension_icons, &ext[1..]))
}

fn qualify_icon(icon: &str, default_pack: &str) -> String {
    if icon.contains(':') {
        icon.into()
    } else if glyph(icon).is_some() || default_pack.is_empty() {
        text!("{BUILTIN_PACK}:{icon}")
    } else {
        text!("{default_pack}:{icon}")
    }
}

// The qualified icon name for a node, or `None` when it shows none. An `icon()` annotation
// always wins; otherwise icons appear only with `showIcons`.
fn node_icon(node: &Node, config: &IconConfig) -> Option<String> {
    match node.icon.as_deref() {
        Some("none") => return None,
        Some(icon) => return Some(qualify_icon(icon, config.default_pack)),
        None => {}
    }
    if !config.show_icons {
        return None;
    }
    if !node.directory {
        match detect_icon(&node.name, config) {
            Some("none") => return None,
            Some(detected) if !detected.is_empty() => return Some(qualify_icon(detected, config.default_pack)),
            _ => {}
        }
    }
    Some(text!("{BUILTIN_PACK}:{}", if node.directory { "folder" } else { "file" }))
}

const ICON_GAP: f64 = 6.0;
const DESC_GAP: f64 = 16.0;
const GUIDE_INSET: f64 = 7.0;
const ELBOW: f64 = 4.0;
const HIGHLIGHT_OVERHANG: f64 = 4.0;

fn setting(config: &Config, key: &str, fallback: f64, min: f64, max: f64) -> f64 {
    let value = config.object("treeView").and_then(|c| c.number(key));
    value.filter(|&v| v >= min && v <= max).unwrap_or(fallback)
}

struct Row {
    node: usize,
    x: f64,
    cy: f64,
    icon: Option<String>,
    text: String,
    label_x: f64,
    highlighted: bool,
    label: Option<Label>,
    description: Option<Label>,
    top: f64,
    height: f64,
}

impl Model for TreeView {
    fn render(&self, config: &Config, options: &RenderOptions) -> Result<Rendered> {
        tighten(options, |tight| Ok(self.draw(config, options, tight)))
    }
}

impl TreeView {
    fn draw(&self, config: &Config, options: &RenderOptions, tight: bool) -> Rendered {
        let size = options.font_size.unwrap_or(16.0);
        let measurer = options.measurer();
        let measurer = &*measurer;
        let pad = options.padding.unwrap_or(8.0);
        let icons = icon_config(config);
        let mono = options.monospace.contains(&MonospacePart::Files);
        let family = if mono { text!(r#" font-family="{FONT_MONO}""#) } else { String::new() };
        let max_width = options.max_width.unwrap_or(320.0);

        let padding_x = setting(config, "paddingX", 5.0, 0.0, 100.0);
        let padding_y = setting(config, "paddingY", 2.0, 0.0, 100.0);
        let row_indent = setting(config, "rowIndent", 15.0, 0.0, 400.0);
        let line_thickness = setting(config, "lineThickness", 1.0, 0.25, 12.0);
        let mut max_depth = 0.0;
        if tight {
            let mut depths: Vec<(usize, f64)> = self.roots.iter().map(|&node| (node, 0.0)).collect();
            let mut i = 0;
            while i < depths.len() {
                let (node, depth) = depths[i];
                max_depth = js::max(max_depth, depth);
                depths.extend(self.nodes[node].children.iter().map(|&child| (child, depth + 1.0)));
                i += 1;
            }
        }
        let step = if tight {
            js::min(row_indent + padding_x, js::max(2.0, (max_width - 120.0) / js::max(1.0, max_depth)))
        } else {
            row_indent + padding_x
        };
        let row_height = js::round(size * 1.5) + 2.0 * padding_y;
        let icon_size = size;

        let title_width = if tight { title_room(options) } else { 4000.0 };
        let title = layout_label(self.title.as_deref().unwrap_or_default(), false, measurer, size, title_width, style::BOLD);
        let title_height = if title.height > 0.0 { title.height + 12.0 } else { 0.0 };

        // Siblings line up: when one entry of a folder has an icon, the others leave room for one.
        let has_icon = |list: &[usize]| list.iter().any(|&child| node_icon(&self.nodes[child], &icons).is_some());
        let mut rows: Vec<Row> = Vec::new();
        let mut row_of = vec![0; self.nodes.len()];
        let mut pending: Vec<(usize, f64, bool)> = Vec::new();
        let push = |pending: &mut Vec<(usize, f64, bool)>, list: &[usize], depth: f64| {
            let slot = has_icon(list);
            pending.extend(list.iter().rev().map(|&node| (node, depth, slot)));
        };
        push(&mut pending, &self.roots, 0.0);
        let mut label_right = 0.0;
        let mut any_highlight = false;
        let mut rows_height = 0.0;
        while let Some((index, depth, slot)) = pending.pop() {
            let node = &self.nodes[index];
            let x = depth * step;
            let text = decode_entities(&node.name).into_owned();
            let label_x = x + if slot { icon_size + ICON_GAP } else { 0.0 };
            let room = js::max(40.0, max_width - 2.0 * pad - 2.0 * HIGHLIGHT_OVERHANG - label_x);
            let text_style = (if node.directory { style::BOLD } else { 0 }) | (if mono { style::MONO } else { 0 });
            let label = tight.then(|| literal_label(&text, measurer, size, room, text_style));
            let description = node
                .description
                .as_deref()
                .filter(|_| tight)
                .map(|description| literal_label(&decode_entities(description), measurer, size, room, style::ITALIC));
            let width = label.as_ref().map_or_else(|| measurer.width(&text, size, text_style), |label| label.width);
            if label_x + width > label_right {
                label_right = label_x + width;
            }
            let highlighted = node.class.as_deref().is_some_and(|class| class.split(js::is_space).any(|name| name == "highlight"));
            any_highlight |= highlighted;
            let label_height = label.as_ref().map_or(0.0, |label| label.height);
            let height = if tight {
                js::max(row_height, label_height + description.as_ref().map_or(0.0, |d| d.height) + 2.0 * padding_y)
            } else {
                row_height
            };
            let cy = rows_height + if tight { padding_y + js::max(icon_size, label_height) / 2.0 } else { height / 2.0 };
            let icon = node_icon(node, &icons);
            row_of[index] = rows.len();
            rows.push(Row { node: index, x, cy, icon, text, label_x, highlighted, label, description, top: rows_height, height });
            rows_height += height;
            push(&mut pending, &node.children, depth + 1.0);
        }

        let desc_x = label_right + DESC_GAP;
        let mut width = label_right;
        for row in &rows {
            let Some(description) = &self.nodes[row.node].description else { continue };
            let w = row.description.as_ref().map_or_else(|| measurer.width(&decode_entities(description), size, style::ITALIC), |d| d.width);
            width = js::max(width, if tight { row.label_x } else { desc_x } + w);
        }
        width = js::max(width, title.width);
        let inset = pad + if any_highlight { HIGHLIGHT_OVERHANG } else { 0.0 };
        let top = pad + title_height;
        let total_width = (width + 2.0 * inset).ceil();
        let total_height = (top + rows_height + pad).ceil();

        let mut guides = String::new();
        for row in &rows {
            let children = &self.nodes[row.node].children;
            let Some(&last) = children.last() else { continue };
            let gx = inset + row.x + GUIDE_INSET;
            let tick = js::max(gx, inset + row.x + step - padding_x);
            let last = top + rows[row_of[last]].cy;
            let r = js::min(ELBOW, tick - gx);
            let mut d = text!("M{},{}V{}", num(gx), num(top + row.top + row.height - 2.0), num(last - r));
            if r > 0.0 {
                put!(d, "Q{},{} {},{}H{}", num(gx), num(last), num(gx + r), num(last), num(tick));
            }
            if tick > gx {
                for &child in &children[..children.len() - 1] {
                    put!(d, "M{},{}H{}", num(gx), num(top + rows[row_of[child]].cy), num(tick));
                }
            }
            put!(guides, r#"<path d="{d}"/>"#);
        }

        let baseline = size * 0.35;
        let mut body = String::new();
        for row in &rows {
            let node = &self.nodes[row.node];
            let cy = top + row.cy;
            let weight = if node.directory { r#" font-weight="var(--_hw)""# } else { "" };
            let mut inner = String::new();
            if row.highlighted {
                let x = inset + row.x - HIGHLIGHT_OVERHANG;
                put!(
                    inner,
                    r#"<rect class="pele-tree-highlight" x="{}" y="{}" width="{}" height="{}" fill="var(--_c)" fill-opacity="0.14"{ROUNDED}/>"#,
                    num(x),
                    num(top + row.top + 1.0),
                    num(total_width - inset + HIGHLIGHT_OVERHANG - x),
                    num(row.height - 2.0)
                );
            }
            if let Some(icon) = &row.icon {
                let name = icon.strip_prefix(BUILTIN_PACK).and_then(|rest| rest.strip_prefix(':')).unwrap_or_default();
                let outline = glyph(name).or_else(|| glyph(if node.directory { "folder" } else { "file" })).unwrap_or_default();
                let drawn = options
                    .icons
                    .as_ref()
                    .and_then(|icons| icons(icon))
                    .unwrap_or_else(|| text!(r#"<path d="{outline}" stroke="var(--_m)" stroke-width="1.5"/>"#));
                put!(
                    inner,
                    r#"<svg class="pele-icon" data-icon="{}" x="{}" y="{}" width="{}" height="{}" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round">{drawn}</svg>"#,
                    esc_text(icon),
                    num(inset + row.x),
                    num(cy - icon_size / 2.0),
                    num(icon_size),
                    num(icon_size)
                );
            }
            if let Some(label) = &row.label {
                inner += &left_label_svg(label, inset + row.label_x, top + row.top + padding_y, &text!(r#" class="pele-label"{weight}{family}"#));
            } else if !row.text.is_empty() {
                put!(
                    inner,
                    r#"<text class="pele-label" x="{}" y="{}"{weight}{family} xml:space="preserve">{}</text>"#,
                    num(inset + row.label_x),
                    num(cy + baseline),
                    esc(&row.text)
                );
            }
            if let Some(description) = &row.description {
                let below = top + row.top + padding_y + row.label.as_ref().map_or(0.0, |label| label.height);
                inner += &left_label_svg(description, inset + row.label_x, below, r#" class="pele-tree-description" font-style="italic" fill="var(--_m)""#);
            } else if let Some(description) = &node.description {
                put!(
                    inner,
                    r#"<text class="pele-tree-description" x="{}" y="{}" font-style="italic" fill="var(--_m)" xml:space="preserve">{}</text>"#,
                    num(inset + desc_x),
                    num(cy + baseline),
                    esc(&decode_entities(description))
                );
            }
            put!(
                body,
                r#"<g class="pele-node pele-tree-{}{}" data-id="{}">{inner}</g>"#,
                if node.directory { "dir" } else { "file" },
                class_names(node.class.as_deref().unwrap_or_default()),
                esc_text(&node.name)
            );
        }

        let mut content = label_svg(&title, total_width / 2.0, pad + title.height / 2.0, TITLE_ATTRS, None);
        if !guides.is_empty() {
            put!(content, r#"<g class="pele-tree-guides" fill="none" stroke="var(--_b)" stroke-width="{}">{guides}</g>"#, num(line_thickness));
        }
        content += &body;
        let svg = svg_document("treeView", total_width, total_height, size, options, &self.acc, &content);
        Rendered { svg, width: total_width, height: total_height, links: Vec::new() }
    }
}
