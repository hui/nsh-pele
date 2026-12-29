mod db;
mod lexer;
mod parser;
mod render;
mod tokens;

use crate::core::{Diagram, Model, Source};
use crate::error::Result;
use crate::types::{RenderOptions, Rendered};
use crate::value::Config;
pub use db::Quadrant;

pub static DIAGRAM: Diagram = Diagram { section: "quadrantChart", keep_comments: false, math: false, parse };

fn parse(source: Source) -> Result<Box<dyn Model>> {
    let mut db = Quadrant { title: source.title, ..Quadrant::default() };
    parser::parse_quadrant(source.text, &mut db)?;
    Ok(Box::new(db))
}

impl Model for Quadrant {
    fn render(&self, config: &Config, options: &RenderOptions) -> Result<Rendered> {
        Ok(render::render_quadrant(self, config, options))
    }
}
