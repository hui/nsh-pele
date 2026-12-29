use crate::error::{Edit, PeleError, Result};
use crate::js;
use crate::regex;
use crate::util::yaml::parse_yaml;
use crate::value::{Config, Value, parse_json};
use regex_lite::Captures;
use std::borrow::Cow;
use std::ops::Range;

/// The edits of each step, when a source position has to be traced back through them.
pub type Steps<'a> = Option<&'a mut Vec<Vec<Edit>>>;

pub struct Preprocessed {
    pub text: String,
    pub title: Option<String>,
    pub config: Config,
    /// The text before its comment lines are removed.
    pub with_comments: String,
    /// The number of front matter lines before it.
    pub line_offset: usize,
}

fn remove_all(text: &str, ranges: &[Range<usize>], steps: &mut Steps) -> String {
    if let Some(steps) = steps {
        steps.push(ranges.iter().map(|r| Edit { from: r.start, to: r.end, len: 0 }).collect());
    }
    let mut out = String::with_capacity(text.len());
    let mut last = 0;
    for range in ranges {
        out.push_str(&text[last..range.start]);
        last = range.end;
    }
    out.push_str(&text[last..]);
    out
}

// The matches of `/^\s*%%(?!{)[^\n]+\n?/gm`.
fn comments(text: &str) -> Vec<Range<usize>> {
    let mut found = Vec::new();
    let mut line = 0;
    loop {
        let start = text.len() - js::trim_start(&text[line..]).len();
        let comment = text[start..].strip_prefix("%%").is_some_and(|rest| !rest.is_empty() && !rest.starts_with(['{', '\n']));
        // `^` also stands after line separators, which `[^\n]` runs over.
        let end = text[start..].find(|c| c == '\n' || !comment && js::is_line_end(c)).map(|n| start + n);
        let end = end.map(|at| at + text[at..].chars().next().map_or(0, char::len_utf8));
        if comment {
            found.push(line..end.unwrap_or(text.len()));
        }
        match end {
            Some(end) => line = end,
            None => return found,
        }
    }
}

pub fn cleanup_comments(text: &str, mut steps: Steps) -> String {
    let text = if text.contains("%%") { Cow::Owned(remove_all(text, &comments(text), &mut steps)) } else { Cow::Borrowed(text) };
    let trimmed = js::trim_start(&text);
    if let Some(steps) = steps {
        steps.push(vec![Edit { from: 0, to: text.len() - trimmed.len(), len: 0 }]);
    }
    trimmed.to_string()
}

pub fn normalize_line_breaks(text: &str) -> Cow<'_, str> {
    if text.contains('\r') { text.replace("\r\n", "\n").replace('\r', "\n").into() } else { text.into() }
}

struct FrontMatter<'a> {
    indent: &'a str,
    body: &'a str,
    length: usize,
}

// The places of the line breaks in the whitespace at `from`.
fn breaks(text: &str, from: usize) -> impl Iterator<Item = usize> {
    let rest = text.get(from..).unwrap_or_default();
    rest.char_indices().take_while(|&(_, c)| js::is_space(c)).filter(|&(_, c)| c == '\n').map(move |(at, _)| from + at)
}

// Finds a `---` fenced YAML block at the start of the text the way Mermaid's front matter regex does.
fn match_front_matter(text: &str) -> Option<FrontMatter<'_>> {
    let start = text.find(|c| !js::is_space(c) || c == '\n')?;
    let indent = &text[..start];
    if !text[start..].starts_with("---") {
        return None;
    }
    let openings: Vec<usize> = breaks(text, start + 3).collect();
    let first = *openings.first()?;

    let needle = text!("\n{indent}---");
    let closing_end = |at: usize| breaks(text, at + needle.len()).last();
    let mut fences = Vec::new();
    let mut from = first + 1;
    while let Some(at) = js::index_of(text, &needle, from) {
        if let Some(end) = closing_end(at) {
            fences.push((at, end));
        }
        from = at + 1;
    }
    let last = fences.last()?.0;
    let body = openings.iter().rev().find(|&&at| at < last)? + 1;
    let &(at, end) = fences.iter().find(|(at, _)| *at >= body)?;
    Some(FrontMatter { indent, body: &text[body..at], length: end + 1 })
}

