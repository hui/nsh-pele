mod abnf;
mod common;
mod ebnf;
mod ir;
mod peg;
mod render;

use crate::core::{Diagram, Model, Source};
use crate::error::{PeleError, Result};
use crate::js;
use crate::regex;
use crate::svg::root::Accessible;
use common::Grammar;

pub static DIAGRAM: Diagram = Diagram { section: "railroad", keep_comments: false, math: false, parse };

pub enum Node {
    Terminal(String),
    Nonterminal(String),
    Special(String),
    Sequence(Vec<Node>),
    Choice(Vec<Node>),
    Optional(Box<Node>),
    /// `max` is infinite when the count has no upper bound.
    Repetition {
        element: Box<Node>,
        min: f64,
        max: f64,
    },
}

impl Node {
    pub fn parts(&self) -> &[Node] {
        match self {
            Node::Sequence(list) | Node::Choice(list) => list,
            Node::Optional(element) | Node::Repetition { element, .. } => std::slice::from_ref(element),
            _ => &[],
        }
    }

    pub fn optional(element: Node) -> Node {
        Node::Optional(Box::new(element))
    }

    pub fn repetition(element: Node, min: f64, max: f64) -> Node {
        Node::Repetition { element: Box::new(element), min, max }
    }

    // A sequence or a choice of one is that one, in every notation.
    pub fn sequence(mut elements: Vec<Node>) -> Node {
        if elements.len() == 1 { elements.pop().expect("one element") } else { Node::Sequence(elements) }
    }

    pub fn choice(mut alternatives: Vec<Node>) -> Node {
        if alternatives.len() == 1 { alternatives.pop().expect("one alternative") } else { Node::Choice(alternatives) }
    }
}

// Nesting is bounded by the length of the text, not by the stack, so the tree is taken apart without recursion.
impl Drop for Node {
    fn drop(&mut self) {
        fn detach(node: &mut Node, into: &mut Vec<Node>) {
            match node {
                Node::Sequence(list) | Node::Choice(list) => into.append(list),
                Node::Optional(element) | Node::Repetition { element, .. } => {
                    if element.parts().is_empty() {
                        return;
                    }
                    into.push(std::mem::replace(&mut **element, Node::Terminal(String::new())));
                }
                _ => {}
            }
        }
        let mut pending = Vec::new();
        detach(self, &mut pending);
        while let Some(mut node) = pending.pop() {
            detach(&mut node, &mut pending);
        }
    }
}

pub struct Rule {
    pub name: String,
    pub definition: Node,
}

pub struct Railroad {
    pub title: Option<String>,
    pub acc: Accessible,
    // Every rule in source order. A name defined twice appears twice.
    pub rules: Vec<Rule>,
}

#[derive(Clone, Copy)]
enum Notation {
    Railroad,
    Ebnf,
    Abnf,
    Peg,
}

// Mermaid has a detector per keyword, each matching without regard to case.
fn notation_of(source: &str) -> Option<Notation> {
    let rest = js::trim_start(source);
    let m = regex!(r"^(?i)railroad-(ebnf-|abnf-|peg-)?beta").captures(rest)?;
    Some(match m.get(1).map(|infix| infix.as_str().to_ascii_lowercase()).as_deref() {
        Some("ebnf-") => Notation::Ebnf,
        Some("abnf-") => Notation::Abnf,
        Some("peg-") => Notation::Peg,
        _ => Notation::Railroad,
    })
}

fn parse(source: Source) -> Result<Box<dyn Model>> {
    let Some(notation) = notation_of(source.text) else { return Err(PeleError::syntax("No railroad diagram keyword found.")) };
    let text = source.text;
    let ast: Grammar = match notation {
        Notation::Ebnf => ebnf::parse_ebnf(text)?,
        Notation::Abnf => abnf::parse_abnf(text)?,
        Notation::Peg => peg::parse_peg(text)?,
        Notation::Railroad => ir::parse_ir(text)?,
    };
    let space = js::SPACE;
    let acc = Accessible {
        title: ast.acc_title.filter(|t| !t.is_empty()).map(|t| js::trim_start(&t).to_string()),
        descr: ast.acc_descr.filter(|t| !t.is_empty()).map(|t| regex!(format!(r"\n[{space}]+")).replace_all(&t, "\n").into_owned()),
    };
    let title = ast.title.filter(|t| !t.is_empty()).or(source.title.filter(|t| !t.is_empty()));
    Ok(Box::new(Railroad { title, acc, rules: ast.rules }))
}
