mod actors;
mod colors;
mod db;
mod lexer;
mod parser;
mod render;

use crate::core::{Diagram, Model, Source};
use crate::error::Result;
use crate::types::{RenderOptions, Rendered};
use crate::value::{Config, Value};
use db::SeqDb;

pub static DIAGRAM: Diagram = Diagram { section: "sequence", keep_comments: false, math: true, parse };

fn parse(source: Source) -> Result<Box<dyn Model>> {
    let config = source.config;
    let wrap = config.bool("wrap");
    let sequence_wrap = config.object("sequence").and_then(|seq| seq.get("wrap")) == Some(&Value::Bool(true));
    let mut db = SeqDb::new(wrap, sequence_wrap);
    db.title = source.title.filter(|title| !title.is_empty());
    parser::parse_sequence(source.text, &mut db)?;
    Ok(Box::new(db))
}

impl Model for SeqDb {
    fn render(&self, config: &Config, options: &RenderOptions) -> Result<Rendered> {
        render::render_sequence(self, config, options)
    }
}
