use super::super::common::scan::{Tokens, skip_space, word_at};
use crate::js;

pub const END: usize = 0;
pub const ERROR: usize = 1;
pub const OPEN_DIRECTIVE: usize = 2;
pub const ACC_TITLE: usize = 3;
pub const ACC_TITLE_VALUE: usize = 4;
pub const ACC_DESCR: usize = 5;
pub const ACC_DESCR_VALUE: usize = 6;
pub const ACC_DESCR_MULTILINE_VALUE: usize = 7;
pub const NL: usize = 8;
pub const HREF: usize = 9;
pub const CALLBACKNAME: usize = 10;
pub const CALLBACKARGS: usize = 11;
pub const CLICK: usize = 12;
pub const GANTT: usize = 13;
pub const DATE_FORMAT: usize = 14;
pub const INCLUSIVE_END_DATES: usize = 15;
pub const TOP_AXIS: usize = 16;
pub const AXIS_FORMAT: usize = 17;
pub const TICK_INTERVAL: usize = 18;
pub const INCLUDES: usize = 19;
pub const EXCLUDES: usize = 20;
pub const TODAY_MARKER: usize = 21;
pub const WEEKDAY_MONDAY: usize = 22;
pub const WEEKEND_FRIDAY: usize = 29;
pub const WEEKEND_SATURDAY: usize = 30;
pub const DATE: usize = 31;
pub const TITLE: usize = 32;
pub const ACC_DESCRIPTION: usize = 33;
pub const SECTION: usize = 34;
pub const TASK_TXT: usize = 35;
pub const TASK_DATA: usize = 36;
pub const COLON: usize = 37;
pub const EOF: usize = 38;

pub const TOKEN_NAMES: [&str; 39] = [
    "$end",
    "INVALID",
    "open_directive",
    "acc_title",
    "acc_title_value",
    "acc_descr",
    "acc_descr_value",
    "acc_descr_multiline_value",
    "NL",
    "href",
    "callbackname",
    "callbackargs",
    "click",
    "gantt",
    "dateFormat",
    "inclusiveEndDates",
    "topAxis",
    "axisFormat",
    "tickInterval",
    "includes",
    "excludes",
    "todayMarker",
    "weekday_monday",
    "weekday_tuesday",
    "weekday_wednesday",
    "weekday_thursday",
    "weekday_friday",
    "weekday_saturday",
    "weekday_sunday",
    "weekend_friday",
    "weekend_saturday",
    "date",
    "title",
    "accDescription",
    "section",
    "taskTxt",
    "taskData",
    ":",
    "EOF",
];

#[derive(Clone, Copy, PartialEq)]
enum State {
    Initial,
    AccTitle,
    AccDescr,
    AccDescrMultiline,
    Href,
    Callbackname,
    Callbackargs,
    Click,
}

pub const DAYS: [&str; 7] = ["monday", "tuesday", "wednesday", "thursday", "friday", "saturday", "sunday"];

fn is_word_at(src: &str, at: usize) -> bool {
    js::char_at(src, at).is_some_and(js::is_word)
}

/// The end of one or more whitespace characters at `at`, if there are any.
fn spaces(src: &str, at: usize) -> Option<usize> {
    let end = skip_space(src, at);
    (end > at).then_some(end)
}

/// `word\s[^…]+`: the keyword, one whitespace character, and at least one character that is not in `stops`.
fn keyword_text(src: &str, p: usize, word: &str, stops: &[u8]) -> Option<usize> {
    if !word_at(src, p, word) {
        return None;
    }
    let after = p + word.len();
    let c = js::char_at(src, after).filter(|&c| js::is_space(c))?;
    let from = after + c.len_utf8();
    let end = src.as_bytes()[from..].iter().position(|b| stops.contains(b)).map_or(src.len(), |at| from + at);
    (end > from).then_some(end)
}

/// `word\b`.
fn keyword_word(src: &str, p: usize, word: &str) -> Option<usize> {
    (word_at(src, p, word) && !is_word_at(src, p + word.len())).then_some(p + word.len())
}

/// `word\s+(name|…)\b`, and the index of the name.
fn keyword_choice(src: &str, p: usize, word: &str, names: &[&str]) -> Option<(usize, usize)> {
    if !word_at(src, p, word) {
        return None;
    }
    let from = spaces(src, p + word.len())?;
    names.iter().enumerate().find_map(|(i, name)| keyword_word(src, from, name).map(|end| (i, end)))
}

