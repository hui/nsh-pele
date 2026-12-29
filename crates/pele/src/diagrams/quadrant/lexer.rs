use super::tokens::T;
use crate::diagrams::common::scan::{line_end, skip_space, word_at};
use crate::js;

pub struct Token {
    pub kind: T,
    pub start: usize,
    pub end: usize,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum S {
    Initial,
    Title,
    AccTitle,
    AccDescr,
    AccDescrMultiline,
    String,
    MdString,
    ClassName,
    PointStart,
    PointX,
    PointY,
}

impl S {
    // The token a state gives for the empty rest of the input, where it gives one.
    fn at_end(self) -> Option<T> {
        Some(match self {
            S::Initial => T::Eof,
            S::Title => T::TitleValue,
            S::AccTitle => T::AccTitleValue,
            S::AccDescr => T::AccDescrValue,
            S::AccDescrMultiline => T::AccDescrMultilineValue,
            S::String => T::Str,
            _ => return None,
        })
    }
}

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
        b' ' | b'\t' | b'\x0b' | b'\x0c' => T::Space,
        b';' => T::Semi,
        b'!' | b'$' | b'%' | b'\'' | b'`' | b'?' | b'\\' | b'/' => T::Punctuation,
        _ => return None,
    })
}

fn is_word(b: &[u8], at: usize) -> bool {
    b.get(at).is_some_and(|&c| js::is_word(char::from(c)))
}

fn is_digit(b: &[u8], at: usize) -> bool {
    b.get(at).is_some_and(u8::is_ascii_digit)
}

fn is_space(src: &str, at: usize) -> bool {
    js::char_at(src, at).is_some_and(js::is_space)
}

fn spaces(b: &[u8], mut q: usize) -> usize {
    while b.get(q) == Some(&b' ') {
        q += 1;
    }
    q
}

// Mermaid's `(1)|(0(.\d+)?)`, where the dot is any character within a line.
fn coordinate(src: &str, q: usize) -> Option<usize> {
    let b = src.as_bytes();
    match b.get(q) {
        Some(b'1') => return Some(q + 1),
        Some(b'0') => {}
        _ => return None,
    }
    let mut e = q + 1;
    // The dot is one UTF-16 code unit.
    if let Some(dot) = js::char_at(src, e).filter(|&c| !js::is_line_end(c) && c.len_utf16() == 1)
        && is_digit(b, e + dot.len_utf8())
    {
        e += dot.len_utf8() + 1;
        while is_digit(b, e) {
            e += 1;
        }
    }
    Some(e)
}

