mod builder;
mod model;
mod parser;
mod render;

use crate::core::{Diagram, Model, Source};
use crate::error::Result;
use crate::types::{RenderOptions, Rendered};
use crate::value::Config;
use model::WardleyModel;

pub static DIAGRAM: Diagram = Diagram { section: "wardley-beta", keep_comments: false, math: false, parse };

fn parse(source: Source) -> Result<Box<dyn Model>> {
    let ast = parser::parse_wardley(source.text)?;
    Ok(Box::new(model::build_wardley(ast, source.title)?))
}

impl Model for WardleyModel {
    fn render(&self, config: &Config, options: &RenderOptions) -> Result<Rendered> {
        render::render_wardley(self, config, options)
    }
}
