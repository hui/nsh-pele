//! Lexer rules that Mermaid's journey and timeline grammars have in common, ported from the
//! compiled Jison rules: comments, whitespace, and the accTitle and accDescr statements.

use crate::js;

#[derive(Debug, Default)]
pub struct Tokens<'a> {
    pub types: Vec<usize>,
    pub texts: Vec<&'a str>,
    pub starts: Vec<usize>,
}

impl<'a> Tokens<'a> {
    pub fn push(&mut self, kind: usize, text: &'a str, start: usize) {
        self.types.push(kind);
        self.texts.push(text);
        self.starts.push(start);
    }
}

/// Whether `word`, written in lower case, is at `at` in either case. As with the `i` flag of a
/// JavaScript regular expression, only ASCII letters match in either case.
pub fn word_at(src: &str, at: usize, word: &str) -> bool {
    src.as_bytes().get(at..at + word.len()).is_some_and(|found| found.eq_ignore_ascii_case(word.as_bytes()))
}

pub fn line_end(src: &str, from: usize) -> usize {
    js::index_of(src, "\n", from).unwrap_or(src.len())
}

/// The end of the whitespace at `from`.
pub fn skip_space(src: &str, from: usize) -> usize {
    src.len() - js::trim_start(&src[from..]).len()
}

/// Skips comments and whitespace. Stops at a line break that starts a token, which is a NEWLINE.
/// Jison compiles `\%%` to `%`, so a single `%` starts a comment.
pub fn skip_trivia(src: &str, from: usize) -> usize {
    let b = src.as_bytes();
    let mut p = from;
    while p < b.len() {
        if (b[p] == b'%' && b.get(p + 1) != Some(&b'{')) || b[p] == b'#' {
            p = line_end(src, p);
            continue;
        }
        let end = skip_space(src, p);
        if b[p] == b'\n' || end == p {
            return p;
        }
        p = end;
    }
    p
}

/// Lexes an accTitle or accDescr statement at `p` and returns where it ends, or `p` if there is none.
/// The token types acc_title, acc_title_value, acc_descr, acc_descr_value and
/// acc_descr_multiline_value must be numbered consecutively from `first`.
pub fn accessibility<'a>(src: &'a str, p: usize, out: &mut Tokens<'a>, first: usize) -> usize {
    let descr = word_at(src, p, "accdescr");
    if !descr && !word_at(src, p, "acctitle") {
        return p;
    }
    let q = skip_space(src, p + 8);
    let mut emit = |kind: usize, s: usize, e: usize| out.push(kind, &src[s..e], s);
    if src[q..].starts_with(':') {
        let q = skip_space(src, q + 1);
        let end = line_end(src, q);
        let kind = first + if descr { 2 } else { 0 };
        emit(kind, p, q);
        emit(kind + 1, q, end);
        return end;
    }
    if !descr || !src[q..].starts_with('{') {
        return p;
    }
    let q = skip_space(src, q + 1);
    if src[q..].starts_with('}') {
        return q + 1;
    }
    let Some(end) = js::index_of(src, "}", q) else {
        // Unclosed, the rule matches the rest and then once more on nothing at the end.
        emit(first + 4, q, src.len());
        if q < src.len() {
            emit(first + 4, src.len(), src.len());
        }
        return src.len();
    };
    emit(first + 4, q, end);
    end + 1
}
