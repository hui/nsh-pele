mod db;
mod layout;
mod lexer;
mod parser;
mod render;

use crate::core::{Diagram, Model, Source};
use crate::error::Result;
use crate::types::{RenderOptions, Rendered};
use crate::value::{Config, json_string};
use std::cmp::Ordering;

pub static DIAGRAM: Diagram = Diagram { section: "venn", keep_comments: false, math: false, parse };

// A set (one id) or an overlap of sets (two or more ids, sorted), with its relative area.
pub struct Subset {
    pub sets: Vec<String>,
    pub size: f64,
    pub label: Option<String>,
}

// A line of text shown inside the region of the given sets.
pub struct TextNode {
    pub sets: Vec<String>,
    pub id: String,
    pub label: Option<String>,
}

// Targets are the sorted ids of a set or overlap, or the id of a text.
pub struct StyleData {
    pub targets: Vec<String>,
    pub styles: Vec<(String, String)>,
}

#[derive(Default)]
pub struct Venn {
    pub title: Option<String>,
    pub subsets: Vec<Subset>,
    pub text_nodes: Vec<TextNode>,
    pub styles: Vec<StyleData>,
}

/// JavaScript's default sort order: by UTF-16 code units.
pub fn compare16(a: &str, b: &str) -> Ordering {
    a.encode_utf16().cmp(b.encode_utf16())
}

/// `JSON.stringify` of a list of strings.
pub fn json_list(ids: &[String]) -> String {
    let ids: Vec<String> = ids.iter().map(|id| json_string(id)).collect();
    text!("[{}]", ids.join(","))
}

fn parse(source: Source) -> Result<Box<dyn Model>> {
    let mut db = Venn { title: source.title.filter(|title| !title.is_empty()), ..Venn::default() };
    parser::parse_venn(source.text, &mut db)?;
    Ok(Box::new(db))
}

impl Model for Venn {
    fn render(&self, _: &Config, options: &RenderOptions) -> Result<Rendered> {
        Ok(render::render_venn(self, options))
    }
}
