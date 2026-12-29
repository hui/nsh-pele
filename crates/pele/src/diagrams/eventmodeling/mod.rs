mod model;
mod parser;
mod render;

use crate::core::{Diagram, Model, Source};
use crate::error::Result;
use crate::types::{RenderOptions, Rendered};
use crate::value::Config;
use model::EventModel;

pub static DIAGRAM: Diagram = Diagram { section: "eventmodeling", keep_comments: true, math: false, parse };

fn parse(source: Source) -> Result<Box<dyn Model>> {
    let ast = parser::parse_event_model(source.text)?;
    Ok(Box::new(model::build_event_model(ast, source.text, source.title)?))
}

impl Model for EventModel {
    fn render(&self, _: &Config, options: &RenderOptions) -> Result<Rendered> {
        render::render_event_model(self, options)
    }
}
