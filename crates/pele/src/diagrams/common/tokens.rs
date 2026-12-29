//! Tokenizer for the diagram types Mermaid defines with Langium grammars. Token types are tried
//! in order and the first match wins, as in Chevrotain.

use crate::error::{PeleError, Result, lexical_error, syntax_error};
use crate::js;
use crate::regex;
use crate::svg::root::Accessible;

/// What a scanner may remember between its calls on one text.
#[derive(Debug, Clone, Copy, Default)]
pub struct Memo {
    /// The kind of the last visible token.
    pub previous: Option<usize>,
    /// Set by a construct that needs a closer when the rest of the text has none, so that the
    /// text is not searched again.
    pub unclosed: bool,
    /// Where the run last read ends.
    pub stop: usize,
}

/// Returns the end of the match at a byte offset.
pub type Scanner = fn(&str, usize, &mut Memo) -> Option<usize>;

#[derive(Clone, Copy)]
pub enum Pattern {
    Text(&'static str),
    /// Mermaid ends a keyword only at whitespace, a comment, or the end of input.
    Keyword(&'static str),
    Scan(Scanner),
}

#[derive(Clone, Copy)]
pub struct TokenType {
    pub name: &'static str,
    pub pattern: Pattern,
    pub hidden: bool,
    /// Chevrotain's LONGER_ALT. When this type matches, these are tried at the same place, and the
    /// first one that matches more text becomes the token.
    pub longer: &'static [usize],
}

impl TokenType {
    pub const fn scan(name: &'static str, scan: Scanner) -> Self {
        TokenType { name, pattern: Pattern::Scan(scan), hidden: false, longer: &[] }
    }

    pub const fn text(text: &'static str) -> Self {
        TokenType { name: text, pattern: Pattern::Text(text), hidden: false, longer: &[] }
    }

    pub const fn keyword(word: &'static str) -> Self {
        TokenType { name: word, pattern: Pattern::Keyword(word), hidden: false, longer: &[] }
    }

    pub const fn hidden(self) -> Self {
        TokenType { hidden: true, ..self }
    }

    pub const fn or_longer(self, longer: &'static [usize]) -> Self {
        TokenType { longer, ..self }
    }

    fn matches(&self, src: &str, at: usize, memo: &mut Memo) -> Option<usize> {
        match self.pattern {
            Pattern::Text(text) => src[at..].starts_with(text).then_some(at + text.len()),
            Pattern::Keyword(word) => {
                let rest = src[at..].strip_prefix(word)?;
                (rest.starts_with("%%") || rest.chars().next().is_none_or(js::is_space)).then_some(at + word.len())
            }
            Pattern::Scan(scan) => scan(src, at, memo),
        }
    }
}

/// The end of a match of a regular expression that starts with `^`, tried at `at`.
pub fn match_at(re: &regex_lite::Regex, src: &str, at: usize) -> Option<usize> {
    re.find(&src[at..]).map(|m| at + m.end())
}

fn blanks(src: &str, at: usize) -> usize {
    src.len() - src[at..].trim_start_matches([' ', '\t']).len()
}

fn spaces(src: &str, at: usize) -> usize {
    src.len() - js::trim_start(&src[at..]).len()
}

/// Past `word` when it is at `at`.
pub fn literal(src: &str, at: usize, word: &str) -> Option<usize> {
    src[at..].starts_with(word).then_some(at + word.len())
}

/// The end of the digits at `at`.
pub fn digits(src: &str, at: usize) -> usize {
    src.len() - src[at..].trim_start_matches(|c: char| c.is_ascii_digit()).len()
}

// The end of the line, or the comment before it.
fn rest_of_line(src: &str, at: usize) -> usize {
    let line = &src[at..];
    let line = &line[..line.find(['\n', '\r']).unwrap_or(line.len())];
    at + line.find("%%").unwrap_or(line.len())
}

fn line_break(src: &str, at: usize) -> Option<usize> {
    literal(src, at, "\n").or_else(|| literal(src, at, "\r\n"))
}

// `(?:\r?\n|(?!\S))`
fn ends_block(src: &str, at: usize) -> Option<usize> {
    line_break(src, at).or_else(|| js::char_at(src, at).is_none_or(js::is_space).then_some(at))
}

fn acc_descr(src: &str, at: usize, memo: &mut Memo) -> Option<usize> {
    let name = literal(src, blanks(src, at), "accDescr")?;
    if let Some(value) = literal(src, blanks(src, name), ":") {
        return Some(rest_of_line(src, value));
    }
    let open = literal(src, spaces(src, name), "{")?;
    if memo.unclosed {
        return None;
    }
    let close = js::index_of(src, "}", open);
    memo.unclosed = close.is_none();
    close.map(|at| at + 1)
}

fn acc_title(src: &str, at: usize, _: &mut Memo) -> Option<usize> {
    let name = literal(src, blanks(src, at), "accTitle")?;
    literal(src, blanks(src, name), ":").map(|value| rest_of_line(src, value))
}

/// A title, or the bare word where `ends` accepts what follows it, so that the word does not
/// split longer names.
pub fn title_before(src: &str, at: usize, ends: impl Fn(&str) -> bool) -> Option<usize> {
    let name = literal(src, blanks(src, at), "title")?;
    let rest = &src[name..];
    if rest.starts_with([' ', '\t']) { Some(rest_of_line(src, name + 1)) } else { ends(rest).then_some(name) }
}

fn string(src: &str, at: usize, _: &mut Memo) -> Option<usize> {
    let quote = js::char_at(src, at).filter(|c| matches!(c, '"' | '\''))?;
    let mut escaped = false;
    for (n, c) in src[at + 1..].char_indices() {
        if escaped {
            if js::is_line_end(c) {
                return None;
            }
            escaped = false;
        } else if c == '\\' {
            escaped = true;
        } else if c == quote {
            return Some(at + n + 2);
        }
    }
    None
}

fn yaml(src: &str, at: usize, memo: &mut Memo) -> Option<usize> {
    if memo.unclosed {
        return None;
    }
    let body = line_break(src, blanks(src, literal(src, at, "---")?))?;
    let mut from = body;
    while let Some(fence) = js::index_of(src, "\n---", from) {
        if let Some(end) = ends_block(src, fence + 4) {
            return Some(end);
        }
        from = fence + 1;
    }
    let end = literal(src, body, "---").and_then(|at| ends_block(src, at));
    memo.unclosed = end.is_none();
    end
}

fn directive(src: &str, at: usize, memo: &mut Memo) -> Option<usize> {
    if memo.unclosed {
        return None;
    }
    let mut from = literal(src, blanks(src, at), "%%{")?;
    while let Some(close) = js::index_of(src, "}%%", from) {
        if let Some(end) = ends_block(src, close + 3) {
            return Some(end);
        }
        from = close + 1;
    }
    memo.unclosed = true;
    None
}

fn comment(src: &str, at: usize, _: &mut Memo) -> Option<usize> {
    let text = literal(src, blanks(src, at), "%%")?;
    Some(src[text..].find(['\n', '\r']).map_or(src.len(), |n| text + n))
}

pub const ACC_DESCR: TokenType = TokenType::scan("ACC_DESCR", acc_descr);
pub const ACC_TITLE: TokenType = TokenType::scan("ACC_TITLE", acc_title);
pub const TITLE: TokenType = TokenType::scan("TITLE", |src, at, _| title_before(src, at, |_| true));
pub const STRING: TokenType = TokenType::scan("STRING", string);
pub const NEWLINE: TokenType = TokenType::scan("NEWLINE", |src, at, _| line_break(src, at));
pub const WHITESPACE: TokenType = TokenType::scan("WHITESPACE", |src, at, _| Some(blanks(src, at))).hidden();
pub const YAML: TokenType = TokenType::scan("YAML", yaml).hidden();
pub const DIRECTIVE: TokenType = TokenType::scan("DIRECTIVE", directive).hidden();
pub const SINGLE_LINE_COMMENT: TokenType = TokenType::scan("SINGLE_LINE_COMMENT", comment).hidden();

/// The kind of the end of input.
pub const END: usize = usize::MAX;

/// Reads tokens for a hand-written parser, with Chevrotain-style messages on failure.
pub struct Reader<'a> {
    pub i: usize,
    pub kinds: Vec<usize>,
    pub starts: Vec<usize>,
    pub ends: Vec<usize>,
    pub src: &'a str,
    types: &'static [TokenType],
}

impl<'a> Reader<'a> {
    pub fn new(src: &'a str, types: &'static [TokenType]) -> Result<Self> {
        let mut r = Reader { i: 0, kinds: Vec::new(), starts: Vec::new(), ends: Vec::new(), src, types };
        let mut memos = vec![Memo::default(); types.len()];
        let mut at = 0;
        while at < src.len() {
            let previous = r.kinds.last().copied();
            let mut matches = |kind: usize| {
                memos[kind].previous = previous;
                types[kind].matches(src, at, &mut memos[kind]).filter(|&end| end > at)
            };
            let Some((mut kind, mut end)) = (0..types.len()).find_map(|kind| Some((kind, matches(kind)?))) else {
                return Err(lexical_error(src, at));
            };
            let longer = types[kind].longer.iter().find_map(|&alt| Some((alt, matches(alt).filter(|&e| e > end)?)));
            if let Some(longer) = longer {
                (kind, end) = longer;
            }
            if !types[kind].hidden {
                r.push(kind, at, end);
            }
            at = end;
        }
        r.push(END, at, at);
        Ok(r)
    }

