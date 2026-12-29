use crate::diagrams::common::scan::{line_end, word_at};
use crate::js;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum T {
    End,
    Error,
    ErDiagram,
    Eof,
    Newline,
    Colon,
    StyleSeparator,
    BlockStart,
    BlockStop,
    Sqs,
    Sqe,
    AccTitle,
    AccTitleValue,
    AccDescr,
    AccDescrValue,
    AccDescrMultilineValue,
    EndKw,
    Subgraph,
    DirectionTb,
    DirectionBt,
    DirectionRl,
    DirectionLr,
    ClassDef,
    UnicodeText,
    StyleText,
    Comma,
    Class,
    Style,
    Semi,
    Num,
    Brkt,
    EntityName,
    DecimalNum,
    EntityOne,
    AttributeWord,
    AttributeKey,
    Comment,
    ZeroOrOne,
    ZeroOrMore,
    OneOrMore,
    OnlyOne,
    MdParent,
    NonIdentifying,
    Identifying,
    Word,
    // A character no rule names; the grammar gives it meaning only as `?` and `,` inside a block.
    Char,
}

impl T {
    pub fn name(self) -> &'static str {
        match self {
            T::End => "$end",
            T::Error => "INVALID",
            T::ErDiagram => "ER_DIAGRAM",
            T::Eof => "EOF",
            T::Newline => "NEWLINE",
            T::Colon => "COLON",
            T::StyleSeparator => "STYLE_SEPARATOR",
            T::BlockStart => "BLOCK_START",
            T::BlockStop => "BLOCK_STOP",
            T::Sqs => "SQS",
            T::Sqe => "SQE",
            T::AccTitle => "acc_title",
            T::AccTitleValue => "acc_title_value",
            T::AccDescr => "acc_descr",
            T::AccDescrValue => "acc_descr_value",
            T::AccDescrMultilineValue => "acc_descr_multiline_value",
            T::EndKw => "END",
            T::Subgraph => "SUBGRAPH",
            T::DirectionTb => "direction_tb",
            T::DirectionBt => "direction_bt",
            T::DirectionRl => "direction_rl",
            T::DirectionLr => "direction_lr",
            T::ClassDef => "CLASSDEF",
            T::UnicodeText => "UNICODE_TEXT",
            T::StyleText => "STYLE_TEXT",
            T::Comma => "COMMA",
            T::Class => "CLASS",
            T::Style => "STYLE",
            T::Semi => "SEMI",
            T::Num => "NUM",
            T::Brkt => "BRKT",
            T::EntityName => "ENTITY_NAME",
            T::DecimalNum => "DECIMAL_NUM",
            T::EntityOne => "ENTITY_ONE",
            T::AttributeWord => "ATTRIBUTE_WORD",
            T::AttributeKey => "ATTRIBUTE_KEY",
            T::Comment => "COMMENT",
            T::ZeroOrOne => "ZERO_OR_ONE",
            T::ZeroOrMore => "ZERO_OR_MORE",
            T::OneOrMore => "ONE_OR_MORE",
            T::OnlyOne => "ONLY_ONE",
            T::MdParent => "MD_PARENT",
            T::NonIdentifying => "NON_IDENTIFYING",
            T::Identifying => "IDENTIFYING",
            T::Word => "WORD",
            T::Char => "CHAR",
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum S {
    Initial,
    Block,
    BlockBq,
    AccTitle,
    AccDescr,
    AccDescrMultiline,
    Style,
}

const DIRECTIONS: [(&str, T); 4] = [("tb", T::DirectionTb), ("bt", T::DirectionBt), ("rl", T::DirectionRl), ("lr", T::DirectionLr)];

#[derive(Default)]
pub struct Tokens<'a> {
    pub types: Vec<T>,
    pub texts: Vec<&'a str>,
    pub starts: Vec<usize>,
}

fn is_word_at(b: &[u8], at: usize) -> bool {
    b.get(at).is_some_and(|&c| js::is_word(char::from(c)))
}

fn is_digit_at(b: &[u8], at: usize) -> bool {
    b.get(at).is_some_and(u8::is_ascii_digit)
}

// The characters of names outside blocks; of style text, which leaves out `.`.
fn is_text(c: u8, style: bool) -> bool {
    c >= 128 || c.is_ascii_alphanumeric() || matches!(c, b'_' | b'-' | b'*') || (!style && c == b'.')
}

// Mermaid's attribute pattern is case-insensitive, which lets the micro sign into its À-￿ range.
fn is_attr(c: char, start: bool) -> bool {
    if !c.is_ascii() {
        return c >= '\u{c0}' || c == '\u{b5}';
    }
    if start {
        c.is_ascii_alphabetic() || c == '_' || c == '*'
    } else {
        js::is_word(c) || "-*.[](),".contains(c)
    }
}

fn space_at(src: &str, at: usize) -> Option<char> {
    js::char_at(src, at).filter(|&c| js::is_space(c))
}

fn skip_spaces(src: &str, mut at: usize) -> usize {
    while let Some(c) = space_at(src, at) {
        at += c.len_utf8();
    }
    at
}

fn digits(b: &[u8], mut at: usize) -> usize {
    while is_digit_at(b, at) {
        at += 1;
    }
    at
}

fn next_line_end(src: &str, from: usize) -> usize {
    src[from..].find(['\n', '\r', '\u{2028}', '\u{2029}']).map_or(src.len(), |at| at + from)
}

// `accTitle\s*:\s*`, `accDescr\s*:\s*` or `accDescr\s*\{\s*` at `at`.
fn acc(src: &str, at: usize, word: &str, sep: u8) -> Option<usize> {
    if !word_at(src, at, word) {
        return None;
    }
    let q = skip_spaces(src, at + word.len());
    (src.as_bytes().get(q) == Some(&sep)).then(|| skip_spaces(src, q + 1))
}

struct Lexer<'a> {
    src: &'a str,
    out: Tokens<'a>,
    p: usize,
    state: S,
    // What the scans for `direction` and `~` found last, so that no line is searched twice.
    dir_next: Option<Option<usize>>,
    dir_failed: usize,
    line_stop: Option<usize>,
    tilde_next: Option<Option<usize>>,
    tilde_line: Option<usize>,
    tilde_last: Option<usize>,
    ws_next: Option<usize>,
}

