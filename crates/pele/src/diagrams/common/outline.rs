//! The indented outline grammar that Mermaid's mindmap and kanban diagrams share.
//! Kanban adds `@{ ... }` metadata after a node and keeps `@` out of node ids.

use crate::error::{Result, lexical_error, syntax_error};
use crate::js;
use std::borrow::Cow;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum T {
    End,
    Error,
    SpaceLine,
    Nl,
    Eof,
    Keyword,
    SpaceList,
    Icon,
    Class,
    NodeDStart,
    NodeId,
    NodeDescr,
    NodeDEnd,
    ShapeData,
}

// As the generated parser prints them. It has no name for the end of input and prints its number.
fn token_name(kind: T, kanban: bool) -> &'static str {
    match kind {
        T::End => "1",
        T::Error => "INVALID",
        T::SpaceLine => "SPACELINE",
        T::Nl => "NL",
        T::Eof => "EOF",
        T::Keyword if kanban => "KANBAN",
        T::Keyword => "MINDMAP",
        T::SpaceList => "SPACELIST",
        T::Icon => "ICON",
        T::Class => "CLASS",
        T::NodeDStart => "NODE_DSTART",
        T::NodeId => "NODE_ID",
        T::NodeDescr => "NODE_DESCR",
        T::NodeDEnd => "NODE_DEND",
        T::ShapeData => "SHAPE_DATA",
    }
}

struct Token<'a> {
    kind: T,
    text: Cow<'a, str>,
    start: usize,
}

/// Mermaid's node types. `Default` is also its `NO_BORDER`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NodeType {
    Default,
    RoundedRect,
    Rect,
    Circle,
    Cloud,
    Bang,
    Hexagon,
}

// Any opening delimiter pairs with any closing one, as in Mermaid.
pub fn node_type(start: &str, end: &str) -> NodeType {
    match start {
        "[" => NodeType::Rect,
        "(" if end == ")" => NodeType::RoundedRect,
        "(" | ")" => NodeType::Cloud,
        "((" => NodeType::Circle,
        "))" => NodeType::Bang,
        "{{" => NodeType::Hexagon,
        _ => NodeType::Default,
    }
}

