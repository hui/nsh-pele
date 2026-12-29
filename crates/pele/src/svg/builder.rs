use crate::js;
use crate::regex;
use crate::text::entities::decode_entities;
use crate::text::label::Label;
use crate::text::measurer::style;
use crate::types::{IconResolver, Markup, MathMarkup};
use crate::util::put::Put;
use std::borrow::Cow;

/// Characters `esc` removes, which can make a value that was checked unsafe.
pub fn is_invalid_xml(c: char) -> bool {
    matches!(c, '\0'..='\x08' | '\x0b' | '\x0c' | '\x0e'..='\x1f' | '\x7f' | '\u{fffe}' | '\u{ffff}')
}

/// Escapes text for XML and drops invalid XML characters and DEL.
pub fn esc(text: &str) -> Cow<'_, str> {
    if !text.contains(|c| matches!(c, '&' | '<' | '>' | '"') || is_invalid_xml(c)) {
        return text.into();
    }
    let mut out = String::with_capacity(text.len() + 16);
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            c if is_invalid_xml(c) => {}
            c => out.push(c),
        }
    }
    out.into()
}

/// Escapes text that is only ever read as text: a tooltip, an accessible name, a `data-id`. Entity
/// codes are turned into their characters first. A value that was checked before it is written,
/// such as a style, a color or a URL, must go through `esc` instead, so that what was checked is
/// what is written.
pub fn esc_text(text: &str) -> String {
    esc(&decode_entities(text)).into_owned()
}

/// A number as text, without an allocation.
#[derive(Clone, Copy)]
pub struct Num {
    // The text is at the end.
    bytes: [u8; 31],
    start: u8,
}

impl std::ops::Deref for Num {
    type Target = str;

    fn deref(&self) -> &str {
        // SAFETY: only `num` makes these, from ASCII.
        unsafe { std::str::from_utf8_unchecked(&self.bytes[usize::from(self.start)..]) }
    }
}

impl std::fmt::Display for Num {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self)
    }
}

impl Put for Num {
    #[inline]
    fn put_to(&self, out: &mut String) {
        out.push_str(self);
    }

    #[inline]
    fn size(&self) -> usize {
        self.len()
    }
}

impl From<Num> for String {
    fn from(num: Num) -> Self {
        num.to_string()
    }
}

/// A coordinate, to two decimals.
pub fn num(value: f64) -> Num {
    let n = js::round(value * 100.0);
    let mut out = Num { bytes: [b'0'; 31], start: 31 };
    let mut put = |byte: u8| {
        out.start -= 1;
        out.bytes[usize::from(out.start)] = byte;
    };
    // Building the text from integers is much faster than converting a double.
    if n.abs() < 1e11 {
        let mut whole = n.abs() as u64;
        let cents = (whole % 100) as u8;
        whole /= 100;
        if cents > 0 {
            if cents % 10 > 0 {
                put(b'0' + cents % 10);
            }
            put(b'0' + cents / 10);
            put(b'.');
        }
        // Most are small enough for 32 bits, which divide faster.
        while whole > u64::from(u32::MAX) {
            put(b'0' + (whole % 10) as u8);
            whole /= 10;
        }
        let mut whole = whole as u32;
        loop {
            put(b'0' + (whole % 10) as u8);
            whole /= 10;
            if whole == 0 {
                break;
            }
        }
        if n < 0.0 {
            put(b'-');
        }
    } else {
        js::string(n / 100.0).bytes().rev().for_each(put);
    }
    out
}

