use super::lexer::usecase_error;
use crate::error::{ErrorCode, PeleError};
use crate::regex;
use crate::text::entities::written_codes;
use crate::util::hash::HashMap;

/// A JSON value. The keys of an object are in the order they were first written, each with its
/// last value, as JSON.parse keeps the values and Mermaid the order.
#[derive(Debug, Clone, PartialEq)]
pub enum Json {
    Null,
    Bool(bool),
    Number(f64),
    String(String),
    Array(Vec<Json>),
    Object(Vec<(String, Json)>),
}

const EOS: u16 = u16::MAX;

// The tokens V8 tells apart in its errors.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Token {
    Eos,
    Number,
    String,
    Other,
}

fn token_of(c: u16) -> Token {
    match c {
        EOS => Token::Eos,
        0x22 => Token::String,
        0x2d | 0x30..=0x39 => Token::Number,
        _ => Token::Other,
    }
}

fn is_digit(c: u16) -> bool {
    (0x30..=0x39).contains(&c)
}

enum Frame {
    Array(Vec<Json>),
    Object { entries: Vec<(String, Json)>, index: HashMap<String, usize>, key: String },
}

/// V8's JSON.parse, with its error messages.
struct V8<'a> {
    s: &'a [u16],
    pos: usize,
}

impl V8<'_> {
    fn cur(&self) -> u16 {
        self.s.get(self.pos).copied().unwrap_or(EOS)
    }

    fn skip_whitespace(&mut self) {
        while matches!(self.cur(), 0x20 | 0x09 | 0x0a | 0x0d) {
            self.pos += 1;
        }
    }

    fn location(&self) -> (usize, usize) {
        let end = self.pos.min(self.s.len());
        let mut line = 1;
        let mut last_break = 0;
        let mut k = 0;
        while k < end {
            if self.s[k] == 0x0d && k + 1 < end && self.s[k + 1] == 0x0a {
                k += 1;
            }
            if self.s[k] == 0x0d || self.s[k] == 0x0a {
                line += 1;
                last_break = k + 1;
            }
            k += 1;
        }
        (line, 1 + end - last_break)
    }

    fn report(&self, token: Token, message: Option<&str>) -> String {
        let pos = self.pos;
        let (line, column) = self.location();
        let at = |what: &str| text!("{what} at position {pos} (line {line} column {column})");
        if let Some(message) = message {
            return at(message);
        }
        match token {
            Token::Eos => "Unexpected end of JSON input".into(),
            Token::Number => at("Unexpected number in JSON"),
            Token::String => at("Unexpected string in JSON"),
            Token::Other => {
                const CONTEXT: usize = 10;
                let shown = String::from_utf16_lossy(&self.s[pos..pos + 1]);
                let len = self.s.len();
                let part = |from: usize, to: usize| String::from_utf16_lossy(&self.s[from..to]);
                let context = if len < 2 * CONTEXT + 1 {
                    text!("\"{}\"", part(0, len))
                } else if pos < CONTEXT {
                    text!("\"{}\"...", part(0, pos + CONTEXT))
                } else if pos < len - CONTEXT {
                    text!("...\"{}\"...", part(pos - CONTEXT, pos + CONTEXT))
                } else {
                    text!("...\"{}\"", part(pos - CONTEXT, len))
                };
                text!("Unexpected token '{shown}', {context} is not valid JSON")
            }
        }
    }

    fn check(&mut self, c: u16) -> bool {
        self.skip_whitespace();
        if self.cur() == c {
            self.pos += 1;
            true
        } else {
            false
        }
    }

    fn expect(&mut self, c: u16, message: &str) -> Result<(), String> {
        if self.cur() == c {
            self.pos += 1;
            Ok(())
        } else {
            Err(self.report(token_of(self.cur()), Some(message)))
        }
    }

    fn expect_next(&mut self, c: u16, message: &str) -> Result<(), String> {
        self.skip_whitespace();
        self.expect(c, message)
    }

    // The opening quote has been read.
    fn string(&mut self) -> Result<String, String> {
        let mut units = Vec::new();
        loop {
            let c = self.cur();
            if c == EOS {
                return Err(self.report(Token::Eos, Some("Unterminated string in JSON")));
            }
            if c == 0x22 {
                self.pos += 1;
                return Ok(String::from_utf16_lossy(&units));
            }
            if c == 0x5c {
                self.pos += 1;
                let unit = match self.cur() {
                    0x22 => 0x22,
                    0x5c => 0x5c,
                    0x2f => 0x2f,
                    0x62 => 0x08,
                    0x66 => 0x0c,
                    0x6e => 0x0a,
                    0x72 => 0x0d,
                    0x74 => 0x09,
                    0x75 => {
                        let mut value = 0u16;
                        for _ in 0..4 {
                            self.pos += 1;
                            let digit = char::from_u32(u32::from(self.cur())).and_then(|c| c.to_digit(16));
                            let Some(digit) = digit.filter(|_| self.cur() != EOS) else {
                                return Err(self.report(Token::Other, Some("Bad Unicode escape in JSON")));
                            };
                            value = value * 16 + digit as u16;
                        }
                        value
                    }
                    _ => return Err(self.report(Token::Other, Some("Bad escaped character in JSON"))),
                };
                units.push(unit);
                self.pos += 1;
                continue;
            }
            if c < 0x20 {
                return Err(self.report(Token::Other, Some("Bad control character in string literal in JSON")));
            }
            units.push(c);
            self.pos += 1;
        }
    }

    fn literal(&mut self, word: &str, value: Json) -> Result<Json, String> {
        let word: Vec<u16> = word.encode_utf16().collect();
        let remaining = self.s.len() - self.pos;
        if remaining >= word.len() && self.s[self.pos + 1..self.pos + word.len()] == word[1..] {
            self.pos += word.len();
            return Ok(value);
        }
        self.pos += 1;
        for &w in word.iter().skip(1).take(remaining - 1) {
            if w != self.cur() {
                return Err(self.report(token_of(self.cur()), None));
            }
            self.pos += 1;
        }
        Err(self.report(Token::Eos, None))
    }

    fn digits(&mut self) {
        while is_digit(self.cur()) {
            self.pos += 1;
        }
    }

    fn number(&mut self) -> Result<Json, String> {
        let start = self.pos;
        let negative = self.cur() == 0x2d;
        if negative {
            self.pos += 1;
        }
        if self.cur() == 0x30 {
            self.pos += 1;
            // Prefix zero is only allowed if it's the only digit before a decimal point or exponent.
            if is_digit(self.cur()) {
                return Err(self.report(Token::Number, None));
            }
        } else {
            let first = self.pos;
            self.digits();
            if first == self.pos {
                return Err(self.report(Token::Other, Some("No number after minus sign in JSON")));
            }
        }
        if self.cur() == 0x2e {
            self.pos += 1;
            if !is_digit(self.cur()) {
                return Err(self.report(Token::Other, Some("Unterminated fractional number in JSON")));
            }
            self.digits();
        }
        if self.cur() | 32 == 0x65 && self.cur() != EOS {
            self.pos += 1;
            if matches!(self.cur(), 0x2b | 0x2d) {
                self.pos += 1;
            }
            if !is_digit(self.cur()) {
                return Err(self.report(Token::Other, Some("Exponent part is missing a number in JSON")));
            }
            self.digits();
        }
        let text = String::from_utf16_lossy(&self.s[start..self.pos]);
        Ok(Json::Number(text.parse().unwrap_or(f64::NAN)))
    }

    fn parse(&mut self) -> Result<Json, String> {
        let mut stack: Vec<Frame> = Vec::new();
        'value: loop {
            self.skip_whitespace();
            let mut value = match self.cur() {
                0x22 => {
                    self.pos += 1;
                    Json::String(self.string()?)
                }
                0x2d | 0x30..=0x39 => self.number()?,
                0x7b => {
                    self.pos += 1;
                    if self.check(0x7d) {
                        Json::Object(Vec::new())
                    } else {
                        self.expect_next(0x22, "Expected property name or '}' in JSON")?;
                        let key = self.string()?;
                        self.expect_next(0x3a, "Expected ':' after property name in JSON")?;
                        stack.push(Frame::Object { entries: Vec::new(), index: HashMap::default(), key });
                        continue 'value;
                    }
                }
                0x5b => {
                    self.pos += 1;
                    if self.check(0x5d) {
                        Json::Array(Vec::new())
                    } else {
                        stack.push(Frame::Array(Vec::new()));
                        continue 'value;
                    }
                }
                0x74 => self.literal("true", Json::Bool(true))?,
                0x66 => self.literal("false", Json::Bool(false))?,
                0x6e => self.literal("null", Json::Null)?,
                c => return Err(self.report(token_of(c), None)),
            };
            loop {
                match stack.last_mut() {
                    None => {
                        self.skip_whitespace();
                        if self.cur() != EOS {
                            return Err(self.report(Token::Other, Some("Unexpected non-whitespace character after JSON")));
                        }
                        return Ok(value);
                    }
                    Some(Frame::Object { entries, index, key }) => {
                        match index.get(key.as_str()) {
                            Some(&at) => entries[at].1 = value,
                            None => {
                                index.insert(key.clone(), entries.len());
                                entries.push((std::mem::take(key), value));
                            }
                        }
                        if self.check(0x2c) {
                            self.expect_next(0x22, "Expected double-quoted property name in JSON")?;
                            *key = self.string()?;
                            self.expect_next(0x3a, "Expected ':' after property name in JSON")?;
                            continue 'value;
                        }
                        self.expect(0x7d, "Expected ',' or '}' after property value in JSON")?;
                        let Some(Frame::Object { entries, .. }) = stack.pop() else { unreachable!() };
                        value = Json::Object(entries);
                    }
                    Some(Frame::Array(items)) => {
                        items.push(value);
                        if self.check(0x2c) {
                            continue 'value;
                        }
                        self.expect(0x5d, "Expected ',' or ']' after array element in JSON")?;
                        let Some(Frame::Array(items)) = stack.pop() else { unreachable!() };
                        value = Json::Array(items);
                    }
                }
            }
        }
    }
}

