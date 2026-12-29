mod db;
mod parser;
mod render;

use crate::core::{Diagram, Model, Source};
use crate::error::Result;

pub static DIAGRAM: Diagram = Diagram { section: "gitGraph", keep_comments: false, math: false, parse };

fn parse(source: Source) -> Result<Box<dyn Model>> {
    let ast = parser::parse_git(source.text)?;
    Ok(Box::new(db::build_git(ast, source.config, source.title)?))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum CommitType {
    Normal,
    Reverse,
    Highlight,
    Merge,
    CherryPick,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Direction {
    LR,
    TB,
    BT,
}
