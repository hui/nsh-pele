use super::tokens::T;
use crate::js::{self, is_space, is_word};
use crate::util::unicode::is_unicode_letter;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum S {
    Initial,
    String,
    Bqstring,
    Generic,
    CallbackName,
    CallbackArgs,
    AccTitle,
    AccDescr,
    AccDescrMultiline,
    Cls,
    ClassBody,
    Namespace,
    NamespaceBody,
}

impl S {
    // The token each state gives at the end of input, before the parser sees the end itself.
    fn at_end(self) -> T {
        match self {
            S::Initial | S::Bqstring | S::Cls | S::Namespace => T::Eof,
            S::String => T::Str,
            S::Generic => T::GenericType,
            S::CallbackName => T::CallbackName,
            S::CallbackArgs => T::CallbackArgs,
            S::AccTitle => T::AccTitleValue,
            S::AccDescr => T::AccDescrValue,
            S::AccDescrMultiline => T::AccDescrMultilineValue,
            S::ClassBody | S::NamespaceBody => T::EofInStruct,
        }
    }
}

const DIRECTIONS: [(&str, T); 4] = [("TB", T::DirectionTb), ("BT", T::DirectionBt), ("RL", T::DirectionRl), ("LR", T::DirectionLr)];

struct Lexer<'a> {
    src: &'a str,
    b: &'a [u8],
    n: usize,
    out: Lexed<'a>,
    stack: Vec<S>,
    state: S,
    p: usize,
    dir_next: Option<usize>,
    line_end: Option<usize>,
    dir_failed: usize,
}

impl<'a> Lexer<'a> {
    fn byte(&self, at: usize) -> u8 {
        self.b.get(at).copied().unwrap_or(0)
    }