fn json_parse(text: &str) -> Result<Json, String> {
    let units: Vec<u16> = text.encode_utf16().collect();
    V8 { s: &units, pos: 0 }.parse()
}

// Walks JSON text to find the offset of the first character that is not valid JSON, in UTF-16
// code units. Nesting is kept on a stack of its own, so depth is limited by memory and not by the call stack.
fn invalid_at(t: &[u16]) -> Option<usize> {
    let n = t.len();
    let ch = |at: usize| t.get(at).copied().unwrap_or(EOS);
    let mut at = 0;
    let skip = |at: &mut usize| {
        while *at < n && matches!(t[*at], 32 | 9 | 10 | 13) {
            *at += 1;
        }
    };
    let read_string = |at: &mut usize| -> Result<(), usize> {
        *at += 1;
        while *at < n {
            let start = *at;
            let c = t[*at];
            *at += 1;
            if c == 0x22 {
                return Ok(());
            }
            if c < 0x20 {
                return Err(start);
            }
            if c != 0x5c {
                continue;
            }
            let escape_at = *at;
            let escape = ch(*at);
            *at += 1;
            match escape {
                0x22 | 0x5c | 0x2f | 0x62 | 0x66 | 0x6e | 0x72 | 0x74 => {}
                0x75 => {
                    let hex = t.get(*at..*at + 4).is_some_and(|unit| unit.iter().all(|&u| u < 128 && (u as u8).is_ascii_hexdigit()));
                    if !hex {
                        return Err(*at);
                    }
                    *at += 4;
                }
                _ => return Err(escape_at),
            }
        }
        Err(*at)
    };
    let literal = |at: &mut usize, word: &str| -> Result<(), usize> {
        for (k, w) in word.encode_utf16().enumerate() {
            if ch(*at + k) != w {
                return Err(*at + k);
            }
        }
        *at += word.len();
        Ok(())
    };
    let number = |at: &mut usize| -> Result<(), usize> {
        let digit = |at: usize| is_digit(ch(at));
        if ch(*at) == 0x2d {
            *at += 1;
        }
        if ch(*at) == 0x30 {
            *at += 1;
        } else if digit(*at) {
            while digit(*at) {
                *at += 1;
            }
        } else {
            return Err(*at);
        }
        if ch(*at) == 0x2e {
            *at += 1;
            if !digit(*at) {
                return Err(*at);
            }
            while digit(*at) {
                *at += 1;
            }
        }
        if *at < n && ch(*at) | 32 == 0x65 {
            *at += 1;
            if matches!(ch(*at), 0x2b | 0x2d) {
                *at += 1;
            }
            if !digit(*at) {
                return Err(*at);
            }
            while digit(*at) {
                *at += 1;
            }
        }
        Ok(())
    };

    #[derive(PartialEq)]
    enum State {
        Value,
        Key,
        After,
    }
    // Whether each open container is an object.
    let mut stack: Vec<bool> = Vec::new();
    let mut state = State::Value;
    let walk = (|| -> Result<(), usize> {
        skip(&mut at);
        loop {
            match state {
                State::Value => {
                    skip(&mut at);
                    let c = ch(at);
                    state = State::After;
                    match c {
                        0x7b => {
                            at += 1;
                            skip(&mut at);
                            if ch(at) == 0x7d {
                                at += 1;
                            } else {
                                stack.push(true);
                                state = State::Key;
                            }
                        }
                        0x5b => {
                            at += 1;
                            skip(&mut at);
                            if ch(at) == 0x5d {
                                at += 1;
                            } else {
                                stack.push(false);
                                state = State::Value;
                            }
                        }
                        0x22 => read_string(&mut at)?,
                        0x74 => literal(&mut at, "true")?,
                        0x66 => literal(&mut at, "false")?,
                        0x6e => literal(&mut at, "null")?,
                        c if c == 0x2d || is_digit(c) => number(&mut at)?,
                        _ => return Err(at),
                    }
                }
                State::Key => {
                    if ch(at) != 0x22 {
                        return Err(at);
                    }
                    read_string(&mut at)?;
                    skip(&mut at);
                    if ch(at) != 0x3a {
                        return Err(at);
                    }
                    at += 1;
                    state = State::Value;
                }
                State::After => {
                    let Some(&object) = stack.last() else { break };
                    skip(&mut at);
                    let c = ch(at);
                    if c == if object { 0x7d } else { 0x5d } {
                        at += 1;
                        stack.pop();
                    } else if c != 0x2c {
                        return Err(at);
                    } else {
                        at += 1;
                        skip(&mut at);
                        state = if object { State::Key } else { State::Value };
                    }
                }
            }
        }
        skip(&mut at);
        if at != n { Err(at) } else { Ok(()) }
    })();
    walk.err()
}

