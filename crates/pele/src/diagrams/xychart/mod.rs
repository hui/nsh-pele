mod db;
mod lexer;
mod parser;
mod render;
mod ticks;

use crate::core::{Diagram, Model, Source};
use crate::error::Result;

pub static DIAGRAM: Diagram = Diagram { section: "xyChart", keep_comments: false, math: false, parse };

fn parse(source: Source) -> Result<Box<dyn Model>> {
    let mut db = db::XyChart::new(source.title);
    parser::parse_xychart(source.text, &mut db)?;
    Ok(Box::new(db))
}
