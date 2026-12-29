//! A small YAML reader covering what Mermaid feeds to js-yaml with the JSON schema:
//! block and flow collections, quoted and plain scalars, and block scalars.

use crate::js;
use crate::regex;
use crate::value::{Config, Value};

enum Fault {
    /// A quoted scalar or flow collection runs past the text read so far.
    Incomplete(&'static str),
    Bad(String),
}

impl Fault {
    fn message(self) -> String {
        match self {
            Fault::Incomplete(message) => message.into(),
            Fault::Bad(message) => message,
        }
    }
}

type Read<T> = Result<T, Fault>;

fn bad<T>(message: &str) -> Read<T> {
    Err(Fault::Bad(message.into()))
}

const MAX_DEPTH: usize = 64;

fn at(s: &str, i: usize) -> Option<u8> {
    s.as_bytes().get(i).copied()
}

fn is_blank(b: Option<u8>) -> bool {
    matches!(b, Some(b' ' | b'\t' | b'\n' | b'\r'))
}

fn space_before(s: &str, i: usize) -> bool {
    js::char_before(s, i).is_some_and(js::is_space)
}

// The length of the whitespace a line starts with, in UTF-16 units as indents are compared.
fn lead(line: &str) -> usize {
    js::len16(&line[..line.len() - js::trim_start(line).len()])
}

fn is_blank_line(line: &str) -> bool {
    js::trim(line).is_empty()
}

struct Reader {
    lines: Vec<String>,
    i: usize,
}

impl Reader {
    fn new(src: &str) -> Self {
        let src = src.replace("\r\n", "\n").replace('\r', "\n");
        Reader { lines: src.split('\n').map(String::from).collect(), i: 0 }
    }

    fn line(&self) -> Option<&str> {
        self.lines.get(self.i).map(String::as_str)
    }

    fn skip_blank(&mut self) {
        while let Some(line) = self.line() {
            let t = js::trim(line);
            if !t.is_empty() && !t.starts_with('#') && t != "---" {
                break;
            }
            self.i += 1;
        }
    }

