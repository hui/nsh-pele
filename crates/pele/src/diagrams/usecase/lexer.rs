use super::tokens::T;
use crate::error::{PeleError, written};
use crate::js;

pub struct Tokens {
    pub types: Vec<T>,
    pub starts: Vec<usize>,
    pub ends: Vec<usize>,
}

fn is_word(c: u8) -> bool {
    c.is_ascii_alphanumeric() || c == b'_'
}

fn is_punctuation(c: u8) -> bool {
    b"!#$&*+/=?^|~".contains(&c)
}

fn is_blank(c: u8) -> bool {
    c == b' ' || c == b'\t'
}

fn is_line_break(c: u8) -> bool {
    c == b'\n' || c == b'\r'
}

// Mermaid's INCLUDE and EXTEND are the only keywords matched without regard to case.
fn starts_with_no_case(b: &[u8], at: usize, word: &str) -> bool {
    word.bytes().enumerate().all(|(k, w)| b.get(at + k).is_some_and(|&c| c | 32 == w))
}

// The keyword that is a prefix of the text at `at`, tried in the order of Mermaid's token list.
fn keyword_at(src: &str, at: usize, c: u8) -> Option<T> {
    let rest = &src[at..];
    let b = src.as_bytes();
    let word = |text: &str, t: T| rest.starts_with(text).then_some(t);
    match c {
        b'a' => word("actor", T::Actor),
        b's' => word("systemBoundary", T::SystemBoundary).or_else(|| word("style", T::Style)),
        b'e' => word("end", T::End).or_else(|| starts_with_no_case(b, at, "extend").then_some(T::Extend)),
        b'E' => starts_with_no_case(b, at, "extend").then_some(T::Extend),
        b'd' => word("direction", T::Direction),
        b'T' => word("TD", T::Td).or_else(|| word("TB", T::Tb)),
        b'B' => word("BT", T::Bt),
        b'L' => word("LR", T::Lr),
        b'R' => word("RL", T::Rl),
        b'n' => word("note", T::Note),
        b'f' => word("for", T::For).or_else(|| word("false", T::False)),
        b'j' => word("json", T::Json),
        b'c' => word("classDef", T::ClassDef).or_else(|| word("class", T::Class)),
        b'i' | b'I' => starts_with_no_case(b, at, "include").then_some(T::Include),
        b't' => word("true", T::True),
        b'u' => word("usecase-beta", T::Usecase),
        _ => None,
    }
}

/// The offset of a byte of `src` in the text it came from, in UTF-16 code units, and that text.
pub fn written16(src: &str, offset: usize) -> (String, usize) {
    let (text, at) = written(src, offset);
    let units = js::len16(&text[..at]);
    (text, units)
}

pub fn line_column(src: &str, offset: usize) -> (usize, usize) {
    let (text, at) = written(src, offset);
    let b = text.as_bytes();
    let mut line = 1;
    let mut line_start = 0;
    let mut i = 0;
    while i < at {
        let c = b[i];
        if !is_line_break(c) {
            i += 1;
            continue;
        }
        if c == b'\r' && i + 1 < at && b[i + 1] == b'\n' {
            i += 1;
        }
        line += 1;
        line_start = i + 1;
        i += 1;
    }
    (line, js::len16(&text[line_start..at]) + 1)
}

pub fn location_text(src: &str, start: usize, end: usize) -> String {
    let (line, column) = line_column(src, start);
    text!("line {line}, column {column} [{},{})", written16(src, start).1, written16(src, end).1)
}

pub fn usecase_error(message: String, code: crate::error::ErrorCode, (line, column): (usize, usize)) -> PeleError {
    let mut error = PeleError::new(code, message);
    error.line = line;
    error.column = column;
    error
}

// The end of a quoted string that opens at `at`, or none when the line ends first.
fn string_end(b: &[u8], at: usize, quote: u8) -> Option<usize> {
    for (k, &c) in b.iter().enumerate().skip(at + 1) {
        if c == quote {
            return Some(k + 1);
        }
        if is_line_break(c) {
            return None;
        }
    }
    None
}

fn starts_token(b: &[u8], at: usize) -> bool {
    let c = b[at];
    if c != b'"' && c != b'\'' {
        return true;
    }
    (c == b'"' && b.get(at + 1) == Some(&b'`')) || string_end(b, at, c).is_some()
}

// Mermaid reports the first character no token starts with, and how many characters its lexer
// skipped before one did.
fn lex_error(src: &str, offset: usize, length: usize) -> PeleError {
    let place = line_column(src, offset);
    let (from, to) = (written16(src, offset).1, written16(src, offset + length).1);
    let shown = js::char_at(src, offset).map(String::from).unwrap_or_default();
    usecase_error(
        text!(
            "Error lexing usecase diagram: unexpected character: ->{shown}<- at offset: {from}, skipped {} characters. at line {}, column {} [{from},{to})",
            to - from,
            place.0,
            place.1
        ),
        crate::error::ErrorCode::Syntax,
        place,
    )
}

