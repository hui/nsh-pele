use crate::diagrams::common::tokens::{
    ACC_DESCR, ACC_TITLE, DIRECTIVE, END, Memo, NEWLINE, Reader, SINGLE_LINE_COMMENT, STRING, TITLE, Titles, TokenType, WHITESPACE,
    YAML, digits, literal, string_value,
};
use crate::error::Result;
use crate::js;

const T_LBRACKET: usize = 0;
const T_COMMA: usize = 1;
const T_RBRACKET: usize = 2;
const T_AT: usize = 3;
const T_SLASH: usize = 4;
const T_LPAREN: usize = 5;
const T_RPAREN: usize = 6;
const T_MINUS: usize = 7;
const T_LBRACE: usize = 8;
const T_RBRACE: usize = 9;
const T_NUMBER: usize = 10;
const T_ARROW: usize = 11;
const T_LINK_PORT: usize = 12;
const T_LINK_ARROW: usize = 13;
const T_LINK_LABEL: usize = 14;
const T_STRATEGY: usize = 15;
const T_WARDLEY: usize = 16;
const T_SIZE: usize = 17;
const T_EVOLUTION: usize = 18;
const T_ANCHOR: usize = 19;
const T_COMPONENT: usize = 20;
const T_LABEL: usize = 21;
const T_INERTIA: usize = 22;
const T_EVOLVE: usize = 23;
const T_PIPELINE: usize = 24;
const T_NOTE: usize = 25;
const T_ANNOTATIONS: usize = 26;
const T_ANNOTATION: usize = 27;
const T_ACCELERATOR: usize = 28;
const T_DEACCELERATOR: usize = 29;
const T_NAME: usize = 30;
const T_ACC_DESCR: usize = 32;
const T_ACC_TITLE: usize = 33;
const T_TITLE: usize = 34;
const T_INT: usize = 35;
const T_STRING: usize = 36;
const T_ID: usize = 37;
const T_NEWLINE: usize = 38;
const T_YAML: usize = 40;

const fn word(name: &'static str, text: &'static str) -> TokenType {
    TokenType { name, ..TokenType::text(text) }
}

static TOKENS: [TokenType; 43] = [
    TokenType::text("["),
    TokenType::text(","),
    TokenType::text("]"),
    TokenType::text("@"),
    TokenType::text("/"),
    TokenType::text("("),
    TokenType::text(")"),
    TokenType::text("-").or_longer(&[T_ARROW, T_LINK_ARROW, T_YAML]),
    TokenType::text("{"),
    TokenType::text("}"),
    TokenType::scan("WARDLEY_NUMBER", number),
    TokenType::scan("ARROW", |src, at, _| literal(src, at, "->")),
    TokenType::scan("LINK_PORT", |src, at, _| ["+<>", "+>", "+<"].iter().find_map(|port| literal(src, at, port))),
    TokenType::scan("LINK_ARROW", link_arrow),
    TokenType::scan("LINK_LABEL", |src, at, _| {
        let text = literal(src, at, ";")?;
        let end = src[text..].find(['\n', '\r']).map_or(src.len(), |n| text + n);
        (end > text).then_some(end)
    }),
    TokenType::scan("STRATEGY", |src, at, _| ["build", "buy", "outsource", "market"].iter().find_map(|word| literal(src, at, word))),
    word("KW_WARDLEY", "wardley-beta"),
    word("KW_SIZE", "size"),
    word("KW_EVOLUTION", "evolution"),
    word("KW_ANCHOR", "anchor"),
    word("KW_COMPONENT", "component"),
    word("KW_LABEL", "label"),
    word("KW_INERTIA", "inertia"),
    word("KW_EVOLVE", "evolve"),
    word("KW_PIPELINE", "pipeline"),
    word("KW_NOTE", "note"),
    word("KW_ANNOTATIONS", "annotations"),
    word("KW_ANNOTATION", "annotation"),
    word("KW_ACCELERATOR", "accelerator"),
    word("KW_DEACCELERATOR", "deaccelerator"),
    TokenType::scan("NAME_WITH_SPACES", name_with_spaces),
    TokenType::scan("WS", |src, at, _| Some(at + src.as_bytes()[at..].iter().take_while(|&&c| c == b' ' || c == b'\t').count())).hidden(),
    ACC_DESCR,
    ACC_TITLE,
    TITLE,
    TokenType::scan("INT", int),
    STRING,
    TokenType::scan("ID", id),
    NEWLINE,
    WHITESPACE,
    YAML,
    DIRECTIVE,
    SINGLE_LINE_COMMENT,
];

