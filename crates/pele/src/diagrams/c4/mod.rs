mod db;
mod layout;
mod lexer;
mod parser;
mod render;
mod route;

use crate::core::{Diagram, Model, Source};
use crate::error::Result;
use crate::types::{RenderOptions, Rendered};
use crate::value::Config;
use db::C4Db;

pub static DIAGRAM: Diagram = Diagram { section: "c4", keep_comments: false, math: false, parse };

fn parse(source: Source) -> Result<Box<dyn Model>> {
    let mut db = C4Db::default();
    db.title = source.title.filter(|title| !title.is_empty());
    parser::parse_c4(source.text, &mut db)?;
    Ok(Box::new(db))
}

impl Model for C4Db {
    fn render(&self, _: &Config, options: &RenderOptions) -> Result<Rendered> {
        render::render_c4(self, options)
    }
}
