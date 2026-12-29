pub mod db;
pub mod graph;
mod lexer;
mod parser;
pub mod render;
pub mod shapes;
mod tokens;

use crate::core::{Diagram, Model, Source};
use crate::error::Result;
use crate::types::{RenderOptions, Rendered};
use crate::value::Config;
pub use db::FlowDb;

pub static DIAGRAM: Diagram = Diagram { section: "flowchart", keep_comments: false, math: true, parse };

fn parse(source: Source) -> Result<Box<dyn Model>> {
    Ok(Box::new(read(source, Dialect::Flowchart)?))
}

/// The languages that are read as a flowchart.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Dialect {
    #[default]
    Flowchart,
    /// Flows for subgraphs, with connectors, globals, comments and fewer kinds of links.
    Agentflow,
}

pub fn read(source: Source, dialect: Dialect) -> Result<FlowDb> {
    let inherit_dir = source.config.object("flowchart").and_then(|flow| flow.bool("inheritDir")) == Some(true);
    let mut db = FlowDb::new(dialect, source.limits.max_edges, inherit_dir);
    db.title = source.title;
    parser::parse_flowchart(source.text, &mut db)?;
    Ok(db)
}

impl Model for FlowDb {
    fn render(&self, config: &Config, options: &RenderOptions) -> Result<Rendered> {
        render::render_flowchart(self, config, options, None)
    }
}
