use super::{Edge, Group, LayoutHint, Node, NodeKind, Side};
use crate::diagrams::common::tokens::{
    ACC_DESCR, ACC_TITLE, DIRECTIVE, END, NEWLINE, Reader, SINGLE_LINE_COMMENT, STRING, Titles, TokenType, WHITESPACE, YAML,
    string_value, title_before,
};
use crate::error::Result;
use crate::js;

const T_HEADER: usize = 0;
const T_JUNCTION: usize = 1;
const T_SERVICE: usize = 2;
const T_COLUMN: usize = 3;
const T_GROUP: usize = 4;
const T_ALIGN: usize = 5;
const T_ROW: usize = 6;
const T_DASHES: usize = 7;
const T_IN: usize = 8;
const T_COLON: usize = 9;
const T_DASH: usize = 10;
const T_DIRECTION: usize = 11;
const T_ARROW_GROUP: usize = 12;
const T_INTO: usize = 13;
const T_ACC_DESCR: usize = 14;
const T_ACC_TITLE: usize = 15;
const T_TITLE: usize = 16;
const T_STRING: usize = 17;
const T_ID: usize = 18;
const T_NEWLINE: usize = 19;
const T_YAML: usize = 21;
const T_ICON: usize = 24;
const T_LABEL: usize = 25;

fn is_word(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_'
}

// `[\w]([-\w]*\w)?`
fn id(src: &str, at: usize) -> Option<usize> {
    let b = src.as_bytes();
    if !is_word(b[at]) {
        return None;
    }
    let mut end = at + 1;
    let mut last = end;
    while end < b.len() && (is_word(b[end]) || b[end] == b'-') {
        end += 1;
        if is_word(b[end - 1]) {
            last = end;
        }
    }
    Some(last)
}

// `\([\w-:]+\)`
fn icon(src: &str, at: usize) -> Option<usize> {
    let b = src.as_bytes();
    if b[at] != b'(' {
        return None;
    }
    let end = at + 1 + src[at + 1..].bytes().take_while(|&c| is_word(c) || c == b'-' || c == b':').count();
    (end > at + 1 && b.get(end) == Some(&b')')).then_some(end + 1)
}

// The end of a quoted string at `at`, `"([^"\\]|\\.)*"` or its single-quoted form.
fn quoted(src: &str, at: usize) -> Option<usize> {
    let quote = js::char_at(src, at).filter(|c| matches!(c, '"' | '\''))?;
    let mut chars = src[at + 1..].char_indices();
    while let Some((n, c)) = chars.next() {
        if c == quote {
            return Some(at + 1 + n + 1);
        }
        if c == '\\' && chars.next().is_none_or(|(_, c)| js::is_line_end(c)) {
            return None;
        }
    }
    None
}

// `\[(?:"([^"\\]|\\.)*"|'([^'\\]|\\.)*'|[^\[\]\r\n]+)\]`
fn label(src: &str, at: usize) -> Option<usize> {
    let b = src.as_bytes();
    if b[at] != b'[' {
        return None;
    }
    if let Some(end) = quoted(src, at + 1).filter(|&end| b.get(end) == Some(&b']')) {
        return Some(end + 1);
    }
    let end = src[at + 1..].find(['[', ']', '\r', '\n']).map_or(src.len(), |n| at + 1 + n);
    (end > at + 1 && b.get(end) == Some(&b']')).then_some(end + 1)
}

// A keyword that is the start of a longer id is part of that id.
const fn word(text: &'static str) -> TokenType {
    TokenType::text(text).or_longer(&[T_ID])
}

// The direction letters come before identifiers and have no longer alternative, so Mermaid
// reads an id that starts with L, R, T or B as a direction followed by the rest.
static TOKENS: [TokenType; 26] = [
    word("architecture-beta"),
    word("junction"),
    word("service"),
    word("column"),
    word("group"),
    word("align"),
    word("row"),
    TokenType::text("--").or_longer(&[T_YAML]),
    word("in"),
    TokenType::text(":"),
    TokenType::text("-").or_longer(&[T_YAML]),
    TokenType::scan("ARROW_DIRECTION", |src, at, _| matches!(src.as_bytes()[at], b'L' | b'R' | b'T' | b'B').then_some(at + 1)),
    TokenType { name: "ARROW_GROUP", ..TokenType::text("{group}") },
    TokenType::scan("ARROW_INTO", |src, at, _| matches!(src.as_bytes()[at], b'<' | b'>').then_some(at + 1)),
    ACC_DESCR,
    ACC_TITLE,
    // `title` is a bare word unless it starts a longer name, `[-\w]*\w`.
    TokenType::scan("TITLE", |src, at, _| {
        title_before(src, at, |rest| !rest.bytes().take_while(|&c| is_word(c) || c == b'-').any(is_word))
    }),
    STRING,
    TokenType::scan("ID", |src, at, _| id(src, at)),
    NEWLINE,
    WHITESPACE,
    YAML,
    DIRECTIVE,
    SINGLE_LINE_COMMENT,
    TokenType::scan("ARCH_ICON", |src, at, _| icon(src, at)),
    TokenType::scan("ARCH_TITLE", |src, at, _| label(src, at)),
];