impl<'a> Lexer<'a> {
    fn emit(&mut self, kind: T, s: usize, e: usize) {
        self.out.types.push(kind);
        self.out.texts.push(&self.src[s..e]);
        self.out.starts.push(s);
        self.p = e;
    }

    fn byte(&self, at: usize) -> Option<u8> {
        self.src.as_bytes().get(at).copied()
    }

    // A lower-case keyword at p, ignoring case, that ends at a word boundary.
    fn kwb(&self, word: &str) -> bool {
        word_at(self.src, self.p, word) && !is_word_at(self.src.as_bytes(), self.p + word.len())
    }

    // `.*direction\s+XX[^\n]*` at p: the last such statement on the line, through the next line feed.
    fn direction_at(&self, kind: &str, stop: usize) -> Option<usize> {
        let src = self.src;
        let line = &src[self.p..stop];
        let mut end = line.len();
        while let Some(at) = line[..end].rfind(['d', 'D']) {
            end = at;
            let at = self.p + at;
            if !word_at(src, at, "direction") {
                continue;
            }
            let q = skip_spaces(src, at + 9);
            if q > at + 9 && word_at(src, q, kind) {
                return Some(line_end(src, q + 2));
            }
        }
        None
    }

    // A direction statement swallows its whole line, from wherever the lexer stands on it.
    fn direction(&mut self) -> bool {
        let p = self.p;
        let next = match self.dir_next {
            Some(None) => return false,
            Some(Some(next)) if next >= p => next,
            _ => {
                let found = (p..self.src.len()).find(|&at| word_at(self.src, at, "direction"));
                self.dir_next = Some(found);
                match found {
                    Some(next) => next,
                    None => return false,
                }
            }
        };
        if p < self.dir_failed {
            return false;
        }
        let stop = match self.line_stop {
            Some(stop) if stop >= p => stop,
            _ => {
                let stop = next_line_end(self.src, p);
                self.line_stop = Some(stop);
                stop
            }
        };
        if next >= stop {
            return false;
        }
        for (word, kind) in DIRECTIONS {
            if let Some(e) = self.direction_at(word, stop) {
                self.emit(kind, p, e);
                return true;
            }
        }
        self.dir_failed = stop;
        false
    }

