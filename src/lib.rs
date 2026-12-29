//! The native half of nsh-pele: parses Mermaid text, lays it out and turns it into the paint
//! operations that `src/index.tsx` replays on a canvas.

mod color;
mod paint;
mod svg;

use nsh_core::{prelude::*, time::unix_ms};
use pele::js;
use pele::text::measurer::{TextMeasurer, drawn_size, style};
use pele::types::{IconResolver, MonospacePart};
use pele::util::hash::HashMap;
use pele::value::parse_json;
use pele::{Config, PeleError, RenderOptions, Value};
use std::cell::RefCell;
use std::rc::Rc;

/// What the nshm's TSX imports.
#[native_module("nsh-pele/native")]
fn native(registry: &mut Registry) {
    registry.class::<Drawing>();
}

/// Why a diagram cannot be drawn.
#[derive(Debug, Clone, PartialEq, JsObject)]
pub struct Failure {
    pub message: String,
    pub code: String,
    pub kind: Option<String>,
    pub mermaid_type: Option<String>,
    pub line: u32,
    pub column: u32,
    pub snippet: String,
}

/// Where a link of a diagram is, in the diagram's own coordinates.
#[derive(Debug, Clone, PartialEq, JsObject)]
pub struct LinkRegion {
    pub href: String,
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

/// Paint operations: 64-bit floats, and the strings that some of them index, each with a NUL after
/// it. On the web every item of an array would be a call from the browser; these are one each.
#[derive(Debug, Clone, PartialEq, JsObject)]
pub struct Painting {
    pub numbers: Vec<u8>,
    pub strings: String,
}

impl From<PeleError> for Failure {
    fn from(error: PeleError) -> Self {
        Failure {
            message: error.message,
            code: error.code.as_str().into(),
            kind: error.kind.map(Into::into),
            mermaid_type: error.mermaid_type.map(Into::into),
            line: error.line as u32,
            column: error.column as u32,
            snippet: error.snippet,
        }
    }
}

// How many widths are kept for a font before they are all dropped.
const KEPT_WIDTHS: usize = 20_000;

thread_local! {
    /// By font, then text.
    static WIDTHS: RefCell<Vec<(String, HashMap<String, f64>)>> = const { RefCell::new(Vec::new()) };
}

/// Measures with a canvas's `measureText`, so that labels are sized as they are drawn. It comes
/// from JS because `nsh_core`'s own measurer rounds up to whole points on the web.
#[derive(Clone)]
struct Platform(Callback<(String, String), f64>);

impl Platform {
    // The place of a font in `WIDTHS`.
    fn font(font: &str) -> usize {
        WIDTHS.with_borrow_mut(|fonts| {
            fonts.iter().position(|(known, _)| known == font).unwrap_or_else(|| {
                fonts.push((font.into(), HashMap::default()));
                fonts.len() - 1
            })
        })
    }

