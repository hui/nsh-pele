//! A reader for the SVG that pele writes: elements, quoted attributes and text. It is not a
//! general XML parser. Comments, CDATA and processing instructions are skipped.
//!
//! It gives one event at a time and copies nothing but the text that has entities in it, so a
//! drawing is kept as pele's string and read again for each painting.

use pele::js;
use std::borrow::Cow;

pub enum Event<'a> {
    /// An element's tag. Its attributes are in the reader until the next event. `closed` is true
    /// for `<tag/>`, which has no `Close`.
    Open { tag: &'a str, closed: bool },
    Text(Cow<'a, str>),
    Close,
    /// The end of the source, or of the part that is well formed: an icon of the host's may not be.
    End,
}

pub struct Reader<'a> {
    rest: &'a str,
    pub attrs: Attributes<'a>,
}

#[derive(Default)]
pub struct Attributes<'a> {
    list: Vec<(&'a str, Cow<'a, str>)>,
    style: Cow<'a, str>,
}

impl<'a> Attributes<'a> {
    pub fn get(&self, name: &str) -> Option<&Cow<'a, str>> {
        self.list.iter().find(|(key, _)| *key == name).map(|(_, value)| value)
    }

    /// The number an attribute starts with, or 0.
    pub fn number(&self, name: &str) -> f64 {
        self.get(name).map(|value| js::parse_float(value)).filter(|n| !n.is_nan()).unwrap_or(0.0)
    }

    /// The attributes, except `style`.
    pub fn iter(&self) -> impl Iterator<Item = &(&'a str, Cow<'a, str>)> {
        self.list.iter()
    }

    pub fn style(&self) -> &Cow<'a, str> {
        &self.style
    }

    /// The declarations of the `style` attribute, in order.
    pub fn declarations(&self) -> impl Iterator<Item = (&str, &str)> {
        declarations(&self.style)
    }
}

impl<'a> Reader<'a> {
    pub fn new(source: &'a str) -> Self {
        Reader { rest: source, attrs: Attributes::default() }
    }

    pub fn next(&mut self) -> Event<'a> {
        loop {
            let Some(open) = self.rest.find('<') else { return Event::End };
            if open > 0 {
                let text = decode(&self.rest[..open]);
                self.rest = &self.rest[open..];
                return Event::Text(text);
            }
            let rest = &self.rest[1..];
            match rest.as_bytes().first() {
                Some(b'/') => {
                    let Some(end) = rest.find('>') else { return self.end() };
                    self.rest = &rest[end + 1..];
                    return Event::Close;
                }
                Some(b'!' | b'?') => {
                    let end = if rest.starts_with("!--") {
                        "-->"
                    } else if rest.starts_with("![CDATA[") {
                        "]]>"
                    } else {
                        ">"
                    };
                    let Some((_, after)) = rest.split_once(end) else { return self.end() };
                    self.rest = after;
                }
                _ => {
                    let end = rest.bytes().position(|b| matches!(b, b' ' | b'\n' | b'\t' | b'/' | b'>')).unwrap_or(rest.len());
                    let Some((after, closed)) = self.read_attributes(&rest[end..]) else { return self.end() };
                    self.rest = after;
                    return Event::Open { tag: &rest[..end], closed };
                }
            }
        }
    }

    /// Reads past the content of the element that was opened last.
    pub fn skip(&mut self) {
        let mut depth = 1;
        while depth > 0 {
            match self.next() {
                Event::Open { closed: false, .. } => depth += 1,
                Event::Close => depth -= 1,
                Event::End => return,
                _ => {}
            }
        }
    }

    fn end(&mut self) -> Event<'a> {
        self.rest = "";
        Event::End
    }

    // Reads the attributes after a tag's name. Returns what follows the tag, and whether it closes itself.
    fn read_attributes(&mut self, mut rest: &'a str) -> Option<(&'a str, bool)> {
        self.attrs.list.clear();
        self.attrs.style = Cow::Borrowed("");
        loop {
            rest = rest.trim_start();
            match rest.as_bytes() {
                [b'/', b'>', ..] => return Some((&rest[2..], true)),
                [b'>', ..] => return Some((&rest[1..], false)),
                _ => {}
            }
            let equals = rest.bytes().position(|b| b == b'=')?;
            let (name, after) = (&rest[..equals], &rest[equals + 1..]);
            let quote = *after.as_bytes().first().filter(|quote| matches!(quote, b'"' | b'\''))?;
            let mut plain = true;
            let end = 1 + after.as_bytes()[1..].iter().position(|&b| {
                plain &= b != b'&';
                b == quote
            })?;
            let value = &after[1..end];
            let value = if plain { Cow::Borrowed(value) } else { decode(value) };
            if name == "style" {
                self.attrs.style = value;
            } else {
                self.attrs.list.push((name.trim(), value));
            }
            rest = &after[end + 1..];
        }
    }
}