// `[0-9]+\.[0-9]+`. A long run of digits is read once, not again from each of its digits.
fn number(src: &str, at: usize, memo: &mut Memo) -> Option<usize> {
    if at >= memo.stop {
        memo.stop = digits(src, at);
    }
    let end = memo.stop;
    if end == at || src.as_bytes().get(end) != Some(&b'.') {
        return None;
    }
    let stop = digits(src, end + 1);
    (stop > end + 1).then_some(stop)
}

// `0|[1-9][0-9]*(?!\.)`
fn int(src: &str, at: usize, memo: &mut Memo) -> Option<usize> {
    let b = src.as_bytes();
    match b[at] {
        b'0' => Some(at + 1),
        b'1'..=b'9' => {
            if at >= memo.stop {
                memo.stop = digits(src, at);
            }
            let end = memo.stop;
            if b.get(end) != Some(&b'.') {
                Some(end)
            } else {
                (end - at >= 2).then_some(end - 1)
            }
        }
        _ => None,
    }
}

// `-->|-\.->|>|\+'[^']*'<>|\+'[^']*'<|\+'[^']*'>`
fn link_arrow(src: &str, at: usize, _: &mut Memo) -> Option<usize> {
    if let Some(end) = ["-->", "-.->", ">"].iter().find_map(|arrow| literal(src, at, arrow)) {
        return Some(end);
    }
    let open = literal(src, at, "+'")?;
    let close = js::index_of(src, "'", open)? + 1;
    ["<>", "<", ">"].iter().find_map(|end| literal(src, close, end))
}

fn is_name_char(b: &[u8], at: usize) -> bool {
    match b.get(at) {
        Some(c) if c.is_ascii_alphanumeric() || matches!(c, b'_' | b'(' | b')' | b'&') => true,
        Some(b'-') => b.get(at + 1) != Some(&b'>'),
        _ => false,
    }
}

// `(?!title\s|accTitle|accDescr)[A-Za-z](?:[A-Za-z0-9_()&]|-(?!>))*(?:[ \t]+[A-Za-z(](?:[A-Za-z0-9_()&]|-(?!>))*)*`
fn name_with_spaces(src: &str, at: usize, _: &mut Memo) -> Option<usize> {
    let rest = &src[at..];
    if rest.starts_with("accTitle") || rest.starts_with("accDescr") || rest.strip_prefix("title").is_some_and(|after| after.starts_with(js::is_space)) {
        return None;
    }
    let b = src.as_bytes();
    if !b[at].is_ascii_alphabetic() {
        return None;
    }
    let body = |mut i: usize| {
        while is_name_char(b, i) {
            i += 1;
        }
        i
    };
    let mut end = body(at + 1);
    loop {
        let word = end + b[end..].iter().take_while(|&&c| c == b' ' || c == b'\t').count();
        match b.get(word) {
            Some(c) if word > end && (c.is_ascii_alphabetic() || *c == b'(') => end = body(word + 1),
            _ => return Some(end),
        }
    }
}

// `[\w]([-\w]*\w)?`
fn id(src: &str, at: usize, _: &mut Memo) -> Option<usize> {
    let b = src.as_bytes();
    let word = |i: usize| b.get(i).is_some_and(|&c| js::is_word(char::from(c)));
    if !word(at) {
        return None;
    }
    let mut end = at + 1;
    let mut last = end;
    while word(end) || b.get(end) == Some(&b'-') {
        end += 1;
        if word(end - 1) {
            last = end;
        }
    }
    Some(last)
}

pub struct LabelAst {
    pub x: f64,
    pub y: f64,
}

pub struct Stage {
    pub name: String,
    pub boundary: Option<f64>,
    pub second_name: Option<String>,
}

pub struct ComponentAst {
    pub name: String,
    pub visibility: f64,
    pub evolution: f64,
    pub label: Option<LabelAst>,
    pub strategy: Option<String>,
    pub inertia: bool,
}

pub struct PipelineComponentAst {
    pub name: String,
    pub evolution: f64,
    pub label: Option<LabelAst>,
}