struct Directive<'a> {
    range: Range<usize>,
    name: &'a str,
    body: &'a str,
}

fn word(text: &str, from: usize) -> usize {
    text[from..].find(|c| !js::is_word(c)).map_or(text.len(), |n| from + n)
}

fn spaces(text: &str, from: usize) -> usize {
    text.len() - js::trim_start(&text[from..]).len()
}

// The matches of `/%{2}{\s*(?:(\w+)\s*:|(\w+))\s*(?:(\w+)|((?:(?!}%{2}).|\r?\n)*))?\s*(?:}%{2})?/gi`.
fn find_directives(text: &str) -> Vec<Directive<'_>> {
    let mut found = Vec::new();
    let mut from = 0;
    while let Some(start) = js::index_of(text, "%%{", from) {
        let name = spaces(text, start + 3);
        let name_end = word(text, name);
        if name_end == name {
            from = start + 1;
            continue;
        }
        let colon = spaces(text, name_end);
        let value = spaces(text, if text[colon..].starts_with(':') { colon + 1 } else { name_end });
        let mut end = word(text, value);
        let mut body = "";
        if end == value {
            let stop = js::index_of(text, "}%%", value).unwrap_or(text.len());
            end = text[value..stop].find(['\r', '\u{2028}', '\u{2029}']).map_or(stop, |n| value + n);
            body = &text[value..end];
        }
        end = spaces(text, end);
        if text[end..].starts_with("}%%") {
            end += 3;
        }
        found.push(Directive { range: start..end, name: &text[name..name_end], body });
        from = end;
    }
    found
}

fn directives(text: &str, config: &mut Config, steps: &mut Steps) -> String {
    if !text.contains("%%{") {
        return text.into();
    }
    let normalized = js::trim(text).replace('\'', "\"");
    for directive in find_directives(&normalized) {
        match directive.name {
            "wrap" => config.set("wrap", Value::Bool(true)),
            // Mermaid ignores an init directive whose body is not valid JSON.
            "init" | "initialize" => {
                if let Some(Value::Object(args)) = parse_json(js::trim(directive.body)) {
                    config.merge(&args);
                }
            }
            _ => {}
        }
    }
    let ranges: Vec<_> = find_directives(text).into_iter().map(|d| d.range).collect();
    remove_all(text, &ranges, steps)
}

