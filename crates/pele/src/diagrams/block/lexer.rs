use crate::js;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum T {
    End,
    Error,
    Key,
    IdBlock,
    Columns,
    MdStr,
    Str,
    SpaceBlock,
    Default,
    LinkStyle,
    Interpolate,
    ClassDef,
    DefaultClassDefId,
    ClassDefId,
    ClassDefStyleOpts,
    Class,
    ClassEntityIds,
    StyleClass,
    Style,
    StyleEntityIds,
    StyleDefinitionData,
    AccTitle,
    AccTitleValue,
    AccDescr,
    AccDescrValue,
    AccDescrMultilineValue,
    BlockEnd,
    NodeDStart,
    NodeDEnd,
    BlockArrowStart,
    BlockArrowEnd,
    Dir,
    NodeId,
    Link,
    StartLink,
    LinkLabel,
    Size,
    Eof,
}

impl T {
    // As the generated parser prints them.
    pub fn name(self) -> &'static str {
        match self {
            T::End => "$end",
            T::Error => "INVALID",
            T::Key => "BLOCK_DIAGRAM_KEY",
            T::IdBlock => "id-block",
            T::Columns => "COLUMNS",
            T::MdStr => "MD_STR",
            T::Str => "STR",
            T::SpaceBlock => "SPACE_BLOCK",
            T::Default => "DEFAULT",
            T::LinkStyle => "LINKSTYLE",
            T::Interpolate => "INTERPOLATE",
            T::ClassDef => "classDef",
            T::DefaultClassDefId => "DEFAULT_CLASSDEF_ID",
            T::ClassDefId => "CLASSDEF_ID",
            T::ClassDefStyleOpts => "CLASSDEF_STYLEOPTS",
            T::Class => "class",
            T::ClassEntityIds => "CLASSENTITY_IDS",
            T::StyleClass => "STYLECLASS",
            T::Style => "style",
            T::StyleEntityIds => "STYLE_ENTITY_IDS",
            T::StyleDefinitionData => "STYLE_DEFINITION_DATA",
            T::AccTitle => "acc_title",
            T::AccTitleValue => "acc_title_value",
            T::AccDescr => "acc_descr",
            T::AccDescrValue => "acc_descr_value",
            T::AccDescrMultilineValue => "acc_descr_multiline_value",
            T::BlockEnd => "end",
            T::NodeDStart => "NODE_DSTART",
            T::NodeDEnd => "NODE_DEND",
            T::BlockArrowStart => "BLOCK_ARROW_START",
            T::BlockArrowEnd => "BLOCK_ARROW_END",
            T::Dir => "DIR",
            T::NodeId => "NODE_ID",
            T::Link => "LINK",
            T::StartLink => "START_LINK",
            T::LinkLabel => "LINK_LABEL",
            T::Size => "SIZE",
            T::Eof => "EOF",
        }
    }
}

pub struct Token {
    pub kind: T,
    pub text: String,
    pub start: usize,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum S {
    Initial,
    String,
    MdString,
    Node,
    BlockArrow,
    ArrowDir,
    LLabel,
    ClassDef,
    ClassDefId,
    Class,
    ClassStyle,
    StyleStmnt,
    StyleDefinition,
    AccTitle,
    AccDescr,
    AccDescrMultiline,
}

const DIRECTIONS: [&str; 6] = ["right", "left", "x", "y", "up", "down"];

fn is_word(c: Option<u8>) -> bool {
    c.is_some_and(|c| js::is_word(c as char))
}

// Characters that end a node id: ( ) [ { } < > - : = and whitespace.
fn id_stop(c: char) -> bool {
    matches!(c, '(' | ')' | '[' | '{' | '}' | '<' | '>' | '-' | ':' | '=') || js::is_space(c)
}

struct Lexer<'a> {
    src: &'a str,
    b: &'a [u8],
    tokens: Vec<Token>,
    stack: Vec<S>,
    state: S,
    p: usize,
}