    fn quoted(&mut self) {
        let p = self.p;
        let Some(e) = js::index_of(self.src, "\"", p + 1) else {
            self.emit(T::Char, p, p + 1);
            return;
        };
        let name = e > p + 1 && !self.src[p + 1..e].contains(['%', '\\', '\r', '\n', '\x0b', '\x08']);
        self.emit(if name { T::EntityName } else { T::Word }, p, e + 1);
    }

    fn number(&mut self, c: u8) {
        let p = self.p;
        let b = self.src.as_bytes();
        let d = self.byte(p + 1);
        if d == Some(b'+') && (c == b'1' || c == b'0') {
            self.emit(if c == b'1' { T::OneOrMore } else { T::ZeroOrMore }, p, p + 2);
            return;
        }
        let q = digits(b, p + 1);
        if self.byte(q) == Some(b'.') && is_digit_at(b, q + 1) {
            self.emit(T::DecimalNum, p, digits(b, q + 2));
            return;
        }
        if c == b'1' {
            if let Some(space) = space_at(self.src, p + 1) {
                let r = skip_spaces(self.src, p + 1 + space.len_utf8());
                if is_word_at(b, r) || matches!(self.byte(r), Some(b'"' | b'\'')) {
                    self.emit(T::OnlyOne, p, p + 1);
                    return;
                }
            } else if matches!(d, Some(b'-' | b'.')) && matches!(self.byte(p + 2), Some(b'-' | b'.')) {
                self.emit(T::OnlyOne, p, p + 1);
                return;
            }
            if !is_word_at(b, p + 1) {
                self.emit(T::EntityOne, p, p + 1);
                return;
            }
        }
        self.emit(T::Num, p, q);
    }

    fn keyword(&mut self, lc: u8) -> bool {
        let p = self.p;
        let d = self.byte(p + 1);
        let b = self.src.as_bytes();
        let lower_o = || self.byte(p + 1).map(|c| c.to_ascii_lowercase()) == Some(b'o') && !is_word_at(b, p + 2);
        let (kind, len) = match lc {
            b'e' if self.kwb("erdiagram") => (T::ErDiagram, 9),
            b'e' if self.kwb("end") => (T::EndKw, skip_spaces(self.src, p + 3) - p),
            b's' if self.kwb("style") => {
                self.state = S::Style;
                (T::Style, 5)
            }
            b's' if self.kwb("subgraph") => (T::Subgraph, 8),
            b'c' if self.kwb("classdef") => {
                self.state = S::Style;
                (T::ClassDef, 8)
            }
            b'c' if self.kwb("class") => (T::Class, 5),
            b'o' if self.kwb("one or zero") => (T::ZeroOrOne, 11),
            b'o' if self.kwb("one or more") || self.kwb("one or many") => (T::OneOrMore, 11),
            b'o' if self.kwb("one") => (T::OnlyOne, 3),
            b'o' if self.kwb("only one") => (T::OnlyOne, 8),
            b'o' if d == Some(b'|') => (T::ZeroOrOne, 2),
            b'o' if d == Some(b'{') => (T::ZeroOrMore, 2),
            b'o' if self.kwb("optionally to") => (T::NonIdentifying, 13),
            b'z' if self.kwb("zero or one") => (T::ZeroOrOne, 11),
            b'z' if self.kwb("zero or more") || self.kwb("zero or many") => (T::ZeroOrMore, 12),
            b'm' if word_at(self.src, p, "many(0)") => (T::ZeroOrMore, 7),
            b'm' if word_at(self.src, p, "many(1)") => (T::OneOrMore, 7),
            b'm' if self.kwb("many") => (T::ZeroOrMore, 4),
            b't' if self.kwb("to") => (T::Identifying, 2),
            b'u' if matches!(d, Some(b'.' | b'-' | b'|')) => (T::MdParent, 1),
            b'|' if lower_o() => (T::ZeroOrOne, 2),
            b'|' if d == Some(b'|') => (T::OnlyOne, 2),
            b'|' if d == Some(b'{') => (T::OneOrMore, 2),
            b'}' if lower_o() => (T::ZeroOrMore, 2),
            b'}' if d == Some(b'|') => (T::OneOrMore, 2),
            b'.' if matches!(d, Some(b'.' | b'-')) => (T::NonIdentifying, 2),
            b'-' if d == Some(b'-') => (T::Identifying, 2),
            b'-' if d == Some(b'.') => (T::NonIdentifying, 2),
            _ => return false,
        };
        self.emit(kind, p, p + len);
        true
    }

