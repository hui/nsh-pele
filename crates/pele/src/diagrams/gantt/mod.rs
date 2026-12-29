mod axis;
mod dates;
mod db;
mod lexer;
mod parser;
mod render;
mod time;

use crate::core::{Diagram, Model, Source};
use crate::error::Result;
use db::Db;

pub static DIAGRAM: Diagram = Diagram { section: "gantt", keep_comments: false, math: false, parse };

fn parse(source: Source) -> Result<Box<dyn Model>> {
    let mut db = Db::default();
    db.title = source.title.filter(|title| !title.is_empty());
    if let Some(mode) = source.config.object("gantt").and_then(|gantt| gantt.str("displayMode")) {
        db.display_mode = mode.into();
    }
    parser::parse_gantt(source.text, &mut db)?;
    Ok(Box::new(db))
}
