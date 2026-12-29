//! `railroad-ebnf-beta`: EBNF in the W3C and ISO 14977 styles.

use super::common::{self, ACC_DESCR, ACC_TITLE, Grammar, HIDDEN, identifier, name_char, parse_grammar, quoted, terminal, unescape};
use super::{Node, Rule};
use crate::diagrams::common::tokens::{Memo, Reader, TokenType};
use crate::error::Result;
use crate::js;

const T_DEFINES: usize = 1;
const T_EQUALS: usize = 2;
const T_SEMICOLON: usize = 3;
const T_BAR: usize = 4;
const T_COMMA: usize = 5;
const T_GROUP: usize = 6;
const T_OPTION: usize = 8;
const T_REPEAT: usize = 10;
const T_QUESTION: usize = 12;
const T_STAR: usize = 13;
const T_PLUS: usize = 14;
const T_MINUS: usize = 15;
const T_TITLE: usize = 16;
const T_ID: usize = 19;
const T_STRING: usize = 20;
const T_SPECIAL: usize = 21;
const T_YAML: usize = 23;
const T_ISO_COMMENT: usize = 27;

// A question mark, text with something other than blanks in it and no `?` or `;`, and a question mark.
// Mermaid's pattern looks ahead with two nested runs, which rescans; this reads the text once.
fn special_sequence(src: &str, at: usize, _: &mut Memo) -> Option<usize> {
    if src.as_bytes().get(at) != Some(&b'?') {
        return None;
    }
    let mut solid = false;
    for (i, c) in src[at + 1..].char_indices() {
        match c {
            '?' => return solid.then_some(at + 1 + i + 1),
            ';' => return None,
            c => solid |= !js::is_space(c),
        }
    }
    None
}

fn iso_comment(src: &str, at: usize, memo: &mut Memo) -> Option<usize> {
    common::comment(src, at, memo, "(*", "*)")
}

static TOKENS: [TokenType; 28] = [
    TokenType::keyword("railroad-ebnf-beta").or_longer(&[T_ID]),
    TokenType::text("::="),
    TokenType::text("="),
    TokenType::text(";"),
    TokenType::text("|"),
    TokenType::text(","),
    TokenType::text("(").or_longer(&[T_ISO_COMMENT]),
    TokenType::text(")"),
    TokenType::text("["),
    TokenType::text("]"),
    TokenType::text("{"),
    TokenType::text("}"),
    TokenType::text("?").or_longer(&[T_SPECIAL]),
    TokenType::text("*"),
    TokenType::text("+"),
    TokenType::text("-").or_longer(&[T_YAML]),
    TokenType::scan("TITLE", |src, at, _| common::title(src, at, name_char)),
    ACC_TITLE,
    ACC_DESCR,
    TokenType::scan("EBNF_ID", identifier),
    quoted("EBNF_STRING"),
    TokenType::scan("EBNF_SPECIAL_SEQUENCE", special_sequence),
    HIDDEN[0],
    HIDDEN[1],
    HIDDEN[2],
    HIDDEN[3],
    TokenType::scan("EBNF_BLOCK_COMMENT", common::block_comment).hidden(),
    TokenType::scan("EBNF_ISO_COMMENT", iso_comment).hidden(),
];

#[derive(Clone, Copy)]
enum Bracket {
    Group,
    Optional,
    Repetition,
}

// One open bracket, or the rule itself at the bottom of the stack.
struct Frame {
    alternatives: Vec<Node>,
    // The terms of the alternative being read. The last is the term that postfixes apply to.
    sequence: Vec<Node>,
    // The bracket, its closing token, and whether it is the right side of an exception.
    bracket: Option<(Bracket, usize)>,
    except: bool,
}

impl Frame {
    fn new(bracket: Option<(Bracket, usize)>, except: bool) -> Self {
        Frame { alternatives: Vec::new(), sequence: Vec::new(), bracket, except }
    }