    fn initial(&mut self, c: u8) {
        let p = self.p;
        let src = self.src;
        if c | 32 == b'a' && word_at(src, p, "acc") {
            if let Some(e) = acc(src, p, "acctitle", b':') {
                self.state = S::AccTitle;
                self.emit(T::AccTitle, p, e);
                return;
            }
            if let Some(e) = acc(src, p, "accdescr", b':') {
                self.state = S::AccDescr;
                self.emit(T::AccDescr, p, e);
                return;
            }
            if let Some(e) = acc(src, p, "accdescr", b'{') {
                self.state = S::AccDescrMultiline;
                self.p = e;
                return;
            }
        }
        if self.direction() {
            return;
        }
        match c {
            b' ' | b'\t' | b'\r' => {
                let mut e = p + 1;
                while matches!(self.byte(e), Some(b' ' | b'\t' | b'\r')) {
                    e += 1;
                }
                self.p = e;
            }
            b'\n' => {
                let mut e = p + 1;
                while self.byte(e) == Some(b'\n') {
                    e += 1;
                }
                self.emit(T::Newline, p, e);
            }
            b'"' => self.quoted(),
            b'{' => {
                self.state = S::Block;
                self.emit(T::BlockStart, p, p + 1);
            }
            b'#' => self.emit(T::Brkt, p, p + 1),
            b',' => self.emit(T::Comma, p, p + 1),
            b':' if self.byte(p + 1) == Some(b':') && self.byte(p + 2) == Some(b':') => self.emit(T::StyleSeparator, p, p + 3),
            b':' => self.emit(T::Colon, p, p + 1),
            b'[' => self.emit(T::Sqs, p, p + 1),
            b']' => self.emit(T::Sqe, p, p + 1),
            _ if c.is_ascii_digit() => self.number(c),
            _ if self.keyword(c.to_ascii_lowercase()) => {}
            _ if is_text(c, false) => {
                let mut e = p + 1;
                while self.byte(e).is_some_and(|d| is_text(d, false)) {
                    e += 1;
                }
                self.emit(T::UnicodeText, p, e);
            }
            _ => self.emit(T::Char, p, p + 1),
        }
    }

    // Mermaid's generic type rule: a run of non-space characters holding a `~`, through the last `~` on the line.
    fn generic(&mut self) -> bool {
        let p = self.p;
        let src = self.src;
        let next = match self.tilde_next {
            Some(None) => return false,
            Some(Some(next)) if next >= p => next,
            _ => {
                let found = js::index_of(src, "~", p);
                self.tilde_next = Some(found);
                match found {
                    Some(next) => next,
                    None => return false,
                }
            }
        };
        let ws = match self.ws_next {
            Some(ws) if ws >= p => ws,
            _ => {
                let ws = src[p..].find(js::is_space).map_or(src.len(), |at| at + p);
                self.ws_next = Some(ws);
                ws
            }
        };
        if next >= ws {
            return false;
        }
        if self.tilde_line.is_none_or(|line| line < p) {
            let line = next_line_end(src, p);
            self.tilde_line = Some(line);
            self.tilde_last = src[..line].rfind('~');
        }
        let Some(last) = self.tilde_last.filter(|&last| last > next) else { return false };
        let e = src[last + 1..].find(js::is_space).map_or(src.len(), |at| at + last + 1);
        self.emit(T::AttributeWord, p, e);
        true
    }

