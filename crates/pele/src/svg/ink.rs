use crate::js;
use crate::regex;
use std::sync::LazyLock;

// Named colors that #fff contrasts with more than #1f1f1f does, and the rest.
const DARK: &str = "black blue blueviolet brown crimson darkblue darkcyan darkgreen darkmagenta darkolivegreen darkorchid darkred darkslateblue darkslategray darkviolet dimgray firebrick forestgreen green indigo maroon mediumblue mediumslateblue mediumvioletred midnightblue navy olive purple rebeccapurple royalblue saddlebrown seagreen sienna slateblue steelblue teal";
const LIGHT: &str = "aliceblue antiquewhite aqua aquamarine azure beige bisque blanchedalmond burlywood cadetblue chartreuse chocolate coral cornflowerblue cornsilk cyan darkgoldenrod darkgray darkkhaki darkorange darksalmon darkseagreen darkturquoise deeppink deepskyblue dodgerblue floralwhite fuchsia gainsboro ghostwhite gold goldenrod gray greenyellow honeydew hotpink indianred ivory khaki lavender lavenderblush lawngreen lemonchiffon lightblue lightcoral lightcyan lightgoldenrodyellow lightgray lightgreen lightpink lightsalmon lightseagreen lightskyblue lightslategray lightsteelblue lightyellow lime limegreen linen magenta mediumaquamarine mediumorchid mediumpurple mediumseagreen mediumspringgreen mediumturquoise mintcream mistyrose moccasin navajowhite oldlace olivedrab orange orangered orchid palegoldenrod palegreen paleturquoise palevioletred papayawhip peachpuff peru pink plum powderblue red rosybrown salmon sandybrown seashell silver skyblue slategray snow springgreen tan thistle tomato turquoise violet wheat white whitesmoke yellow yellowgreen";

pub const ON_LIGHT: &str = "var(--pele-fg-on-light,#1f1f1f)";
pub const ON_DARK: &str = "var(--pele-fg-on-dark,#fff)";

fn linear(c: f64) -> f64 {
    if c <= 0.04045 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) }
}

fn luminance([r, g, b]: [f64; 3]) -> f64 {
    0.2126 * linear(r) + 0.7152 * linear(g) + 0.0722 * linear(b)
}

// Luminance where #1f1f1f and #fff have equal contrast.
static EVEN: LazyLock<f64> = LazyLock::new(|| (1.05 * (luminance([31.0 / 255.0; 3]) + 0.05)).sqrt() - 0.05);

// A number and its unit, both NaN and empty when `raw` is not one.
fn measure(raw: &str) -> (f64, String) {
    let re = regex!(r"^(?i)[+-]?(?:[0-9]+(?:\.[0-9]+)?|\.[0-9]+)(?:e[+-]?[0-9]+)?(%|deg|grad|rad|turn)?$");
    match re.captures(raw) {
        Some(m) => (js::parse_float(raw), m.get(1).map_or(String::new(), |unit| unit.as_str().to_ascii_lowercase())),
        None => (f64::NAN, String::new()),
    }
}

fn amount(raw: &str, full: f64) -> f64 {
    let (n, unit) = measure(raw);
    match unit.as_str() {
        _ if n.is_nan() => n,
        "" => (n / full).clamp(0.0, 1.0),
        "%" => (n / 100.0).clamp(0.0, 1.0),
        _ => f64::NAN,
    }
}

fn hue(raw: &str) -> f64 {
    let (n, unit) = measure(raw);
    match unit.as_str() {
        "%" => f64::NAN,
        "turn" => n * 360.0,
        "rad" => n * 180.0 / std::f64::consts::PI,
        "grad" => n * 0.9,
        _ => n,
    }
}

// The comma syntax takes no `none`, rgb() channels all or none in %, and hsl() saturation and lightness in %.
fn args(body: &str, hsl: bool) -> Option<Vec<&str>> {
    if body.contains(',') {
        let list: Vec<&str> = body.split(',').map(js::trim).collect();
        if !(3..=4).contains(&list.len()) {
            return None;
        }
        let percent = list[usize::from(hsl)..3].iter().filter(|c| c.ends_with('%')).count();
        return (percent == if hsl { 2 } else { 3 } || (!hsl && percent == 0)).then_some(list);
    }
    let mut parts = body.split('/');
    let main = parts.next()?;
    let alpha = parts.next();
    if parts.next().is_some() {
        return None;
    }
    let mut list: Vec<&str> = main.split(js::is_space).filter(|c| !c.is_empty()).collect();
    if list.len() != 3 {
        return None;
    }
    list.extend(alpha.map(js::trim));
    Some(list.into_iter().map(|c| if c == "none" { "0" } else { c }).collect())
}

fn is_hex(value: &str) -> bool {
    value.strip_prefix('#').is_some_and(|d| matches!(d.len(), 3 | 4 | 6 | 8) && d.bytes().all(|b| b.is_ascii_hexdigit()))
}

fn listed(names: &str, name: &str) -> bool {
    names.split(' ').any(|n| n == name)
}