pub fn tokenize(src: &str) -> Tokens<'_> {
    let n = src.len();
    let b = src.as_bytes();
    let mut out = Tokens::default();
    let mut state = State::Initial;
    let mut p = 0;
    let until = |ch: &str, from: usize| js::index_of(src, ch, from).unwrap_or(n);

    loop {
        if p >= n {
            let kind = match state {
                State::Initial => EOF,
                State::AccTitle => ACC_TITLE_VALUE,
                State::AccDescr => ACC_DESCR_VALUE,
                State::AccDescrMultiline => ACC_DESCR_MULTILINE_VALUE,
                State::Href => HREF,
                State::Callbackname => CALLBACKNAME,
                State::Callbackargs => CALLBACKARGS,
                State::Click => CLICK,
            };
            out.push(kind, "", n);
            break;
        }
        let c = b[p];
        let mut emit = |kind: usize, s: usize, e: usize| {
            out.push(kind, &src[s..e], s);
            e
        };
        match state {
            State::Initial => {
                if c == b'%' {
                    if b.get(p + 1) != Some(&b'%') {
                        let e = until("\n", p + 1);
                        p = e + b[e..].iter().take_while(|&&c| c == b'\n').count();
                    } else if b.get(p + 2) == Some(&b'{') {
                        // The grammar enters a lexer state it never defines, so nothing can follow.
                        emit(OPEN_DIRECTIVE, p, p + 3);
                        emit(ERROR, p, p);
                        return out;
                    } else {
                        p = until("\n", p + 2);
                    }
                } else if c == b'\n' {
                    let e = p + b[p..].iter().take_while(|&&c| c == b'\n').count();
                    p = emit(NL, p, e);
                } else if let Some(e) = spaces(src, p) {
                    p = e;
                } else if let Some((next, token)) = keyword(src, p, c) {
                    state = next;
                    p = match token {
                        Some((kind, e)) => emit(kind, p, e),
                        None => skip(src, p, c),
                    };
                } else if c.is_ascii_digit() && is_date(src, p) {
                    p = emit(DATE, p, p + 10);
                } else if c != b':' {
                    let e = b[p + 1..].iter().position(|&c| c == b':' || c == b'\n').map_or(n, |at| p + 1 + at);
                    p = emit(TASK_TXT, p, e);
                } else {
                    let e = b[p + 1..].iter().position(|&c| matches!(c, b'#' | b'\n' | b';')).map_or(n, |at| p + 1 + at);
                    p = emit(if e > p + 1 { TASK_DATA } else { COLON }, p, e);
                }
            }
            State::AccTitle | State::AccDescr => {
                let kind = if state == State::AccTitle { ACC_TITLE_VALUE } else { ACC_DESCR_VALUE };
                state = State::Initial;
                p = emit(kind, p, until("\n", p));
            }
            State::AccDescrMultiline => {
                if c == b'}' {
                    state = State::Initial;
                    p += 1;
                } else {
                    p = emit(ACC_DESCR_MULTILINE_VALUE, p, until("}", p));
                }
            }
            State::Href => {
                if c == b'"' {
                    state = State::Initial;
                    p += 1;
                } else {
                    p = emit(HREF, p, until("\"", p));
                }
            }
            State::Callbackname => {
                if c == b'(' {
                    let inner = skip_space(src, p + 1);
                    if b.get(inner) == Some(&b')') {
                        state = State::Initial;
                        p = inner + 1;
                    } else {
                        state = State::Callbackargs;
                        p += 1;
                    }
                } else {
                    p = emit(CALLBACKNAME, p, until("(", p));
                }
            }
            State::Callbackargs => {
                if c == b')' {
                    state = State::Initial;
                    p += 1;
                } else {
                    p = emit(CALLBACKARGS, p, until(")", p));
                }
            }
            State::Click => {
                if let Some(c) = js::char_at(src, p).filter(|&c| js::is_space(c)) {
                    state = State::Initial;
                    p += c.len_utf8();
                } else {
                    let e = src[p..].find(js::is_space).map_or(n, |at| p + at);
                    p = emit(CLICK, p, e);
                }
            }
        }
    }

    out.push(END, "", n);
    out
}

/// `\d\d\d\d-\d\d-\d\d\b` at `p`.
fn is_date(src: &str, p: usize) -> bool {
    let Some(b) = src.as_bytes().get(p..p + 10) else { return false };
    b.iter().enumerate().all(|(i, c)| if i == 4 || i == 7 { *c == b'-' } else { c.is_ascii_digit() }) && !is_word_at(src, p + 10)
}

/// Where a statement that is skipped without a token ends: `accDescr {`, `href "`, `call `, `click `, or a bare title.
fn skip(src: &str, p: usize, c: u8) -> usize {
    match c | 32 {
        b'a' => skip_space(src, skip_space(src, p + 8) + 1),
        b'h' => skip_space(src, p + 4) + 1,
        b'c' if word_at(src, p, "call") => skip_space(src, p + 4),
        b'c' => skip_space(src, p + 5),
        _ => bare_title(src, p).unwrap_or(p),
    }
}