// Produces the tokens of Mermaid's Chevrotain lexer for use case diagrams: the first pattern in
// its list that matches wins, a keyword gives way to a longer identifier, and `json id@` and `<<`
// switch to modes that read a JSON object and a stereotype.
pub fn tokenize(src: &str) -> Result<Tokens, PeleError> {
    let b = src.as_bytes();
    let at = |k: usize| b.get(k).copied().unwrap_or(0);
    let mut out = Tokens { types: Vec::new(), starts: Vec::new(), ends: Vec::new() };
    let push = |out: &mut Tokens, t: T, s: usize, e: usize| {
        out.types.push(t);
        out.starts.push(s);
        out.ends.push(e);
    };
    let n = b.len();
    let mut i = 0;
    // Whether only blanks came before on this line, where comments and accessibility lines may start.
    let mut line_start = true;
    let mut no_brace = false;

    'scan: while i < n {
        let c = b[i];
        if is_blank(c) {
            i += 1;
            continue;
        }
        let mut kind: Option<T> = None;
        let mut end = i + 1;
        let mut fresh = false;

        if c < 128 && is_word(c) {
            if c == b'a' && line_start && src[i..].starts_with("acc") {
                let descr = src[i + 3..].starts_with("Descr");
                if descr || src[i + 3..].starts_with("Title") {
                    let mut j = i + 8;
                    while is_blank(at(j)) {
                        j += 1;
                    }
                    let next = at(j);
                    if next == b':' {
                        kind = Some(if descr { T::AccDescrLine } else { T::AccTitleLine });
                        end = j + 1;
                        while end < n && !is_line_break(b[end]) {
                            end += 1;
                        }
                    } else if next == b'{' && descr && !no_brace {
                        match js::index_of(src, "}", j + 1) {
                            None => no_brace = true,
                            Some(close) => {
                                kind = Some(T::AccDescrBlock);
                                end = close + 1;
                            }
                        }
                    }
                }
            } else if c == b'j' && src[i..].starts_with("json") && is_blank(at(i + 4)) {
                let mut j = i + 5;
                while is_blank(at(j)) {
                    j += 1;
                }
                let id = j;
                while is_word(at(j)) {
                    j += 1;
                }
                if j > id {
                    while is_blank(at(j)) {
                        j += 1;
                    }
                    if at(j) == b'@' {
                        j += 1;
                        while is_blank(at(j)) {
                            j += 1;
                        }
                        if at(j) == b'{' {
                            push(&mut out, T::JsonDeclarationStart, i, j);
                            let mut depth = 0;
                            let mut quoted = false;
                            let mut escaped = false;
                            let mut k = j;
                            while k < n {
                                let ch = b[k];
                                if quoted {
                                    if escaped {
                                        escaped = false;
                                    } else if ch == b'\\' {
                                        escaped = true;
                                    } else if ch == b'"' {
                                        quoted = false;
                                    }
                                } else if ch == b'"' {
                                    quoted = true;
                                } else if ch == b'{' {
                                    depth += 1;
                                } else if ch == b'}' {
                                    depth -= 1;
                                    if depth == 0 {
                                        break;
                                    }
                                }
                                k += 1;
                            }
                            i = if k < n { k + 1 } else { n };
                            push(&mut out, if k < n { T::JsonObjectLiteral } else { T::UnclosedJsonObjectLiteral }, j, i);
                            line_start = false;
                            continue 'scan;
                        }
                    }
                }
            }
            if kind.is_none() {
                while end < n && is_word(b[end]) {
                    end += 1;
                }
                kind = Some(if let Some(keyword) = keyword_at(src, i, c) {
                    // A keyword that is only the start of a longer word is an identifier.
                    if keyword == T::Usecase || end - i == keyword.keyword_length() {
                        end = i + keyword.keyword_length();
                        keyword
                    } else {
                        T::Identifier
                    }
                } else if (c == b'o' || c == b'x') && at(i + 1) == b'-' && at(i + 2) == b'-' {
                    end = i + 3;
                    if c == b'o' { T::BackwardCircle } else { T::BackwardCross }
                } else if c.is_ascii_digit() {
                    // `1mg` is an identifier, and `1.5px` is a number because the identifier stops at the dot.
                    let mut digits = i + 1;
                    while at(digits).is_ascii_digit() {
                        digits += 1;
                    }
                    if at(digits) == b'.' && at(digits + 1).is_ascii_digit() {
                        end = digits + 2;
                        while at(end).is_ascii_digit() {
                            end += 1;
                        }
                        while at(end).is_ascii_alphabetic() {
                            end += 1;
                        }
                        T::Number
                    } else {
                        T::Identifier
                    }
                } else {
                    let mut t = T::Identifier;
                    while at(end) == b'-' && is_word(at(end + 1)) {
                        t = T::CssIdentifier;
                        end += 2;
                        while is_word(at(end)) {
                            end += 1;
                        }
                    }
                    t
                });
            }
        } else if c == b'\n' {
            kind = Some(T::Newline);
            fresh = true;
        } else if c == b'\r' {
            kind = Some(T::Newline);
            fresh = true;
            if at(end) == b'\n' {
                end += 1;
            }
        } else if c == b'"' || c == b'\'' {
            if c == b'"' && at(i + 1) == b'`' {
                let close = js::index_of(src, "`\"", i + 2);
                kind = Some(if close.is_none() { T::UnclosedMarkdownString } else { T::MarkdownString });
                end = close.map_or(n, |close| close + 2);
            } else {
                kind = Some(T::PlainString);
                match string_end(b, i, c) {
                    Some(e) => end = e,
                    None => {
                        let mut resume = i + 1;
                        while resume < n && !starts_token(b, resume) {
                            resume += 1;
                        }
                        return Err(lex_error(src, i, resume - i));
                    }
                }
            }
        } else if c == b'%' {
            if line_start && at(end) == b'%' {
                kind = Some(T::Comment);
                while end < n && !is_line_break(b[end]) {
                    end += 1;
                }
            } else {
                kind = Some(T::Percent);
            }
        } else if c == b'-' {
            if at(end) != b'-' {
                kind = Some(T::Dash);
            } else {
                while at(end) == b'-' {
                    end += 1;
                }
                let next = at(end);
                let two = end - i == 2;
                kind = Some(if two && next == b'|' && at(end + 1) == b'>' {
                    end += 2;
                    T::Generalization
                } else if next == b'>' {
                    end += 1;
                    T::ForwardSolid
                } else if two && (next == b'o' || next == b'x') {
                    end += 1;
                    if next == b'o' { T::ForwardCircle } else { T::ForwardCross }
                } else {
                    T::MarkerlessSolid
                });
            }
        } else if c == b'.' {
            let next = at(end);
            kind = Some(if next == b'.' && at(end + 1) == b'>' {
                end += 2;
                T::DependencyArrow
            } else if next.is_ascii_digit() {
                while at(end).is_ascii_digit() {
                    end += 1;
                }
                while at(end).is_ascii_alphabetic() {
                    end += 1;
                }
                T::Number
            } else {
                T::Dot
            });
        } else if c == b'<' {
            if at(end) == b'<' {
                push(&mut out, T::StereotypeStart, i, i + 2);
                i += 2;
                if i >= n {
                    break;
                }
                if b[i] == b'>' && at(i + 1) == b'>' {
                    kind = Some(T::StereotypeEnd);
                    end = i + 2;
                } else {
                    let mut close = i;
                    let mut found = false;
                    while close < n {
                        let ch = b[close];
                        if is_line_break(ch) {
                            break;
                        }
                        if ch == b'>' && at(close + 1) == b'>' {
                            found = true;
                            break;
                        }
                        close += 1;
                    }
                    if found && !js::trim(&src[i..close]).is_empty() {
                        push(&mut out, T::StereotypeText, i, close);
                        kind = Some(T::StereotypeEnd);
                        i = close;
                        end = close + 2;
                    } else {
                        while close < n && !is_line_break(b[close]) {
                            close += 1;
                        }
                        if close == i {
                            while close < n && is_line_break(b[close]) {
                                close += 1;
                            }
                            return Err(lex_error(src, i, close - i));
                        }
                        kind = Some(T::UnclosedStereotypeText);
                        end = close;
                    }
                }
            } else if at(end) == b'-' && at(end + 1) == b'-' {
                end += 2;
                while at(end) == b'-' {
                    end += 1;
                }
                kind = Some(T::BackwardSolid);
            } else {
                kind = Some(T::LabelPunctuation);
            }
        } else if c == b':' {
            kind = Some(if at(end) == b':' && at(end + 1) == b':' {
                end += 2;
                T::ClassSeparator
            } else {
                T::Colon
            });
        } else if c == b'@' {
            kind = Some(if at(end) == b'{' {
                end += 1;
                T::MetadataStart
            } else {
                T::At
            });
        } else if c == b'{' {
            kind = Some(T::Lbrace);
        } else if c == b'}' {
            kind = Some(T::Rbrace);
        } else if c == b'[' {
            kind = Some(T::Lbracket);
        } else if c == b']' {
            kind = Some(T::Rbracket);
        } else if c == b'(' {
            kind = Some(T::Lparen);
        } else if c == b')' {
            kind = Some(T::Rparen);
        } else if c == b',' {
            kind = Some(T::Comma);
        } else if c == b'#' {
            while at(end).is_ascii_hexdigit() {
                end += 1;
            }
            kind = Some(if end > i + 1 { T::HashColor } else { T::CssPunctuation });
        } else if c == b'\\' {
            kind = Some(if at(end) == b',' {
                end += 1;
                T::CssEscapedComma
            } else {
                T::LabelPunctuation
            });
        } else if c < 127 && c > 32 {
            kind = Some(if is_punctuation(c) { T::CssPunctuation } else { T::LabelPunctuation });
        } else {
            while end < n {
                let ch = b[end];
                if (32..127).contains(&ch) || ch == b'\t' || is_line_break(ch) {
                    break;
                }
                end += 1;
            }
            kind = Some(T::LabelSymbol);
        }

        push(&mut out, kind.unwrap_or(T::Identifier), i, end);
        i = end;
        line_start = fresh;
    }

    for _ in 0..3 {
        push(&mut out, T::Eof, n, n);
    }
    Ok(out)
}
