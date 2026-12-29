use crate::detect::{Detected, detect_diagram};
use crate::diagrams;
use crate::error::{ErrorCode, PeleError, Result, input_offset, locating_in};
use crate::js;
use crate::preprocess::{cleanup_comments, encode_entities, normalize_line_breaks, preprocess};
use crate::svg::palette::{palette, with_palette};
use crate::text::entities::{decode_entities, written_codes};
use crate::text::icons::with_icons;
use crate::text::math::with_math;
use crate::types::{IconResolver, ParseLimits, RenderOptions, Rendered};
use crate::value::{Config, Value};
use std::rc::Rc;

// Mermaid's default maxTextSize.
const DEFAULT_LIMIT: usize = 50_000;
// Mermaid has no limit on its output. A source within the limit can still describe a drawing
// of many megabytes, which would stall the page it is put into.
const DEFAULT_OUTPUT_LIMIT: usize = 4_000_000;
// Mermaid stops at 500. Pele draws 5,000 edges in tens of milliseconds, and `A & B --> C & D`
// multiplies: without a limit, a few kilobytes of source ask for millions of edges.
const DEFAULT_MAX_EDGES: usize = 5000;

/// What a diagram type is given to parse.
pub struct Source<'a> {
    /// Preprocessed and entity-encoded, and ending with a newline, as Mermaid's parsers expect.
    pub text: &'a str,
    pub config: &'a Config,
    pub title: Option<String>,
    /// The number of front matter lines that were removed before the text.
    pub line_offset: usize,
    pub limits: ParseLimits,
}

/// What a diagram type provides.
pub struct Diagram {
    /// The name of this type's section in Mermaid's config.
    pub section: &'static str,
    /// A diagram that reports source positions is given the text with its `%%` comment lines kept.
    pub keep_comments: bool,
    /// Enables $$...$$ in labels.
    pub math: bool,
    pub parse: fn(Source) -> Result<Box<dyn Model>>,
}

/// A parsed diagram.
pub trait Model {
    fn render(&self, config: &Config, options: &RenderOptions) -> Result<Rendered>;
}

/// A diagram that was read, ready to be drawn any number of times.
pub struct Parsed {
    pub kind: &'static str,
    pub mermaid_type: &'static str,
    pub config: Config,
    diagram: &'static Diagram,
    model: Box<dyn Model>,
}

fn tagged<T>(found: Detected, result: Result<T>) -> Result<T> {
    result.map_err(|mut error| {
        error.kind.get_or_insert(found.kind);
        error.mermaid_type.get_or_insert(found.mermaid_type);
        error.message = written_codes(&error.message).into_owned();
        error.snippet = written_codes(&error.snippet).into_owned();
        error
    })
}

/// Finds the byte of `text` that a byte of what was parsed came from.
fn in_source(text: &str, keep_comments: bool, at: usize) -> (String, usize) {
    let mut steps = Vec::new();
    if let Ok(pre) = preprocess(text, Some(&mut steps)) {
        let body = if keep_comments { pre.with_comments } else { cleanup_comments(&pre.with_comments, Some(&mut steps)) };
        encode_entities(&body, Some(&mut steps));
    }
    // Match the line break appended for parsing.
    (text!("{}\n", normalize_line_breaks(text)), input_offset(&steps, at))
}

pub fn parse(text: &str, options: &RenderOptions) -> Result<Parsed> {
    let limit = options.limit.unwrap_or(DEFAULT_LIMIT);
    if js::len16(text) > limit {
        return Err(PeleError::limit(text!("Diagram source is longer than the limit of {limit} characters.")));
    }
    let pre = preprocess(text, None)?;
    let Some(found) = detect_diagram(&pre.text) else {
        return Err(PeleError::new(ErrorCode::UnsupportedDiagram, "No diagram type detected for the given text."));
    };
    let Some(diagram) = diagrams::find(found.kind) else {
        let message = text!("Diagram type \"{}\" is not part of this build.", found.kind);
        return tagged(found, Err(PeleError::new(ErrorCode::UnsupportedDiagram, message)));
    };
    let mut config = options.config.clone().unwrap_or_default();
    for (key, value) in pre.config.iter() {
        config.set(key, value.clone());
    }
    let keep_comments = diagram.keep_comments;
    let parsed = encode_entities(if keep_comments { &pre.with_comments } else { &pre.text }, None) + "\n";
    let written = text.to_string();
    let find = Rc::new(move |at| in_source(&written, keep_comments, at));
    let limits = ParseLimits { max_edges: options.max_edges.unwrap_or(DEFAULT_MAX_EDGES) };
    let source = Source { text: &parsed, config: &config, title: pre.title, line_offset: pre.line_offset, limits };
    let model = tagged(found, locating_in(&parsed, find, || (diagram.parse)(source)))?;
    Ok(Parsed { kind: found.kind, mermaid_type: found.mermaid_type, config, diagram, model })
}

impl Parsed {
    pub fn render(&self, options: &RenderOptions) -> Result<Rendered> {
        let found = Detected { kind: self.kind, mermaid_type: self.mermaid_type };
        let fixed = self.config.object(self.diagram.section).and_then(|section| section.get("useMaxWidth")) == Some(&Value::Bool(false));
        // The host's icon resolver and the ids in `links` see names as the author meant them, with
        // entity codes turned into their characters, as `data-icon` and `data-id` in the SVG do.
        let icons = options.icons.clone().map(|resolve| Rc::new(move |name: &str| resolve(&decode_entities(name))) as IconResolver);
        let options = RenderOptions { responsive: Some(options.responsive.unwrap_or(!fixed)), icons: icons.clone(), ..options.clone() };
        let math = options.math.clone().filter(|_| self.diagram.math);
        let draw = || self.model.render(&self.config, &options);
        let rendered = with_palette(palette(self.kind, &self.config), || with_math(math, || with_icons(icons, draw)));
        let mut rendered = tagged(found, rendered)?;
        let limit = options.output_limit.unwrap_or(DEFAULT_OUTPUT_LIMIT);
        if js::len16(&rendered.svg) > limit {
            return tagged(found, Err(PeleError::limit(text!("Diagram output is longer than the limit of {limit} characters."))));
        }
        for link in &mut rendered.links {
            link.id = decode_entities(&link.id).into_owned();
        }
        Ok(rendered)
    }
}

/// The type of the diagram in `text`, when it has one that is known.
pub fn detect_type(text: &str) -> Result<Option<&'static str>> {
    Ok(detect_diagram(&preprocess(text, None)?.text).map(|found| found.kind))
}

/// Whether this build can draw the diagram in `text`.
pub fn supports(text: &str) -> bool {
    detect_type(text).ok().flatten().is_some_and(|kind| diagrams::find(kind).is_some())
}

/// Parses and draws a diagram.
pub fn render(text: &str, options: &RenderOptions) -> Result<Rendered> {
    parse(text, options)?.render(options)
}
