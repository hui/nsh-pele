use crate::js;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum T {
    End,
    Error,
    Eof,
    Newline,
    Venn,
    Title,
    Set,
    Union,
    Text,
    IndentText,
    Style,
    BracketLabel,
    Numeric,
    HexColor,
    RgbColor,
    RgbaColor,
    Identifier,
    String,
    Comma,
    Colon,
}

impl T {
    pub fn name(self) -> &'static str {
        match self {
            T::End => "$end",
            T::Error => "INVALID",
            T::Eof => "EOF",
            T::Newline => "NEWLINE",
            T::Venn => "VENN",
            T::Title => "TITLE",
            T::Set => "SET",
            T::Union => "UNION",
            T::Text => "TEXT",
            T::IndentText => "INDENT_TEXT",
            T::Style => "STYLE",
            T::BracketLabel => "BRACKET_LABEL",
            T::Numeric => "NUMERIC",
            T::HexColor => "HEXCOLOR",
            T::RgbColor => "RGBCOLOR",
            T::RgbaColor => "RGBACOLOR",
            T::Identifier => "IDENTIFIER",
            T::String => "STRING",
            T::Comma => "COMMA",
            T::Colon => "COLON",
        }
    }
}

const KEYWORDS: [(&str, T); 5] = [("venn-beta", T::Venn), ("set", T::Set), ("union", T::Union), ("text", T::Text), ("style", T::Style)];

// Reads tokens one at a time, as Mermaid's Jison lexer for venn diagrams does: every rule
// ignores case, the first rule that matches wins, and a keyword must end at a word boundary.
pub struct VennLexer<'a> {
    src: &'a str,
    // The text and position of the token `next` returned last.
    pub text: &'a str,
    pub start: usize,
    at: usize,
    line_start: bool,
    ended: bool,
    // Whether an indented `text` line belongs to the set or union before it. The parser sets it.
    pub indent: bool,
}

fn is_word_byte(b: &[u8], at: usize) -> bool {
    b.get(at).is_some_and(|&c| js::is_word(char::from(c)))
}

fn is_digit(b: &[u8], at: usize) -> bool {
    b.get(at).is_some_and(u8::is_ascii_digit)
}

fn is_blank(b: &[u8], at: usize) -> bool {
    matches!(b.get(at), Some(b' ' | b'\t'))
}

fn is_break(b: &[u8], at: usize) -> bool {
    matches!(b.get(at), Some(b'\n' | b'\r'))
}

impl<'a> VennLexer<'a> {
    pub fn new(src: &'a str) -> Self {
        VennLexer { src, text: "", start: 0, at: 0, line_start: false, ended: false, indent: false }
    }

    // Only upper-case ASCII letters of the source match the lower-case letters of `word`.
    fn word(&self, at: usize, word: &str) -> bool {
        let b = self.src.as_bytes();
        word.bytes().enumerate().all(|(k, w)| b.get(at + k).is_some_and(|&c| c == w || (c.is_ascii_uppercase() && c + 32 == w)))
    }

    fn keyword(&self, at: usize, word: &str) -> bool {
        self.word(at, word) && !is_word_byte(self.src.as_bytes(), at + word.len())
    }

    fn skip_spaces(&self, mut i: usize) -> usize {
        while let Some(c) = js::char_at(self.src, i).filter(|&c| js::is_space(c)) {
            i += c.len_utf8();
        }
        i
    }

    // The end of `rgb(1, 2, 3)` or `rgba(1, 2, 3, 0.5)` whose parenthesis opens at `at`.
    fn color(&self, at: usize, parts: usize) -> Option<usize> {
        let b = self.src.as_bytes();
        let mut i = at + 1;
        for part in 0..parts {
            i = self.skip_spaces(i);
            let from = i;
            while is_digit(b, i) || b.get(i) == Some(&b'.') {
                i += 1;
            }
            if i == from {
                return None;
            }
            i = self.skip_spaces(i);
            if b.get(i) != Some(if part == parts - 1 { &b')' } else { &b',' }) {
                return None;
            }
            i += 1;
        }
        Some(i)
    }

    fn after_line_feed(&self, at: usize) -> bool {
        let b = self.src.as_bytes();
        let before = self.src[..at].trim_end_matches([' ', '\t']).len();
        before > 0 && b[before - 1] == b'\n'
    }

    fn line_end(&self, from: usize) -> usize {
        js::index_of(self.src, "\n", from).unwrap_or(self.src.len())
    }

