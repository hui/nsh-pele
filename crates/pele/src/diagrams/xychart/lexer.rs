use crate::diagrams::common::scan::word_at;
use crate::js;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum T {
    End,
    Error,
    Newline,
    Title,
    AccTitle,
    AccTitleValue,
    AccDescr,
    AccDescrValue,
    AccDescrMultilineValue,
    Xychart,
    ChartOrientation,
    XAxis,
    YAxis,
    ArrowDelimiter,
    Line,
    Bar,
    NumberWithDecimal,
    SquareBracesStart,
    SquareBracesEnd,
    Str,
    Alpha,
    Colon,
    Plus,
    Comma,
    Equals,
    Mult,
    Brkt,
    Underscore,
    Dot,
    Amp,
    Minus,
    Num,
    Semi,
    Eof,
}

impl T {
    pub fn name(self) -> &'static str {
        match self {
            T::End => "$end",
            T::Error => "INVALID",
            T::Newline => "NEWLINE",
            T::Title => "title",
            T::AccTitle => "acc_title",
            T::AccTitleValue => "acc_title_value",
            T::AccDescr => "acc_descr",
            T::AccDescrValue => "acc_descr_value",
            T::AccDescrMultilineValue => "acc_descr_multiline_value",
            T::Xychart => "XYCHART",
            T::ChartOrientation => "CHART_ORIENTATION",
            T::XAxis => "X_AXIS",
            T::YAxis => "Y_AXIS",
            T::ArrowDelimiter => "ARROW_DELIMITER",
            T::Line => "LINE",
            T::Bar => "BAR",
            T::NumberWithDecimal => "NUMBER_WITH_DECIMAL",
            T::SquareBracesStart => "SQUARE_BRACES_START",
            T::SquareBracesEnd => "SQUARE_BRACES_END",
            T::Str => "STR",
            T::Alpha => "ALPHA",
            T::Colon => "COLON",
            T::Plus => "PLUS",
            T::Comma => "COMMA",
            T::Equals => "EQUALS",
            T::Mult => "MULT",
            T::Brkt => "BRKT",
            T::Underscore => "UNDERSCORE",
            T::Dot => "DOT",
            T::Amp => "AMP",
            T::Minus => "MINUS",
            T::Num => "NUM",
            T::Semi => "SEMI",
            T::Eof => "EOF",
        }
    }
}

pub struct Token<'a> {
    pub kind: T,
    pub text: &'a str,
    pub start: usize,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum S {
    Initial,
    AxisData,
    AxisBandData,
    Data,
    DataInner,
    String,
    AccTitle,
    AccDescr,
    AccDescrMultiline,
}

// The token each state gives for the empty rest of the input.
fn at_end(state: S) -> T {
    match state {
        S::String => T::Str,
        S::AccTitle => T::AccTitleValue,
        S::AccDescr => T::AccDescrValue,
        S::AccDescrMultiline => T::AccDescrMultilineValue,
        _ => T::Eof,
    }
}

// Mermaid's grammar means to open a markdown string at `"` followed by a backtick, but its quoting turns
// the rule into one that matches this text and leaves the current state. Markdown strings are never read.
const BROKEN_RULE: &str = concat!(
    "`)",
    "                                    ",
    "{ this.pushstate(md_string); }\n<md_string>(?:(?!`\").)+",
    "                  ",
    "{ return md_str; }\n<md_string>(?:`"
);

fn single(c: u8) -> Option<T> {
    Some(match c {
        b':' => T::Colon,
        b'+' => T::Plus,
        b',' => T::Comma,
        b'=' => T::Equals,
        b'*' => T::Mult,
        b'#' => T::Brkt,
        b'_' => T::Underscore,
        b'.' => T::Dot,
        b'&' => T::Amp,
        b'-' => T::Minus,
        b';' => T::Semi,
        _ => return None,
    })
}

fn is_digit(b: Option<u8>) -> bool {
    b.is_some_and(|b| b.is_ascii_digit())
}

