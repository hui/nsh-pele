//! `railroad-abnf-beta`: ABNF as in RFC 5234, with each rule closed by a semicolon.

use super::common::{self, ACC_DESCR, ACC_TITLE, Grammar, HIDDEN, parse_grammar, unquote};
use super::{Node, Rule};
use crate::diagrams::common::tokens::{Memo, Reader, TokenType, digits, literal};
use crate::error::Result;
use crate::js;

const T_EQUALS: usize = 1;
const T_SEMICOLON: usize = 2;
const T_SLASH: usize = 3;
const T_GROUP: usize = 4;
const T_OPTION: usize = 6;
const T_TITLE: usize = 8;
const T_NAME: usize = 11;
const T_STRING: usize = 12;
const T_NUMBER: usize = 13;
const T_REPEAT: usize = 14;
const T_EXACT: usize = 15;
const T_COMMENT: usize = 20;

fn name_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '-'
}

fn name(src: &str, at: usize, _: &mut Memo) -> Option<usize> {
    src.as_bytes().get(at).filter(|c| c.is_ascii_alphabetic())?;
    Some(src.len() - src[at + 1..].trim_start_matches(name_char).len())
}

fn comment(src: &str, at: usize, _: &mut Memo) -> Option<usize> {
    let rest = src[at..].strip_prefix(';')?;
    Some(at + 1 + rest.find(['\n', '\r']).unwrap_or(rest.len()))
}

fn string(src: &str, at: usize, _: &mut Memo) -> Option<usize> {
    let rest = src[at..].strip_prefix('"')?;
    rest.find('"').map(|end| at + end + 2)
}

fn hex_end(src: &str, at: usize) -> usize {
    src.len() - src[at..].trim_start_matches(|c: char| c.is_ascii_hexdigit()).len()
}

// `%[xXdDbB][0-9A-Fa-f]+(?:-[0-9A-Fa-f]+|\.[0-9A-Fa-f]+)*`
fn number(src: &str, at: usize, _: &mut Memo) -> Option<usize> {
    let b = src.as_bytes();
    if b.get(at) != Some(&b'%') || !matches!(b.get(at + 1), Some(b'x' | b'X' | b'd' | b'D' | b'b' | b'B')) {
        return None;
    }
    let mut end = hex_end(src, at + 2);
    if end == at + 2 {
        return None;
    }
    while matches!(b.get(end), Some(b'-' | b'.')) {
        let next = hex_end(src, end + 1);
        if next == end + 1 {
            break;
        }
        end = next;
    }
    Some(end)
}

fn repeat(src: &str, at: usize, _: &mut Memo) -> Option<usize> {
    let star = digits(src, at);
    literal(src, star, "*").map(|after| digits(src, after))
}

static TOKENS: [TokenType; 21] = [
    TokenType::keyword("railroad-abnf-beta").or_longer(&[T_NAME]),
    TokenType::text("="),
    // A semicolon closes a rule only at the end of its line; with anything after it, it starts a comment.
    TokenType::text(";").or_longer(&[T_COMMENT]),
    TokenType::text("/"),
    TokenType::text("("),
    TokenType::text(")"),
    TokenType::text("["),
    TokenType::text("]"),
    TokenType::scan("TITLE", |src, at, _| common::title(src, at, name_char)),
    ACC_TITLE,
    ACC_DESCR,
    TokenType::scan("ABNF_RULENAME", name),
    TokenType::scan("ABNF_STRING", string),
    TokenType::scan("ABNF_NUMVAL", number),
    TokenType::scan("ABNF_REPEAT", repeat),
    TokenType::scan("ABNF_EXACT_REPEAT", |src, at, _| Some(digits(src, at))),
    HIDDEN[0],
    HIDDEN[1],
    HIDDEN[2],
    HIDDEN[3],
    TokenType::scan("ABNF_COMMENT", comment).hidden(),
];

// One open bracket, or the rule itself at the bottom of the stack.
struct Frame<'a> {
    alternatives: Vec<Node>,
    concatenation: Vec<Node>,
    // Whether the bracket is optional, its closing token, and the repeat written before it.
    bracket: Option<(bool, usize)>,
    repeat: Option<&'a str>,
}

impl<'a> Frame<'a> {
    fn new(bracket: Option<(bool, usize)>, repeat: Option<&'a str>) -> Self {
        Frame { alternatives: Vec::new(), concatenation: Vec::new(), bracket, repeat }
    }

    fn alternation(mut self) -> Node {
        self.alternatives.push(Node::sequence(std::mem::take(&mut self.concatenation)));
        Node::choice(std::mem::take(&mut self.alternatives))
    }
}

fn element(primary: Node, repeat: Option<&str>) -> Node {
    let Some(repeat) = repeat.filter(|r| !r.is_empty()) else { return primary };
    let star = repeat.find('*');
    let min = match star {
        Some(0) => 0.0,
        _ => js::parse_int(repeat, 10),
    };
    let max = match star {
        None => min,
        Some(star) if star < repeat.len() - 1 => js::parse_int(&repeat[star + 1..], 10),
        Some(_) => f64::INFINITY,
    };
    if min == 0.0 && max == 1.0 { Node::optional(primary) } else { Node::repetition(primary, min, max) }
}

fn starts_element(k: usize) -> bool {
    matches!(k, T_STRING | T_NUMBER | T_NAME | T_GROUP | T_OPTION | T_REPEAT | T_EXACT)
}

fn alternation<'a>(r: &mut Reader<'a>) -> Result<Node> {
    let mut stack: Vec<Frame<'a>> = Vec::new();
    let mut top = Frame::new(None, None);
    loop {
        let mut repeat = if matches!(r.kind(), T_REPEAT | T_EXACT) { Some(r.take()) } else { None };
        let kind = r.kind();
        let mut primary = match kind {
            T_STRING => Node::Terminal(unquote(r.take())),
            T_NUMBER => Node::Terminal(r.take().into()),
            T_NAME => Node::Nonterminal(r.take().into()),
            T_GROUP | T_OPTION => {
                r.i += 1;
                stack.push(std::mem::replace(&mut top, Frame::new(Some((kind == T_OPTION, kind + 1)), repeat)));
                continue;
            }
            _ => return Err(r.fail("a string, a number, a name, or an opening bracket")),
        };
        loop {
            top.concatenation.push(element(primary, repeat));
            let k = r.kind();
            if let Some((optional, _)) = top.bracket.filter(|&(_, close)| close == k) {
                r.i += 1;
                repeat = top.repeat;
                let outer = stack.pop().unwrap_or_else(|| Frame::new(None, None));
                let inner = std::mem::replace(&mut top, outer).alternation();
                primary = if optional { Node::optional(inner) } else { inner };
                continue;
            }
            if k == T_SLASH {
                r.i += 1;
                let concatenation = std::mem::take(&mut top.concatenation);
                top.alternatives.push(Node::sequence(concatenation));
            } else if !starts_element(k) {
                match top.bracket {
                    None => return Ok(top.alternation()),
                    Some((_, close)) => return Err(r.fail(&text!("token of type '{}'", TOKENS[close].name))),
                }
            }
            break;
        }
    }
}

pub fn parse_abnf(src: &str) -> Result<Grammar> {
    parse_grammar(src, &TOKENS, T_TITLE, unquote, |r| {
        let name = r.expect(T_NAME)?.to_string();
        r.expect(T_EQUALS)?;
        let definition = alternation(r)?;
        r.expect(T_SEMICOLON)?;
        Ok(Rule { name, definition })
    })
}