/// `title[^\S\r\n]*(?=[\r\n]|$)`.
fn bare_title(src: &str, p: usize) -> Option<usize> {
    if !word_at(src, p, "title") {
        return None;
    }
    let rest = &src[p + 5..];
    let e = p + 5 + (rest.len() - rest.trim_start_matches(|c| js::is_space(c) && c != '\r' && c != '\n').len());
    (e == src.len() || matches!(src.as_bytes()[e], b'\r' | b'\n')).then_some(e)
}

type Found = (State, Option<(usize, usize)>);

/// A statement that starts with a keyword: the state it leads to, and its token if it has one.
fn keyword(src: &str, p: usize, c: u8) -> Option<Found> {
    let token = |kind: usize, e: usize| Some((State::Initial, Some((kind, e))));
    match c | 32 {
        b'a' => {
            let descr = word_at(src, p, "accdescr");
            if descr || word_at(src, p, "acctitle") {
                let q = skip_space(src, p + 8);
                match src.as_bytes().get(q) {
                    Some(b':') => {
                        let e = skip_space(src, q + 1);
                        return Some(if descr { (State::AccDescr, Some((ACC_DESCR, e))) } else { (State::AccTitle, Some((ACC_TITLE, e))) });
                    }
                    Some(b'{') if descr => return Some((State::AccDescrMultiline, None)),
                    _ => {}
                }
            }
        }
        b'h' if word_at(src, p, "href") && spaces(src, p + 4).is_some_and(|e| src.as_bytes().get(e) == Some(&b'"')) => {
            return Some((State::Href, None));
        }
        b'c' if word_at(src, p, "call") && spaces(src, p + 4).is_some() => return Some((State::Callbackname, None)),
        b'c' if word_at(src, p, "click") && spaces(src, p + 5).is_some() => return Some((State::Click, None)),
        b't' if bare_title(src, p).is_some() => return Some((State::Initial, None)),
        b'w' => {
            if let Some((day, e)) = keyword_choice(src, p, "weekday", &DAYS) {
                return token(WEEKDAY_MONDAY + day, e);
            }
            if let Some((day, e)) = keyword_choice(src, p, "weekend", &["friday", "saturday"]) {
                return token(WEEKEND_FRIDAY + day, e);
            }
        }
        _ => {}
    }
    const TEXT: &[u8] = b"#\n;";
    let found = match c | 32 {
        b'a' => keyword_text(src, p, "axisformat", TEXT)
            .map(|e| (AXIS_FORMAT, e))
            .or_else(|| keyword_text(src, p, "accdescription", TEXT).map(|e| (ACC_DESCRIPTION, e))),
        b'g' => keyword_word(src, p, "gantt").map(|e| (GANTT, e)),
        b'd' => keyword_text(src, p, "dateformat", TEXT).map(|e| (DATE_FORMAT, e)),
        b'i' => keyword_word(src, p, "inclusiveenddates")
            .map(|e| (INCLUSIVE_END_DATES, e))
            .or_else(|| keyword_text(src, p, "includes", TEXT).map(|e| (INCLUDES, e))),
        b't' => keyword_word(src, p, "topaxis")
            .map(|e| (TOP_AXIS, e))
            .or_else(|| keyword_text(src, p, "tickinterval", TEXT).map(|e| (TICK_INTERVAL, e)))
            .or_else(|| keyword_text(src, p, "todaymarker", b"\n;").map(|e| (TODAY_MARKER, e)))
            .or_else(|| title(src, p).map(|e| (TITLE, e))),
        b'e' => keyword_text(src, p, "excludes", TEXT).map(|e| (EXCLUDES, e)),
        b's' => keyword_text(src, p, "section", b"\n").map(|e| (SECTION, e)),
        _ => None,
    };
    found.map(|(kind, e)| (State::Initial, Some((kind, e))))
}

/// `title[^\S\r\n][^\n]+`.
fn title(src: &str, p: usize) -> Option<usize> {
    if !word_at(src, p, "title") {
        return None;
    }
    let c = js::char_at(src, p + 5).filter(|&c| js::is_space(c) && c != '\r' && c != '\n')?;
    let from = p + 5 + c.len_utf8();
    let end = js::index_of(src, "\n", from).unwrap_or(src.len());
    (end > from).then_some(end)
}

/// The text of a keyword statement after the keyword and the whitespace character that follows it.
pub fn after_keyword(text: &str, length: usize) -> &str {
    let rest = text.get(length..).unwrap_or_default();
    let mut chars = rest.chars();
    chars.next();
    chars.as_str()
}
