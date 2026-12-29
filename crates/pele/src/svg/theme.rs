use super::builder::{esc, is_invalid_xml};
use crate::js;
use crate::regex;

/// Private aliases set once on the root element, so each use is short and the public
/// --pele-* tokens keep their fallbacks. The text color is set as well: an icon is drawn in
/// currentColor, which would otherwise be whatever color the page gives the diagram's container.
pub const ROOT_STYLE: &str = "--_bg:var(--pele-bg,#fff);--_fg:var(--pele-fg,#1f1f1f);--_m:var(--pele-muted,#6e6e6e);\
--_l:var(--pele-line,#1f1f1f);--_s:var(--pele-surface,#f3f3f3);--_a:var(--pele-surface-alt,#e6e6e6);\
--_b:var(--pele-border,#8a8a8a);--_c:var(--pele-accent,#5b7bd5);color:var(--_fg)";

pub const FONT_MONO: &str = "var(--_fm)";
pub const RADIUS: &str = "var(--pele-radius,4px)";

/// Use CSS for rx variables to support older browsers. Put the default first so
/// diagram styles can override it.
pub const ROUNDED: &str = r#" style="rx:var(--_r)""#;

/// The color of what a diagram marks as critical. It is not one of the series colors, as a theme
/// may put those in any order.
pub const CRITICAL: &str = "var(--pele-critical,#e45756)";

/// Expects a shape style from `resolve_style`.
pub fn sets_fill(shape: &str) -> bool {
    shape.contains("\"fill:") || shape.contains(";fill:")
}

pub fn rounded(attrs: &str) -> String {
    match attrs.find(r#" style=""#) {
        None => text!("{attrs}{ROUNDED}"),
        Some(at) => text!("{}rx:var(--_r);{}", &attrs[..at + 8], &attrs[at + 8..]),
    }
}

// A list of font names, quoted or not, and nothing that could end the declaration it is put in.
fn is_family_list(list: &str) -> bool {
    let mut rest = list;
    loop {
        rest = js::trim_start(rest);
        let Some(first) = rest.chars().next() else { return false };
        let end = if first == '"' || first == '\'' {
            let Some(end) = rest[1..].find(first) else { return false };
            if rest[1..=end].contains(|c| "\"'\\\n<>{}();:@".contains(c)) {
                return false;
            }
            end + 2
        } else {
            let named = |c: char| c.is_alphanumeric() || c == '_' || c == '-';
            if !named(first) {
                return false;
            }
            rest.find(|c| !named(c) && c != ' ' && c != '.').unwrap_or(rest.len())
        };
        rest = js::trim_start(&rest[end..]);
        if rest.is_empty() {
            return true;
        }
        let Some(after) = rest.strip_prefix(',') else { return false };
        rest = after;
    }
}

fn families<'a>(list: Option<&'a str>, generic: &'a str) -> &'a str {
    list.filter(|list| is_family_list(list)).unwrap_or(generic)
}

/// The fonts the labels were measured in are the ones they are drawn in, unless the page names
/// others. The rest of what text inherits is pinned, as none of it was measured.
pub fn font_style(size: f64, family: Option<&str>, mono: Option<&str>) -> String {
    text!(
        ";--_fm:var(--pele-font-mono,{});font:{}px sans-serif;letter-spacing:normal;word-spacing:normal;\
text-transform:none;direction:ltr;font-family:var(--pele-font,{})",
        families(mono, "monospace"),
        js::string(size),
        families(family, "sans-serif")
    )
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct ResolvedStyle {
    pub shape: String,
    pub line: String,
    pub text: String,
    pub stroke: Option<String>,
    pub bold: bool,
    pub italic: bool,
    pub font_size: Option<f64>,
}

fn is_shape_prop(prop: &str) -> bool {
    matches!(
        prop,
        "fill" | "fill-opacity" | "stroke" | "stroke-width" | "stroke-dasharray" | "stroke-dashoffset" | "stroke-linecap"
            | "stroke-linejoin" | "stroke-opacity" | "opacity" | "rx" | "ry"
    )
}

fn is_text_prop(prop: &str) -> bool {
    matches!(
        prop,
        "color" | "font-size" | "font-family" | "font-weight" | "font-style" | "text-decoration" | "letter-spacing"
            | "word-spacing" | "opacity"
    )
}

/// Splits Mermaid style declarations into what applies to a shape and what applies to its text.
pub fn resolve_style<S: AsRef<str>>(declarations: &[S]) -> ResolvedStyle {
    type Props = Vec<(String, String)>;
    fn set(props: &mut Props, prop: &str, value: &str) {
        match props.iter_mut().find(|(p, _)| p == prop) {
            Some(slot) => slot.1 = value.into(),
            None => props.push((prop.into(), value.into())),
        }
    }
    let mut shape = Props::new();
    let mut text = Props::new();
    for declaration in declarations {
        let Some((prop, value)) = declaration.as_ref().split_once(':') else { continue };
        let prop = js::trim(prop).to_lowercase();
        let value = if value.contains('!') { regex!(r"(?i)!important").replace_all(value, "") } else { value.into() };
        let value = js::trim(&value);
        let plain = value.bytes().all(|b| b.is_ascii_alphanumeric() || b"#.,% ".contains(&b));
        let unsafe_value = regex!(format!(
            r"(?i)url[{s}]*\(|expression[{s}]*\(|javascript:|[<>{{}};\\]|@import|image-set|/\*",
            s = js::SPACE
        ));
        if value.is_empty() || !plain && (unsafe_value.is_match(value) || value.contains(is_invalid_xml)) {
            continue;
        }
        if is_shape_prop(&prop) {
            set(&mut shape, &prop, value);
        }
        if is_text_prop(&prop) {
            set(&mut text, if prop == "color" { "fill" } else { &prop }, value);
        }
    }
    let attr = |props: &Props, keep: fn(&str) -> bool| {
        let css: String = props.iter().filter(|(p, _)| keep(p)).map(|(p, v)| text!("{p}:{v};")).collect();
        if css.is_empty() { css } else { text!(r#" style="{}""#, esc(&css)) }
    };
    let get = |props: &Props, prop: &str| props.iter().find(|(p, _)| p == prop).map(|(_, v)| v.clone());
    let weight = get(&text, "font-weight").unwrap_or_default();
    let px = get(&text, "font-size").filter(|size| regex!(r"^[0-9.]+(px)?$").is_match(size)).map(|size| js::parse_float(&size));
    ResolvedStyle {
        shape: attr(&shape, |_| true),
        line: attr(&shape, |p| p != "fill" && p != "fill-opacity"),
        text: attr(&text, |_| true),
        stroke: get(&shape, "stroke"),
        bold: weight == "bold" || weight == "bolder" || js::number(&weight) >= 600.0,
        italic: get(&text, "font-style").as_deref() == Some("italic"),
        font_size: px.filter(|&px| px > 0.0 && px <= 200.0),
    }
}

/// The classes in `raw` as they follow another class, with a space before them.
pub fn class_names(raw: &str) -> String {
    let words: Vec<&str> = raw.split(|c| !js::is_word(c) && c != '-').filter(|w| !w.is_empty()).collect();
    if words.is_empty() { String::new() } else { text!(" {}", words.join(" ")) }
}

const SERIES: [&str; 8] = ["#4c78a8", "#f58518", "#54a24b", "#e45756", "#72b7b2", "#eeca3b", "#b279a2", "#9d755d"];

/// Color for the nth data series in a chart, cycling through eight tokens.
pub fn series_color(index: usize) -> String {
    let k = index % 8;
    text!("var(--pele-series-{},{})", k + 1, SERIES[k])
}
