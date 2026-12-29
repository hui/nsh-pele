mod graph;
mod render;

use super::flowchart::{self, Dialect, FlowDb};
use crate::core::{Diagram, Model, Source};
use crate::error::Result;
use crate::types::{RenderOptions, Rendered};
use crate::value::Config;

pub static DIAGRAM: Diagram = Diagram { section: "agentflow", keep_comments: true, math: false, parse };

struct Agentflow(FlowDb);

fn parse(source: Source) -> Result<Box<dyn Model>> {
    Ok(Box::new(Agentflow(flowchart::read(source, Dialect::Agentflow)?)))
}

impl Model for Agentflow {
    fn render(&self, config: &Config, options: &RenderOptions) -> Result<Rendered> {
        render::render_agentflow(&self.0, config, options)
    }
}