    fn choice(mut self) -> Node {
        self.alternatives.push(Node::sequence(std::mem::take(&mut self.sequence)));
        Node::choice(std::mem::take(&mut self.alternatives))
    }
}

fn starts_primary(k: usize) -> bool {
    matches!(k, T_STRING | T_ID | T_SPECIAL | T_GROUP | T_OPTION | T_REPEAT)
}

// Each postfix operator applies to everything before it in the term.
fn apply(term: Option<&mut Node>, change: impl FnOnce(Node) -> Node) {
    if let Some(term) = term {
        let before = std::mem::replace(term, Node::Terminal(String::new()));
        *term = change(before);
    }
}

fn definition(r: &mut Reader) -> Result<Node> {
    let mut stack: Vec<Frame> = Vec::new();
    let mut top = Frame::new(None, false);
    let mut except = false;
    loop {
        let kind = r.kind();
        let mut primary = match kind {
            T_STRING => Node::Terminal(unescape(r.take())),
            T_ID => Node::Nonterminal(r.take().into()),
            T_SPECIAL => {
                let text = r.take();
                Node::Special(js::trim(&text[1..text.len() - 1]).into())
            }
            T_GROUP | T_OPTION | T_REPEAT => {
                r.i += 1;
                let bracket = match kind {
                    T_GROUP => Bracket::Group,
                    T_OPTION => Bracket::Optional,
                    _ => Bracket::Repetition,
                };
                stack.push(std::mem::replace(&mut top, Frame::new(Some((bracket, kind + 1)), except)));
                except = false;
                continue;
            }
            _ => return Err(r.fail("a terminal, a name, or an opening bracket")),
        };
        loop {
            if except {
                apply(top.sequence.last_mut(), |result| Node::Sequence(vec![result, terminal("-"), primary]));
                except = false;
            } else {
                top.sequence.push(primary);
            }
            loop {
                let k = r.kind();
                if k == T_QUESTION {
                    r.i += 1;
                    apply(top.sequence.last_mut(), Node::optional);
                } else if k == T_STAR || k == T_PLUS {
                    r.i += 1;
                    let min = if k == T_PLUS { 1.0 } else { 0.0 };
                    apply(top.sequence.last_mut(), |result| Node::repetition(result, min, f64::INFINITY));
                } else {
                    break;
                }
            }
            let k = r.kind();
            if let Some((bracket, _)) = top.bracket.filter(|&(_, close)| close == k) {
                r.i += 1;
                except = top.except;
                let outer = stack.pop().unwrap_or_else(|| Frame::new(None, false));
                let choice = std::mem::replace(&mut top, outer).choice();
                primary = match bracket {
                    Bracket::Group => choice,
                    Bracket::Optional => Node::optional(choice),
                    Bracket::Repetition => Node::repetition(choice, 0.0, f64::INFINITY),
                };
                continue;
            }
            if k == T_MINUS {
                r.i += 1;
                except = true;
            } else if k == T_COMMA {
                r.i += 1;
            } else if k == T_BAR {
                r.i += 1;
                let sequence = std::mem::take(&mut top.sequence);
                top.alternatives.push(Node::sequence(sequence));
            } else if !starts_primary(k) {
                match top.bracket {
                    None => return Ok(top.choice()),
                    Some((_, close)) => return Err(r.fail(&text!("token of type '{}'", TOKENS[close].name))),
                }
            }
            break;
        }
    }
}

pub fn parse_ebnf(src: &str) -> Result<Grammar> {
    parse_grammar(src, &TOKENS, T_TITLE, unescape, |r| {
        let name = r.expect(T_ID)?.to_string();
        if !r.accept(T_EQUALS) {
            r.expect(T_DEFINES)?;
        }
        let definition = definition(r)?;
        r.expect(T_SEMICOLON)?;
        Ok(Rule { name, definition })
    })
}
