//! `railroad-beta`: Mermaid's own notation, one constructor call per node.

use super::common::{self, ACC_DESCR, ACC_TITLE, Grammar, HIDDEN, identifier, name_char, parse_grammar, quoted, unescape};
use super::{Node, Rule};
use crate::diagrams::common::tokens::{Reader, TokenType};
use crate::error::Result;

const T_NONTERMINAL: usize = 1;
const T_ZERO_OR_MORE: usize = 2;
const T_ONE_OR_MORE: usize = 3;
const T_SEQUENCE: usize = 4;
const T_OPTIONAL: usize = 5;
const T_TERMINAL: usize = 6;
const T_SPECIAL: usize = 7;
const T_CHOICE: usize = 8;
const T_EQUALS: usize = 9;
const T_SEMICOLON: usize = 10;
const T_OPEN: usize = 11;
const T_COMMA: usize = 12;
const T_CLOSE: usize = 13;
const T_TITLE: usize = 14;
const T_ID: usize = 17;
const T_STRING: usize = 18;

const ID: TokenType = TokenType::scan("RR_ID", identifier);
const WORD: &[usize] = &[T_ID];

static TOKENS: [TokenType; 24] = [
    TokenType::keyword("railroad-beta").or_longer(WORD),
    TokenType::text("nonterminal").or_longer(WORD),
    TokenType::text("zeroOrMore").or_longer(WORD),
    TokenType::text("oneOrMore").or_longer(WORD),
    TokenType::text("sequence").or_longer(WORD),
    TokenType::text("optional").or_longer(WORD),
    TokenType::text("terminal").or_longer(WORD),
    TokenType::text("special").or_longer(WORD),
    TokenType::text("choice").or_longer(WORD),
    TokenType::text("="),
    TokenType::text(";"),
    TokenType::text("("),
    TokenType::text(","),
    TokenType::text(")"),
    TokenType::scan("TITLE", |src, at, _| common::title(src, at, name_char)),
    ACC_TITLE,
    ACC_DESCR,
    ID,
    quoted("RR_STRING"),
    HIDDEN[0],
    HIDDEN[1],
    HIDDEN[2],
    HIDDEN[3],
    TokenType::scan("RR_BLOCK_COMMENT", common::block_comment).hidden(),
];

fn argument(r: &mut Reader) -> Result<String> {
    r.i += 1;
    r.expect(T_OPEN)?;
    let value = unescape(r.expect(T_STRING)?);
    r.expect(T_CLOSE)?;
    Ok(value)
}

enum Open {
    Sequence(Vec<Node>),
    Choice(Vec<Node>),
    Optional,
    OneOrMore,
    ZeroOrMore,
}

fn expression(r: &mut Reader) -> Result<Node> {
    let mut open: Vec<Open> = Vec::new();
    loop {
        let container = match r.kind() {
            T_SEQUENCE => Open::Sequence(Vec::new()),
            T_CHOICE => Open::Choice(Vec::new()),
            T_OPTIONAL => Open::Optional,
            T_ONE_OR_MORE => Open::OneOrMore,
            T_ZERO_OR_MORE => Open::ZeroOrMore,
            kind => {
                let leaf = match kind {
                    T_TERMINAL => Node::Terminal,
                    T_NONTERMINAL => Node::Nonterminal,
                    T_SPECIAL => Node::Special,
                    _ => return Err(r.fail("an expression")),
                };
                let mut value = leaf(argument(r)?);
                loop {
                    let Some(parent) = open.pop() else { return Ok(value) };
                    let built = match parent {
                        Open::Sequence(mut list) => {
                            list.push(value);
                            if r.accept(T_COMMA) {
                                open.push(Open::Sequence(list));
                                break;
                            }
                            Node::sequence(list)
                        }
                        Open::Choice(mut list) => {
                            list.push(value);
                            if r.accept(T_COMMA) {
                                open.push(Open::Choice(list));
                                break;
                            }
                            Node::choice(list)
                        }
                        Open::Optional => Node::optional(value),
                        Open::OneOrMore => Node::repetition(value, 1.0, f64::INFINITY),
                        Open::ZeroOrMore => Node::repetition(value, 0.0, f64::INFINITY),
                    };
                    r.expect(T_CLOSE)?;
                    value = built;
                }
                continue;
            }
        };
        r.i += 1;
        r.expect(T_OPEN)?;
        open.push(container);
    }
}

pub fn parse_ir(src: &str) -> Result<Grammar> {
    parse_grammar(src, &TOKENS, T_TITLE, unescape, |r| {
        let name = r.expect(T_ID)?.to_string();
        r.expect(T_EQUALS)?;
        let definition = expression(r)?;
        r.expect(T_SEMICOLON)?;
        Ok(Rule { name, definition })
    })
}