pub enum Decoration<'a> {
    Icon(&'a str),
    Class(&'a str),
}

pub trait OutlineDb {
    fn add_node(&mut self, level: usize, id: &str, descr: &str, kind: NodeType, shape_data: Option<&str>) -> Result<()>;
    fn decorate_node(&mut self, decoration: Decoration);
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum S {
    Initial,
    Class,
    Icon,
    Node,
    NStr,
    NStr2,
    Data,
    DataStr,
}

// Jison's case-insensitive flag folds ASCII letters only.
fn letters(b: &[u8], p: usize, word: &str) -> bool {
    word.bytes().enumerate().all(|(k, w)| b.get(p + k).is_some_and(|&c| c | 32 == w))
}

// The end of the longest run from `from` of characters that `keep` accepts.
fn run(src: &str, from: usize, keep: impl Fn(char) -> bool) -> usize {
    src[from..].find(|c| !keep(c)).map_or(src.len(), |at| from + at)
}

fn tokenize(src: &str, kanban: bool) -> Vec<Token<'_>> {
    let b = src.as_bytes();
    let n = b.len();
    let keyword = if kanban { "kanban" } else { "mindmap" };
    let id_stop: &[char] = if kanban { &['(', '[', '\n', ')', '{', '}', '@'] } else { &['(', '[', '\n', ')', '{', '}'] };
    let mut tokens = Vec::new();
    let mut state = S::Initial;
    let mut p = 0;
    let mut next_break: Option<usize> = None;
    let up_to = |p: usize, ch: char| js::index_of(src, &ch.to_string(), p).unwrap_or(n);
    let line = |from: usize| run(src, from, |c| !js::is_line_end(c));

    macro_rules! put {
        ($kind:expr, $text:expr, $end:expr) => {{
            let end = $end;
            tokens.push(Token { kind: $kind, text: $text, start: p });
            p = end;
        }};
    }
    macro_rules! emit {
        ($kind:expr, $end:expr, $next:expr) => {{
            let end = $end;
            put!($kind, Cow::Borrowed(&src[p..end]), end);
            state = $next;
        }};
    }

    while p < n {
        let c = b[p];
        let d = b.get(p + 1).copied();
        match state {
            S::Initial => {
                let w = run(src, p, js::is_space);
                if kanban && c == b'@' && d == Some(b'{') {
                    put!(T::ShapeData, Cow::Borrowed(""), p + 2);
                    state = S::Data;
                } else if b.get(w) == Some(&b'%') && b.get(w + 1) == Some(&b'%') {
                    emit!(T::SpaceLine, line(w), S::Initial);
                } else if w > p {
                    let found = match next_break {
                        Some(at) if at >= p => at,
                        _ => up_to(p, '\n'),
                    };
                    next_break = Some(found);
                    if found >= w {
                        emit!(T::SpaceList, w, S::Initial);
                    } else if let Some(e) = src[..w].rfind('\n').filter(|&e| e > p) {
                        emit!(T::SpaceLine, e + 1, S::Initial);
                    } else {
                        emit!(T::Nl, p + 1, S::Initial);
                    }
                } else if letters(b, p, keyword) && !b.get(p + keyword.len()).is_some_and(|&c| js::is_word(c as char)) {
                    emit!(T::Keyword, p + keyword.len(), S::Initial);
                } else if c == b':' && d == Some(b':') && b.get(p + 2) == Some(&b':') {
                    p += 3;
                    state = S::Class;
                } else if c == b':' && d == Some(b':') && letters(b, p + 2, "icon") && b.get(p + 6) == Some(&b'(') {
                    p += 7;
                    state = S::Icon;
                } else if (c == b'-' && d == Some(b')'))
                    || (c == b'(' && matches!(d, Some(b'-' | b'(')))
                    || ((c == b')' || c == b'{') && d == Some(c))
                {
                    emit!(T::NodeDStart, p + 2, S::Node);
                } else if matches!(c, b')' | b'(' | b'[') {
                    emit!(T::NodeDStart, p + 1, S::Node);
                } else {
                    let e = run(src, p, |c| !id_stop.contains(&c));
                    if e == p {
                        break;
                    }
                    emit!(T::NodeId, e, S::Initial);
                }
            }
            S::Node => {
                if c == b'"' {
                    let md = d == Some(b'`');
                    state = if md { S::NStr2 } else { S::NStr };
                    p += if md { 2 } else { 1 };
                } else if c == b')' || c == b'(' {
                    let two = d == Some(c) || (c == b'(' && d == Some(b'-'));
                    emit!(T::NodeDEnd, p + if two { 2 } else { 1 }, S::Initial);
                } else if c == b']' {
                    emit!(T::NodeDEnd, p + 1, S::Initial);
                } else if (c == b'}' && d == Some(b'}')) || (c == b'-' && d == Some(b')')) {
                    emit!(T::NodeDEnd, p + 2, S::Initial);
                } else {
                    // A lone closing brace takes the rest of its line as text.
                    let e = if c == b'}' { line(p) } else { run(src, p, |c| !matches!(c, ')' | ']' | '(' | '}')) };
                    emit!(T::NodeDescr, e, S::Node);
                }
            }
            S::NStr => {
                if c == b'"' {
                    p += 1;
                    state = S::Node;
                } else {
                    emit!(T::NodeDescr, up_to(p, '"'), S::NStr);
                }
            }
            S::NStr2 => {
                if c == b'`' && d == Some(b'"') {
                    p += 2;
                    state = S::Node;
                } else {
                    let e = run(src, p, |c| c != '`' && c != '"');
                    if e == p {
                        break;
                    }
                    emit!(T::NodeDescr, e, S::NStr2);
                }
            }
            S::Class => {
                let e = line(p);
                if e > p {
                    emit!(T::Class, e, S::Initial);
                } else if c == b'\n' {
                    p += 1;
                    state = S::Initial;
                } else {
                    break;
                }
            }
            S::Icon => {
                if c == b')' {
                    p += 1;
                    state = S::Initial;
                } else {
                    emit!(T::Icon, up_to(p, ')'), S::Icon);
                }
            }
            S::Data => {
                if c == b'"' {
                    emit!(T::ShapeData, p + 1, S::DataStr);
                } else if c == b'}' {
                    p += 1;
                    state = S::Initial;
                } else {
                    let e = run(src, p, |c| !matches!(c, '}' | '^' | '"'));
                    if e == p {
                        break;
                    }
                    emit!(T::ShapeData, e, S::Data);
                }
            }
            S::DataStr => {
                if c == b'"' {
                    emit!(T::ShapeData, p + 1, S::Data);
                } else {
                    let e = up_to(p, '"');
                    put!(T::ShapeData, Cow::Owned(breaks(&src[p..e])), e);
                }
            }
        }
    }

    let mut last = |kind: T| tokens.push(Token { kind, text: Cow::Borrowed(""), start: p });
    if p < n {
        last(T::Error);
    } else {
        if state == S::Initial {
            last(T::Eof);
        }
        last(T::End);
    }
    tokens
}

// Writes each line break, with the whitespace after it, as `<br/>`.
fn breaks(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find('\n') {
        out.push_str(&rest[..at]);
        out.push_str("<br/>");
        rest = js::trim_start(&rest[at + 1..]);
    }
    out.push_str(rest);
    out
}

const STOP: &str = "'SPACELINE', 'NL', 'EOF'";

fn is_start(kind: T) -> bool {
    matches!(kind, T::SpaceLine | T::SpaceList | T::Icon | T::Class | T::NodeDStart | T::NodeId)
}

fn is_stop(kind: T) -> bool {
    matches!(kind, T::SpaceLine | T::Nl | T::Eof)
}

/// Makes the calls on `db` that the grammar's actions make, in the same order, and reports
/// errors in the state where the generated parser would.
pub fn parse_outline(src: &str, db: &mut dyn OutlineDb, kanban: bool) -> Result<()> {
    let tokens = tokenize(src, kanban);
    let data = if kanban { ", 'SHAPE_DATA'" } else { "" };
    let kind = |i: usize| tokens.get(i).map_or(T::End, |t| t.kind);
    let text = |i: usize| tokens.get(i).map_or("", |t| &*t.text);
    let fail = |i: usize, expected: &str| {
        let start = tokens.get(i).map_or(src.len(), |t| t.start);
        match kind(i) {
            T::Error => lexical_error(src, start),
            t => syntax_error(src, start, &text!("Expecting {expected}, got '{}'", token_name(t, kanban))),
        }
    };
    let mut i = 0;

    let keyword = text!("'{}'", token_name(T::Keyword, kanban));
    if kind(i) == T::SpaceLine {
        i += 1;
        while matches!(kind(i), T::SpaceLine | T::Nl) {
            i += 1;
        }
        if kind(i) != T::Keyword {
            return Err(fail(i, &text!("'SPACELINE', 'NL', {keyword}")));
        }
    } else if kind(i) != T::Keyword {
        return Err(fail(i, &text!("'SPACELINE', {keyword}")));
    }
    i += 1;
    let mut first = "'SPACELINE', 'NL', 'SPACELIST', 'ICON', 'CLASS', 'NODE_DSTART', 'NODE_ID'";
    if kind(i) == T::Nl {
        i += 1;
        first = "'SPACELINE', 'SPACELIST', 'ICON', 'CLASS', 'NODE_DSTART', 'NODE_ID'";
    }

    loop {
        let mut t = kind(i);
        let mut level = 0;
        let indented = t == T::SpaceList;
        if indented {
            level = js::len16(text(i));
            i += 1;
            t = kind(i);
        }
        if t == T::NodeId || t == T::NodeDStart {
            let mut id = None;
            let descr;
            let mut node = NodeType::Default;
            if t == T::NodeId {
                id = Some(text(i));
                i += 1;
            }
            if kind(i) == T::NodeDStart {
                let start = text(i);
                i += 1;
                if kind(i) != T::NodeDescr {
                    return Err(fail(i, "'NODE_DESCR'"));
                }
                descr = text(i);
                i += 1;
                if kind(i) != T::NodeDEnd {
                    return Err(fail(i, "'NODE_DEND'"));
                }
                let end = text(i);
                i += 1;
                if !is_stop(kind(i)) && kind(i) != T::ShapeData {
                    return Err(fail(i, &text!("{STOP}{data}")));
                }
                node = node_type(start, end);
            } else {
                if !is_stop(kind(i)) && kind(i) != T::ShapeData {
                    return Err(fail(i, &text!("{STOP}, 'NODE_DSTART'{data}")));
                }
                descr = id.unwrap_or_default();
            }
            let id = id.unwrap_or(descr);
            if kind(i) == T::ShapeData {
                let mut shape_data = String::new();
                while kind(i) == T::ShapeData {
                    shape_data.push_str(text(i));
                    i += 1;
                }
                if !is_stop(kind(i)) {
                    return Err(fail(i, &text!("{STOP}{data}")));
                }
                db.add_node(level, id, descr, node, Some(&shape_data))?;
            } else {
                db.add_node(level, id, descr, node, None)?;
            }
        } else if t == T::Icon || t == T::Class {
            let found = text(i);
            i += 1;
            if !is_stop(kind(i)) {
                return Err(fail(i, STOP));
            }
            db.decorate_node(if t == T::Icon { Decoration::Icon(found) } else { Decoration::Class(found) });
        } else if indented {
            if !is_stop(t) {
                return Err(fail(i, &text!("{STOP}, 'ICON', 'CLASS', 'NODE_DSTART', 'NODE_ID'")));
            }
        } else if t == T::SpaceLine {
            i += 1;
            if !is_stop(kind(i)) {
                return Err(fail(i, STOP));
            }
        } else {
            return Err(fail(i, first));
        }

        i += 1;
        while matches!(kind(i), T::Nl | T::Eof) {
            i += 1;
        }
        if kind(i) == T::End {
            return Ok(());
        }
        if !is_start(kind(i)) {
            return Err(fail(i, &text!("{STOP}, 'SPACELIST', 'ICON', 'CLASS', 'NODE_DSTART', 'NODE_ID'")));
        }
    }
}
