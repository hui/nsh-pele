use crate::js;

/// A value of a diagram's configuration: JSON, or what YAML's JSON schema reads.
#[derive(Debug, Clone, PartialEq, Default)]
pub enum Value {
    #[default]
    Null,
    Bool(bool),
    Number(f64),
    String(String),
    Array(Vec<Value>),
    Object(Config),
}

/// An object, in the order its keys were first set.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Config(Vec<(String, Value)>);

impl Config {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn get(&self, key: &str) -> Option<&Value> {
        self.0.iter().find(|(k, _)| k == key).map(|(_, v)| v)
    }

    pub fn get_mut(&mut self, key: &str) -> Option<&mut Value> {
        self.0.iter_mut().find(|(k, _)| k == key).map(|(_, v)| v)
    }

    pub fn set(&mut self, key: impl Into<String>, value: Value) {
        let key = key.into();
        match self.get_mut(&key) {
            Some(slot) => *slot = value,
            None => self.0.push((key, value)),
        }
    }

    pub fn iter(&self) -> impl Iterator<Item = (&str, &Value)> {
        self.0.iter().map(|(k, v)| (k.as_str(), v))
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// The object under `key`, when there is one.
    pub fn object(&self, key: &str) -> Option<&Config> {
        self.get(key).and_then(Value::as_object)
    }

    /// The number under `key`, only when it is a number (`typeof v === 'number'`).
    pub fn number(&self, key: &str) -> Option<f64> {
        self.get(key).and_then(Value::as_number)
    }

    /// The string under `key`, only when it is a string.
    pub fn str(&self, key: &str) -> Option<&str> {
        self.get(key).and_then(Value::as_str)
    }

    /// The boolean under `key`, only when it is a boolean.
    pub fn bool(&self, key: &str) -> Option<bool> {
        self.get(key).and_then(Value::as_bool)
    }

    /// Copies `source` over this, object by object.
    pub fn merge(&mut self, source: &Config) {
        for (key, value) in &source.0 {
            if matches!(key.as_str(), "__proto__" | "constructor" | "prototype") {
                continue;
            }
            match value {
                Value::Object(from) => {
                    if let Some(Value::Object(into)) = self.get_mut(key) {
                        into.merge(from);
                    } else {
                        let mut into = Config::new();
                        into.merge(from);
                        self.set(key.clone(), Value::Object(into));
                    }
                }
                _ => self.set(key.clone(), value.clone()),
            }
        }
    }
}

impl Value {
    pub fn as_object(&self) -> Option<&Config> {
        if let Value::Object(o) = self { Some(o) } else { None }
    }

    pub fn as_array(&self) -> Option<&[Value]> {
        if let Value::Array(a) = self { Some(a) } else { None }
    }

    pub fn as_number(&self) -> Option<f64> {
        if let Value::Number(n) = self { Some(*n) } else { None }
    }

    pub fn as_str(&self) -> Option<&str> {
        if let Value::String(s) = self { Some(s) } else { None }
    }

    pub fn as_bool(&self) -> Option<bool> {
        if let Value::Bool(b) = self { Some(*b) } else { None }
    }

    /// Whether `if (value)` runs.
    pub fn truthy(&self) -> bool {
        match self {
            Value::Null => false,
            Value::Bool(b) => *b,
            Value::Number(n) => *n != 0.0 && !n.is_nan(),
            Value::String(s) => !s.is_empty(),
            Value::Array(_) | Value::Object(_) => true,
        }
    }

    /// `String(value)`.
    pub fn string(&self) -> String {
        match self {
            Value::Null => "null".into(),
            Value::Bool(b) => b.to_string(),
            Value::Number(n) => js::string(*n),
            Value::String(s) => s.clone(),
            Value::Array(items) => {
                let items: Vec<String> = items.iter().map(|v| if *v == Value::Null { String::new() } else { v.string() }).collect();
                items.join(",")
            }
            Value::Object(_) => "[object Object]".into(),
        }
    }

    /// `JSON.stringify(value)`.
    pub fn json(&self) -> String {
        match self {
            Value::Number(n) if !n.is_finite() => "null".into(),
            Value::Null | Value::Bool(_) | Value::Number(_) => self.string(),
            Value::String(text) => json_string(text),
            Value::Array(items) => text!("[{}]", items.iter().map(Value::json).collect::<Vec<_>>().join(",")),
            Value::Object(fields) => {
                let fields: Vec<String> = fields.iter().map(|(key, value)| text!("{}:{}", json_string(key), value.json())).collect();
                text!("{{{}}}", fields.join(","))
            }
        }
    }