pub struct Ast {
    pub titles: Titles,
    pub groups: Vec<Group>,
    pub services: Vec<Node>,
    pub junctions: Vec<Node>,
    pub edges: Vec<Edge>,
    pub alignments: Vec<LayoutHint>,
}

// Mermaid's ArchitectureValueConverter for ARCH_TITLE.
fn label_value(text: &str) -> String {
    let result = js::trim(&text[1..text.len() - 1]);
    let quoted = |q: char| result.starts_with(q) && result.ends_with(q);
    if quoted('"') || quoted('\'') {
        let inner = result.get(1..result.len().saturating_sub(1)).unwrap_or_default();
        return js::trim(&inner.replace("\\\"", "\"").replace("\\'", "'")).into();
    }
    result.into()
}

fn side(text: &str) -> Side {
    match text {
        "L" => Side::L,
        "R" => Side::R,
        "T" => Side::T,
        _ => Side::B,
    }
}

pub fn parse_architecture(src: &str) -> Result<Ast> {
    let mut r = Reader::new(src, &TOKENS)?;
    let mut ast = Ast {
        titles: Titles::default(),
        groups: Vec::new(),
        services: Vec::new(),
        junctions: Vec::new(),
        edges: Vec::new(),
        alignments: Vec::new(),
    };
    let parent = |r: &mut Reader| -> Result<Option<String>> { Ok(if r.accept(T_IN) { Some(r.expect(T_ID)?.into()) } else { None }) };

    r.skip(T_NEWLINE);
    r.expect(T_HEADER)?;
    while r.kind() != END {
        match r.kind() {
            T_NEWLINE => {
                r.i += 1;
                continue;
            }
            T_ACC_DESCR => ast.titles.set_acc_descr(r.take()),
            T_ACC_TITLE => ast.titles.set_acc_title(r.take()),
            T_TITLE => ast.titles.set_title(r.take()),
            T_GROUP => {
                r.i += 1;
                let id = r.expect(T_ID)?.into();
                let icon = (r.kind() == T_ICON).then(|| strip(r.take()));
                let title = (r.kind() == T_LABEL).then(|| label_value(r.take()));
                ast.groups.push(Group { id, icon, title, parent: parent(&mut r)? });
            }
            T_SERVICE => {
                r.i += 1;
                let id = r.expect(T_ID)?.into();
                let (mut icon, mut icon_text) = (None, None);
                if r.kind() == T_STRING {
                    icon_text = Some(string_value(r.take()));
                } else if r.kind() == T_ICON {
                    icon = Some(strip(r.take()));
                }
                let title = (r.kind() == T_LABEL).then(|| label_value(r.take()));
                ast.services.push(Node { id, kind: NodeKind::Service { icon, icon_text, title }, parent: parent(&mut r)? });
            }
            T_JUNCTION => {
                r.i += 1;
                let id = r.expect(T_ID)?.into();
                ast.junctions.push(Node { id, kind: NodeKind::Junction, parent: parent(&mut r)? });
            }
            T_ID => {
                let lhs_id = r.take().into();
                let lhs_group = r.accept(T_ARROW_GROUP);
                r.expect(T_COLON)?;
                let lhs_dir = side(r.expect(T_DIRECTION)?);
                let lhs_into = r.accept(T_INTO);
                let mut title = None;
                if !r.accept(T_DASHES) {
                    if r.kind() != T_DASH {
                        return Err(r.fail("'--' or '-'"));
                    }
                    r.i += 1;
                    title = Some(label_value(r.expect(T_LABEL)?));
                    r.expect(T_DASH)?;
                }
                let rhs_into = r.accept(T_INTO);
                let rhs_dir = side(r.expect(T_DIRECTION)?);
                r.expect(T_COLON)?;
                let rhs_id = r.expect(T_ID)?.into();
                let rhs_group = r.accept(T_ARROW_GROUP);
                ast.edges.push(Edge { lhs_id, lhs_dir, lhs_into, lhs_group, rhs_id, rhs_dir, rhs_into, rhs_group, title });
            }
            T_ALIGN => {
                r.i += 1;
                if r.kind() != T_ROW && r.kind() != T_COLUMN {
                    return Err(r.fail("'row' or 'column'"));
                }
                let row = r.take() == "row";
                let mut members = vec![r.expect(T_ID)?.to_string(), r.expect(T_ID)?.to_string()];
                while r.kind() == T_ID {
                    members.push(r.take().into());
                }
                ast.alignments.push(LayoutHint { row, members });
            }
            _ => return Err(r.fail("a group, a service, a junction, an edge, an alignment, a title, or a line break")),
        }
        r.end_of_line(T_NEWLINE)?;
    }
    Ok(ast)
}

fn strip(icon: &str) -> String {
    icon[1..icon.len() - 1].into()
}