    pub fn next(&mut self) -> T {
        let src = self.src;
        let b = src.as_bytes();
        let n = src.len();
        loop {
            let mut i = self.at;
            self.start = i;
            self.text = "";
            if i >= n {
                if self.ended {
                    return T::End;
                }
                self.ended = true;
                return T::Eof;
            }
            let c = b[i];
            if c == b'%' && b.get(i + 1) == Some(&b'%') && b.get(i + 2) != Some(&b'{') {
                self.at = self.line_end(i + 2);
                continue;
            }
            if self.line_start && self.word(i, "title") && self.after_line_feed(i) && js::trim(&src[i + 5..self.line_end(i + 5)]).is_empty() {
                // Skip a bare title like a comment, so it doesn't end indented text.
                let mut j = self.line_end(i + 5);
                while is_break(b, j) {
                    j += 1;
                }
                self.at = j;
                continue;
            }
            if self.line_start {
                if c == b' ' || c == b'\t' {
                    let mut j = i + 1;
                    while is_blank(b, j) {
                        j += 1;
                    }
                    self.at = j;
                    if self.keyword(j, "text") && self.indent {
                        // The word `text` itself is dropped; the indentation stands for it.
                        self.at = j + 4;
                        self.line_start = false;
                        self.text = &src[i..j];
                        return T::IndentText;
                    }
                    continue;
                }
                if c != b'\n' && c != b'\r' {
                    self.indent = false;
                    self.line_start = false;
                }
            }
            if c == b'\n' || c == b'\r' {
                i += 1;
                while is_break(b, i) {
                    i += 1;
                }
                self.line_start = true;
                return self.token(T::Newline, i);
            }
            if c == b'%' && b.get(i + 1) == Some(&b'%') {
                self.at = self.line_end(i);
                continue;
            }
            if c == b' ' || c == b'\t' {
                i += 1;
                while is_blank(b, i) {
                    i += 1;
                }
                self.at = i;
                continue;
            }

            if c.is_ascii_alphabetic() || c == b'_' {
                if self.word(i, "title")
                    && let Some(sep) = js::char_at(src, i + 5).filter(|&sep| js::is_space(sep) && sep != '\n' && sep != '\r')
                {
                    let after = i + 5 + sep.len_utf8();
                    let end = src[after..].find(['#', '\n', ';']).map_or(n, |at| after + at);
                    if end > after {
                        return self.token(T::Title, end);
                    }
                }
                for (word, kind) in KEYWORDS {
                    // A hyphen continues a name, as in `set-theory`.
                    if self.keyword(i, word) && b.get(i + word.len()) != Some(&b'-') {
                        return self.token(kind, i + word.len());
                    }
                }
                if self.word(i, "rgb") {
                    let alpha = b.get(i + 3).is_some_and(|&c| c | 32 == b'a');
                    let open = i + if alpha { 4 } else { 3 };
                    let end = if b.get(open) == Some(&b'(') { self.color(open, if alpha { 4 } else { 3 }) } else { None };
                    if let Some(end) = end {
                        return self.token(if alpha { T::RgbaColor } else { T::RgbColor }, end);
                    }
                }
                i += 1;
                while is_word_byte(b, i) || b.get(i) == Some(&b'-') {
                    i += 1;
                }
                return self.token(T::Identifier, i);
            }
            if c == b'[' {
                if b.get(i + 1) == Some(&b'"') {
                    let Some(quote) = js::index_of(src, "\"", i + 2).filter(|&q| b.get(q + 1) == Some(&b']')) else { return T::Error };
                    self.at = quote + 2;
                    self.text = &src[i + 2..quote];
                    return T::BracketLabel;
                }
                let end = src[i + 1..].find([']', '"']).map_or(n, |at| i + 1 + at);
                if end == i + 1 || b.get(end) != Some(&b']') {
                    return T::Error;
                }
                self.at = end + 1;
                self.text = js::trim(&src[i + 1..end]);
                return T::BracketLabel;
            }
            if c.is_ascii_digit() || c == b'.' || c == b'+' || c == b'-' {
                if c == b'+' || c == b'-' {
                    i += 1;
                }
                let from = i;
                while is_digit(b, i) {
                    i += 1;
                }
                if i > from || (b.get(i) == Some(&b'.') && is_digit(b, i + 1)) {
                    if b.get(i) == Some(&b'.') && is_digit(b, i + 1) {
                        i += 2;
                        while is_digit(b, i) {
                            i += 1;
                        }
                    }
                } else {
                    return T::Error;
                }
                return self.token(T::Numeric, i);
            }
            if c == b'#' {
                let mut end = i + 1;
                while end < i + 9 && b.get(end).is_some_and(u8::is_ascii_hexdigit) {
                    end += 1;
                }
                return if end >= i + 4 { self.token(T::HexColor, end) } else { T::Error };
            }
            if c == b'"' {
                return match js::index_of(src, "\"", i + 1) {
                    Some(quote) => self.token(T::String, quote + 1),
                    None => T::Error,
                };
            }
            if c == b',' {
                return self.token(T::Comma, i + 1);
            }
            if c == b':' {
                return self.token(T::Colon, i + 1);
            }
            return T::Error;
        }
    }

    fn token(&mut self, kind: T, end: usize) -> T {
        self.text = &self.src[self.at..end];
        self.at = end;
        kind
    }
}