/// Writes a measured label as SVG text centered on (cx, cy).
pub fn label_svg(label: &Label, cx: f64, cy: f64, attrs: &str, icons: Option<&IconResolver>) -> String {
    let lines = &label.lines;
    let shift = label.size * 0.35;
    let mut top = cy - label.height / 2.0;
    match lines.as_slice() {
        [] => return String::new(),
        [line] => {
            if let [only] = line.as_slice()
                && only.is_text()
                && only.style == 0
            {
                let y = num(top + label.line_height / 2.0 + shift);
                return text!(r#"<text{attrs} x="{}" y="{y}" text-anchor="middle">{}</text>"#, num(cx), esc(&only.text));
            }
        }
        _ => {}
    }

    let shared = shared_style(label);
    let mut math_look = None;
    let mut body = String::new();
    let mut extra = String::new();
    for (i, line) in lines.iter().enumerate() {
        let h = label.heights.as_ref().map_or(label.line_height, |heights| heights[i]);
        let mid = top + h / 2.0;
        let y = num(mid + shift);
        if line.iter().any(|span| !span.is_text()) {
            let mut x = cx - label.widths[i] / 2.0;
            for span in line {
                if let Some(math) = &span.math {
                    let at = num(mid - math.height / 2.0);
                    let area = text!(r#"x="{}" y="{at}" width="{}" height="{}""#, num(x), num(math.width), num(math.height));
                    match math_look.get_or_insert_with(|| look_of(attrs)) {
                        MathLook::Halo(halo) => put!(extra, r#"<rect {area} rx="2" fill="{halo}"/>"#),
                        MathLook::Attrs(look) => extra.push_str(&math_svg(math, &area, label.size, look)),
                    }
                } else if let Some(icon) = &span.icon {
                    let side = label.size * 1.1;
                    extra.push_str(&icon_svg(icon, x, mid - side / 2.0, side, icons));
                } else if !span.text.is_empty() {
                    let own = span_style(span.style & !shared);
                    put!(body, r#"<tspan x="{}" y="{y}" text-anchor="start"{own}>{}</tspan>"#, num(x), esc(&span.text));
                }
                x += span.width;
            }
        } else {
            for (j, span) in line.iter().enumerate() {
                let pos = if j == 0 { text!(r#" x="{}" y="{y}""#, num(cx)) } else { String::new() };
                put!(body, "<tspan{pos}{}>{}</tspan>", span_style(span.style & !shared), esc(&span.text));
            }
            if line.is_empty() {
                put!(body, r#"<tspan x="{}" y="{y}"> </tspan>"#, num(cx));
            }
        }
        top += h;
    }
    text!(r#"<text{} text-anchor="middle" xml:space="preserve">{body}</text>{extra}"#, text_style(attrs, shared))
}

/// A square for a named icon, in the form labels use. The host's resolver supplies the drawing, if any.
pub fn icon_svg(name: &str, x: f64, y: f64, side: f64, icons: Option<&IconResolver>) -> String {
    let (x, y, side) = (num(x), num(y), num(side));
    let inner = icons.and_then(|icons| icons(name)).unwrap_or_default();
    text!(
        r#"<svg class="pele-icon" data-icon="{}" x="{x}" y="{y}" width="{side}" height="{side}" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round">{inner}</svg>"#,
        esc_text(name)
    )
}

// Copy only color and opacity to preserve measured math dimensions.
// Use a solid patch for the cluster title's outline to hide edges behind math.
enum MathLook {
    Attrs(String),
    Halo(String),
}

fn look_of(attrs: &str) -> MathLook {
    let group = |re: &regex_lite::Regex, text: &str| re.captures(text).map(|m| m[1].to_string());
    let style = group(regex!(r#" style="([^"]*)""#), attrs).unwrap_or_default();
    let space = js::SPACE;
    let fill = group(regex!(format!("(?:^|;)[{space}]*fill:([^;]*)")), &style)
        .or_else(|| group(regex!(r#" fill="([^"]*)""#), attrs))
        .unwrap_or_default();
    let fill = js::trim(&fill);
    if fill == "none" {
        return MathLook::Halo(group(regex!(r#" stroke="([^"]*)""#), attrs).unwrap_or_else(|| "none".into()));
    }
    let mut look = String::new();
    if !fill.is_empty() {
        put!(look, r#" color="{fill}""#);
    }
    let opacity = group(regex!(format!("(?:^|;)[{space}]*opacity:([^;]*)")), &style).unwrap_or_default();
    let opacity = js::trim(&opacity);
    if !opacity.is_empty() {
        put!(look, r#" opacity="{opacity}""#);
    }
    MathLook::Attrs(look)
}

// Resolver markup is trusted.
fn math_svg(math: &MathMarkup, area: &str, size: f64, attrs: &str) -> String {
    match &math.markup {
        Markup::Svg(svg) => text!(r#"<svg class="pele-math" {area} overflow="visible"{attrs}>{svg}</svg>"#),
        Markup::Html(html) => text!(
            r#"<foreignObject class="pele-math" {area} overflow="visible"{attrs}><div xmlns="http://www.w3.org/1999/xhtml" style="display:flex;align-items:center;justify-content:center;width:100%;height:100%;font-size:{}px;line-height:normal;white-space:nowrap">{html}</div></foreignObject>"#,
            num(size)
        ),
    }
}

const BOLD: &str = r#" font-weight="var(--_w)""#;
const ITALIC: &str = r#" font-style="italic""#;
const MONO: &str = r#" font-family="var(--_fm)""#;

/// The attributes that give a span its style.
pub fn span_style(bits: u32) -> String {
    let mut out = String::new();
    let mut add = |bit: u32, attr: &str| {
        if bits & bit != 0 {
            out.push_str(attr);
        }
    };
    add(style::BOLD, BOLD);
    add(style::ITALIC, ITALIC);
    add(style::MONO, MONO);
    add(style::UNDERLINE, r#" text-decoration="underline""#);
    if bits & style::SUB != 0 {
        add(style::SUB, r#" baseline-shift="sub" font-size="smaller""#);
    } else {
        add(style::SUP, r#" baseline-shift="super" font-size="smaller""#);
    }
    out
}

/// The emphasis every span of a label has. It is written once, on the text element, where a
/// CSS rule for the label reaches it.
pub fn shared_style(label: &Label) -> u32 {
    let texts = label.lines.iter().flatten().filter(|span| span.icon.is_none() && !span.text.is_empty());
    texts.map(|span| span.style & (style::BOLD | style::ITALIC | style::MONO)).reduce(|a, b| a & b).unwrap_or(0)
}

/// Adds that emphasis to a text element's attributes, unless they give a weight of their own.
pub fn text_style(attrs: &str, shared: u32) -> String {
    let mut out = attrs.to_string();
    for (bit, name, attr) in [
        (style::BOLD, r#" font-weight=""#, BOLD),
        (style::ITALIC, r#" font-style=""#, ITALIC),
        (style::MONO, r#" font-family=""#, MONO),
    ] {
        if shared & bit != 0 && !attrs.contains(name) {
            out.push_str(attr);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn coordinates_round_to_two_decimals() {
        for (n, s) in [(1.005, "1"), (-0.004, "0"), (2.5, "2.5"), (-3.07, "-3.07"), (12.999, "13"), (2e9, "2000000000"), (f64::NAN, "NaN")] {
            assert_eq!(&*num(n), s);
        }
    }
}