    fn push(&mut self, kind: usize, start: usize, end: usize) {
        self.kinds.push(kind);
        self.starts.push(start);
        self.ends.push(end);
    }

    pub fn kind(&self) -> usize {
        self.kinds[self.i]
    }

    /// The kind of the token `ahead` of this one.
    pub fn peek(&self, ahead: usize) -> usize {
        self.kinds.get(self.i + ahead).copied().unwrap_or(END)
    }

    pub fn text_at(&self, index: usize) -> &'a str {
        &self.src[self.starts[index]..self.ends[index]]
    }

    pub fn text(&self) -> &'a str {
        self.text_at(self.i)
    }

    pub fn take(&mut self) -> &'a str {
        self.i += 1;
        self.text_at(self.i - 1)
    }

    pub fn accept(&mut self, kind: usize) -> bool {
        let found = self.kind() == kind;
        self.i += usize::from(found);
        found
    }

    pub fn expect(&mut self, kind: usize) -> Result<&'a str> {
        if self.kind() != kind {
            return Err(self.fail(&text!("token of type '{}'", self.types[kind].name)));
        }
        Ok(self.take())
    }

    /// Skips any number of tokens of a kind.
    pub fn skip(&mut self, kind: usize) {
        while self.accept(kind) {}
    }

    /// Ends a statement at line breaks of the kind `newline` or at the end of input.
    pub fn end_of_line(&mut self, newline: usize) -> Result<()> {
        if self.kind() != END && self.kind() != newline {
            return Err(self.fail("a line break or the end of input"));
        }
        self.skip(newline);
        Ok(())
    }

    pub fn fail(&self, expected: &str) -> PeleError {
        let mut at = self.starts[self.i];
        let found = if self.kind() == END {
            // Locate EOF errors after the last token, before trailing line breaks and hidden comments.
            if let Some(k) = (0..self.i).rev().find(|&k| !js::trim(self.text_at(k)).is_empty()) {
                at = self.ends[k];
            }
            "end of input".into()
        } else {
            text!("`{}`", self.text())
        };
        syntax_error(self.src, at, &text!("Expecting {expected} but found {found}."))
    }
}

