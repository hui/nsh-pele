use super::builder::esc;
use super::ink::{ink, plain_color};
use crate::js;
use crate::regex;
use crate::value::{Config, Value};
use std::cell::RefCell;

const SLOTS: usize = 8;

const FUNCTIONS: [&str; 13] =
    ["rgb", "rgba", "hsl", "hsla", "hwb", "lab", "lch", "oklab", "oklch", "color", "color-mix", "light-dark", "var"];

// A color that can't load a resource, end its declaration or read the page's own variables.
// Values outside functions are checked as colors, so a typo keeps the theme color.
fn safe_color(value: &Value) -> Option<&str> {
    let color = js::trim(value.as_str()?);
    let allowed = |c: char| js::is_word(c) || js::is_space(c) || "#%.,+-/()".contains(c);
    if color.is_empty() || color.chars().count() > 200 || !color.chars().all(allowed) {
        return None;
    }
    if !color.contains('(') {
        return plain_color(color).then_some(color);
    }
    let mut depth = 0;
    for c in color.chars() {
        match c {
            '(' => depth += 1,
            ')' if depth == 0 => return None,
            ')' => depth -= 1,
            _ => {}
        }
    }
    let space = js::SPACE;
    let known = regex!(format!(r"([\w-]*)[{space}]*\(")).captures_iter(color).all(|m| FUNCTIONS.contains(&m[1].to_ascii_lowercase().as_str()));
    let own = regex!(format!(r"(?i)var\([{space}]*([\w-]*)")).captures_iter(color).all(|m| m[1].starts_with("--pele-"));
    (depth == 0 && known && own).then_some(color)
}

// Splits at the commas between colors, not those inside rgb() and other functions.
fn split_list(value: &str) -> Vec<Value> {
    let mut depth = 0;
    let parts = value.split(|c| {
        match c {
            '(' => depth += 1,
            ')' => depth -= 1,
            _ => {}
        }
        c == ',' && depth == 0
    });
    parts.map(|part| Value::String(js::trim(part).into())).collect()
}

// Mermaid's palette theme variables, which set a diagram's own series colors, and whether the
// colors repeat. Mindmap branches start at cScale1, as cScale0 is the root's in Mermaid's
// styles. A venn palette repeats the colors it sets, as in Mermaid.
fn entries(kind: &str, vars: &Config) -> Option<(Vec<Value>, bool)> {
    let (prefix, first) = match kind {
        "xychart" => return Some((split_list(vars.object("xyChart")?.str("plotColorPalette")?), true)),
        "pie" => ("pie", 1),
        "gitGraph" => ("git", 0),
        "timeline" | "radar" | "treemap" => ("cScale", 0),
        "mindmap" => ("cScale", 1),
        "venn" => ("venn", 1),
        _ => return None,
    };
    let list = (first..first + SLOTS).map(|n| vars.get(&text!("{prefix}{n}")).cloned().unwrap_or_default());
    if kind == "venn" {
        return Some((list.filter(|v| *v != Value::Null && v.as_str() != Some("")).collect(), true));
    }
    Some((list.collect(), false))
}

#[derive(Default)]
pub struct Palette {
    style: String,
    // Label colors for text on each series, where the contrast of its color is known.
    inks: [Option<&'static str>; SLOTS],
}

/// The --pele-series-* declarations for the palette a diagram's theme variables set. An entry
/// that isn't a usable color leaves its series in the theme's color.
pub fn palette(kind: &str, config: &Config) -> Palette {
    let mut out = Palette::default();
    let Some((list, repeat)) = config.object("themeVariables").and_then(|vars| entries(kind, vars)) else { return out };
    if list.is_empty() {
        return out;
    }
    let mut style = String::new();
    for i in 0..if repeat { SLOTS } else { list.len() } {
        if let Some(color) = safe_color(&list[i % list.len()]) {
            style.push_str(&text!(";--pele-series-{}:{color}", i + 1));
            out.inks[i] = ink(&text!(";fill:{color}"), "");
        }
    }
    out.style = esc(&style).into_owned();
    out
}

thread_local! {
    static CURRENT: RefCell<Palette> = RefCell::default();
}

pub fn with_palette<T>(next: Palette, run: impl FnOnce() -> T) -> T {
    struct Restore(Palette);
    impl Drop for Restore {
        fn drop(&mut self) {
            CURRENT.set(std::mem::take(&mut self.0));
        }
    }
    let _restore = Restore(CURRENT.replace(next));
    run()
}

pub fn palette_style() -> String {
    CURRENT.with_borrow(|palette| palette.style.clone())
}

/// A fill for a label on the series color, when the palette sets one that needs it.
pub fn series_ink_fill(index: usize) -> String {
    let color = CURRENT.with_borrow(|palette| palette.inks[index % SLOTS]);
    color.map_or(String::new(), |color| text!(r#" fill="{color}""#))
}