fn location_at(text: &[u16], offset: f64, mut line: usize, mut column: usize) -> (usize, usize) {
    let end = offset.max(0.0).min(text.len() as f64) as usize;
    for i in 0..end {
        let c = text[i];
        if c == 13 {
            line += 1;
            column = 1;
        } else if c == 10 {
            if i == 0 || text[i - 1] != 13 {
                line += 1;
                column = 1;
            }
        } else {
            column += 1;
        }
    }
    (line, column)
}

// Engines word JSON.parse errors differently: some give an offset, some a line and column.
fn location_from_message(message: &str, text: &[u16], line: usize, column: usize) -> Option<(usize, usize)> {
    if let Some(m) = regex!(r"\bposition (\d+)\b").captures(message) {
        return Some(location_at(text, m[1].parse().unwrap_or(f64::INFINITY), line, column));
    }
    if let Some(m) = regex!(r"\bline (\d+) column (\d+)\b").captures(message) {
        let local_line: f64 = m[1].parse().unwrap_or(f64::INFINITY);
        let local_column: f64 = m[2].parse().unwrap_or(f64::INFINITY);
        let line = line as f64 + local_line - 1.0;
        let column = if local_line == 1.0 { column as f64 + local_column - 1.0 } else { local_column };
        return Some((line as usize, column as usize));
    }
    if regex!(r"(?i)unexpected end|end of json input").is_match(message) {
        return Some(location_at(text, text.len() as f64, line, column));
    }
    None
}

fn json_error(message: String, line: usize, column: usize) -> PeleError {
    usecase_error(text!("{message} (line {line}, column {column})"), ErrorCode::Syntax, (line, column))
}

/// Parses the body of a `json` node. `origin` gives the line and column the text starts at in the diagram.
pub fn parse_ordered_json(text: &str, origin: impl Fn() -> (usize, usize)) -> Result<Json, PeleError> {
    let mut message = match json_parse(text) {
        Ok(value) => return Ok(value),
        Err(message) => message,
    };
    // Reparse restored entity codes so error messages and positions match the source.
    let shown = written_codes(text);
    if shown != text
        && let Err(again) = json_parse(&shown)
    {
        message = again;
    }
    let units: Vec<u16> = shown.encode_utf16().collect();
    let (line, column) = origin();
    let location = location_from_message(&message, &units, line, column)
        .unwrap_or_else(|| location_at(&units, invalid_at(&units).unwrap_or(0) as f64, line, column));
    Err(json_error(text!("Invalid JSON: {message}"), location.0, location.1))
}