pub fn tokenize(src: &str) -> Vec<Token<'_>> {
    let b = src.as_bytes();
    let n = b.len();
    let mut tokens = Vec::new();
    let mut stack = Vec::new();
    let mut state = S::Initial;
    let mut p = 0;

    let line_end = |q: usize| js::index_of(src, "\n", q).unwrap_or(n);
    let run = |q: usize| q + src[q..].len() - js::trim_start(&src[q..]).len();
    let digits = |mut q: usize| {
        while is_digit(b.get(q).copied()) {
            q += 1;
        }
        q
    };
    let keyword = |p: usize, word: &str| word_at(src, p, word) && !b.get(p + word.len()).is_some_and(|&c| js::is_word(c as char));

    macro_rules! emit {
        ($kind:expr, $s:expr, $e:expr) => {{
            let (s, e) = ($s, $e);
            tokens.push(Token { kind: $kind, text: &src[s..e], start: s });
            p = e;
        }};
    }
    macro_rules! push {
        ($s:expr) => {{
            stack.push(state);
            state = $s;
        }};
    }
    macro_rules! pop {
        () => {
            if let Some(outer) = stack.pop() {
                state = outer;
            }
        };
    }

    while p < n {
        let c = b[p];

        match state {
            S::String => {
                if c == b'"' {
                    p += 1;
                    pop!();
                } else {
                    emit!(T::Str, p, js::index_of(src, "\"", p).unwrap_or(n));
                }
                continue;
            }
            S::AccTitle | S::AccDescr => {
                emit!(at_end(state), p, line_end(p));
                pop!();
                continue;
            }
            S::AccDescrMultiline => {
                if c == b'}' {
                    p += 1;
                    pop!();
                } else {
                    emit!(T::AccDescrMultilineValue, p, js::index_of(src, "}", p).unwrap_or(n));
                }
                continue;
            }
            _ => {}
        }

        let next = b.get(p + 1).copied();
        if c == b'%' && next == Some(b'%') {
            p = line_end(p + 2);
            continue;
        }
        if c == b'\n' || c == b'\r' {
            // Only a line break that directly follows an axis or a series ends it; one after spaces is skipped
            // with them, and the state carries on to the next line.
            if matches!(state, S::AxisData | S::Data) && (c == b'\n' || next == Some(b'\n')) {
                emit!(T::Newline, p, if c == b'\n' { p + 1 } else { p + 2 });
                pop!();
                continue;
            }
            let mut e = p + 1;
            while matches!(b.get(e), Some(b'\n' | b'\r')) {
                e += 1;
            }
            emit!(T::Newline, p, e);
            continue;
        }

        let matched = match c | 32 {
            b't' if keyword(p, "title") => Some((T::Title, 5, None)),
            b'a' if word_at(src, p, "acc") => {
                let descr = word_at(src, p + 3, "descr");
                if descr || word_at(src, p + 3, "title") {
                    let k = run(p + 8);
                    match b.get(k) {
                        Some(b':') => {
                            emit!(if descr { T::AccDescr } else { T::AccTitle }, p, run(k + 1));
                            push!(if descr { S::AccDescr } else { S::AccTitle });
                            continue;
                        }
                        Some(b'{') if descr => {
                            p = run(k + 1);
                            push!(S::AccDescrMultiline);
                            continue;
                        }
                        _ => None,
                    }
                } else {
                    None
                }
            }
            b'x' if keyword(p, "xychart-beta") => Some((T::Xychart, 12, None)),
            b'x' if keyword(p, "xychart") => Some((T::Xychart, 7, None)),
            b'x' if keyword(p, "x-axis") => Some((T::XAxis, 6, Some(S::AxisData))),
            b'y' if keyword(p, "y-axis") => Some((T::YAxis, 6, Some(S::AxisData))),
            b'v' if word_at(src, p, "vertical") => Some((T::ChartOrientation, 8, None)),
            b'h' if word_at(src, p, "horizontal") => Some((T::ChartOrientation, 10, None)),
            b'l' if keyword(p, "line") => Some((T::Line, 4, Some(S::Data))),
            b'b' if keyword(p, "bar") => Some((T::Bar, 3, Some(S::Data))),
            _ => None,
        };
        if let Some((kind, len, then)) = matched {
            emit!(kind, p, p + len);
            if let Some(then) = then {
                push!(then);
            }
            continue;
        }

        if c == b'[' {
            if state == S::AxisData {
                push!(S::AxisBandData);
            } else if state == S::Data {
                push!(S::DataInner);
            }
            emit!(T::SquareBracesStart, p, p + 1);
            continue;
        }
        if c == b']' {
            if matches!(state, S::DataInner | S::AxisBandData) {
                pop!();
            }
            emit!(T::SquareBracesEnd, p, p + 1);
            continue;
        }
        if state == S::AxisData && c == b'-' && next == Some(b'-') && b.get(p + 2) == Some(&b'>') {
            emit!(T::ArrowDelimiter, p, p + 3);
            continue;
        }
        if matches!(state, S::AxisData | S::DataInner) {
            let q = if c == b'+' || c == b'-' { p + 1 } else { p };
            let d = b.get(q).copied();
            let mut e = None;
            if is_digit(d) {
                let mut end = digits(q + 1);
                if b.get(end) == Some(&b'.') && is_digit(b.get(end + 1).copied()) {
                    end = digits(end + 2);
                }
                e = Some(end);
            } else if d == Some(b'.') && is_digit(b.get(q + 1).copied()) {
                e = Some(digits(q + 2));
            }
            if let Some(e) = e {
                emit!(T::NumberWithDecimal, p, e);
                continue;
            }
        }
        if c == b'`' && word_at(src, p, BROKEN_RULE) {
            p += BROKEN_RULE.len();
            pop!();
            continue;
        }
        if c == b'"' {
            p += 1;
            push!(S::String);
            continue;
        }
        if c.is_ascii_alphabetic() {
            let mut e = p + 1;
            while b.get(e).is_some_and(u8::is_ascii_alphabetic) {
                e += 1;
            }
            emit!(T::Alpha, p, e);
            continue;
        }
        if c.is_ascii_digit() {
            emit!(T::Num, p, digits(p + 1));
            continue;
        }
        if let Some(space) = js::char_at(src, p).filter(|&ch| js::is_space(ch)) {
            p = run(p + space.len_utf8());
            continue;
        }
        if let Some(kind) = single(c) {
            emit!(kind, p, p + 1);
            continue;
        }
        break;
    }

    if p < n {
        tokens.push(Token { kind: T::Error, text: "", start: p });
        return tokens;
    }
    // Jison tries the rules of the current state once more against the empty rest of the input.
    tokens.push(Token { kind: at_end(state), text: "", start: n });
    tokens.push(Token { kind: T::End, text: "", start: n });
    tokens
}
