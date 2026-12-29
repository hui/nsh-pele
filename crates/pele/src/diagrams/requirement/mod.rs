mod db;
mod lexer;
mod parser;
mod render;

use crate::core::{Diagram, Model, Source};
use crate::error::Result;
use crate::svg::root::Accessible;
use crate::types::{RenderOptions, Rendered};
use crate::value::Config;

pub static DIAGRAM: Diagram = Diagram { section: "requirement", keep_comments: false, math: true, parse };

#[derive(Debug, Default)]
pub struct Styled {
    pub css_styles: Vec<String>,
    pub classes: Vec<String>,
}

#[derive(Debug)]
pub struct Requirement {
    pub name: String,
    pub kind: &'static str,
    pub id: String,
    pub text: String,
    pub risk: String,
    pub verify_method: String,
    pub styled: Styled,
}

#[derive(Debug)]
pub struct Element {
    pub name: String,
    pub kind: String,
    pub doc_ref: String,
    pub styled: Styled,
}

#[derive(Debug)]
pub struct Relation {
    pub kind: &'static str,
    pub src: String,
    pub dst: String,
}

#[derive(Debug)]
pub struct RequirementDiagram {
    pub direction: &'static str,
    pub requirements: Vec<Requirement>,
    pub elements: Vec<Element>,
    pub relations: Vec<Relation>,
    pub title: Option<String>,
    pub acc: Accessible,
}

fn parse(source: Source) -> Result<Box<dyn Model>> {
    let mut db = db::Db::default();
    parser::parse_requirement(source.text, &mut db)?;
    Ok(Box::new(db.finish(source.title.filter(|title| !title.is_empty()))))
}

impl Model for RequirementDiagram {
    fn render(&self, _: &Config, options: &RenderOptions) -> Result<Rendered> {
        render::render_requirement(self, options)
    }
}