/// Splits a diagram's source into its text, title and configuration. `steps` maps the source,
/// with its line breaks normalized, to `with_comments`.
pub fn preprocess(source: &str, mut steps: Steps) -> Result<Preprocessed> {
    let mut text = normalize_line_breaks(source);
    if text.contains('<') && text.contains("=\"") {
        let quoted = regex!(r"<(\w+)([^>]*)>").replace_all(&text, |m: &Captures| {
            text!("<{}{}>", &m[1], regex!(r#"="([^"]*)""#).replace_all(&m[2], "='${1}'"))
        });
        text = Cow::Owned(quoted.into_owned());
    }

    let mut config = Config::new();
    let mut title = None;
    let mut line_offset = 0;

    if let Some(front) = match_front_matter(&text) {
        let body = if front.indent.is_empty() {
            Cow::Borrowed(front.body)
        } else {
            let lines: Vec<&str> = front.body.split('\n').map(|line| line.strip_prefix(front.indent).unwrap_or(line)).collect();
            Cow::Owned(lines.join("\n"))
        };
        let parsed = parse_yaml(&body).map_err(|message| PeleError::syntax(text!("Front matter is not valid YAML. {message}")))?;
        if let Value::Object(parsed) = parsed {
            title = parsed.get("title").filter(|v| v.truthy()).map(Value::string);
            if let Some(from) = parsed.object("config") {
                config.merge(from);
            }
            if let Some(mode) = parsed.get("displayMode").filter(|v| v.truthy()) {
                let mut gantt = config.object("gantt").cloned().unwrap_or_default();
                gantt.set("displayMode", Value::String(mode.string()));
                config.set("gantt", Value::Object(gantt));
            }
        }
        let length = front.length;
        line_offset = text[..length].matches('\n').count();
        text = Cow::Owned(text[length..].to_string());
        if let Some(steps) = &mut steps {
            steps.push(vec![Edit { from: 0, to: length, len: 0 }]);
        }
    }

    let with_comments = directives(&text, &mut config, &mut steps);
    Ok(Preprocessed { text: cleanup_comments(&with_comments, None), title, config, with_comments, line_offset })
}

// Does what Mermaid's `text.replace(/keyword.*:\S*#.*;/g, drop the last character)` does:
// on a line where the keyword is followed by a colon, a color-like `#`, and later a semicolon,
// the last semicolon goes. Mermaid's regex backtracks without bound; this is one pass.
fn drop_color_semicolons(text: &str, keyword: &str, steps: &mut Steps) -> String {
    let mut dropped = Vec::new();
    let mut from = text.find(keyword);
    while let Some(start) = from {
        let end = text[start..].find(js::is_line_end).map_or(text.len(), |n| start + n);
        let rest = start + keyword.len();
        let mut after_colon = false;
        for (at, c) in text[rest..end].char_indices() {
            match c {
                ':' => after_colon = true,
                '#' if after_colon => {
                    let hash = rest + at;
                    if let Some(semi) = text[hash..end].rfind(';').map(|n| hash + n) {
                        dropped.push(semi..semi + 1);
                    }
                    break;
                }
                c if js::is_space(c) => after_colon = false,
                _ => {}
            }
        }
        from = js::index_of(text, keyword, end);
    }
    remove_all(text, &dropped, steps)
}

/// Mermaid hides `#name;` entity codes behind placeholder characters so `#` and `;` survive parsing.
pub fn encode_entities(text: &str, mut steps: Steps) -> String {
    if !text.contains('#') {
        return text.into();
    }
    let text = drop_color_semicolons(text, "style", &mut steps);
    let text = drop_color_semicolons(&text, "classDef", &mut steps);
    let mut edits = Vec::new();
    let encoded = regex!(r"#(\w+);").replace_all(&text, |m: &Captures| {
        let numeric = m[1].bytes().all(|b| b.is_ascii_digit());
        let code = text!("{}{}¶ß", if numeric { "ﬂ°°" } else { "ﬂ°" }, &m[1]);
        let range = m.get(0).expect("whole match").range();
        // The original counts characters, so each of the code's stands for one of the entity's,
        // and those left over for its semicolon.
        let last = range.len() - 1;
        let rest = code.char_indices().nth(last).map_or(code.len(), |(at, _)| at);
        edits.extend(code[..rest].chars().zip(range.start..).map(|(c, from)| Edit { from, to: from + 1, len: c.len_utf8() }));
        edits.push(Edit { from: range.start + last, to: range.end, len: code.len() - rest });
        code
    });
    let encoded = encoded.into_owned();
    if let Some(steps) = steps {
        steps.push(edits);
    }
    encoded
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn front_matter_and_directives_become_configuration() {
        let pre = preprocess(
            "---\ntitle: A 'b'\nconfig:\n  pie: {textPosition: 0.5}\n---\n%%{init: {'pie': {'donutHole': 0.3}}}%%\n%% note\npie\n",
            None,
        )
        .unwrap();
        assert_eq!(pre.title.as_deref(), Some("A 'b'"));
        assert_eq!(pre.text, "pie\n");
        assert_eq!(pre.with_comments, "\n%% note\npie\n");
        assert_eq!(pre.line_offset, 5);
        let pie = pre.config.object("pie").unwrap();
        assert_eq!((pie.number("textPosition"), pie.number("donutHole")), (Some(0.5), Some(0.3)));
    }

    #[test]
    fn only_a_colors_last_semicolon_goes() {
        assert_eq!(encode_entities("style a fill:#fff;\nb #35; #lt;", None), "style a fill:#fff\nb ﬂ°°35¶ß ﬂ°lt¶ß");
        assert_eq!(encode_entities("style a #fff;", None), "style a ﬂ°fff¶ß");
    }
}