pub fn tokenize(src: &str) -> Vec<Token> {
    let n = src.len();
    let b = src.as_bytes();
    let mut tokens = Vec::new();
    let mut stack = Vec::new();
    let mut state = S::Initial;
    let mut p = 0;
    // The last run scanned of each kind, so that a long run is not scanned again from each of its characters.
    let (mut space_from, mut space_to) = (0, 0);
    let (mut dash_from, mut dash_to) = (0, 0);
    let (mut ws_from, mut ws_to) = (0, 0);
    let (mut gap_from, mut gap_to) = (0, 0);

    let emit = |tokens: &mut Vec<Token>, kind: T, start: usize, end: usize| tokens.push(Token { kind, start, end });
    let push = |stack: &mut Vec<S>, state: &mut S, next: S| {
        stack.push(*state);
        *state = next;
    };
    let pop = |stack: &mut Vec<S>, state: &mut S| {
        if let Some(top) = stack.pop() {
            *state = top;
        }
    };

    'lexing: while p < n {
        let c = b[p];
        let next = b.get(p + 1).copied();

        match state {
            S::Initial => {}
            S::Title | S::AccTitle | S::AccDescr => {
                let end = line_end(src, p);
                emit(&mut tokens, state.at_end().unwrap_or(T::Eof), p, end);
                p = end;
                pop(&mut stack, &mut state);
                continue;
            }
            S::AccDescrMultiline => {
                if c == b'}' {
                    p += 1;
                    pop(&mut stack, &mut state);
                } else {
                    let end = js::index_of(src, "}", p).unwrap_or(n);
                    emit(&mut tokens, T::AccDescrMultilineValue, p, end);
                    p = end;
                }
                continue;
            }
            S::String => {
                if c == b'"' {
                    p += 1;
                    pop(&mut stack, &mut state);
                } else {
                    let end = js::index_of(src, "\"", p).unwrap_or(n);
                    emit(&mut tokens, T::Str, p, end);
                    p = end;
                }
                continue;
            }
            S::MdString => {
                if c == b'`' && next == Some(b'"') {
                    p += 2;
                    pop(&mut stack, &mut state);
                    continue;
                }
                if c != b'`' && c != b'"' {
                    let from = p + js::char_at(src, p).map_or(1, char::len_utf8);
                    let end = src[from..].find(['`', '"']).map_or(n, |at| from + at);
                    emit(&mut tokens, T::MdStr, p, end);
                    p = end;
                    continue;
                }
                break 'lexing;
            }
            S::ClassName => {
                if is_word(b, p) {
                    let mut e = p + 1;
                    while is_word(b, e) {
                        e += 1;
                    }
                    emit(&mut tokens, T::ClassName, p, e);
                    p = e;
                    pop(&mut stack, &mut state);
                    continue;
                }
                break 'lexing;
            }
            S::PointStart => {
                if let Some(e) = coordinate(src, p) {
                    emit(&mut tokens, T::PointX, p, e);
                    p = e;
                    push(&mut stack, &mut state, S::PointX);
                    continue;
                }
                let k = skip_space(src, p);
                if b.get(k) == Some(&b']') {
                    p = spaces(b, k + 1);
                    pop(&mut stack, &mut state);
                    continue;
                }
                break 'lexing;
            }
            S::PointX => {
                let k = skip_space(src, p);
                if b.get(k) == Some(&b',') {
                    p = skip_space(src, k + 1);
                    state = S::PointY;
                    continue;
                }
                break 'lexing;
            }
            S::PointY => {
                if let Some(e) = coordinate(src, p) {
                    emit(&mut tokens, T::PointY, p, e);
                    p = e;
                    pop(&mut stack, &mut state);
                    continue;
                }
                break 'lexing;
            }
        }

        if c == b'%' && next == Some(b'%') {
            p = line_end(src, p + 2);
            continue;
        }
        if c == b'\n' || c == b'\r' {
            let mut e = p + 1;
            while matches!(b.get(e), Some(b'\n' | b'\r')) {
                e += 1;
            }
            emit(&mut tokens, T::Newline, p, e);
            p = e;
            continue;
        }

        let lower = c | 32;
        if lower == b't' && word_at(src, p, "title") && !is_word(b, p + 5) {
            emit(&mut tokens, T::Title, p, p + 5);
            p += 5;
            push(&mut stack, &mut state, S::Title);
            continue;
        }
        if lower == b'a' && word_at(src, p, "acc") {
            let descr = word_at(src, p + 3, "descr");
            if descr || word_at(src, p + 3, "title") {
                let k = skip_space(src, p + 8);
                match b.get(k) {
                    Some(b':') => {
                        let end = skip_space(src, k + 1);
                        emit(&mut tokens, if descr { T::AccDescr } else { T::AccTitle }, p, end);
                        p = end;
                        push(&mut stack, &mut state, if descr { S::AccDescr } else { S::AccTitle });
                        continue;
                    }
                    Some(b'{') if descr => {
                        p = skip_space(src, k + 1);
                        push(&mut stack, &mut state, S::AccDescrMultiline);
                        continue;
                    }
                    _ => {}
                }
            }
        }

        // Axis, quadrant and chart keywords and the axis arrow take the spaces around them.
        let mut j = p;
        if c == b' ' {
            if p < space_from || p >= space_to {
                space_from = p;
                space_to = spaces(b, p);
            }
            j = space_to;
        }
        let d = b.get(j).copied().unwrap_or(0);
        let dl = d | 32;
        let mut found = None;
        if dl == b'x' && word_at(src, j, "x-axis") {
            found = Some((T::XAxis, j + 6));
        } else if dl == b'y' && word_at(src, j, "y-axis") {
            found = Some((T::YAxis, j + 6));
        } else if d == b'-' {
            if j < dash_from || j >= dash_to {
                dash_from = j;
                dash_to = j;
                while b.get(dash_to) == Some(&b'-') {
                    dash_to += 1;
                }
            }
            if dash_to - j >= 2 && b.get(dash_to) == Some(&b'>') {
                found = Some((T::Delimiter, dash_to + 1));
            }
        } else if dl == b'q' && word_at(src, j, "quadrant") {
            let q = b.get(j + 9).copied().unwrap_or(0);
            if b.get(j + 8) == Some(&b'-') && (b'1'..=b'4').contains(&q) {
                let kind = [T::Quadrant1, T::Quadrant2, T::Quadrant3, T::Quadrant4][usize::from(q - b'1')];
                found = Some((kind, j + 10));
            } else if word_at(src, j + 8, "chart") {
                found = Some((T::Quadrant, j + 13));
            }
        }
        if let Some((kind, end)) = found {
            let end = spaces(b, end);
            emit(&mut tokens, kind, p, end);
            p = end;
            continue;
        }

        if lower == b'c' && word_at(src, p, "classdef") && !is_word(b, p + 8) {
            emit(&mut tokens, T::Classdef, p, p + 8);
            p += 8;
            continue;
        }
        if c == b'"' {
            if next == Some(b'`') {
                p += 2;
                push(&mut stack, &mut state, S::MdString);
            } else {
                p += 1;
                push(&mut stack, &mut state, S::String);
            }
            continue;
        }
        if c == b':' && next == Some(b':') && b.get(p + 2) == Some(&b':') {
            p += 3;
            push(&mut stack, &mut state, S::ClassName);
            continue;
        }
        // A point's `: [`, with any whitespace before, between and after, line breaks included.
        if c == b':' || is_space(src, p) {
            let mut k = p;
            if c != b':' {
                if p < ws_from || p >= ws_to {
                    ws_from = p;
                    ws_to = skip_space(src, p);
                }
                k = ws_to;
            }
            if b.get(k) == Some(&b':') {
                if k + 1 < gap_from || k + 1 >= gap_to {
                    gap_from = k + 1;
                    gap_to = skip_space(src, k + 1);
                }
                if b.get(gap_to) == Some(&b'[') {
                    let end = skip_space(src, gap_to + 1);
                    emit(&mut tokens, T::PointStart, p, end);
                    p = end;
                    push(&mut stack, &mut state, S::PointStart);
                    continue;
                }
            }
        }

        if c.is_ascii_alphabetic() {
            let mut e = p + 1;
            while b.get(e).is_some_and(u8::is_ascii_alphabetic) {
                e += 1;
            }
            emit(&mut tokens, T::Alpha, p, e);
            p = e;
            continue;
        }
        if c >= 128 {
            let mut e = p + 1;
            while b.get(e).is_some_and(|&c| c >= 128) {
                e += 1;
            }
            emit(&mut tokens, T::UnicodeText, p, e);
            p = e;
            continue;
        }
        if c.is_ascii_digit() {
            let mut e = p + 1;
            while is_digit(b, e) {
                e += 1;
            }
            emit(&mut tokens, T::Num, p, e);
            p = e;
            continue;
        }
        if let Some(kind) = single(c) {
            emit(&mut tokens, kind, p, p + 1);
            p += 1;
            continue;
        }
        break;
    }

    if p < n {
        emit(&mut tokens, T::Error, p, p);
        return tokens;
    }
    // Jison tries the rules of the current state once more against the empty rest of the input.
    if let Some(kind) = state.at_end() {
        emit(&mut tokens, kind, n, n);
    }
    emit(&mut tokens, T::End, n, n);
    tokens
}
