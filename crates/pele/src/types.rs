use crate::text::measurer::{MetricsMeasurer, TextMeasurer};
use crate::value::Config;
use std::rc::Rc;

/// The SVG content of a named icon on a 24 by 24 grid, when the host has one.
pub type IconResolver = Rc<dyn Fn(&str) -> Option<String>>;

/// Typesets TeX, without its `$$` delimiters, at a font size in pixels.
pub type MathResolver = Rc<dyn Fn(&str, f64) -> Option<MathMarkup>>;

/// The host's offset from UTC, in milliseconds, at a UTC time: local time is UTC plus this.
pub type ZoneOffset = Rc<dyn Fn(f64) -> f64>;

#[derive(Debug, Clone, PartialEq)]
pub enum Markup {
    Svg(String),
    /// HTML requires the typesetter's CSS.
    Html(String),
}

/// A typeset expression and its size in pixels.
#[derive(Debug, Clone, PartialEq)]
pub struct MathMarkup {
    pub markup: Markup,
    pub width: f64,
    pub height: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MonospacePart {
    Members,
    Attributes,
    Files,
    Messages,
}

#[derive(Clone, Default)]
pub struct RenderOptions {
    /// Defaults to a table of Arial's widths.
    pub measurer: Option<Rc<dyn TextMeasurer>>,
    pub font_family: Option<String>,
    pub font_family_mono: Option<String>,
    pub monospace: Vec<MonospacePart>,
    pub font_size: Option<f64>,
    pub id_prefix: Option<String>,
    pub responsive: Option<bool>,
    /// The width the host has for the diagram, in pixels. A type that can draw itself narrower
    /// does, so that its text is not shrunk with it.
    pub max_width: Option<f64>,
    /// Whether a diagram that runs across may be drawn running down when it does not fit
    /// `max_width`, and the width under which that is done. On by default, under 640 pixels.
    pub auto_direction: Option<bool>,
    pub direction_breakpoint: Option<f64>,
    pub padding: Option<f64>,
    pub limit: Option<usize>,
    pub output_limit: Option<usize>,
    /// The most edges a flowchart may have. One short line can ask for millions of them.
    pub max_edges: Option<usize>,
    /// Schemes a link or an image may use besides a relative address.
    pub link_schemes: Option<Vec<String>>,
    pub image_schemes: Option<Vec<String>>,
    pub links: Option<bool>,
    pub images: Option<bool>,
    /// Link `rel` attribute. Defaults to `noopener`; an empty string omits it.
    pub link_rel: Option<String>,
    pub icons: Option<IconResolver>,
    pub math: Option<MathResolver>,
    pub config: Option<Config>,
    /// The time gantt charts treat as now, in milliseconds since 1970. Defaults to the current time,
    /// which a host on `wasm32-unknown-unknown` has to give: Rust has no clock there.
    pub now: Option<f64>,
    /// The time zone of gantt charts. Defaults to UTC, as Rust's standard library cannot read the host's.
    pub zone_offset: Option<ZoneOffset>,
}

impl RenderOptions {
    pub fn measurer(&self) -> Rc<dyn TextMeasurer> {
        self.measurer.clone().unwrap_or_else(|| Rc::new(MetricsMeasurer))
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct LinkInfo {
    pub id: String,
    pub href: String,
    pub internal: bool,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Rendered {
    pub svg: String,
    pub width: f64,
    pub height: f64,
    pub links: Vec<LinkInfo>,
}

/// Limits set by the host. A diagram's own configuration cannot change them.
#[derive(Debug, Clone, Copy)]
pub struct ParseLimits {
    pub max_edges: usize,
}
