use crate::js;
use crate::regex;
use regex_lite::Captures;
use std::borrow::Cow;
use crate::util::hash::HashMap;
use std::sync::LazyLock;

// `name:code` pairs.
static NAMED: LazyLock<HashMap<&str, char>> = LazyLock::new(|| {
    include_str!("entities.txt")
        .trim()
        .split(',')
        .filter_map(|pair| {
            let (name, code) = pair.split_once(':')?;
            Some((name, char::from_u32(code.parse().ok()?)?))
        })
        .collect()
});

const OPEN: &str = "ﬂ°";
const CLOSE: &str = "¶ß";

// Mermaid's placeholders run from `ﬂ°` to `¶ß`, with a second `°` marking a numeric code. Like
// Mermaid, turn them back into entities, so that each code is decoded once.
fn restore_placeholders(text: &str) -> String {
    let mut out = String::new();
    let mut last = 0;
    let mut from = text.find(OPEN);
    while let Some(start) = from {
        let inner = start + OPEN.len();
        let Some(stop) = js::index_of(text, "¶", inner) else { break };
        if text[stop..].starts_with(CLOSE) {
            let name = &text[inner..stop];
            out.push_str(&text[last..start]);
            match name.strip_prefix('°') {
                Some(code) => {
                    out.push_str("&#");
                    out.push_str(code);
                }
                None => {
                    out.push('&');
                    out.push_str(name);
                }
            }
            out.push(';');
            last = stop + CLOSE.len();
        }
        from = js::index_of(text, OPEN, stop + '¶'.len_utf8());
    }
    out.push_str(&text[last..]);
    out
}

/// Turns the placeholders in a message back into the codes the author wrote.
pub fn written_codes(text: &str) -> Cow<'_, str> {
    if text.contains(CLOSE) { regex!(r"ﬂ°°?([0-9A-Za-z_]+)¶ß").replace_all(text, "#${1};") } else { text.into() }
}

fn code_point(n: f64) -> Option<char> {
    if n > 0.0 && n <= 1_114_111.0 { char::from_u32(n as u32) } else { None }
}

/// Turns Mermaid's `#35;` and `#quot;` codes, as hidden by `encode_entities`, and HTML entities
/// into characters.
pub fn decode_entities(text: &str) -> Cow<'_, str> {
    let text = if text.contains(CLOSE) { Cow::Owned(restore_placeholders(text)) } else { Cow::Borrowed(text) };
    if !text.contains('&') {
        return text;
    }
    let decoded = regex!(r"&(?:#([0-9]+)|#[xX]([0-9a-fA-F]+)|([0-9A-Za-z_]+));").replace_all(&text, |m: &Captures| {
        let c = if let Some(dec) = m.get(1) {
            code_point(js::number(dec.as_str()))
        } else if let Some(hex) = m.get(2) {
            code_point(js::parse_int(hex.as_str(), 16))
        } else {
            NAMED.get(&m[3]).copied()
        };
        c.map_or_else(|| m[0].to_string(), String::from)
    });
    Cow::Owned(decoded.into_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_code_is_decoded_once() {
        assert_eq!(decode_entities("a ﬂ°quot¶ß b ﬂ°°35¶ß"), "a \" b #");
        assert_eq!(decode_entities("&#x1F600;&lt;&nope;&#0;"), "😀<&nope;&#0;");
        assert_eq!(decode_entities("ﬂ°amp¶ßlt;"), "&lt;");
        assert_eq!(decode_entities("ﬂ°open ¶ ﬂ°gt¶ß"), "ﬂ°open ¶ >");
        assert_eq!(written_codes("xﬂ°°35¶ßyﬂ°quot¶ß"), "x#35;y#quot;");
    }
}
