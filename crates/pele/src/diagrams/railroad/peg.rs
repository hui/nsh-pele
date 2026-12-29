//! `railroad-peg-beta`: parsing expression grammars.

use super::common::{self, ACC_DESCR, ACC_TITLE, Grammar, HIDDEN, identifier, name_char, parse_grammar, quoted, unescape};
use super::{Node, Rule};
use crate::diagrams::common::tokens::{Memo, Reader, TokenType};
use crate::error::Result;

const T_ARROW: usize = 1;
const T_SEMICOLON: usize = 2;
const T_SLASH: usize = 3;
const T_AND: usize = 4;
const T_NOT: usize = 5;
const T_QUESTION: usize = 6;
const T_STAR: usize = 7;
const T_PLUS: usize = 8;
const T_GROUP: usize = 9;
const T_GROUP_END: usize = 10;
const T_DOT: usize = 11;
const T_TITLE: usize = 12;
const T_ID: usize = 15;
const T_STRING: usize = 16;

fn line_comment(src: &str, at: usize, _: &mut Memo) -> Option<usize> {
    let rest = src[at..].strip_prefix('#')?;
    Some(at + 1 + rest.find(['\n', '\r']).unwrap_or(rest.len()))
}

static TOKENS: [TokenType; 22] = [
    TokenType::keyword("railroad-peg-beta").or_longer(&[T_ID]),
    TokenType::text("<-"),
    TokenType::text(";"),
    TokenType::text("/"),
    TokenType::text("&"),
    TokenType::text("!"),
    TokenType::text("?"),
    TokenType::text("*"),
    TokenType::text("+"),
    TokenType::text("("),
    TokenType::text(")"),
    TokenType::text("."),
    TokenType::scan("TITLE", |src, at, _| common::title(src, at, name_char)),
    ACC_TITLE,
    ACC_DESCR,
    TokenType::scan("PEG_ID", identifier),
    quoted("PEG_STRING"),
    HIDDEN[0],
    HIDDEN[1],
    HIDDEN[2],
    HIDDEN[3],
    TokenType::scan("PEG_LINE_COMMENT", line_comment).hidden(),
];

// One open group, or the rule itself at the bottom of the stack.
struct Frame<'a> {
    alternatives: Vec<Node>,
    sequence: Vec<Node>,
    // The predicate written before the group.
    operator: Option<&'a str>,
}

impl<'a> Frame<'a> {
    fn new(operator: Option<&'a str>) -> Self {
        Frame { alternatives: Vec::new(), sequence: Vec::new(), operator }
    }

    fn choice(mut self) -> Node {
        self.alternatives.push(Node::sequence(std::mem::take(&mut self.sequence)));
        Node::choice(std::mem::take(&mut self.alternatives))
    }
}

// What a predicate shows of the expression it looks ahead for.
fn label(node: &Node) -> String {
    match node {
        Node::Terminal(value) => text!("\"{value}\""),
        Node::Nonterminal(name) => name.clone(),
        Node::Special(text) => text.clone(),
        _ => "(...)".into(),
    }
}

fn definition<'a>(r: &mut Reader<'a>) -> Result<Node> {
    let mut stack: Vec<Frame<'a>> = Vec::new();
    let mut top = Frame::new(None);
    loop {
        let mut operator = if matches!(r.kind(), T_AND | T_NOT) { Some(r.take()) } else { None };
        let mut primary = match r.kind() {
            T_STRING => Node::Terminal(unescape(r.take())),
            T_ID => Node::Nonterminal(r.take().into()),
            T_DOT => Node::Special(r.take().into()),
            T_GROUP => {
                r.i += 1;
                stack.push(std::mem::replace(&mut top, Frame::new(operator)));
                continue;
            }
            _ => return Err(r.fail("a literal, a name, a dot, or an opening parenthesis")),
        };
        loop {
            let suffix = match r.kind() {
                T_QUESTION => {
                    r.i += 1;
                    Node::optional(primary)
                }
                T_STAR | T_PLUS => {
                    let min = if r.take() == "+" { 1.0 } else { 0.0 };
                    Node::repetition(primary, min, f64::INFINITY)
                }
                _ => primary,
            };
            top.sequence.push(match operator {
                Some(operator) => Node::Special(text!("{operator}{}", label(&suffix))),
                None => suffix,
            });
            let k = r.kind();
            if k == T_GROUP_END && !stack.is_empty() {
                r.i += 1;
                operator = top.operator;
                let outer = stack.pop().unwrap_or_else(|| Frame::new(None));
                primary = std::mem::replace(&mut top, outer).choice();
                continue;
            }
            if k == T_SLASH {
                r.i += 1;
                let sequence = std::mem::take(&mut top.sequence);
                top.alternatives.push(Node::sequence(sequence));
            } else if !matches!(k, T_AND | T_NOT | T_STRING | T_ID | T_DOT | T_GROUP) {
                if stack.is_empty() {
                    return Ok(top.choice());
                }
                return Err(r.fail("token of type ')'"));
            }
            break;
        }
    }
}

pub fn parse_peg(src: &str) -> Result<Grammar> {
    parse_grammar(src, &TOKENS, T_TITLE, unescape, |r| {
        let name = r.expect(T_ID)?.to_string();
        r.expect(T_ARROW)?;
        let definition = definition(r)?;
        r.expect(T_SEMICOLON)?;
        Ok(Rule { name, definition })
    })
}