fn single(text: &str) -> String {
    regex!(r"[\t ]{2,}").replace_all(js::trim(text), " ").into_owned()
}

/// The title, accTitle and accDescr statements a diagram starts with.
#[derive(Debug, Default)]
pub struct Titles {
    title: Option<String>,
    acc: Accessible,
}

impl Titles {
    pub fn set_title(&mut self, token: &str) {
        self.title = Some(single(js::trim_start(token).strip_prefix("title").unwrap_or_default()));
    }

    pub fn set_acc_title(&mut self, token: &str) {
        self.acc.title = token.split_once(':').map(|(_, value)| single(value));
    }

    pub fn set_acc_descr(&mut self, token: &str) {
        let rest = js::trim_start(js::trim_start(token).strip_prefix("accDescr").unwrap_or_default());
        self.acc.descr = Some(match rest.strip_prefix(':') {
            Some(value) => single(value),
            None => braced(rest.strip_prefix('{').and_then(|rest| rest.strip_suffix('}')).unwrap_or(rest)),
        });
    }

    /// The title, or the front matter's when the diagram gives none, and the accessible names.
    pub fn finish(self, title: Option<String>) -> (Option<String>, Accessible) {
        (self.title.filter(|t| !t.is_empty()).or(title), self.acc)
    }
}

// Trims every line, drops the empty ones, and joins runs of blanks. The break after a line stays
// the character it is.
fn braced(text: &str) -> String {
    let mut out = String::new();
    let mut end = None;
    for line in text.split_inclusive(js::is_line_end) {
        let kept = single(line);
        if kept.is_empty() {
            continue;
        }
        out.extend(end);
        out.push_str(&kept);
        end = line.chars().next_back().filter(|&c| js::is_line_end(c));
    }
    out
}

/// The text of a quoted string token.
pub fn string_value(token: &str) -> String {
    let mut out = String::new();
    let mut chars = token[1..token.len() - 1].chars();
    while let Some(c) = chars.next() {
        out.push(match c {
            '\\' => match chars.next() {
                Some('b') => '\x08',
                Some('f') => '\x0c',
                Some('n') => '\n',
                Some('r') => '\r',
                Some('t') => '\t',
                Some('v') => '\x0b',
                Some('0') => '\0',
                Some(c) => c,
                None => break,
            },
            c => c,
        });
    }
    out
}