    fn width(&self, text: &str, font: usize) -> f64 {
        if let Some(width) = WIDTHS.with_borrow(|fonts| fonts[font].1.get(text).copied()) {
            return width;
        }
        let name = WIDTHS.with_borrow(|fonts| fonts[font].0.clone());
        let width = self.0.call((text.into(), name)).unwrap_or(0.0);
        WIDTHS.with_borrow_mut(|fonts| {
            let widths = &mut fonts[font].1;
            if widths.len() >= KEPT_WIDTHS {
                widths.clear();
            }
            widths.insert(text.into(), width);
        });
        width
    }
}

struct Measurer {
    platform: Platform,
    family: String,
    mono: String,
    /// The fonts of the sizes and styles measured so far.
    fonts: RefCell<Vec<((u64, u32), usize)>>,
}

impl TextMeasurer for Measurer {
    fn width(&self, text: &str, size: f64, bits: u32) -> f64 {
        let key = (size.to_bits(), bits);
        let known = self.fonts.borrow().iter().find(|(known, _)| *known == key).map(|&(_, font)| font);
        let font = known.unwrap_or_else(|| {
            let weight = if bits & style::BOLD != 0 { "bold" } else { "normal" };
            let family = if bits & style::MONO != 0 { &self.mono } else { &self.family };
            let font = Platform::font(&paint::font(bits & style::ITALIC != 0, weight, drawn_size(size, bits), family));
            self.fonts.borrow_mut().push((key, font));
            font
        });
        self.platform.width(text, font)
    }
}

// The options of `renderDiagram`, but for its functions.
fn render_options(options: &Config, platform: &Platform, icons: Option<IconResolver>) -> RenderOptions {
    let text = |key: &str| options.str(key).unwrap_or_default().to_string();
    let count = |key: &str| options.number(key).map(|limit| limit as usize);
    let list = |key: &str| options.get(key).and_then(Value::as_array).map(|items| items.iter().map(Value::string).collect::<Vec<_>>());
    let (family, mono) = (text("fontFamily"), text("fontFamilyMono"));
    RenderOptions {
        measurer: Some(Rc::new(Measurer { platform: platform.clone(), family: family.clone(), mono: mono.clone(), fonts: RefCell::default() })),
        font_family: Some(family),
        font_family_mono: Some(mono),
        monospace: list("monospace").iter().flatten().filter_map(|part| monospace_part(part)).collect(),
        font_size: options.number("fontSize"),
        responsive: Some(false),
        max_width: options.number("maxWidth"),
        auto_direction: options.bool("autoDirection"),
        direction_breakpoint: options.number("directionBreakpoint"),
        padding: options.number("padding"),
        limit: count("limit"),
        max_edges: count("maxEdges"),
        link_schemes: list("linkSchemes"),
        image_schemes: list("imageSchemes"),
        links: options.bool("links"),
        images: options.bool("images"),
        icons,
        config: options.object("config").cloned(),
        now: options.number("now").or_else(|| Some(unix_ms())),
        ..RenderOptions::default()
    }
}

fn monospace_part(name: &str) -> Option<MonospacePart> {
    Some(match name {
        "members" => MonospacePart::Members,
        "attributes" => MonospacePart::Attributes,
        "files" => MonospacePart::Files,
        "messages" => MonospacePart::Messages,
        _ => return None,
    })
}

/// A diagram that was laid out, or why it cannot be.
#[class]
pub struct Drawing {
    platform: Platform,
    svg: String,
    summary: Option<String>,
    failure: Option<Failure>,
}

#[class]
impl Drawing {
    /// Parses Mermaid text and lays it out. `options` is JSON. `measure` gives a text's width in a
    /// CSS font, and `zone_offset` local time less UTC, in milliseconds, at a UTC time.
    pub fn new(
        source: String,
        options: String,
        #[args(text, font)] measure: Callback<(String, String), f64>,
        #[args(utc)] zone_offset: Callback<f64, f64>,
        #[args(name)] icons: Option<Callback<String, Option<String>>>,
    ) -> Self {
        let platform = Platform(measure);
        // An icon that the host cannot give is one it does not have.
        let icons = icons.map(|icons| Rc::new(move |name: &str| icons.call(name.into()).ok().flatten()) as IconResolver);
        let zone_offset = Rc::new(move |utc| zone_offset.call(utc).unwrap_or(0.0));
        let given = if let Some(Value::Object(given)) = parse_json(&options) { given } else { Config::new() };
        let options = RenderOptions { zone_offset: Some(zone_offset), ..render_options(&given, &platform, icons) };
        let rendered = pele::parse(&source, &options).and_then(|parsed| Ok((parsed.kind, parsed.render(&options)?)));
        match rendered {
            Err(error) => Drawing { platform, svg: String::new(), summary: None, failure: Some(error.into()) },
            Ok((kind, rendered)) => {
                let (width, height) = (js::string(rendered.width), js::string(rendered.height));
                let links = if rendered.links.is_empty() { "" } else { "1" };
                let mut summary = [kind, &width, &height, links].join("\0");
                if let Some(title) = paint::title_of(&rendered.svg) {
                    summary += "\0";
                    summary += &title;
                }
                Drawing { platform, svg: rendered.svg, summary: Some(summary), failure: None }
            }
        }
    }

    /// Why there is nothing to draw.
    #[getter]
    pub fn failure(&self) -> Option<Failure> {
        self.failure.clone()
    }

    /// Pele's diagram type, the width and height in points at scale 1, whether there are links, and
    /// the title the source gives the diagram for assistive technology when it does, with a NUL
    /// between them. Nothing when there is nothing to draw.
    #[getter]
    pub fn summary(&self) -> Option<String> {
        self.summary.clone()
    }

    /// Where the links are. A link inside another is listed before it.
    pub fn links(&self) -> Vec<LinkRegion> {
        let regions = paint::link_regions(&self.svg, &self.measure());
        regions.into_iter().map(|paint::Region { href, x, y, width, height }| LinkRegion { href, x, y, width, height }).collect()
    }

    /// What draws the diagram with the CSS custom properties given: names and values in turn, each
    /// with a NUL after it.
    pub fn paint(&self, properties: String) -> Painting {
        let operations = paint::paint(&self.svg, &properties, &self.measure());
        Painting { numbers: operations.numbers.iter().flat_map(|n| n.to_le_bytes()).collect(), strings: operations.strings }
    }

    /// Pele's type of the diagram in a text, when it finds one.
    pub fn detect_type(source: String) -> Result<Option<String>, String> {
        pele::detect_type(&source).map(|kind| kind.map(String::from)).map_err(|error| error.message)
    }

    /// Whether the app has the type of the diagram in a text.
    pub fn supports(source: String) -> bool {
        pele::supports(&source)
    }

    /// Forgets measured text widths.
    pub fn forget_text_widths() {
        WIDTHS.with_borrow_mut(|fonts| fonts.iter_mut().for_each(|(_, widths)| widths.clear()));
    }
}

impl Drawing {
    fn measure(&self) -> impl Fn(&str, &str) -> f64 {
        |text, font| self.platform.width(text, Platform::font(font))
    }
}