    fn emit(&mut self, kind: T, s: usize, e: usize) -> bool {
        self.out.types.push(kind);
        self.out.texts.push(&self.src[s..e]);
        self.out.starts.push(s);
        self.p = e;
        true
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

    fn kw(&self, word: &str) -> bool {
        self.src[self.p..].starts_with(word) && !is_word(self.byte(self.p + word.len()) as char)
    }

    fn skip_ws(&self, mut q: usize) -> usize {
        while let Some(c) = js::char_at(self.src, q).filter(|&c| is_space(c)) {
            q += c.len_utf8();
        }
        q
    }

    fn until(&self, ch: &str) -> usize {
        js::index_of(self.src, ch, self.p).unwrap_or(self.n)
    }

    // A run of whitespace is a NEWLINE up to its last line feed; the rest is skipped.
    fn space(&mut self, leaves: bool) {
        let mut q = self.p;
        let mut k = None;
        while let Some(c) = js::char_at(self.src, q).filter(|&c| is_space(c)) {
            if c == '\n' {
                k = Some(q);
            }
            q += c.len_utf8();
        }
        let Some(k) = k else {
            self.p = q;
            return;
        };
        if leaves {
            self.pop();
        }
        self.emit(T::Newline, self.p, k + 1);
    }

    // The keywords that every state recognizes, even inside generics and backtick names.
    fn keyword(&mut self, c: u8) -> bool {
        let p = self.p;
        match c {
            b'c' => {
                if self.kw("cssClass") {
                    return self.emit(T::CssClass, p, p + 8);
                }
                if self.kw("callback") {
                    return self.emit(T::Callback, p, p + 8);
                }
                if self.kw("click") {
                    return self.emit(T::Click, p, p + 5);
                }
            }
            b'l' if self.kw("link") => return self.emit(T::Link, p, p + 4),
            b'n' => {
                if self.kw("note for") {
                    return self.emit(T::NoteFor, p, p + 8);
                }
                if self.kw("note") {
                    return self.emit(T::Note, p, p + 4);
                }
            }
            b'<' if self.byte(p + 1) == b'<' => return self.emit(T::AnnotationStart, p, p + 2),
            b'>' if self.byte(p + 1) == b'>' => return self.emit(T::AnnotationEnd, p, p + 2),
            b'h' if self.kw("href") => return self.emit(T::Href, p, p + 4),
            _ => {}
        }
        false
    }

    fn common(&mut self, c: u8) -> bool {
        if self.keyword(c) {
            return true;
        }
        let p = self.p;
        let d = self.byte(p + 1);
        match c {
            b'"' => {
                self.push(S::String);
                self.p += 1;
                return true;
            }
            b'~' => {
                self.push(S::Generic);
                self.p += 1;
                return true;
            }
            b'`' => {
                self.push(S::Bqstring);
                self.p += 1;
                return true;
            }
            b'_' => {
                for target in ["_self", "_blank", "_parent", "_top"] {
                    if self.kw(target) {
                        return self.emit(T::LinkTarget, p, p + target.len());
                    }
                }
            }
            b'<' => return if d == b'|' { self.emit(T::Extension, p, p + 2) } else { self.emit(T::Dependency, p, p + 1) },
            b'|' => return d == b'>' && self.emit(T::Extension, p, p + 2),
            b'>' => return self.emit(T::Dependency, p, p + 1),
            b'*' => return self.emit(T::Composition, p, p + 1),
            b'o' if !is_word(d as char) => return self.emit(T::Aggregation, p, p + 1),
            b'(' => return d == b')' && self.emit(T::Lollipop, p, p + 2),
            b'-' => return if d == b'-' { self.emit(T::Line, p, p + 2) } else { self.emit(T::Minus, p, p + 1) },
            b'.' => return if d == b'.' { self.emit(T::DottedLine, p, p + 2) } else { self.emit(T::Dot, p, p + 1) },
            b':' => {
                let mut q = p + 1;
                while q < self.n && !matches!(self.b[q], b':' | b'\n' | b';') {
                    q += 1;
                }
                if q > p + 1 {
                    return self.emit(T::Label, p, q);
                }
                return d == b':' && self.byte(p + 2) == b':' && self.emit(T::StyleSeparator, p, p + 3);
            }
            b'+' => return self.emit(T::Plus, p, p + 1),
            b'%' => return self.emit(T::Pct, p, p + 1),
            b'=' => return self.emit(T::Equals, p, p + 1),
            b'[' => return self.emit(T::Sqs, p, p + 1),
            b']' => return self.emit(T::Sqe, p, p + 1),
            b'!' | b'#' | b'$' | b'&' | b'\'' | b',' | b'?' | b'\\' | b'/' => return self.emit(T::Punctuation, p, p + 1),
            _ => {}
        }
        if is_word(c as char) {
            let mut q = p + 1;
            while is_word(self.byte(q) as char) {
                q += 1;
            }
            return self.emit(T::Alpha, p, q);
        }
        match js::char_at(self.src, p) {
            Some(ch) if is_unicode_letter(ch) => self.emit(T::UnicodeText, p, p + ch.len_utf8()),
            _ => false,
        }
    }

    // `.*direction\s+XX[^\n]*`, sticky at `p`: the last `direction` on this line that is followed
    // by one of the four.
    fn direction(&mut self) -> bool {
        let p = self.p;
        if p < self.dir_failed {
            return false;
        }
        if self.dir_next.is_some_and(|at| at < p) {
            self.dir_next = js::index_of(self.src, "direction", p);
        }
        let Some(next) = self.dir_next else { return false };
        let line_end = match self.line_end.filter(|&end| end >= p) {
            Some(end) => end,
            None => {
                let end = self.src[p..].find(js::is_line_end).map_or(self.n, |at| p + at);
                self.line_end = Some(end);
                end
            }
        };
        if next >= line_end {
            return false;
        }
        let line = &self.src[p..line_end];
        for (word, kind) in DIRECTIONS {
            for (at, _) in line.rmatch_indices("direction") {
                let after = p + at + 9;
                let rest = self.skip_ws(after);
                if rest > after && self.src[rest..].starts_with(word) {
                    let end = js::index_of(self.src, "\n", rest + 2).unwrap_or(self.n);
                    return self.emit(kind, p, end);
                }
            }
        }
        // No direction statement starts anywhere in the rest of this line either.
        self.dir_failed = line_end;
        false
    }

    fn initial(&mut self, c: u8) -> bool {
        if self.direction() {
            return true;
        }
        let p = self.p;
        if js::char_at(self.src, p).is_some_and(is_space) {
            self.space(false);
            return true;
        }
        match c {
            b'%' if self.byte(p + 1) == b'%' => {
                let mut e = self.until("\n");
                while e < self.n && matches!(self.b[e], b'\n' | b'\r') {
                    e += 1;
                }
                self.p = e;
                return true;
            }
            b'a' => {
                let rest = &self.src[p..];
                let title = rest.starts_with("accTitle");
                if title || rest.starts_with("accDescr") {
                    let q = self.skip_ws(p + 8);
                    match self.byte(q) {
                        b':' => {
                            let end = self.skip_ws(q + 1);
                            self.emit(if title { T::AccTitle } else { T::AccDescr }, p, end);
                            self.push(if title { S::AccTitle } else { S::AccDescr });
                            return true;
                        }
                        b'{' if !title => {
                            self.p = self.skip_ws(q + 1);
                            self.push(S::AccDescrMultiline);
                            return true;
                        }
                        _ => {}
                    }
                }
            }
            b'c' => {
                if self.kw("classDiagram-v2") {
                    return self.emit(T::ClassDiagram, p, p + 15);
                }
                if self.kw("classDiagram") {
                    return self.emit(T::ClassDiagram, p, p + 12);
                }
                if self.src[p..].starts_with("call") && js::char_at(self.src, p + 4).is_some_and(is_space) {
                    self.p = self.skip_ws(p + 4);
                    self.push(S::CallbackName);
                    return true;
                }
                if self.kw("classDef") {
                    return self.emit(T::ClassDef, p, p + 8);
                }
                if self.kw("class") {
                    self.push(S::Cls);
                    return self.emit(T::Class, p, p + 5);
                }
            }
            b'[' if self.src[p + 1..].starts_with("*]") => return self.emit(T::EdgeState, p, p + 3),
            b's' if self.kw("style") => return self.emit(T::Style, p, p + 5),
            b'n' if self.kw("namespace") => {
                self.push(S::Namespace);
                return self.emit(T::Namespace, p, p + 9);
            }
            b',' => return self.emit(T::Comma, p, p + 1),
            b'#' => return self.emit(T::Brkt, p, p + 1),
            _ => {}
        }
        self.common(c) || (c == b':' && self.emit(T::Colon, p, p + 1))
    }

    fn step(&mut self, c: u8) -> bool {
        let p = self.p;
        match self.state {
            S::Initial => return self.initial(c),
            S::Cls => match c {
                b'}' => {
                    self.pop();
                    self.pop();
                    self.emit(T::StructStop, p, p + 1);
                }
                b'{' => {
                    self.push(S::ClassBody);
                    self.emit(T::StructStart, p, p + 1);
                }
                _ if js::char_at(self.src, p).is_some_and(is_space) => self.space(true),
                _ => return self.common(c),
            },
            S::ClassBody => match c {
                b'"' => {
                    self.push(S::String);
                    self.p += 1;
                }
                b'}' => {
                    self.pop();
                    self.emit(T::StructStop, p, p + 1);
                }
                b'[' if self.src[p + 1..].starts_with("*]") => _ = self.emit(T::EdgeState, p, p + 3),
                b'{' => _ = self.emit(T::OpenInStruct, p, p + 1),
                b'\n' => self.p += 1,
                _ => {
                    let from = p + js::char_at(self.src, p).map_or(1, char::len_utf8);
                    let q = self.src[from..].find(['{', '}', '\n']).map_or(self.n, |at| from + at);
                    self.emit(T::Member, p, q);
                }
            },
            S::Namespace => match c {
                b'{' => {
                    self.push(S::NamespaceBody);
                    self.emit(T::StructStart, p, p + 1);
                }
                // The brace is read again in the state the namespace was opened from.
                b'}' => self.pop(),
                b'n' if self.kw("namespace") => {
                    self.push(S::Namespace);
                    self.emit(T::Namespace, p, p + 9);
                }
                _ if js::char_at(self.src, p).is_some_and(is_space) => self.space(true),
                _ => return self.common(c),
            },
            S::NamespaceBody => match c {
                b'}' => {
                    self.pop();
                    self.emit(T::StructStop, p, p + 1);
                }
                b'n' if self.kw("namespace") => {
                    self.push(S::Namespace);
                    self.emit(T::Namespace, p, p + 9);
                }
                b'[' if self.src[p + 1..].starts_with("*]") => _ = self.emit(T::EdgeState, p, p + 3),
                b'c' if self.kw("class") => {
                    self.push(S::Cls);
                    self.emit(T::Class, p, p + 5);
                }
                _ if js::char_at(self.src, p).is_some_and(is_space) => self.space(false),
                _ => return self.common(c),
            },
            S::String => {
                if c == b'"' {
                    self.pop();
                    self.p += 1;
                } else {
                    let e = self.until("\"");
                    self.emit(T::Str, p, e);
                }
            }
            S::Generic => {
                if c == b'"' {
                    self.push(S::String);
                    self.p += 1;
                } else if !self.keyword(c) {
                    if c == b'~' {
                        self.pop();
                        self.p += 1;
                    } else {
                        let e = self.until("~");
                        self.emit(T::GenericType, p, e);
                    }
                }
            }
            S::Bqstring => {
                if c == b'"' {
                    self.push(S::String);
                    self.p += 1;
                } else if !self.keyword(c) {
                    if c == b'~' {
                        self.push(S::Generic);
                        self.p += 1;
                    } else if c == b'`' {
                        self.pop();
                        self.p += 1;
                    } else {
                        let e = self.until("`");
                        self.emit(T::BquoteStr, p, e);
                    }
                }
            }
            S::CallbackName => {
                if c == b'(' {
                    let q = self.skip_ws(p + 1);
                    self.pop();
                    if self.byte(q) == b')' {
                        self.p = q + 1;
                    } else {
                        self.push(S::CallbackArgs);
                        self.p += 1;
                    }
                } else {
                    let e = self.until("(");
                    self.emit(T::CallbackName, p, e);
                }
            }
            S::CallbackArgs => {
                if c == b')' {
                    self.pop();
                    self.p += 1;
                } else {
                    let e = self.until(")");
                    self.emit(T::CallbackArgs, p, e);
                }
            }
            S::AccTitle | S::AccDescr => {
                let kind = if self.state == S::AccTitle { T::AccTitleValue } else { T::AccDescrValue };
                let e = self.until("\n");
                self.emit(kind, p, e);
                self.pop();
            }
            S::AccDescrMultiline => {
                if c == b'}' {
                    self.pop();
                    self.p += 1;
                } else {
                    let e = self.until("}");
                    self.emit(T::AccDescrMultilineValue, p, e);
                }
            }
        }
        true
    }
}

pub struct Lexed<'a> {
    pub types: Vec<T>,
    pub texts: Vec<&'a str>,
    pub starts: Vec<usize>,
}

pub fn tokenize(src: &str) -> Lexed<'_> {
    let mut lx = Lexer {
        src,
        b: src.as_bytes(),
        n: src.len(),
        out: Lexed { types: Vec::new(), texts: Vec::new(), starts: Vec::new() },
        stack: Vec::new(),
        state: S::Initial,
        p: 0,
        dir_next: src.find("direction"),
        line_end: None,
        dir_failed: 0,
    };
    loop {
        if lx.p >= lx.n {
            let kind = lx.state.at_end();
            lx.emit(kind, lx.n, lx.n);
            break;
        }
        let c = lx.b[lx.p];
        if !lx.step(c) {
            let p = lx.p;
            lx.emit(T::Error, p, p);
            return lx.out;
        }
    }
    lx.emit(T::End, lx.n, lx.n);
    lx.out
}
