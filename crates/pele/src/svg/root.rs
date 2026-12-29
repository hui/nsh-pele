use super::builder::{esc, esc_text};
use super::palette::palette_style;
use super::theme::{RADIUS, ROOT_STYLE, font_style};
use crate::js;
use crate::types::RenderOptions;

/// The names a diagram gives itself for people who cannot see it.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Accessible {
    pub title: Option<String>,
    pub descr: Option<String>,
}

pub fn svg_document(
    kind: &str,
    width: f64,
    height: f64,
    font_size: f64,
    options: &RenderOptions,
    acc: &Accessible,
    content: &str,
) -> String {
    let prefix = esc(options.id_prefix.as_deref().unwrap_or("pele"));
    let mut head = String::new();
    let mut aria = String::new();
    if let Some(title) = acc.title.as_deref().filter(|t| !t.is_empty()) {
        head += &text!(r#"<title id="{prefix}-title">{}</title>"#, esc_text(title));
        aria += &text!(r#" aria-labelledby="{prefix}-title""#);
    }
    if let Some(descr) = acc.descr.as_deref().filter(|t| !t.is_empty()) {
        head += &text!(r#"<desc id="{prefix}-desc">{}</desc>"#, esc_text(descr));
        aria += &text!(r#" aria-describedby="{prefix}-desc""#);
    }
    let fit = if options.responsive == Some(false) { "" } else { "max-width:100%;height:auto;" };
    // The radius and the weights of bold text, each set only in a diagram that uses it.
    let mut used = String::new();
    let aliases = ["r)", "tw)", "hw)", "w)"];
    let mut uses = [false; 4];
    let mut rest = content;
    // One search for what the four names start with, not one for each.
    while uses != [true; 4]
        && let Some(at) = rest.find("(--_")
    {
        rest = &rest[at + 4..];
        if let Some(alias) = aliases.iter().position(|alias| rest.starts_with(alias)) {
            uses[alias] |= content[..content.len() - rest.len() - 4].ends_with("var");
        }
    }
    let values = [RADIUS, "var(--pele-title-weight,bold)", "var(--pele-heading-weight,bold)", "var(--pele-bold-weight,bold)"];
    for k in (0..4).filter(|&k| uses[k]) {
        put!(used, ";--_{}:{}", aliases[k].trim_end_matches(')'), values[k]);
    }
    let font = font_style(font_size, options.font_family.as_deref(), options.font_family_mono.as_deref());
    let (font, palette) = (esc(&font), palette_style());
    let (width, height) = (js::string(width), js::string(height));
    text!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" class="pele pele-{kind}" viewBox="0 0 {width} {height}" width="{width}" height="{height}" style="{fit}{ROOT_STYLE}{used}{font}{palette}" fill="var(--_fg)" role="graphics-document document" aria-roledescription="{kind}"{aria}>{head}{content}</svg>"#
    )
}