impl Lexer<'_> {
    fn at(&self, q: usize) -> Option<u8> {
        self.b.get(q).copied()
    }

    fn starts(&self, q: usize, text: &str) -> bool {
        self.b.get(q..).is_some_and(|rest| rest.starts_with(text.as_bytes()))
    }

    fn put(&mut self, kind: T, text: String, end: usize) -> bool {
        self.tokens.push(Token { kind, text, start: self.p });
        self.p = end;
        true
    }

    fn emit(&mut self, kind: T, end: usize) -> bool {
        let text = self.src[self.p..end].to_string();
        self.put(kind, text, end)
    }

    fn push(&mut self, s: S) {
        self.stack.push(self.state);
        self.state = s;
    }

    fn pop(&mut self) {
        if let Some(s) = self.stack.pop() {
            self.state = s;
        }
    }

    fn ws(&self, q: usize) -> usize {
        match self.src.get(q..) {
            Some(rest) => q + rest.len() - js::trim_start(rest).len(),
            None => q,
        }
    }

    fn digits(&self, q: usize) -> usize {
        q + self.b.get(q..).map_or(0, |rest| rest.iter().take_while(|c| c.is_ascii_digit()).count())
    }

    fn word(&self, q: usize) -> usize {
        q + self.b.get(q..).map_or(0, |rest| rest.iter().take_while(|&&c| js::is_word(c as char)).count())
    }

    fn keyword(&self, text: &str) -> bool {
        self.starts(self.p, text) && !is_word(self.at(self.p + text.len()))
    }

    fn quote(&mut self) -> bool {
        if self.at(self.p + 1) == Some(b'`') {
            self.push(S::MdString);
            self.p += 2;
        } else {
            self.push(S::String);
            self.p += 1;
        }
        true
    }

    // End of `.+-[xo>]?` at q.
    fn dotted(&self, mut q: usize) -> Option<usize> {
        if self.at(q) != Some(b'.') {
            return None;
        }
        while self.at(q) == Some(b'.') {
            q += 1;
        }
        if self.at(q) != Some(b'-') {
            return None;
        }
        Some(if matches!(self.at(q + 1), Some(b'x' | b'o' | b'>')) { q + 2 } else { q + 1 })
    }

    // End of a complete link at q, before its trailing whitespace.
    fn link_end(&self, mut q: usize) -> Option<usize> {
        if matches!(self.at(q), Some(b'x' | b'o' | b'<')) {
            q += 1;
        }
        let line = self.at(q);
        if line == Some(b'.') {
            return self.dotted(q);
        }
        if line != Some(b'-') && line != Some(b'=') {
            return None;
        }
        let mut k = q + 1;
        while self.at(k) == line {
            k += 1;
        }
        if k - q == 1 {
            return if line == Some(b'-') { self.dotted(k) } else { None };
        }
        if matches!(self.at(k), Some(b'x' | b'o' | b'>')) {
            return Some(k + 1);
        }
        (k - q >= 3).then_some(k)
    }

    fn link(&mut self) -> bool {
        if let Some(e) = self.link_end(self.p) {
            return self.emit(T::Link, self.ws(e));
        }
        let q = if self.at(self.p) == Some(b'<') { self.p + 1 } else { self.p };
        let (a, b) = (self.at(q), self.at(q + 1));
        if (a == Some(b'-') && matches!(b, Some(b'-' | b'.'))) || (a == Some(b'=') && b == Some(b'=')) {
            self.push(S::LLabel);
            return self.emit(T::StartLink, self.ws(q + 2));
        }
        false
    }

    fn line_state(&mut self, kind: T) -> bool {
        let e = js::index_of(self.src, "\n", self.p).unwrap_or(self.src.len());
        self.pop();
        self.emit(kind, e)
    }

    // `\w+(,\s*\w+)*`
    fn id_list(&mut self, kind: T, next: S) -> bool {
        let mut k = self.word(self.p);
        if k == self.p {
            return false;
        }
        while self.at(k) == Some(b',') {
            let from = self.ws(k + 1);
            let to = self.word(from);
            if to == from {
                break;
            }
            k = to;
        }
        self.state = next;
        self.emit(kind, k)
    }

    fn node_start(&mut self, end: usize) -> bool {
        self.push(S::Node);
        self.emit(T::NodeDStart, end)
    }

    fn initial(&mut self, c: char) -> bool {
        let p = self.p;
        if js::is_space(c) {
            self.p = self.ws(p + c.len_utf8());
            return true;
        }
        let d = self.at(p + 1);
        match self.b[p] {
            b'b' if self.starts(p, "block") => {
                if self.keyword("block-beta") {
                    return self.emit(T::Key, p + 10);
                }
                if self.at(p + 5) == Some(b':') {
                    return self.emit(T::IdBlock, p + 6);
                }
                if !is_word(self.at(p + 5)) {
                    return self.emit(T::Key, p + 5);
                }
            }
            b'c' if self.starts(p, "columns") => {
                let q = self.ws(p + 7);
                if q > p + 7 {
                    if self.starts(q, "auto") && !is_word(self.at(q + 4)) {
                        return self.put(T::Columns, "-1".into(), q + 4);
                    }
                    let e = self.digits(q);
                    if e > q {
                        return self.put(T::Columns, self.src[q..e].into(), e);
                    }
                }
            }
            b'c' if self.starts(p, "class") => {
                let def = self.starts(p + 5, "Def");
                let from = if def { p + 8 } else { p + 5 };
                let q = self.ws(from);
                if q > from {
                    self.push(if def { S::ClassDef } else { S::Class });
                    return self.emit(if def { T::ClassDef } else { T::Class }, q);
                }
            }
            b'"' => return self.quote(),
            b's' if self.starts(p, "space") => {
                if self.at(p + 5) == Some(b':') {
                    let e = self.digits(p + 6);
                    if e > p + 6 {
                        return self.put(T::SpaceBlock, self.src[p + 6..e].into(), e);
                    }
                }
                if !is_word(self.at(p + 5)) {
                    return self.put(T::SpaceBlock, "1".into(), p + 5);
                }
            }
            b's' if self.starts(p, "style") => {
                let q = self.ws(p + 5);
                if q > p + 5 {
                    self.push(S::StyleStmnt);
                    return self.emit(T::Style, q);
                }
            }
            b'd' if self.keyword("default") => return self.emit(T::Default, p + 7),
            b'l' if self.keyword("linkStyle") => return self.emit(T::LinkStyle, p + 9),
            b'i' if self.keyword("interpolate") => return self.emit(T::Interpolate, p + 11),
            b'a' if self.starts(p, "accTitle") => {
                let q = self.ws(p + 8);
                if self.at(q) == Some(b':') {
                    self.push(S::AccTitle);
                    return self.emit(T::AccTitle, self.ws(q + 1));
                }
            }
            b'a' if self.starts(p, "accDescr") => {
                let q = self.ws(p + 8);
                match self.at(q) {
                    Some(b':') => {
                        self.push(S::AccDescr);
                        return self.emit(T::AccDescr, self.ws(q + 1));
                    }
                    Some(b'{') => {
                        self.push(S::AccDescrMultiline);
                        self.p = self.ws(q + 1);
                        return true;
                    }
                    _ => {}
                }
            }
            b'e' if self.keyword("end") => return self.emit(T::BlockEnd, self.ws(p + 3)),
            b'-' if d == Some(b')') => return self.node_start(p + 2),
            b'-' | b'=' => return self.link(),
            b'<' if d == Some(b'[') => {
                self.push(S::BlockArrow);
                return self.emit(T::BlockArrowStart, p + 2);
            }
            b'<' => return self.link(),
            b'(' => {
                let len = match d {
                    Some(b'-' | b'[') => 2,
                    Some(b'(') if self.at(p + 2) == Some(b'(') => 3,
                    Some(b'(') => 2,
                    _ => 1,
                };
                return self.node_start(p + len);
            }
            c @ (b')' | b'{') => return self.node_start(if d == Some(c) { p + 2 } else { p + 1 }),
            b'>' => return self.node_start(p + 1),
            b'[' => {
                let two = matches!(d, Some(b'[' | b'|' | b'(' | b'\\' | b'/'));
                return self.node_start(if two { p + 2 } else { p + 1 });
            }
            b':' => {
                let e = self.digits(p + 1);
                return e > p + 1 && self.put(T::Size, self.src[p + 1..e].into(), e);
            }
            _ => {}
        }
        let q = self.src[p..].find(id_stop).map_or(self.src.len(), |at| p + at);
        q > p && self.emit(T::NodeId, q)
    }

    fn node_end(&mut self, c: u8) -> bool {
        let p = self.p;
        let d = self.at(p + 1);
        let len = match c {
            b'"' => return self.quote(),
            b'(' => match d {
                Some(b'-') => 2,
                Some(b'(') if self.at(p + 2) == Some(b'(') => 3,
                Some(b'(') => 2,
                _ => 1,
            },
            b')' => match d {
                Some(b')') if self.at(p + 2) == Some(b')') => 3,
                Some(b')' | b']') => 2,
                _ => 1,
            },
            b'}' if d == Some(b'}') => 2,
            b'}' => 1,
            b'-' if d == Some(b')') => 2,
            b']' if matches!(d, Some(b']' | b')' | b'>')) => 2,
            b']' => 1,
            b'\\' | b'/' if d == Some(b']') => 2,
            _ => 0,
        };
        if len == 0 {
            return false;
        }
        self.pop();
        self.emit(T::NodeDEnd, p + len)
    }

    fn arrow_dir(&mut self, c: u8) -> bool {
        let p = self.p;
        if c == b')' {
            self.pop();
            self.pop();
            return self.put(T::BlockArrowEnd, "]>".into(), self.ws(p + 1));
        }
        let comma = c == b',';
        let from = self.ws(if comma { p + 1 } else { p });
        for dir in DIRECTIONS {
            if self.starts(from, dir) {
                let e = self.ws(from + dir.len());
                return self.put(T::Dir, self.src[if comma { from } else { p }..e].into(), e);
            }
        }
        false
    }

    fn step(&mut self, ch: char) -> bool {
        let p = self.p;
        let c = self.b[p];
        let n = self.src.len();
        match self.state {
            S::Initial => self.initial(ch),
            S::String => {
                if c == b'"' {
                    self.pop();
                    self.p += 1;
                } else {
                    let e = js::index_of(self.src, "\"", p).unwrap_or(n);
                    self.emit(T::Str, e);
                }
                true
            }
            S::MdString => {
                if c == b'`' {
                    let ok = self.at(p + 1) == Some(b'"');
                    if ok {
                        self.pop();
                        self.p += 2;
                    }
                    ok
                } else if c == b'"' {
                    false
                } else {
                    let q = p + 1 + self.b[p + 1..].iter().take_while(|&&c| c != b'`' && c != b'"').count();
                    self.emit(T::MdStr, q)
                }
            }
            S::Node => self.node_end(c),
            S::BlockArrow => {
                if c == b'"' {
                    self.quote()
                } else if c == b']' && self.at(p + 1) == Some(b'>') {
                    let q = self.ws(p + 2);
                    let ok = self.at(q) == Some(b'(');
                    if ok {
                        self.push(S::ArrowDir);
                        self.p = q + 1;
                    }
                    ok
                } else {
                    false
                }
            }
            S::ArrowDir => self.arrow_dir(c),
            S::LLabel => {
                if c == b'"' {
                    if self.at(p + 1) == Some(b'`') {
                        self.quote();
                    } else {
                        self.emit(T::LinkLabel, p + 1);
                        self.push(S::String);
                    }
                    true
                } else {
                    match self.link_end(self.ws(p)) {
                        Some(e) => {
                            self.pop();
                            self.emit(T::Link, self.ws(e))
                        }
                        None => false,
                    }
                }
            }
            S::ClassDef => {
                let mut kind = T::DefaultClassDefId;
                let mut k = if self.starts(p, "DEFAULT") { p + 7 } else { p };
                let mut q = self.ws(k);
                if k == p || q == k {
                    kind = T::ClassDefId;
                    k = self.word(p);
                    q = self.ws(k);
                }
                let ok = k > p && q > k;
                if ok {
                    self.state = S::ClassDefId;
                    self.emit(kind, q);
                }
                ok
            }
            S::ClassDefId => self.line_state(T::ClassDefStyleOpts),
            S::Class => self.id_list(T::ClassEntityIds, S::ClassStyle),
            S::ClassStyle => self.line_state(T::StyleClass),
            S::StyleStmnt => self.id_list(T::StyleEntityIds, S::StyleDefinition),
            S::StyleDefinition => self.line_state(T::StyleDefinitionData),
            S::AccTitle => self.line_state(T::AccTitleValue),
            S::AccDescr => self.line_state(T::AccDescrValue),
            S::AccDescrMultiline => {
                if c == b'}' {
                    self.pop();
                    self.p += 1;
                } else {
                    let e = js::index_of(self.src, "}", p).unwrap_or(n);
                    self.emit(T::AccDescrMultilineValue, e);
                }
                true
            }
        }
    }
}

pub fn tokenize(src: &str) -> Vec<Token> {
    let n = src.len();
    let mut lx = Lexer { src, b: src.as_bytes(), tokens: Vec::new(), stack: Vec::new(), state: S::Initial, p: 0 };
    loop {
        let Some(c) = src[lx.p..].chars().next() else {
            let kind = match lx.state {
                S::Initial => Some(T::Eof),
                S::String => Some(T::Str),
                S::ClassDefId => Some(T::ClassDefStyleOpts),
                S::ClassStyle => Some(T::StyleClass),
                S::StyleDefinition => Some(T::StyleDefinitionData),
                S::AccTitle => Some(T::AccTitleValue),
                S::AccDescr => Some(T::AccDescrValue),
                S::AccDescrMultiline => Some(T::AccDescrMultilineValue),
                _ => None,
            };
            lx.p = n;
            if let Some(kind) = kind {
                lx.put(kind, String::new(), n);
            }
            break;
        };
        if !lx.step(c) {
            lx.tokens.push(Token { kind: T::Error, text: String::new(), start: lx.p });
            return lx.tokens;
        }
    }
    lx.tokens.push(Token { kind: T::End, text: String::new(), start: n });
    lx.tokens
}
