use crate::js;
use crate::regex;
use crate::svg::builder::{esc, is_invalid_xml};
use crate::text::entities::decode_entities;
use crate::types::{LinkInfo, RenderOptions};
use std::borrow::Cow;

const BLANK: &str = "about:blank";

fn is_ctrl(c: char) -> bool {
    matches!(c, '\0'..='\x1f' | '\x7f'..='\u{9f}' | '\u{2000}'..='\u{200d}' | '\u{feff}' | '\u{fffe}' | '\u{ffff}')
}

/// `decodeURIComponent`, or the text as it is when that throws.
fn decode(uri: String) -> String {
    let bytes = uri.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] != b'%' {
            out.push(bytes[i]);
            i += 1;
            continue;
        }
        let Some(hex) = uri.get(i + 1..i + 3).filter(|hex| hex.bytes().all(|b| b.is_ascii_hexdigit())) else { return uri };
        out.push(u8::from_str_radix(hex, 16).unwrap_or_default());
        i += 3;
    }
    String::from_utf8(out).unwrap_or(uri)
}

// Removes the control characters, entity codes and escapes that could hide a scheme, and with
// `percent`, percent escapes too. `None` for a URL wrapped too many times to be a real one.
fn unwrap(url: &str, percent: bool) -> Option<String> {
    let entity = regex!(r"&#(\w+);?");
    let ctrl_entity = regex!(r"(?i)&(newline|tab);");
    let escape = regex!(r"(\\|%5[cC])((%(6[eE]|72|74))|[nrt])");
    let mut out = js::trim(url).to_string();
    // Nearly every URL: nothing in it is hidden.
    if !out.contains(|c| matches!(c, '&' | '\\' | '%') || is_ctrl(c)) {
        return Some(out);
    }
    if percent {
        out = decode(out);
    }
    for _ in 0..32 {
        out.retain(|c| !is_ctrl(c));
        // `String.fromCharCode` of the digits, or of 0 when they are not a number. Two codes can
        // make one surrogate pair; a lone half is removed with the control characters.
        let mut units: Vec<u16> = Vec::with_capacity(out.len());
        let mut last = 0;
        for m in entity.captures_iter(&out) {
            let whole = m.get(0).expect("a match");
            units.extend(out[last..whole.start()].encode_utf16());
            let code = js::number(&m[1]);
            units.push(if code.is_finite() { code.rem_euclid(65536.0) as u16 } else { 0 });
            last = whole.end();
        }
        units.extend(out[last..].encode_utf16());
        let text: String = char::decode_utf16(units).filter_map(std::result::Result::ok).collect();
        let mut text = ctrl_entity.replace_all(&text, "").into_owned();
        text.retain(|c| !is_ctrl(c));
        out = js::trim(&escape.replace_all(&text, "")).to_string();
        if percent {
            out = decode(out);
        }
        if !(out.contains(is_ctrl) || entity.is_match(&out) || ctrl_entity.is_match(&out) || escape.is_match(&out)) {
            return Some(out);
        }
    }
    None
}

/// Refuses what @braintree/sanitize-url refuses, the check Mermaid applies to click targets.
/// Unlike it, keeps percent escapes, so `file=A%26B` still names the note `A&B`.
pub fn sanitize_url(url: &str) -> String {
    let (Some(decoded), Some(kept)) = (unwrap(url, true), unwrap(url, false)) else { return BLANK.into() };
    if decoded.is_empty() || kept.is_empty() {
        return BLANK.into();
    }
    if decoded.starts_with(['.', '/']) {
        return kept;
    }
    // Up to the last colon of the first line that has one after something else.
    let start = js::trim_start(&decoded);
    let scheme = if start.contains(|c| c == '&' || js::is_line_end(c)) {
        regex!(r"(?i)[^\n\r\u{2028}\u{2029}]+(?::|&colon;)").find(start).map(|m| m.as_str())
    } else {
        start.rfind(':').filter(|&at| at > 0).map(|at| &start[..=at])
    };
    let Some(scheme) = scheme else { return kept };
    let protocol = js::trim(&scheme.to_lowercase()).to_string();
    let word = protocol.trim_start_matches(|c| !js::is_word(c));
    if ["javascript", "data", "vbscript"].iter().any(|bad| word.starts_with(bad)) {
        return BLANK.into();
    }
    let normalized = js::trim_start(&kept).replace('\\', "/");
    if protocol == "http:" || protocol == "https:" {
        return url::Url::parse(&normalized).map_or(BLANK.into(), String::from);
    }
    normalized
}