    fn block(&mut self, c: u8) {
        let p = self.p;
        let src = self.src;
        let b = src.as_bytes();
        if space_at(src, p).is_some() {
            self.p = skip_spaces(src, p);
            return;
        }
        if matches!(c | 32, b'p' | b'f' | b'u') && self.byte(p + 1).is_some_and(|d| d | 32 == b'k') && !is_word_at(b, p + 2) {
            self.emit(T::AttributeKey, p, p + 2);
            return;
        }
        if self.generic() {
            return;
        }
        let Some(ch) = js::char_at(src, p) else { return };
        if is_attr(ch, true) {
            let mut e = p + ch.len_utf8();
            while let Some(d) = js::char_at(src, e).filter(|&d| is_attr(d, false)) {
                e += d.len_utf8();
            }
            self.emit(T::AttributeWord, p, e);
            return;
        }
        match c {
            b'`' => {
                self.state = S::BlockBq;
                self.p += 1;
                return;
            }
            b'"' => {
                if let Some(e) = js::index_of(src, "\"", p + 1) {
                    self.emit(T::Comment, p, e + 1);
                    return;
                }
            }
            b'}' => {
                self.state = S::Initial;
                self.emit(T::BlockStop, p, p + 1);
                return;
            }
            _ => {}
        }
        self.emit(T::Char, p, p + ch.len_utf8());
    }

    // Returns false at a character no rule of the style state matches.
    fn style(&mut self, c: u8) -> bool {
        let p = self.p;
        match c {
            b'\n' => {
                let mut e = p + 1;
                while self.byte(e) == Some(b'\n') {
                    e += 1;
                }
                self.state = S::Initial;
                self.emit(T::Newline, p, e);
            }
            _ if space_at(self.src, p).is_some() => self.p = skip_spaces(self.src, p),
            b':' => self.emit(T::Colon, p, p + 1),
            b',' => self.emit(T::Comma, p, p + 1),
            b'#' => self.emit(T::Brkt, p, p + 1),
            b';' => self.emit(T::Semi, p, p + 1),
            _ if is_text(c, true) => {
                let mut e = p + 1;
                while self.byte(e).is_some_and(|d| is_text(d, true)) {
                    e += 1;
                }
                self.emit(T::StyleText, p, e);
            }
            _ => return false,
        }
        true
    }
}

pub fn tokenize(src: &str) -> Tokens<'_> {
    let n = src.len();
    let mut lx = Lexer {
        src,
        out: Tokens::default(),
        p: 0,
        state: S::Initial,
        dir_next: None,
        dir_failed: 0,
        line_stop: None,
        tilde_next: None,
        tilde_line: None,
        tilde_last: None,
        ws_next: None,
    };
    while lx.p < n {
        let p = lx.p;
        let c = src.as_bytes()[p];
        match lx.state {
            S::Initial => lx.initial(c),
            S::Block => lx.block(c),
            S::BlockBq => {
                if c == b'`' {
                    lx.state = S::Block;
                    lx.p += 1;
                } else {
                    lx.emit(T::AttributeWord, p, js::index_of(src, "`", p).unwrap_or(n));
                }
            }
            S::AccTitle | S::AccDescr => {
                let kind = if lx.state == S::AccTitle { T::AccTitleValue } else { T::AccDescrValue };
                lx.emit(kind, p, line_end(src, p));
                lx.state = S::Initial;
            }
            S::AccDescrMultiline => {
                if c == b'}' {
                    lx.state = S::Initial;
                    lx.p += 1;
                } else {
                    lx.emit(T::AccDescrMultilineValue, p, js::index_of(src, "}", p).unwrap_or(n));
                }
            }
            S::Style => {
                if !lx.style(c) {
                    lx.out.types.push(T::Error);
                    lx.out.texts.push("");
                    lx.out.starts.push(p);
                    return lx.out;
                }
            }
        }
    }

    // At the end of input Jison's INITIAL state yields EOF, the title and description states yield
    // an empty value, and the block and style states yield nothing.
    let last = match lx.state {
        S::Initial => Some(T::Eof),
        S::AccTitle => Some(T::AccTitleValue),
        S::AccDescr => Some(T::AccDescrValue),
        S::AccDescrMultiline => Some(T::AccDescrMultilineValue),
        S::Block | S::BlockBq | S::Style => None,
    };
    let mut out = lx.out;
    if let Some(last) = last {
        out.types.push(last);
        out.texts.push("");
        out.starts.push(n);
    }
    out.types.push(T::End);
    out.texts.push("");
    out.starts.push(n);
    out
}