    /// `Number(value)`.
    pub fn number(&self) -> f64 {
        match self {
            Value::Null => 0.0,
            Value::Bool(b) => f64::from(u8::from(*b)),
            Value::Number(n) => *n,
            Value::Object(_) => f64::NAN,
            Value::String(_) | Value::Array(_) => js::number(&self.string()),
        }
    }
}

/// `JSON.stringify` of a string.
pub fn json_string(text: &str) -> String {
    let mut out = String::from("\"");
    for c in text.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\u{8}' => out.push_str("\\b"),
            '\u{c}' => out.push_str("\\f"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '\0'..='\x1f' => out.push_str(&text!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out + "\""
}

/// `JSON.parse`; `None` for text that is not JSON.
pub fn parse_json(text: &str) -> Option<Value> {
    let mut json = Json { text, at: 0 };
    let value = json.value(0)?;
    json.blanks();
    (json.at == text.len()).then_some(value)
}

struct Json<'a> {
    text: &'a str,
    at: usize,
}

impl Json<'_> {
    fn peek(&self) -> Option<u8> {
        self.text.as_bytes().get(self.at).copied()
    }

    fn blanks(&mut self) {
        while matches!(self.peek(), Some(b' ' | b'\t' | b'\n' | b'\r')) {
            self.at += 1;
        }
    }

    fn eat(&mut self, token: &str) -> bool {
        let found = self.text[self.at..].starts_with(token);
        if found {
            self.at += token.len();
        }
        found
    }

    fn value(&mut self, depth: usize) -> Option<Value> {
        if depth > 128 {
            return None;
        }
        self.blanks();
        match self.peek()? {
            b'{' => {
                self.at += 1;
                let mut out = Config::new();
                self.blanks();
                if self.eat("}") {
                    return Some(Value::Object(out));
                }
                loop {
                    self.blanks();
                    let key = self.string()?;
                    self.blanks();
                    if !self.eat(":") {
                        return None;
                    }
                    let value = self.value(depth + 1)?;
                    out.set(key, value);
                    self.blanks();
                    if self.eat("}") {
                        return Some(Value::Object(out));
                    }
                    if !self.eat(",") {
                        return None;
                    }
                }
            }
            b'[' => {
                self.at += 1;
                let mut out = Vec::new();
                self.blanks();
                if self.eat("]") {
                    return Some(Value::Array(out));
                }
                loop {
                    out.push(self.value(depth + 1)?);
                    self.blanks();
                    if self.eat("]") {
                        return Some(Value::Array(out));
                    }
                    if !self.eat(",") {
                        return None;
                    }
                }
            }
            b'"' => self.string().map(Value::String),
            b't' => self.eat("true").then_some(Value::Bool(true)),
            b'f' => self.eat("false").then_some(Value::Bool(false)),
            b'n' => self.eat("null").then_some(Value::Null),
            _ => {
                let found = crate::regex!(r"^-?(?:0|[1-9][0-9]*)(?:\.[0-9]+)?(?:[eE][-+]?[0-9]+)?").find(&self.text[self.at..])?;
                self.at += found.end();
                found.as_str().parse().ok().map(Value::Number)
            }
        }
    }

    fn unit(&mut self) -> Option<u16> {
        let digits = self.text.get(self.at..self.at + 4)?;
        if !digits.bytes().all(|b| b.is_ascii_hexdigit()) {
            return None;
        }
        self.at += 4;
        u16::from_str_radix(digits, 16).ok()
    }

    fn string(&mut self) -> Option<String> {
        if !self.eat("\"") {
            return None;
        }
        let mut out = String::new();
        loop {
            let c = js::char_at(self.text, self.at)?;
            self.at += c.len_utf8();
            match c {
                '"' => return Some(out),
                '\0'..='\x1f' => return None,
                '\\' => {
                    let e = self.peek()?;
                    self.at += 1;
                    match e {
                        b'"' | b'\\' | b'/' => out.push(e as char),
                        b'b' => out.push('\u{8}'),
                        b'f' => out.push('\u{c}'),
                        b'n' => out.push('\n'),
                        b'r' => out.push('\r'),
                        b't' => out.push('\t'),
                        b'u' => {
                            let mut units = vec![self.unit()?];
                            if (0xd800..0xdc00).contains(&units[0]) && self.eat("\\u") {
                                units.push(self.unit()?);
                            }
                            out.push_str(&String::from_utf16_lossy(&units));
                        }
                        _ => return None,
                    }
                }
                _ => out.push(c),
            }
        }
    }
}