/// A URL as written in a diagram: entity codes are read first, so they cannot hide a scheme.
pub fn safe_url(url: &str) -> String {
    sanitize_url(&decode_entities(url))
}

const LINK_SCHEMES: [&str; 4] = ["http", "https", "mailto", "tel"];
const IMAGE_SCHEMES: [&str; 2] = ["http", "https"];

// Stricter than Mermaid, which lets any scheme but three through: a diagram in a shared note
// could otherwise open a local file, a network share, or another application.
fn allowed(url: &str, given: Option<&[String]>, defaults: &[&str]) -> bool {
    if url.starts_with(['/', '\\']) && url[1..].starts_with(['/', '\\']) {
        return false;
    }
    let named = |scheme: &str| {
        scheme.starts_with(|c: char| c.is_ascii_alphabetic()) && scheme.bytes().all(|b| b.is_ascii_alphanumeric() || b"+.-".contains(&b))
    };
    let Some((scheme, _)) = url.split_once(':').filter(|(scheme, _)| named(scheme)) else { return true };
    let scheme = scheme.to_ascii_lowercase();
    match given {
        Some(schemes) => schemes.contains(&scheme),
        None => defaults.contains(&scheme.as_str()),
    }
}

// The decoded URL is checked too, for an app that decodes the href before opening it.
fn allow<'a>(url: &'a str, given: Option<&[String]>, defaults: &[&str]) -> Option<&'a str> {
    let decoded = unwrap(url, true)?;
    (allowed(url, given, defaults) && allowed(&decoded, given, defaults)).then_some(url)
}

/// Both take a URL that `sanitize_url` has passed, and keep it only when it is relative or its
/// scheme is one the host allows. One that is refused is left out of the drawing: written as
/// `about:blank`, a link would still take the page it is in somewhere when clicked.
pub fn link_url<'a>(url: &'a str, options: &RenderOptions) -> Option<&'a str> {
    if options.links == Some(false) { None } else { allow(url, options.link_schemes.as_deref(), &LINK_SCHEMES) }
}

pub fn image_url<'a>(url: &'a str, options: &RenderOptions) -> Option<&'a str> {
    if options.images == Some(false) { None } else { allow(url, options.image_schemes.as_deref(), &IMAGE_SCHEMES) }
}

/// Whether a name can be written as the href of an internal link. The href keeps the original
/// name, so sanitizing alone is not enough.
pub fn internal_link(name: &str, options: &RenderOptions) -> bool {
    let url = sanitize_url(name);
    if url == BLANK || link_url(&url, options).is_none() {
        return false;
    }
    // Match character removal by esc() and the browser.
    let seen: String = name.chars().filter(|&c| !is_invalid_xml(c) && !matches!(c, '\t' | '\n' | '\r')).collect();
    link_url(seen.trim_start_matches(|c: char| c <= ' '), options).is_some()
}

/// Wraps `body` in a link, unless the host does not allow the URL.
pub fn linked(body: String, url: &str, id: &str, links: &mut Vec<LinkInfo>, options: &RenderOptions, attrs: &str) -> String {
    let Some(href) = link_url(url, options) else { return body };
    links.push(LinkInfo { id: id.into(), href: href.into(), internal: false });
    text!(r#"<a href="{}"{attrs}{}>{body}</a>"#, esc(href), rel_attr(options))
}

pub fn rel_attr(options: &RenderOptions) -> Cow<'static, str> {
    match options.link_rel.as_deref() {
        None => r#" rel="noopener""#.into(),
        Some("") => "".into(),
        Some(rel) => text!(r#" rel="{}""#, esc(rel)).into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn schemes_cannot_be_hidden() {
        for bad in ["javascript:alert(1)", " java\nscript:x", "&#106;avascript:x", "javascript&colon;x", "%6aavascript:x", "data:text/html,x", ""] {
            assert_eq!(safe_url(bad), BLANK, "{bad:?}");
        }
        assert_eq!(safe_url("https://Example.com"), "https://example.com/");
        assert_eq!(safe_url("/a?file=A%26B"), "/a?file=A%26B");
        let options = RenderOptions::default();
        assert_eq!(link_url("obsidian://x", &options), None);
        assert_eq!(link_url("//host/x", &options), None);
        assert_eq!(link_url("mailto:a@b.c", &options), Some("mailto:a@b.c"));
        assert!(internal_link("A note", &options) && !internal_link("\u{1}file:x", &options));
    }
}