pub struct LinkAst {
    pub from: String,
    pub from_port: Option<String>,
    pub arrow: Option<String>,
    pub to: String,
    pub to_port: Option<String>,
    pub link_label: Option<String>,
}

pub struct Placed {
    pub name: String,
    pub x: f64,
    pub y: f64,
}

pub struct AnnotationAst {
    pub number: f64,
    pub x: f64,
    pub y: f64,
    pub text: String,
}

#[derive(Default)]
pub struct WardleyAst {
    pub titles: Titles,
    pub size: Option<(f64, f64)>,
    pub evolution: Option<Vec<Stage>>,
    // Name, visibility, evolution.
    pub anchors: Vec<(String, f64, f64)>,
    pub components: Vec<ComponentAst>,
    pub links: Vec<LinkAst>,
    // Component and target.
    pub evolves: Vec<(String, f64)>,
    pub pipelines: Vec<(String, Vec<PipelineComponentAst>)>,
    // Text, visibility, evolution.
    pub notes: Vec<(String, f64, f64)>,
    pub annotations: Vec<(f64, f64)>,
    pub annotation: Vec<AnnotationAst>,
    pub accelerators: Vec<Placed>,
    pub deaccelerators: Vec<Placed>,
}

fn is_name(r: &Reader) -> bool {
    matches!(r.kind(), T_STRING | T_ID | T_NAME)
}

fn name(r: &mut Reader) -> Result<String> {
    match r.kind() {
        T_STRING => Ok(string_value(r.take())),
        T_ID | T_NAME => Ok(r.take().to_string()),
        _ => Err(r.fail("a name")),
    }
}

fn number_value(r: &mut Reader) -> Result<f64> {
    Ok(js::number(r.expect(T_NUMBER)?))
}

fn int_value(r: &mut Reader) -> Result<f64> {
    Ok(js::parse_int(r.expect(T_INT)?, 10))
}

fn coordinate(r: &mut Reader) -> Result<f64> {
    if r.kind() == T_NUMBER { Ok(js::number(r.take())) } else { int_value(r) }
}

fn pair(r: &mut Reader, read: fn(&mut Reader) -> Result<f64>) -> Result<(f64, f64)> {
    r.expect(T_LBRACKET)?;
    let first = read(r)?;
    r.expect(T_COMMA)?;
    let second = read(r)?;
    r.expect(T_RBRACKET)?;
    Ok((first, second))
}

fn label(r: &mut Reader) -> Result<LabelAst> {
    r.expect(T_LABEL)?;
    r.expect(T_LBRACKET)?;
    let neg_x = r.accept(T_MINUS);
    let x = int_value(r)?;
    r.expect(T_COMMA)?;
    let neg_y = r.accept(T_MINUS);
    let y = int_value(r)?;
    r.expect(T_RBRACKET)?;
    let sign = |negative: bool| if negative { -1.0 } else { 1.0 };
    Ok(LabelAst { x: sign(neg_x) * x, y: sign(neg_y) * y })
}

fn stage(r: &mut Reader) -> Result<Stage> {
    let name = name(r)?;
    let boundary = if r.accept(T_AT) { Some(number_value(r)?) } else { None };
    let second_name = if r.accept(T_SLASH) { Some(self::name(r)?) } else { None };
    Ok(Stage { name, boundary, second_name })
}

fn end_of_line(r: &mut Reader) -> Result<()> {
    r.end_of_line(T_NEWLINE)
}

