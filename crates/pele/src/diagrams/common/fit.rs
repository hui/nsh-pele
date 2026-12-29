use crate::js::{self, SPACE};
use crate::regex;
use crate::text::label::{Label, layout_label};
use crate::text::measurer::TextMeasurer;

/// Lays out text the way Mermaid's journey and timeline draw it: as plain text in which only
/// <br> is markup, so other tags and icon names show as written instead of being read as formatting.
pub fn plain_label(raw: &str, measurer: &dyn TextMeasurer, size: f64, max: f64, base: u32) -> Label {
    let mut text = String::with_capacity(raw.len());
    for (at, c) in raw.char_indices() {
        if c == '<' && js::br_tag(&raw[at..]).is_none() {
            text.push_str("&lt;");
        } else {
            text.push(c);
        }
    }
    layout_label(&text.replace(":fa-", "&colon;fa-"), false, measurer, size, max, base)
}

/// `layout_label` wraps at spaces only. For a box of fixed width, this also cuts any word too long to fit.
pub fn fit_label(raw: &str, measurer: &dyn TextMeasurer, size: f64, max: f64, base: u32) -> Label {
    let label = plain_label(raw, measurer, size, max, base);
    if label.width <= max {
        return label;
    }
    // A line break, an encoded entity, or one character: the pieces a word can be cut between.
    let units = regex!(format!(r"(?i)<br[{SPACE}]*/?>|ﬂ°°?\w+¶ß|&#?\w+;|[^\x00]|\x00"));
    let mut out = String::new();
    let mut width = 0.0;
    for unit in units.find_iter(raw).map(|m| m.as_str()) {
        let long = js::len16(unit) > 2;
        if js::trim(unit).is_empty() || (long && unit.starts_with('<')) {
            width = 0.0;
        } else {
            let w = measurer.width(if long { "x" } else { unit }, size, base);
            if width > 0.0 && width + w > max {
                out.push('\n');
                width = 0.0;
            }
            width += w;
        }
        out.push_str(unit);
    }
    plain_label(&out, measurer, size, max, base)
}
