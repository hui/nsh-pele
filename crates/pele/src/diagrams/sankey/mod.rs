mod layout;
mod lexer;
mod parser;
mod render;

use crate::core::{Diagram, Model, Source};
use crate::error::Result;
use crate::types::{RenderOptions, Rendered};
use crate::value::Config;

pub static DIAGRAM: Diagram = Diagram { section: "sankey", keep_comments: false, math: false, parse };

pub struct Link {
    pub source: usize,
    pub target: usize,
    pub value: f64,
}

#[derive(Default)]
pub struct Sankey {
    /// The node ids, by index.
    pub nodes: Vec<String>,
    pub links: Vec<Link>,
    pub title: Option<String>,
}

fn parse(source: Source) -> Result<Box<dyn Model>> {
    let mut db = parser::parse_sankey(source.text)?;
    db.title = source.title.filter(|title| !title.is_empty());
    Ok(Box::new(db))
}

impl Model for Sankey {
    fn render(&self, config: &Config, options: &RenderOptions) -> Result<Rendered> {
        render::render_sankey(self, config, options)
    }
}
