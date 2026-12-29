//! What the four railroad grammars share: the title and accessibility tokens (which, unlike
//! the ones in Mermaid's common grammar, do not take leading blanks), the hidden tokens, the
//! statements before the first rule, string values, and the walk from a syntax tree to the rule model.

use super::{Node, Rule};
use crate::diagrams::common::tokens::{self, END, Memo, Reader, TokenType};
use crate::error::Result;
use crate::js;

// The end of the line, or the comment before it.
fn rest_of_line(src: &str, at: usize) -> usize {
    let line = &src[at..];
    let line = &line[..line.find(['\n', '\r']).unwrap_or(line.len())];
    at + line.find("%%").unwrap_or(line.len())
}

fn blanks(src: &str, at: usize) -> usize {
    src.len() - src[at..].trim_start_matches([' ', '\t']).len()
}

/// `title`, then a value, or the bare word where `rest` does not accept the next character, so
/// that the word does not split longer names.
pub fn title(src: &str, at: usize, rest: fn(char) -> bool) -> Option<usize> {
    let name = tokens::literal(src, at, "title")?;
    let after = &src[name..];
    if after.starts_with([' ', '\t']) {
        Some(rest_of_line(src, name + 1))
    } else {
        (!after.chars().next().is_some_and(rest)).then_some(name)
    }
}

/// A character of `[\w-]`.
pub fn name_char(c: char) -> bool {
    js::is_word(c) || c == '-'
}

fn acc_title(src: &str, at: usize, _: &mut Memo) -> Option<usize> {
    let name = tokens::literal(src, at, "accTitle")?;
    tokens::literal(src, blanks(src, name), ":").map(|value| rest_of_line(src, value))
}

// The braced form scans to the next closing brace. Once none is found, none exists further on
// either, so later braced descriptions fail without scanning again.
fn acc_descr(src: &str, at: usize, memo: &mut Memo) -> Option<usize> {
    let name = tokens::literal(src, at, "accDescr")?;
    let i = blanks(src, name);
    if let Some(value) = tokens::literal(src, i, ":") {
        let line = &src[value..];
        let end = line.find(['\n', '\r']).unwrap_or(line.len());
        return Some(value + line[..end].find("%%").unwrap_or(end));
    }
    let i = src.len() - js::trim_start(&src[i..]).len();
    if !src[i..].starts_with('{') || (memo.unclosed && i >= memo.stop) {
        return None;
    }
    match js::index_of(src, "}", i + 1) {
        Some(close) => Some(close + 1),
        None => {
            memo.unclosed = true;
            memo.stop = i;
            None
        }
    }
}

pub const ACC_TITLE: TokenType = TokenType::scan("ACC_TITLE", acc_title);
pub const ACC_DESCR: TokenType = TokenType::scan("ACC_DESCR", acc_descr);

pub fn identifier(src: &str, at: usize, _: &mut Memo) -> Option<usize> {
    let first = src.as_bytes().get(at)?;
    if !first.is_ascii_alphabetic() && *first != b'_' {
        return None;
    }
    Some(src.len() - src[at + 1..].trim_start_matches(name_char).len())
}

/// `/"([^"\\]|\\.)*"|'([^'\\]|\\.)*'/`
pub const fn quoted(name: &'static str) -> TokenType {
    TokenType { name, ..tokens::STRING }
}

fn whitespace(src: &str, at: usize, _: &mut Memo) -> Option<usize> {
    Some(src.len() - src[at..].trim_start_matches([' ', '\t', '\r', '\n']).len())
}

/// Whitespace, front matter, directive, and `%%` comment, in the order every railroad grammar lists them.
pub const HIDDEN: [TokenType; 4] =
    [TokenType::scan("WHITESPACE", whitespace).hidden(), tokens::YAML, tokens::DIRECTIVE, tokens::SINGLE_LINE_COMMENT];

/// A comment from `open` to `close`. When it is not closed, no later one is either.
pub fn comment(src: &str, at: usize, memo: &mut Memo, open: &str, close: &str) -> Option<usize> {
    let body = tokens::literal(src, at, open)?;
    if memo.unclosed {
        return None;
    }
    let end = js::index_of(src, close, body).map(|end| end + close.len());
    memo.unclosed = end.is_none();
    end
}

pub fn block_comment(src: &str, at: usize, memo: &mut Memo) -> Option<usize> {
    comment(src, at, memo, "/*", "*/")
}