/// A hex color or one of CSS's named colors.
pub fn plain_color(raw: &str) -> bool {
    let value = js::trim(raw).to_lowercase();
    let name = value.replacen("grey", "gray", 1);
    is_hex(&value) || listed(DARK, &name) || listed(LIGHT, &name) || value == "transparent" || value == "currentcolor"
}

// Luminance and alpha; named colors use 0 or 1 to preserve the contrast choice.
fn color(raw: &str) -> Option<(f64, f64)> {
    let value = js::trim(raw).to_lowercase();
    let name = value.replacen("grey", "gray", 1);
    if listed(DARK, &name) {
        return Some((0.0, 1.0));
    }
    if listed(LIGHT, &name) {
        return Some((1.0, 1.0));
    }
    if is_hex(&value) {
        let digits = &value[1..];
        let short = digits.len() < 6;
        let n = |i: usize| {
            let pair = if short { digits[i..=i].repeat(2) } else { digits[2 * i..2 * i + 2].to_string() };
            js::parse_int(&pair, 16) / 255.0
        };
        let alpha = if matches!(digits.len(), 4 | 8) { n(3) } else { 1.0 };
        return Some((luminance([n(0), n(1), n(2)]), alpha));
    }
    let m = regex!(r"^(rgba?|hsla?)\(([^()]*)\)$").captures(&value)?;
    let hsl = m[1].starts_with("hsl");
    let body = m.get(2)?.as_str();
    let list = args(body, hsl)?;
    let alpha = list.get(3).map_or(1.0, |a| amount(a, 1.0));
    let rgb = if hsl {
        let h = ((hue(list[0]) % 360.0 + 360.0) % 360.0) / 30.0;
        let s = amount(list[1], 100.0);
        let l = amount(list[2], 100.0);
        let a = s * js::min(l, 1.0 - l);
        [0.0, 8.0, 4.0].map(|k| {
            let t = (k + h) % 12.0;
            l - a * js::max(-1.0, js::min(js::min(t - 3.0, 9.0 - t), 1.0))
        })
    } else {
        [0, 1, 2].map(|i| amount(list[i], 255.0))
    };
    let lum = luminance(rgb);
    (!(lum + alpha).is_nan()).then_some((lum, alpha))
}

// How opaque a style's fill-opacity and opacity leave its fill, or NaN when either isn't a plain number.
fn opacity(shape: &str) -> f64 {
    if !shape.contains("opacity:") {
        return 1.0;
    }
    let found = regex!(r#"[";](?:fill-)?opacity:([^;"]*)"#).captures_iter(shape);
    found.fold(1.0, |product, m| product * amount(js::trim(&m[1]), 1.0))
}

// What a style that `resolve_style` wrote sets the fill to.
fn fill_of(style: &str) -> Option<&str> {
    let mut found = style.match_indices("fill:").filter(|&(at, _)| style[..at].ends_with(['"', ';']));
    let value = &style[found.next()?.0 + 5..];
    Some(&value[..value.find([';', '"']).unwrap_or(value.len())])
}

/// The color for text on a shape's fill, where the contrast of that fill is known. Fills below
/// half opacity depend on an unknown background.
pub fn ink(shape: &str, text: &str) -> Option<&'static str> {
    if fill_of(text).is_some() {
        return None;
    }
    let (lum, alpha) = color(fill_of(shape)?)?;
    // An opacity that isn't a plain number, such as calc() or var(), may still be low.
    if alpha * opacity(shape) >= 0.5 { Some(if lum > *EVEN { ON_LIGHT } else { ON_DARK }) } else { None }
}

/// Whether a shape's fill shows. Unknown fill colors and opacities are treated as opaque.
pub fn paints(shape: &str) -> bool {
    let fill = js::trim(fill_of(shape).unwrap_or_default()).to_lowercase();
    if matches!(fill.as_str(), "" | "none" | "transparent") {
        return false;
    }
    let scale = opacity(shape);
    color(&fill).map_or(1.0, |c| c.1) * if scale.is_nan() { 1.0 } else { scale } > 0.0
}

pub fn ink_fill(shape: &str, text: &str, fallback: Option<&str>) -> String {
    ink(shape, text).or(fallback).map_or(String::new(), |color| text!(r#" fill="{color}""#))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_contrasts_with_the_fill_behind_it() {
        let on = |fill: &str| ink(&text!(r#" style="fill:{fill};""#), "");
        for dark in ["#000", "navy", "rgb(10, 20, 30)", "rgb(10% 5% 0% / 80%)", "hsl(240 100% 25%)", "darkslategrey"] {
            assert_eq!(on(dark), Some(ON_DARK), "{dark}");
        }
        for light in ["#fff", "#ffff", "hsl(60,100%,80%)", "hsl(0.2turn 100% 80%)", "LightGray"] {
            assert_eq!(on(light), Some(ON_LIGHT), "{light}");
        }
        for unknown in ["#fff3", "#12", "rgb(10%,20,30)", "var(--x)", "hsl(60,100,80%)", "red blue"] {
            assert_eq!(on(unknown), None, "{unknown}");
        }
    }
}
