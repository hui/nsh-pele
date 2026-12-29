use crate::js;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum T {
    End,
    // Not a Jison token: the reference lexer would return the same empty token forever from here.
    Stuck,
    Sankey,
    Newline,
    Comma,
    Dquote,
    NonEscapedText,
    EscapedText,
    Eof,
}

impl T {
    pub fn name(self) -> &'static str {
        match self {
            T::End => "$end",
            T::Stuck => "STUCK",
            T::Sankey => "SANKEY",
            T::Newline => "NEWLINE",
            T::Comma => "COMMA",
            T::Dquote => "DQUOTE",
            T::NonEscapedText => "NON_ESCAPED_TEXT",
            T::EscapedText => "ESCAPED_TEXT",
            T::Eof => "EOF",
        }
    }
}

pub struct Token {
    pub kind: T,
    pub start: usize,
    pub end: usize,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum S {
    Initial,
    Csv,
    EscapedText,
}

// RFC 4180 TEXTDATA extended to Unicode, excluding controls and invalid XML characters.
fn is_text_data(c: char) -> bool {
    matches!(c, ' '..='~' if c != '"' && c != ',') || matches!(c, '\u{a0}'..='\u{d7ff}' | '\u{e000}'..='\u{fffd}' | '\u{10000}'..)
}

// The end of `word` at `at`, in either case, when no word character follows.
fn keyword(src: &str, at: usize, word: &str) -> Option<usize> {
    let want = js::len16(word);
    let mut units = 0;
    let mut end = at;
    for c in src[at..].chars() {
        if units >= want {
            break;
        }
        units += c.len_utf16();
        end += c.len_utf8();
    }
    (units == want && src[at..end].to_lowercase() == word && !js::char_at(src, end).is_some_and(js::is_word)).then_some(end)
}

pub fn tokenize(src: &str) -> Vec<Token> {
    let n = src.len();
    let mut tokens = Vec::new();
    let mut stack = Vec::new();
    let mut state = S::Initial;
    let mut p = 0;
    let b = src.as_bytes();
    let emit = |tokens: &mut Vec<Token>, kind: T, start: usize, end: usize| tokens.push(Token { kind, start, end });

    while p < n {
        let c = b[p];
        let start = p;
        let mut q = p;
        if state == S::EscapedText {
            if c == b'"' && b.get(p + 1) != Some(&b'"') {
                if let Some(top) = stack.pop() {
                    state = top;
                }
                emit(&mut tokens, T::Dquote, p, p + 1);
                p += 1;
                continue;
            }
            while let Some(d) = js::char_at(src, q) {
                if is_text_data(d) || matches!(d, ',' | '\r' | '\n') {
                    q += d.len_utf8();
                } else if d == '"' && b.get(q + 1) == Some(&b'"') {
                    q += 2;
                } else {
                    break;
                }
            }
            emit(&mut tokens, T::EscapedText, p, q);
            p = q;
        } else {
            if state == S::Initial
                && (c | 32) == b's'
                && let Some(end) = keyword(src, p, "sankey-beta").or_else(|| keyword(src, p, "sankey"))
            {
                stack.push(state);
                state = S::Csv;
                emit(&mut tokens, T::Sankey, p, end);
                p = end;
                continue;
            }
            if c == b'\n' || (c == b'\r' && b.get(p + 1) == Some(&b'\n')) {
                let end = if c == b'\n' { p + 1 } else { p + 2 };
                emit(&mut tokens, T::Newline, p, end);
                p = end;
                continue;
            }
            if c == b',' {
                emit(&mut tokens, T::Comma, p, p + 1);
                p += 1;
                continue;
            }
            if c == b'"' {
                stack.push(state);
                state = S::EscapedText;
                emit(&mut tokens, T::Dquote, p, p + 1);
                p += 1;
                continue;
            }
            while let Some(d) = js::char_at(src, q).filter(|&d| is_text_data(d)) {
                q += d.len_utf8();
            }
            emit(&mut tokens, T::NonEscapedText, p, q);
            p = q;
        }
        // A character outside the CSV alphabet matches as empty text and is never consumed.
        if q == start {
            emit(&mut tokens, T::Stuck, p, p);
            return tokens;
        }
    }

    emit(&mut tokens, if state == S::EscapedText { T::EscapedText } else { T::Eof }, n, n);
    emit(&mut tokens, T::End, n, n);
    tokens
}