pub fn parse_wardley(src: &str) -> Result<WardleyAst> {
    let mut r = Reader::new(src, &TOKENS)?;
    let r = &mut r;
    let mut ast = WardleyAst::default();

    r.skip(T_NEWLINE);
    r.expect(T_WARDLEY)?;
    while r.kind() != END {
        match r.kind() {
            T_NEWLINE => r.i += 1,
            T_ACC_DESCR => {
                ast.titles.set_acc_descr(r.take());
                end_of_line(r)?;
            }
            T_ACC_TITLE => {
                ast.titles.set_acc_title(r.take());
                end_of_line(r)?;
            }
            T_TITLE => {
                ast.titles.set_title(r.take());
                end_of_line(r)?;
            }
            T_SIZE => {
                r.i += 1;
                let size = pair(r, int_value)?;
                end_of_line(r)?;
                ast.size = Some(size);
            }
            T_EVOLUTION => {
                r.i += 1;
                let mut stages = vec![stage(r)?];
                r.expect(T_ARROW)?;
                stages.push(stage(r)?);
                while r.accept(T_ARROW) {
                    stages.push(stage(r)?);
                }
                end_of_line(r)?;
                ast.evolution = Some(stages);
            }
            T_ANCHOR => {
                r.i += 1;
                let anchor = name(r)?;
                let (visibility, evolution) = pair(r, number_value)?;
                end_of_line(r)?;
                ast.anchors.push((anchor, visibility, evolution));
            }
            T_COMPONENT => {
                r.i += 1;
                let name = name(r)?;
                let (visibility, evolution) = pair(r, number_value)?;
                let label = if r.kind() == T_LABEL { Some(label(r)?) } else { None };
                let mut strategy = None;
                if r.kind() == T_LPAREN && r.peek(1) == T_STRATEGY {
                    r.i += 1;
                    strategy = Some(r.take().to_string());
                    r.expect(T_RPAREN)?;
                }
                let mut inertia = false;
                if r.accept(T_INERTIA) {
                    inertia = true;
                } else if r.accept(T_LPAREN) {
                    r.expect(T_INERTIA)?;
                    r.expect(T_RPAREN)?;
                    inertia = true;
                }
                end_of_line(r)?;
                ast.components.push(ComponentAst { name, visibility, evolution, label, strategy, inertia });
            }
            T_EVOLVE => {
                r.i += 1;
                let component = name(r)?;
                let target = number_value(r)?;
                end_of_line(r)?;
                ast.evolves.push((component, target));
            }
            T_PIPELINE => {
                r.i += 1;
                let parent = name(r)?;
                r.expect(T_LBRACE)?;
                r.expect(T_NEWLINE)?;
                r.skip(T_NEWLINE);
                let mut components = Vec::new();
                loop {
                    r.expect(T_COMPONENT)?;
                    let name = name(r)?;
                    r.expect(T_LBRACKET)?;
                    let evolution = number_value(r)?;
                    r.expect(T_RBRACKET)?;
                    let label = if r.kind() == T_LABEL { Some(label(r)?) } else { None };
                    end_of_line(r)?;
                    components.push(PipelineComponentAst { name, evolution, label });
                    if r.kind() != T_COMPONENT {
                        break;
                    }
                }
                r.expect(T_RBRACE)?;
                end_of_line(r)?;
                ast.pipelines.push((parent, components));
            }
            T_NOTE => {
                r.i += 1;
                let text = string_value(r.expect(T_STRING)?);
                let (visibility, evolution) = pair(r, number_value)?;
                end_of_line(r)?;
                ast.notes.push((text, visibility, evolution));
            }
            T_ANNOTATIONS => {
                r.i += 1;
                let at = pair(r, coordinate)?;
                end_of_line(r)?;
                ast.annotations.push(at);
            }
            T_ANNOTATION => {
                r.i += 1;
                let number = int_value(r)?;
                r.expect(T_COMMA)?;
                let (x, y) = pair(r, coordinate)?;
                let text = string_value(r.expect(T_STRING)?);
                end_of_line(r)?;
                ast.annotation.push(AnnotationAst { number, x, y, text });
            }
            kind @ (T_ACCELERATOR | T_DEACCELERATOR) => {
                r.i += 1;
                let name = name(r)?;
                let (x, y) = pair(r, number_value)?;
                end_of_line(r)?;
                let force = Placed { name, x, y };
                if kind == T_DEACCELERATOR { ast.deaccelerators.push(force) } else { ast.accelerators.push(force) }
            }
            _ => {
                if !is_name(r) {
                    return Err(r.fail("a statement"));
                }
                let from = name(r)?;
                let from_port = if r.kind() == T_LINK_PORT { Some(r.take().to_string()) } else { None };
                let arrow = if matches!(r.kind(), T_LINK_ARROW | T_ARROW) { Some(r.take().to_string()) } else { None };
                let to = name(r)?;
                let to_port = if r.kind() == T_LINK_PORT { Some(r.take().to_string()) } else { None };
                let link_label = if r.kind() == T_LINK_LABEL { Some(js::trim(&r.take()[1..]).to_string()) } else { None };
                end_of_line(r)?;
                ast.links.push(LinkAst { from, from_port, arrow, to, to_port, link_label });
            }
        }
    }
    Ok(ast)
}