    fn indent(&self) -> Read<usize> {
        let line = self.line().unwrap_or_default();
        let k = line.len() - line.trim_start_matches(' ').len();
        if at(line, k) == Some(b'\t') { bad("YAML: tabs are not allowed for indentation") } else { Ok(k) }
    }
}

fn is_item(line: &str) -> bool {
    line == "-" || line.starts_with("- ")
}

// Splits `key: rest` at the start of a line: the end of the raw key, and where the value starts.
fn split_key(line: &str) -> Option<(usize, usize)> {
    let first = line.chars().next()?;
    let end;
    let mut colon;
    if first == '"' || first == '\'' {
        let mut i = 1;
        loop {
            let c = at(line, i)?;
            if first == '"' && c == b'\\' {
                i += 2;
            } else if c == first as u8 {
                if first == '"' || at(line, i + 1) != Some(b'\'') {
                    break;
                }
                i += 2;
            } else {
                i += 1;
            }
        }
        end = i + 1;
        colon = end;
        while is_blank(at(line, colon)) {
            colon += 1;
        }
    } else {
        if js::is_space(first) || "#:,[]{}&*!|>'\"%@`".contains(first) {
            return None;
        }
        let second = at(line, 1);
        if first == '-' && (is_blank(second) || matches!(second, None | Some(b':' | b'#'))) {
            return None;
        }
        colon = line.find([':', '#'])?;
        end = line[..colon].trim_end_matches([' ', '\t', '\n', '\r']).len();
    }
    if at(line, colon) != Some(b':') {
        return None;
    }
    let mut length = colon + 1;
    if length < line.len() && !is_blank(at(line, length)) {
        return None;
    }
    while is_blank(at(line, length)) {
        length += 1;
    }
    Some((end, length))
}

fn scalar(raw: &str) -> Value {
    let s = js::trim(raw);
    match s {
        "" | "~" | "null" | "Null" | "NULL" => return Value::Null,
        "true" | "True" | "TRUE" => return Value::Bool(true),
        "false" | "False" | "FALSE" => return Value::Bool(false),
        _ => {}
    }
    if s.starts_with(['-', '+', '.', '0', '1', '2', '3', '4', '5', '6', '7', '8', '9']) {
        let negative = s.starts_with('-');
        let unsigned = s.strip_prefix(['-', '+']).unwrap_or(s);
        if regex!(r"^[-+]?(?:0|[1-9][0-9]*)$").is_match(s)
            || regex!(r"^[-+]?(?:[0-9]+(?:\.[0-9]*)?|\.[0-9]+)(?:[eE][-+]?[0-9]+)?$").is_match(s)
        {
            return Value::Number(js::number(s));
        }
        if regex!(r"^(?:0x[0-9a-fA-F]+|0o[0-7]+|0b[01]+)$").is_match(unsigned) {
            let n = js::number(unsigned);
            return Value::Number(if negative { -n } else { n });
        }
        if matches!(unsigned, ".inf" | ".Inf" | ".INF") {
            return Value::Number(if negative { f64::NEG_INFINITY } else { f64::INFINITY });
        }
        if matches!(s, ".nan" | ".NaN" | ".NAN") {
            return Value::Number(f64::NAN);
        }
    }
    Value::String(s.into())
}

// Folds the line breaks of a scalar: blanks around a break go, one break becomes a space, and
// each further break stays.
fn fold(text: &str) -> String {
    let last = text.matches('\n').count();
    let mut out = String::with_capacity(text.len());
    let mut breaks = 0;
    for (i, mut line) in text.split('\n').enumerate() {
        if i > 0 {
            line = line.trim_start_matches([' ', '\t']);
            breaks += 1;
        }
        if i < last {
            line = line.trim_end_matches([' ', '\t']);
        }
        if line.is_empty() && i < last {
            continue;
        }
        match breaks {
            0 => {}
            1 => out.push(' '),
            n => out.extend(std::iter::repeat_n('\n', n - 1)),
        }
        breaks = 0;
        out.push_str(line);
    }
    out
}

fn unquote_double(body: &str) -> Read<String> {
    if !body.contains('\\') {
        return Ok(fold(body));
    }
    let s: Vec<char> = fold(&regex!(r"\\\n[ \t]*").replace_all(body, "")).chars().collect();
    // In UTF-16, so that two escapes can write one surrogate pair.
    let mut out: Vec<u16> = Vec::with_capacity(s.len());
    let mut push = |c: char| out.extend_from_slice(c.encode_utf16(&mut [0; 2]));
    let mut units = Vec::new();
    let mut i = 0;
    while i < s.len() {
        if s[i] != '\\' {
            push(s[i]);
            i += 1;
            continue;
        }
        let e = s.get(i + 1).copied();
        i += 2;
        let len = match e {
            Some('x') => 2,
            Some('u') => 4,
            Some('U') => 8,
            _ => 0,
        };
        if len > 0 {
            let digits: String = s[i.min(s.len())..(i + len).min(s.len())].iter().collect();
            let code = js::parse_int(&digits, 16);
            if !(0.0..=1_114_111.0).contains(&code) {
                return Err(Fault::Bad(text!("Invalid code point {}", js::string(code))));
            }
            i += len;
            match char::from_u32(code as u32) {
                Some(c) => push(c),
                None => {
                    // Half of a pair: it counts only with the other half, which must follow at once.
                    units.push(code as u16);
                    let low: String = s.get(i..i + 6).unwrap_or_default().iter().collect();
                    if let Some(low) = low.strip_prefix("\\u").map(|d| js::parse_int(d, 16))
                        && (0xdc00..0xe000).contains(&(low as u32))
                    {
                        units.push(low as u16);
                        i += 6;
                    }
                    String::from_utf16_lossy(&units).chars().for_each(&mut push);
                    units.clear();
                }
            }
            continue;
        }
        push(match e {
            Some('0') => '\0',
            Some('a') => '\x07',
            Some('b') => '\x08',
            Some('t') => '\t',
            Some('n') => '\n',
            Some('v') => '\x0b',
            Some('f') => '\x0c',
            Some('r') => '\r',
            Some('e') => '\x1b',
            Some(c @ (' ' | '"' | '/' | '\\')) => c,
            Some('N') => '\u{85}',
            Some('_') => '\u{a0}',
            Some('L') => '\u{2028}',
            Some('P') => '\u{2029}',
            _ => return bad("YAML: unknown escape sequence"),
        });
    }
    Ok(String::from_utf16_lossy(&out))
}

fn skip(s: &str, mut pos: usize) -> usize {
    while let Some(c) = at(s, pos) {
        if is_blank(Some(c)) {
            pos += 1;
        } else if c == b'#' && (pos == 0 || space_before(s, pos)) {
            pos = js::index_of(s, "\n", pos).unwrap_or(s.len());
        } else {
            break;
        }
    }
    pos
}

// Moves to the next entry of a flow collection, or past its `close`, which gives `None`.
// Entries are separated by exactly one comma, as js-yaml requires.
fn entry(s: &str, pos: usize, close: u8, separated: bool) -> Read<(usize, bool)> {
    let pos = skip(s, pos);
    match at(s, pos) {
        None => Err(Fault::Incomplete("YAML: unexpected end of the stream within a flow collection")),
        Some(c) if c == close => Ok((pos + 1, false)),
        Some(_) if !separated => bad("YAML: missed comma between flow collection entries"),
        Some(b',') => bad("YAML: expected the node content, but found ','"),
        Some(_) => Ok((pos, true)),
    }
}

// Parses a flow value starting at `pos`; returns the value and the index after it.
fn flow(s: &str, pos: usize, stops: &[u8], depth: usize) -> Read<(Value, usize)> {
    if depth > MAX_DEPTH {
        return bad("YAML: nesting is too deep");
    }
    let mut pos = skip(s, pos);
    match at(s, pos) {
        Some(b'{') => {
            let mut out = Config::new();
            pos += 1;
            let mut separated = true;
            loop {
                let (start, more) = entry(s, pos, b'}', separated)?;
                if !more {
                    return Ok((Value::Object(out), start));
                }
                let (key, end) = flow(s, start, b":,}", depth + 1)?;
                pos = skip(s, end);
                let mut value = Value::Null;
                if at(s, pos) == Some(b':') {
                    (value, pos) = flow(s, pos + 1, b",}", depth + 1)?;
                }
                out.set(key.string(), value);
                pos = skip(s, pos);
                separated = at(s, pos) == Some(b',');
                pos += usize::from(separated);
            }
        }
        Some(b'[') => {
            let mut out = Vec::new();
            pos += 1;
            let mut separated = true;
            loop {
                let (start, more) = entry(s, pos, b']', separated)?;
                if !more {
                    return Ok((Value::Array(out), start));
                }
                let (value, end) = flow(s, start, b",]", depth + 1)?;
                out.push(value);
                pos = skip(s, end);
                separated = at(s, pos) == Some(b',');
                pos += usize::from(separated);
            }
        }
        Some(b'"') => {
            let mut end = pos + 1;
            loop {
                match at(s, end) {
                    None => return Err(Fault::Incomplete("YAML: unexpected end of the stream within a double quoted scalar")),
                    Some(b'"') => return Ok((Value::String(unquote_double(&s[pos + 1..end])?), end + 1)),
                    Some(b'\\') => end += 2,
                    Some(_) => end += 1,
                }
            }
        }
        Some(b'\'') => {
            let mut end = pos + 1;
            loop {
                match at(s, end) {
                    None => return Err(Fault::Incomplete("YAML: unexpected end of the stream within a single quoted scalar")),
                    Some(b'\'') if at(s, end + 1) == Some(b'\'') => end += 2,
                    Some(b'\'') => return Ok((Value::String(fold(&s[pos + 1..end]).replace("''", "'")), end + 1)),
                    Some(_) => end += 1,
                }
            }
        }
        _ => {
            let mut end = pos;
            while let Some(c) = at(s, end) {
                if stops.contains(&c)
                    && (c != b':' || js::char_at(s, end + 1).is_none_or(|n| js::is_space(n) || ",[]{}".contains(n)))
                {
                    break;
                }
                if c == b'#' && end > pos && space_before(s, end) {
                    let after = js::index_of(s, "\n", end).unwrap_or(s.len());
                    return Ok((scalar(&fold(js::trim(&s[pos..end]))), after));
                }
                end += 1;
            }
            Ok((scalar(&fold(js::trim(&s[pos..end]))), end))
        }
    }
}

fn strip_comment(s: &str) -> &str {
    let b = s.as_bytes();
    let mut quote = 0;
    let mut i = 0;
    while i < b.len() {
        let c = b[i];
        if quote != 0 {
            if c == b'\\' && quote == b'"' {
                i += 1;
            } else if c == quote {
                quote = 0;
            }
        } else if c == b'"' || c == b'\'' {
            quote = c;
        } else if c == b'#' && (i == 0 || matches!(b[i - 1], b' ' | b'\t')) {
            return &s[..i];
        }
        i += 1;
    }
    s
}

fn block_scalar(r: &mut Reader, header: &str, parent: isize) -> String {
    let folded = header.starts_with('>');
    let strip = header.contains('-');
    let keep = !strip && header.contains('+');
    let mut indent = header
        .bytes()
        .find(|b| (b'1'..=b'9').contains(b))
        .map(|digit| (parent + isize::from(digit as i8 - b'0' as i8)).max(0) as usize);
    let mut out: Vec<String> = Vec::new();
    while let Some(line) = r.line() {
        if is_blank_line(line) {
            out.push(String::new());
            r.i += 1;
            continue;
        }
        let k = lead(line);
        if indent.is_none() && k as isize <= parent {
            break;
        }
        let from = *indent.get_or_insert(k);
        if k < from {
            break;
        }
        // The indent lies within the leading whitespace, whose characters are each one unit.
        out.push(line.char_indices().nth(from).map_or("", |(at, _)| &line[at..]).into());
        r.i += 1;
    }
    let mut trailing = 0;
    while out.last().is_some_and(String::is_empty) {
        out.pop();
        trailing += 1;
    }
    if out.is_empty() {
        return if keep { "\n".repeat(trailing) } else { String::new() };
    }
    let mut text = String::new();
    for (i, line) in out.iter().enumerate() {
        if i > 0 {
            let before = &out[i - 1];
            if !folded || line.is_empty() {
                text.push('\n');
            } else if !before.is_empty() {
                let indented = before.starts_with([' ', '\t']) || line.starts_with([' ', '\t']);
                text.push(if indented { '\n' } else { ' ' });
            }
        }
        text.push_str(line);
    }
    if keep {
        text.push_str(&"\n".repeat(trailing + 1));
    } else if !strip {
        text.push('\n');
    }
    text
}

fn is_block_header(rest: &str) -> bool {
    let Some(rest) = rest.strip_prefix(['|', '>']) else { return false };
    let rest = js::trim_start(rest.trim_start_matches(|c: char| matches!(c, '-' | '+') || c.is_ascii_digit()));
    rest.is_empty() || (rest.starts_with('#') && !rest.contains(js::is_line_end))
}

fn inline_value(r: &mut Reader, rest: &str, indent: isize) -> Read<Value> {
    if is_block_header(rest) {
        return Ok(Value::String(block_scalar(r, rest, indent)));
    }
    if rest.starts_with(['{', '[', '"', '\'']) {
        // The value may continue on later lines. Read them in growing batches until it closes.
        let start = r.i;
        let mut text = rest.to_string();
        let mut taken = 0;
        let mut batch = 1;
        loop {
            match flow(&text, 0, b"", 0) {
                Ok((value, end)) => {
                    let line_end = js::index_of(&text, "\n", end).unwrap_or(text.len());
                    if !is_blank_line(strip_comment(text.get(end..line_end).unwrap_or_default())) {
                        return bad("YAML: unexpected content after a value");
                    }
                    r.i = start + text[..end].matches('\n').count();
                    return Ok(value);
                }
                Err(Fault::Incomplete(message)) => {
                    let from = start + taken;
                    if from >= r.lines.len() {
                        return bad(message);
                    }
                    let to = (from + batch).min(r.lines.len());
                    for line in &r.lines[from..to] {
                        text.push('\n');
                        text.push_str(line);
                    }
                    taken += to - from;
                    batch *= 2;
                }
                Err(fault) => return Err(fault),
            }
        }
    }
    let mut text = js::trim(strip_comment(rest)).to_string();
    while let Some(line) = r.line() {
        if is_blank_line(line) {
            let next = r.lines[r.i..].iter().position(|l| !is_blank_line(l)).map(|n| r.i + n);
            let Some(next) = next.filter(|&n| lead(&r.lines[n]) as isize > indent) else { break };
            text.push_str(&"\n".repeat(next - r.i));
            r.i = next;
            continue;
        }
        if lead(line) as isize <= indent {
            break;
        }
        if !text.ends_with('\n') {
            text.push(' ');
        }
        text.push_str(js::trim(strip_comment(line)));
        r.i += 1;
    }
    Ok(scalar(&text))
}

fn block(r: &mut Reader, min_indent: usize, depth: usize) -> Read<Value> {
    if depth > MAX_DEPTH {
        return bad("YAML: nesting is too deep");
    }
    r.skip_blank();
    if r.line().is_none() {
        return Ok(Value::Null);
    }
    let indent = r.indent()?;
    if indent < min_indent {
        return Ok(Value::Null);
    }
    let line = r.lines[r.i][indent..].to_string();

    if is_item(&line) {
        let mut out = Vec::new();
        loop {
            r.skip_blank();
            if r.line().is_none() || r.indent()? != indent {
                break;
            }
            let cur = r.lines[r.i][indent..].to_string();
            if !is_item(&cur) {
                break;
            }
            let rest = &cur[1..];
            let pad = lead(rest) + 1;
            let body = js::trim(strip_comment(rest));
            if body.is_empty() {
                r.i += 1;
                out.push(block(r, indent + 1, depth + 1)?);
            } else if split_key(body).is_some() {
                let at = r.i;
                r.lines[at] = " ".repeat(indent + pad) + js::trim_start(rest);
                out.push(block(r, indent + pad, depth + 1)?);
            } else {
                r.i += 1;
                out.push(inline_value(r, js::trim(rest), indent as isize)?);
            }
        }
        return Ok(Value::Array(out));
    }

    if split_key(&line).is_none() {
        r.i += 1;
        return inline_value(r, js::trim(&line), indent as isize - 1);
    }

    let mut out = Config::new();
    loop {
        r.skip_blank();
        if r.line().is_none() {
            break;
        }
        let k = r.indent()?;
        if k < indent {
            break;
        }
        if k > indent {
            return bad("YAML: bad indentation of a mapping entry");
        }
        let cur = r.lines[r.i][indent..].to_string();
        let Some((key_end, length)) = split_key(&cur) else {
            return bad("YAML: can not read a block mapping entry");
        };
        let key = flow(&cur[..key_end], 0, b"", 0)?.0.string();
        let rest = &cur[length..];
        r.i += 1;
        let value = if is_blank_line(strip_comment(rest)) {
            r.skip_blank();
            if r.line().is_some() {
                let next = r.indent()?;
                let item = is_item(&r.lines[r.i][next..]);
                if next > indent || (item && next == indent) {
                    block(r, if item { indent } else { indent + 1 }, depth + 1)?
                } else {
                    Value::Null
                }
            } else {
                Value::Null
            }
        } else {
            inline_value(r, js::trim(rest), indent as isize)?
        };
        out.set(key, value);
    }
    Ok(Value::Object(out))
}

fn document(src: &str) -> Read<Value> {
    let trimmed = js::trim(src);
    if trimmed.starts_with(['{', '[']) {
        let (value, end) = flow(trimmed, 0, b"", 0)?;
        if skip(trimmed, end) == trimmed.len() {
            return Ok(value);
        }
    }
    let mut r = Reader::new(src);
    let value = block(&mut r, 0, 0)?;
    r.skip_blank();
    if r.line().is_some_and(|line| js::trim(line) != "...") {
        return bad("YAML: end of the stream or a document separator is expected");
    }
    Ok(value)
}

/// Reads one document, or says why it is not one.
pub fn parse_yaml(src: &str) -> Result<Value, String> {
    document(src).map_err(Fault::message)
}
