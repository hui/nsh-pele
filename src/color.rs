//! CSS values: `var()` and `color-mix()`.

use pele::js;
use std::borrow::Cow;

// The end of the parenthesis opened at `open`.
fn closing(text: &str, open: usize) -> Option<usize> {
    let mut depth = 0;
    text[open..].bytes().position(|c| {
        match c {
            b'(' => depth += 1,
            b')' => depth -= 1,
            _ => {}
        }
        depth == 0
    }).map(|at| open + at)
}

// Where a short name starts in a value. `str::find` prepares for long texts, which costs more than
// reading a value.
fn find(text: &str, name: &str) -> Option<usize> {
    text.as_bytes().windows(name.len()).position(|part| part == name.as_bytes())
}

fn split_top_level(text: &str) -> Vec<&str> {
    let mut depth = 0;
    let parts = text.split(|c| {
        match c {
            '(' => depth += 1,
            ')' => depth -= 1,
            _ => {}
        }
        c == ',' && depth == 0
    });
    parts.map(str::trim).collect()
}

fn named(color: &str) -> Option<&'static str> {
    Some(match color {
        "black" => "#000000",
        "white" => "#ffffff",
        "red" => "#ff0000",
        "green" => "#008000",
        "blue" => "#0000ff",
        "yellow" => "#ffff00",
        "orange" => "#ffa500",
        "purple" => "#800080",
        "gray" | "grey" => "#808080",
        "transparent" => "#00000000",
        _ => return None,
    })
}

// Red, green and blue up to 255, and alpha up to 1.
fn parse_color(input: &str) -> Option<[f64; 4]> {
    let color = input.trim().to_lowercase();
    let color = named(&color).unwrap_or(&color);
    if let Some(hex) = color.strip_prefix('#') {
        let short = matches!(hex.len(), 3 | 4);
        if !hex.bytes().all(|b| b.is_ascii_hexdigit()) || !(short || matches!(hex.len(), 6 | 8)) {
            return None;
        }
        let step = if short { 1 } else { 2 };
        let channel = |i: usize| {
            let digits = hex.get(i * step..(i + 1) * step)?;
            u8::from_str_radix(&if short { digits.repeat(2) } else { digits.into() }, 16).ok().map(f64::from)
        };
        return Some([channel(0)?, channel(1)?, channel(2)?, channel(3).map_or(1.0, |alpha| alpha / 255.0)]);
    }
    let body = color.strip_prefix("rgb")?;
    let body = body.strip_prefix('a').unwrap_or(body).strip_prefix('(')?.strip_suffix(')')?;
    let parts: Vec<&str> = body.split([' ', ',', '/']).filter(|part| !part.is_empty()).collect();
    let part = |i: usize, percent: f64| parts.get(i).map(|part| js::parse_float(part) * if part.ends_with('%') { percent } else { 1.0 });
    let out = [part(0, 2.55)?, part(1, 2.55)?, part(2, 2.55)?, part(3, 0.01).unwrap_or(1.0)];
    (!out.iter().any(|n| n.is_nan())).then_some(out)
}

// A color and the percentage after it.
fn share_of(part: &str) -> (&str, Option<f64>) {
    let share = part.rsplit_once(' ').and_then(|(color, share)| Some((color.trim(), share.strip_suffix('%')?.parse().ok()?)));
    share.map_or((part, None), |(color, share)| (color, Some(share)))
}

// color-mix(in srgb, A p%, B): the only form pele writes. Anything else keeps the first color.
fn mix(body: &str) -> String {
    let parts = split_top_level(body);
    let (first, first_share) = share_of(parts.get(1).unwrap_or(&"none"));
    let (second, second_share) = share_of(parts.get(2).unwrap_or(&""));
    let (Some(a), Some(b)) = (parse_color(first), parse_color(second)) else { return first.into() };
    let share = first_share.map(|share| share / 100.0).or(second_share.map(|share| 1.0 - share / 100.0)).unwrap_or(0.5);
    let mixed = |i: usize| a[i] * share + b[i] * (1.0 - share);
    let alpha = js::round(mixed(3) * 1000.0) / 1000.0;
    format!("rgba({},{},{},{alpha})", js::round(mixed(0)), js::round(mixed(1)), js::round(mixed(2)))
}

/// The custom properties a diagram is drawn with, the later ones first.
pub struct Variables<'a>(Vec<(&'a str, &'a str)>);

impl<'a> Variables<'a> {
    /// `theme` has names and values in turn, each with a NUL after it. The properties among `own`
    /// win over them.
    pub fn new(theme: &'a str, own: impl Iterator<Item = (&'a str, &'a str)>) -> Self {
        let mut parts = theme.split_terminator('\0');
        let mut values = Vec::with_capacity(48);
        while let (Some(name), Some(value)) = (parts.next(), parts.next()) {
            values.push((name, value));
        }
        values.extend(own.filter(|(name, _)| name.starts_with("--")));
        values.reverse();
        Variables(values)
    }

    fn get(&self, name: &str) -> Option<&'a str> {
        self.0.iter().find(|(key, _)| *key == name).map(|(_, value)| *value)
    }

    /// Resolves `var()` and `color-mix()` in a value.
    pub fn resolve<'v>(&self, value: &'v str) -> Cow<'v, str>
    where
        'a: 'v,
    {
        if !value.as_bytes().contains(&b'(') {
            return Cow::Borrowed(value);
        }
        let mut out = self.substitute(value, 0);
        while let Some(at) = find(&out, "color-mix(") {
            let Some(end) = closing(&out, at + 9) else { break };
            out = Cow::Owned(format!("{}{}{}", &out[..at], mix(&out[at + 10..end]), &out[end + 1..]));
        }
        out
    }

    fn substitute<'v>(&self, value: &'v str, depth: usize) -> Cow<'v, str>
    where
        'a: 'v,
    {
        if depth > 16 {
            return Cow::Borrowed("");
        }
        let mut out = Cow::Borrowed("");
        let mut rest = value;
        while let Some(at) = find(rest, "var(") {
            let Some(end) = closing(rest, at + 3) else { break };
            let (name, fallback) = rest[at + 4..end].split_once(',').unwrap_or((&rest[at + 4..end], ""));
            // Most values are one variable and nothing else, which this does not copy.
            out += &rest[..at];
            out += self.substitute(self.get(name.trim()).unwrap_or(fallback.trim()), depth + 1);
            rest = &rest[end + 1..];
        }
        out += rest;
        out
    }
}

#[cfg(test)]
mod tests {
    use super::Variables;

    #[test]
    fn resolves_variables_and_mixes() {
        let own = [("--loop", "var(--loop)"), ("--w", "#fff"), ("color", "red")];
        let vars = Variables::new("--a\0var(--b,#000)\0--w\0#eee\0", own.into_iter());
        assert_eq!(vars.resolve("var(--a)"), "#000");
        assert_eq!(vars.resolve("var(--none,rgb(1, 2, 3)) x"), "rgb(1, 2, 3) x");
        assert_eq!(vars.resolve("var(--loop)"), "");
        assert_eq!(vars.resolve("color-mix(in srgb,var(--a) 25%,var(--w))"), "rgba(191,191,191,1)");
        assert_eq!(vars.resolve("color-mix(in srgb,rgba(0,0,0,0),#fff 80%)"), "rgba(204,204,204,0.8)");
        assert_eq!(vars.resolve("color-mix(in srgb,oklch(1 0 0) 20%,#fff)"), "oklch(1 0 0)");
        assert_eq!(vars.resolve("var(--a"), "var(--a");
    }
}