/// The numbers in a list such as `points` or `viewBox`.
pub fn numbers(list: &str) -> impl Iterator<Item = f64> {
    list.split([' ', ',', '\n', '\t']).filter(|part| !part.is_empty()).map(js::parse_float)
}

fn decode_entity(name: &str) -> Option<char> {
    if let Some(code) = name.strip_prefix('#') {
        let code = match code.strip_prefix('x') {
            Some(hex) => u32::from_str_radix(hex, 16),
            None => code.parse(),
        };
        return code.ok().filter(|&code| code > 0).and_then(char::from_u32);
    }
    Some(match name {
        "amp" => '&',
        "lt" => '<',
        "gt" => '>',
        "quot" => '"',
        "apos" => '\'',
        _ => return None,
    })
}

fn decode(text: &str) -> Cow<'_, str> {
    let Some(mut at) = text.bytes().position(|b| b == b'&') else { return Cow::Borrowed(text) };
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    loop {
        out.push_str(&rest[..at]);
        rest = &rest[at..];
        let entity = rest.find(';').and_then(|end| Some((decode_entity(&rest[1..end])?, end + 1)));
        let (c, length) = entity.unwrap_or(('&', 1));
        out.push(c);
        rest = &rest[length..];
        let Some(next) = rest.find('&') else { break };
        at = next;
    }
    out.push_str(rest);
    Cow::Owned(out)
}

/// The declarations of a `style` attribute. A `;` in parentheses belongs to a value.
pub fn declarations(style: &str) -> impl Iterator<Item = (&str, &str)> {
    let mut rest = style;
    std::iter::from_fn(move || {
        while !rest.is_empty() {
            let mut depth = 0;
            let mut colon = None;
            let end = rest.bytes().enumerate().position(|(at, b)| {
                match b {
                    b'(' => depth += 1,
                    b')' => depth -= 1,
                    b':' if colon.is_none() => colon = Some(at),
                    _ => {}
                }
                b == b';' && depth == 0
            });
            let part = &rest[..end.unwrap_or(rest.len())];
            rest = end.map_or("", |end| &rest[end + 1..]);
            if let Some(colon) = colon {
                return Some((part[..colon].trim(), part[colon + 1..].trim()));
            }
        }
        None
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    // Tags, texts and ends, as one line.
    fn outline(source: &str) -> String {
        let mut reader = Reader::new(source);
        let mut out = String::new();
        loop {
            match reader.next() {
                Event::Open { tag, closed } => out += &format!("<{tag}{}", if closed { "/" } else { "" }),
                Event::Text(text) => out += &format!("[{text}]"),
                Event::Close => out.push('>'),
                Event::End => return out,
            }
        }
    }

    #[test]
    fn reads_what_pele_writes() {
        let source = r#"<svg viewBox="0 0 10 20" style="--a:b(1;2);color:red"><title>A &lt;b&gt; &#65;</title><!-- <x> --><g><path d="M0,0"/></g> x</svg>"#;
        assert_eq!(outline(source), "<svg<title[A <b> A]><g<path/>[ x]>");
        let mut reader = Reader::new(source);
        reader.next();
        assert_eq!(numbers(reader.attrs.get("viewBox").unwrap()).collect::<Vec<_>>(), [0.0, 0.0, 10.0, 20.0]);
        assert_eq!(reader.attrs.declarations().collect::<Vec<_>>(), [("--a", "b(1;2)"), ("color", "red")]);
    }

    #[test]
    fn stops_where_markup_breaks() {
        assert_eq!(outline(r#"<svg><g><path d="M0,0"/><rect x=1/></g></svg>"#), "<svg<g<path/");
    }
}
