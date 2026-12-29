use super::builder::{label_svg, num};
use crate::text::label::{Label, layout_label};
use crate::text::math::without_math;
use crate::text::measurer::{TextMeasurer, style};

/// Mermaid draws diagram titles as text, whatever they hold.
pub fn title_label(title: Option<&str>, measurer: &dyn TextMeasurer, size: f64, max_width: f64) -> Label {
    without_math(|| layout_label(title.unwrap_or_default(), false, measurer, size, max_width, style::BOLD))
}

pub struct Titled {
    pub width: f64,
    pub height: f64,
    pub content: String,
}

/// Puts a diagram title above content that was laid out without one.
pub fn with_title(
    title: Option<&str>,
    measurer: &dyn TextMeasurer,
    size: f64,
    pad: f64,
    width: f64,
    height: f64,
    content: String,
) -> Titled {
    let label = title_label(title, measurer, size, 4000.0);
    if label.height == 0.0 {
        return Titled { width, height, content };
    }
    let shift = label.height + 12.0;
    let full = width.max((label.width + 2.0 * pad).ceil());
    let heading = label_svg(&label, full / 2.0, pad + label.height / 2.0, TITLE_ATTRS, None);
    Titled {
        width: full,
        height: (height + shift).ceil(),
        content: text!(r#"{heading}<g transform="translate({},{})">{content}</g>"#, num((full - width) / 2.0), num(shift)),
    }
}

/// The attributes of a diagram's title.
pub const TITLE_ATTRS: &str = r#" class="pele-title" font-weight="var(--_tw)""#;