/// Mermaid's railroad value converters know three escapes; any other escaped character stands for itself.
pub fn unescape(text: &str) -> String {
    let inner = text.get(1..text.len().saturating_sub(1)).unwrap_or_default();
    if !text.contains('\\') {
        return inner.into();
    }
    let mut out = String::new();
    let mut chars = inner.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\\' && chars.peek().is_some() {
            out.push(match chars.next() {
                Some('n') => '\n',
                Some('r') => '\r',
                Some('t') => '\t',
                Some(c) => c,
                None => break,
            });
        } else {
            out.push(c);
        }
    }
    out
}

/// What JavaScript's `text.slice(1, -1)` gives.
pub fn unquote(text: &str) -> String {
    text.get(1..text.len().saturating_sub(1)).unwrap_or_default().into()
}

pub struct Grammar {
    pub title: Option<String>,
    pub acc_title: Option<String>,
    pub acc_descr: Option<String>,
    pub rules: Vec<Rule>,
}

fn single(text: &str) -> String {
    crate::regex!(r"[\t ]{2,}").replace_all(js::trim(text), " ").into_owned()
}

fn title_value(token: &str) -> String {
    single(token.strip_prefix("title").unwrap_or_default())
}

fn acc_title_value(token: &str) -> String {
    single(token.split_once(':').map_or("", |(_, value)| value))
}

fn is_line_start(text: &str, at: usize) -> bool {
    at == 0 || js::char_before(text, at).is_some_and(js::is_line_end)
}

// `replace(/^\s*/gm, '')`
fn trim_line_starts(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut at = 0;
    while let Some(c) = js::char_at(text, at) {
        if is_line_start(text, at) && js::is_space(c) {
            at = text.len() - js::trim_start(&text[at..]).len();
            continue;
        }
        out.push(c);
        at += c.len_utf8();
    }
    out
}

// `replace(/\s+$/gm, '')`: a run of whitespace is removed up to the last line end it reaches.
fn trim_line_ends(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut at = 0;
    while let Some(c) = js::char_at(text, at) {
        if js::is_space(c) {
            let end = text.len() - js::trim_start(&text[at..]).len();
            let stop = if end == text.len() || js::char_at(text, end).is_some_and(js::is_line_end) {
                Some(end)
            } else {
                text[at + c.len_utf8()..end].rfind(js::is_line_end).map(|k| at + c.len_utf8() + k)
            };
            if let Some(stop) = stop {
                at = stop;
                // What is left of the run starts with a line end, which a further match may take.
                if stop == end {
                    continue;
                }
                let Some(next) = js::char_at(text, at) else { break };
                out.push(next);
                at += next.len_utf8();
                continue;
            }
        }
        out.push(c);
        at += c.len_utf8();
    }
    out
}

fn acc_descr_value(token: &str) -> String {
    let rest = token.strip_prefix("accDescr").unwrap_or_default();
    let open = rest.trim_start_matches([' ', '\t']);
    if let Some(value) = open.strip_prefix(':') {
        let end = value.find(['\n', '\r']).unwrap_or(value.len());
        return single(&value[..end]);
    }
    let body = js::trim_start(rest).strip_prefix('{').unwrap_or_default();
    let body = &body[..body.find('}').unwrap_or(body.len())];
    let text = trim_line_ends(&trim_line_starts(body));
    let text = crate::regex!(r"[\t ]{2,}").replace_all(&text, " ");
    crate::regex!(r"[\n\r]{2,}").replace_all(&text, "\n").into_owned()
}

/// Parses the keyword, then any titles and accessibility statements, then rules to the end of the text.
/// Every table starts with its keyword and has TITLE, ACC_TITLE, and ACC_DESCR in a row from `meta`.
pub fn parse_grammar(
    src: &str,
    types: &'static [TokenType],
    meta: usize,
    unquote: fn(&str) -> String,
    rule: impl Fn(&mut Reader) -> Result<Rule>,
) -> Result<Grammar> {
    let mut r = Reader::new(src, types)?;
    let mut ast = Grammar { title: None, acc_title: None, acc_descr: None, rules: Vec::new() };
    r.expect(0)?;
    loop {
        let kind = r.kind();
        if kind == meta {
            let title = title_value(r.take());
            let quoted = title.starts_with(['"', '\'']) && title.ends_with(&title[..1]);
            ast.title = Some(if quoted { unquote(&title) } else { title });
        } else if kind == meta + 1 {
            ast.acc_title = Some(acc_title_value(r.take()));
        } else if kind == meta + 2 {
            ast.acc_descr = Some(acc_descr_value(r.take()));
        } else {
            break;
        }
    }
    while r.kind() != END {
        ast.rules.push(rule(&mut r)?);
    }
    Ok(ast)
}

/// A terminal for `value`.
pub fn terminal(value: impl Into<String>) -> Node {
    Node::Terminal(value.into())
}
