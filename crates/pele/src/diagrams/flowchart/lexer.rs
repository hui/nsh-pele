use super::Dialect;
use super::tokens::T;
use crate::js::{self, char_at, index_of, is_line_end, is_space, is_word};
use crate::regex;
use crate::util::unicode::is_unicode_letter;
use std::borrow::Cow;

pub struct Token<'a> {
    pub kind: T,
    pub text: Cow<'a, str>,
    pub start: usize,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum S {
    Initial,
    String,
    MdString,
    AccTitle,
    AccDescr,
    AccDescrMultiline,
    Dir,
    Text,
    EllipseText,
    TrapText,
    EdgeText,
    ThickEdgeText,
    DottedEdgeText,
    Click,
    CallbackName,
    CallbackArgs,
    ShapeData,
    ShapeDataStr,
}

impl S {
    // The token a state gives for the empty rest of the input, where it gives one.
    fn at_end(self) -> Option<T> {
        Some(match self {
            S::Initial => T::Eof,
            S::AccTitle => T::AccTitleValue,
            S::AccDescr => T::AccDescrValue,
            S::AccDescrMultiline => T::AccDescrMultilineValue,
            S::Click => T::Click,
            S::CallbackName => T::CallbackName,
            S::CallbackArgs => T::CallbackArgs,
            _ => return None,
        })
    }
}

/// The kinds of lines that a link can be drawn with.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Line {
    Plain,
    Thick,
    Dotted,
}

const DIRECTIONS: [(&str, T); 5] = [
    ("TB", T::DirectionTb),
    ("BT", T::DirectionBt),
    ("RL", T::DirectionRl),
    ("LR", T::DirectionLr),
    ("TD", T::DirectionTd),
];

fn is_node_char(c: u8) -> bool {
    c.is_ascii_alphanumeric() || b"!\"#$%&'*+.`?\\_/".contains(&c)
}

struct Lexer<'a> {
    agent: bool,
    src: &'a str,
    b: &'a [u8],
    p: usize,
    state: S,
    stack: Vec<S>,
    tokens: Vec<Token<'a>>,
    first_graph: bool,
    /// The last run of whitespace found, so that a long run is not scanned again from each of its characters.
    space: (usize, usize),
    /// The end of the line that was last looked at.
    line_end: usize,
    /// Where the line ends in which no direction statement was found.
    no_direction_to: usize,
    /// The end of the last run of characters that may be a link's id, and its last `@`.
    id_run: (usize, Option<usize>),
}

/// The tokens of a flowchart. The last is `T::End`, or `T::Error` where the text cannot be read.
pub fn tokenize(src: &str, dialect: Dialect) -> Vec<Token<'_>> {
    let mut lexer = Lexer {
        agent: dialect == Dialect::Agentflow,
        src,
        b: src.as_bytes(),
        p: 0,
        state: S::Initial,
        stack: Vec::new(),
        tokens: Vec::new(),
        first_graph: true,
        space: (0, 0),
        line_end: 0,
        no_direction_to: 0,
        id_run: (0, None),
    };
    while lexer.p < src.len() {
        if !lexer.next() {
            lexer.add(T::Error, "");
            return lexer.tokens;
        }
    }
    if let Some(kind) = lexer.state.at_end() {
        lexer.add(kind, "");
    }
    lexer.add(T::End, "");
    lexer.tokens
}

impl<'a> Lexer<'a> {
    fn add(&mut self, kind: T, text: impl Into<Cow<'a, str>>) {
        self.tokens.push(Token { kind, text: text.into(), start: self.p });
    }

    fn emit(&mut self, kind: T, end: usize) -> bool {
        self.add(kind, &self.src[self.p..end]);
        self.p = end;
        true
    }

    // Emits all up to the next `stop`.
    fn emit_to(&mut self, kind: T, stop: &str) -> bool {
        let end = index_of(self.src, stop, self.p).unwrap_or(self.src.len());
        self.emit(kind, end)
    }

    // Emits the character here and those after it, up to one that `stops` at its place.
    fn emit_until(&mut self, kind: T, mut stops: impl FnMut(&mut Self, usize, char) -> bool) -> bool {
        let src = self.src;
        let end = src[self.p..].char_indices().skip(1).find(|&(at, c)| stops(self, self.p + at, c)).map(|(at, _)| self.p + at);
        self.emit(kind, end.unwrap_or(src.len()))
    }

    fn push(&mut self, state: S) {
        self.stack.push(self.state);
        self.state = state;
    }

    fn pop(&mut self) {
        if let Some(state) = self.stack.pop() {
            self.state = state;
        }
    }

    fn enter(&mut self, state: S, end: usize) -> bool {
        self.push(state);
        self.p = end;
        true
    }

    fn leave(&mut self, end: usize) -> bool {
        self.pop();
        self.p = end;
        true
    }

    fn open(&mut self, state: S, kind: T, length: usize) -> bool {
        self.push(state);
        self.emit(kind, self.p + length)
    }

    fn close(&mut self, kind: T, length: usize) -> bool {
        self.pop();
        self.emit(kind, self.p + length)
    }

    fn at(&self, q: usize) -> Option<u8> {
        self.b.get(q).copied()
    }

    fn is_word_at(&self, q: usize) -> bool {
        self.at(q).is_some_and(|c| is_word(char::from(c)))
    }

    fn skip_space(&mut self, q: usize) -> usize {
        if q < self.space.0 || q > self.space.1 || self.space.0 == self.space.1 {
            let rest = &self.src[q..];
            self.space = (q, q + rest.len() - rest.trim_start_matches(is_space).len());
        }
        self.space.1
    }

    fn has_word(&self, word: &str) -> bool {
        self.src[self.p..].starts_with(word) && !self.is_word_at(self.p + word.len())
    }

    // Past spaces and tabs.
    fn blank_end(&self, q: usize) -> usize {
        index_where(self.src, q, |c| !matches!(c, ' ' | '\t'))
    }

    // Past `word`, whitespace, `mark` and more whitespace.
    fn marked(&mut self, word: &str, mark: u8) -> Option<usize> {
        let q = self.src[self.p..].starts_with(word).then_some(self.p + word.len())?;
        let q = self.skip_space(q);
        (self.at(q) == Some(mark)).then(|| self.skip_space(q + 1))
    }

    // Past `word` and at least one space.
    fn spaced(&mut self, word: &str) -> Option<usize> {
        let q = self.src[self.p..].starts_with(word).then_some(self.p + word.len())?;
        Some(self.skip_space(q)).filter(|&end| end > q)
    }

    // The end of a comment at `q`: `%%` not followed by `{`, through the end of the line.
    fn comment_end(&self, q: usize) -> Option<usize> {
        let found = self.agent && self.src[q..].starts_with("%%") && self.at(q + 2) != Some(b'{');
        found.then(|| index_of(self.src, "\n", q + 2).unwrap_or(self.src.len()))
    }

    // Past a comment here.
    fn skip_comment(&mut self) -> bool {
        let end = self.comment_end(self.p);
        self.p = end.unwrap_or(self.p);
        end.is_some()
    }

    // First character after any run of whitespace, skipping one optional x, o or <.
    fn link_char(&mut self, q: usize) -> Option<u8> {
        let head = self.link_head(q);
        self.at(head)
    }

    fn link_head(&mut self, q: usize) -> usize {
        let q = self.skip_space(q);
        q + usize::from(matches!(self.at(q), Some(b'x' | b'o' | b'<')))
    }

    // How often `c` stands in a row at `q`.
    fn repeats(&self, q: usize, c: u8) -> usize {
        self.b[q.min(self.b.len())..].iter().take_while(|&&d| d == c).count()
    }

    // The end of a whole link at `q`.
    fn link_end(&mut self, q: usize, line: Line) -> Option<usize> {
        let q = self.link_head(q);
        let tip = |lexer: &Self, q: usize| matches!(lexer.at(q), Some(b'x' | b'o' | b'>'));
        let end = if line == Line::Dotted {
            let q = q + usize::from(self.at(q) == Some(b'-'));
            let dots = self.repeats(q, b'.');
            if dots == 0 || self.at(q + dots) != Some(b'-') {
                return None;
            }
            let end = q + dots + 1;
            end + usize::from(tip(self, end))
        } else {
            let run = self.repeats(q, if line == Line::Thick { b'=' } else { b'-' });
            let end = q + run + usize::from(run >= 2 && tip(self, q + run));
            if end - q < 3 {
                return None;
            }
            end
        };
        Some(self.skip_space(end))
    }

    // The end of the first half of a link with a label in it.
    fn link_start(&mut self, line: Line) -> Option<usize> {
        let q = self.link_head(self.p);
        let half = match line {
            Line::Plain => "--",
            Line::Thick => "==",
            Line::Dotted => "-.",
        };
        self.src[q..].starts_with(half).then(|| self.skip_space(q + half.len()))
    }

    // The end of an agentflow's arrow at `q`: dashes and a tip.
    fn arrow_end(&mut self, q: usize) -> Option<usize> {
        let q = self.skip_space(q);
        let run = self.repeats(q, b'-');
        (run >= 2 && matches!(self.at(q + run), Some(b'x' | b'>'))).then(|| self.skip_space(q + run + 1))
    }

    // An agentflow has arrows and dotted lines, and labels only in arrows.
    fn agent_link(&mut self) -> bool {
        if let Some(end) = self.arrow_end(self.p) {
            return self.emit(T::Link, end);
        }
        let q = self.skip_space(self.p);
        if self.src[q..].starts_with("--") {
            self.push(S::EdgeText);
            let end = self.skip_space(q + 2);
            return self.emit(T::StartLink, end);
        }
        let dots = if self.at(q) == Some(b'-') { self.repeats(q + 1, b'.') } else { 0 };
        if dots == 0 || self.at(q + dots + 1) != Some(b'-') {
            return false;
        }
        let end = self.skip_space(q + dots + 2);
        self.emit(T::Link, end)
    }

    fn invisible_end(&mut self, q: usize) -> Option<usize> {
        if self.agent {
            return None;
        }
        let q = self.skip_space(q);
        let run = self.repeats(q, b'~');
        (run >= 3).then(|| self.skip_space(q + run))
    }

    fn invisible_link(&mut self) -> bool {
        self.invisible_end(self.p).is_some_and(|end| self.emit(T::Link, end))
    }

    fn quote(&mut self) -> bool {
        if self.at(self.p + 1) == Some(b'`') { self.enter(S::MdString, self.p + 2) } else { self.enter(S::String, self.p + 1) }
    }

    fn opener(&mut self) -> bool {
        let next = |k: usize| self.at(self.p + k);
        match (self.at(self.p), next(1)) {
            (Some(b'('), Some(b'-')) => self.open(S::EllipseText, T::EllipseStart, 2),
            (Some(b'('), Some(b'[')) => self.open(S::Text, T::StadiumStart, 2),
            (Some(b'('), Some(b'(')) if next(2) == Some(b'(') => self.open(S::Text, T::DoubleCircleStart, 3),
            (Some(b'('), _) => self.open(S::Text, T::Ps, 1),
            (Some(b'['), Some(b'[')) => self.open(S::Text, T::SubroutineStart, 2),
            (Some(b'['), Some(b'(')) => self.open(S::Text, T::CylinderStart, 2),
            (Some(b'['), Some(b'/')) => self.open(S::TrapText, T::TrapStart, 2),
            (Some(b'['), Some(b'\\')) => self.open(S::TrapText, T::InvTrapStart, 2),
            (Some(b'['), _) => self.open(S::Text, T::Sqs, 1),
            (Some(b'|'), _) => self.open(S::Text, T::Pipe, 1),
            (Some(b'{'), _) => self.open(S::Text, T::DiamondStart, 1),
            _ => false,
        }
    }

    fn graph(&mut self, length: usize) -> bool {
        if std::mem::take(&mut self.first_graph) {
            self.push(S::Dir);
        }
        self.emit(T::Graph, self.p + length)
    }

    fn node_string(&mut self) -> bool {
        let mut q = self.p;
        while let Some(c) = self.at(q) {
            let joins = c == b'-' && self.at(q + 1).is_some_and(|d| !matches!(d, b'>' | b'-' | b'.'));
            if !is_node_char(c) && !joins {
                break;
            }
            q += 1;
        }
        q > self.p && self.emit(T::NodeString, q)
    }

    fn link(&mut self) -> bool {
        if self.agent {
            return self.agent_link();
        }
        let lines: &[Line] = match self.link_char(self.p) {
            Some(b'-') => &[Line::Plain, Line::Dotted],
            Some(b'=') => &[Line::Thick],
            Some(b'.') => &[Line::Dotted],
            _ => &[],
        };
        for &line in lines {
            if let Some(end) = self.link_end(self.p, line) {
                return self.emit(T::Link, end);
            }
            if let Some(end) = self.link_start(line) {
                self.push(match line {
                    Line::Plain => S::EdgeText,
                    Line::Thick => S::ThickEdgeText,
                    Line::Dotted => S::DottedEdgeText,
                });
                return self.emit(T::StartLink, end);
            }
        }
        !matches!(self.at(self.p), Some(b'-' | b'=' | b'.')) && self.invisible_link()
    }

    // The words that mean something at the start of a token.
    fn word(&mut self, c: char) -> bool {
        let words: &[(&str, T)] = match c {
            'a' => {
                if let Some(end) = self.marked("accTitle", b':') {
                    self.push(S::AccTitle);
                    return self.emit(T::AccTitle, end);
                }
                if let Some(end) = self.marked("accDescr", b':') {
                    self.push(S::AccDescr);
                    return self.emit(T::AccDescr, end);
                }
                if let Some(end) = self.marked("accDescr", b'{') {
                    return self.enter(S::AccDescrMultiline, end);
                }
                if self.agent { &[("agentflow-beta", T::Graph)] } else { &[] }
            }
            '@' if self.at(self.p + 1) == Some(b'{') => {
                self.add(T::ShapeData, "");
                return self.enter(S::ShapeData, self.p + 2);
            }
            '"' => return self.quote(),
            'c' => {
                if let Some(end) = self.spaced("call") {
                    return self.enter(S::CallbackName, end);
                }
                if let Some(end) = self.spaced("click") {
                    return self.enter(S::Click, end);
                }
                let words: &[(&str, T)] = &[("classDef", T::ClassDef), ("class", T::Class), ("connector", T::Connector)];
                if self.agent { words } else { &words[..2] }
            }
            'h' => {
                let space = self.src[self.p..].strip_prefix("href").and_then(|rest| rest.chars().next()).filter(|&c| is_space(c));
                return space.is_some_and(|c| self.emit(T::Href, self.p + 4 + c.len_utf8()));
            }
            'e' if self.has_word("end") => {
                let end = if self.agent { self.blank_end(self.p + 3) } else { self.skip_space(self.p + 3) };
                return self.emit(T::EndWord, end);
            }
            'g' if self.agent => {
                let end = self.has_word("global").then(|| self.blank_end(self.p + 6));
                return end.is_some_and(|end| self.emit(T::Global, end));
            }
            's' if self.agent => &[("style", T::Style)],
            'f' if self.agent => &[("flow", T::Flow)],
            's' => &[("style", T::Style), ("swimlane-beta", T::Graph), ("subgraph", T::Subgraph)],
            'd' => &[("default", T::Default)],
            'l' => &[("linkStyle", T::LinkStyle)],
            'i' => &[("interpolate", T::Interpolate)],
            'f' => &[("flowchart-elk", T::Graph), ("flowchart", T::Graph)],
            'g' => &[("graph", T::Graph)],
            '_' => {
                &[("_self", T::LinkTarget), ("_blank", T::LinkTarget), ("_parent", T::LinkTarget), ("_top", T::LinkTarget)]
            }
            _ => &[],
        };
        match words.iter().find(|(word, _)| self.has_word(word)) {
            Some((word, T::Graph)) => self.graph(word.len()),
            Some(&(word, kind)) => self.emit(kind, self.p + word.len()),
            None => false,
        }
    }

    // Mermaid lets anything stand before a direction statement on its line.
    fn direction(&mut self) -> bool {
        if self.p < self.no_direction_to {
            return false;
        }
        if self.line_end <= self.p {
            self.line_end = index_where(self.src, self.p, is_line_end);
        }
        let line = &self.src[self.p..self.line_end];
        let places: Vec<usize> = line.match_indices("direction").map(|(at, word)| self.p + at + word.len()).collect();
        for (dir, kind) in DIRECTIONS {
            for &q in places.iter().rev() {
                let end = self.skip_space(q);
                if end > q && self.src[end..].starts_with(dir) {
                    let end = index_of(self.src, "\n", end).unwrap_or(self.src.len());
                    return self.emit(kind, end);
                }
            }
        }
        // No direction statement starts anywhere in the rest of this line either.
        self.no_direction_to = self.line_end;
        false
    }

    // A link id is a run of non-space characters up to its last `@` that is not followed by `{` or `"`.
    fn link_id(&mut self) -> bool {
        if self.p >= self.id_run.0 {
            let end = index_where(self.src, self.p, |c| c == '"' || is_space(c));
            let is_last = |&q: &usize| self.b[q] == b'@' && self.at(q + 1).is_some_and(|after| after != b'{' && after != b'"');
            self.id_run = (end, (self.p..end).rev().find(is_last));
        }
        match self.id_run.1 {
            Some(at) if at > self.p => self.emit(T::LinkId, at + 1),
            _ => false,
        }
    }

    fn initial(&mut self, c: char) -> bool {
        if self.word(c) || self.direction() || (c != '"' && !is_space(c) && self.link_id()) {
            return true;
        }
        let one = self.p + 1;
        let next = self.at(one);
        match c {
            '0'..='9' => {
                let end = index_where(self.src, self.p, |c| !c.is_ascii_digit());
                self.emit(T::Num, end)
            }
            '#' => self.emit(T::Brkt, one),
            ':' if self.src[self.p..].starts_with(":::") => self.emit(T::StyleSeparator, self.p + 3),
            ':' => self.emit(T::Colon, one),
            '&' => self.emit(T::Amp, one),
            ';' => self.emit(T::Semi, one),
            ',' => self.emit(T::Comma, one),
            '*' => self.emit(T::Mult, one),
            'x' | 'o' | '.' => self.link() || self.node_string(),
            '<' => self.link() || self.emit(T::TagStart, one),
            '-' => self.link() || self.node_string() || self.emit(T::Minus, one),
            '=' => self.link(),
            '~' => self.invisible_link(),
            '[' if next == Some(b'|') => self.emit(T::VertexWithPropsStart, self.p + 2),
            '(' | '[' | '|' | '{' => self.opener(),
            '>' => self.open(S::Text, T::TagEnd, 1),
            '^' => self.emit(T::Up, one),
            '\\' if next == Some(b'|') => self.emit(T::Sep, self.p + 2),
            'v' if !self.is_word_at(one) => self.emit(T::Down, one),
            '%' if self.comment_end(self.p).is_some() => self.emit_to(T::Comment, "\n"),
            c if is_space(c) => {
                if self.link() {
                    return true;
                }
                let after = self.skip_space(self.p);
                if let Some(end) = self.comment_end(after).filter(|_| self.blank_end(self.p) == after) {
                    return self.emit(T::Comment, end);
                }
                let mut end = self.p;
                while let Some(rest) = self.src[end..].strip_prefix('\n').or_else(|| self.src[end..].strip_prefix("\r\n")) {
                    end = self.src.len() - rest.len();
                }
                if end > self.p {
                    return self.emit(T::Newline, end);
                }
                if self.agent {
                    return self.emit(T::Space, self.p + c.len_utf8());
                }
                let end = index_where(self.src, self.p, |c| !is_space(c) || matches!(c, '\n' | '\r'));
                end > self.p && self.emit(T::Space, end)
            }
            c if c.is_ascii() => self.node_string(),
            c => is_unicode_letter(c) && self.emit(T::UnicodeText, self.p + c.len_utf8()),
        }
    }

    fn edge_text(&mut self, c: char, line: Line) -> bool {
        if c == '"' {
            return self.quote();
        }
        if self.agent {
            if let Some(end) = self.arrow_end(self.p) {
                self.pop();
                return self.emit(T::Link, end);
            }
            let ends = |lexer: &Self, q: usize| lexer.src[q..].starts_with("--");
            return !ends(self, self.p)
                && self.emit_until(T::EdgeText, |lexer, q, c| {
                    c == '"' || (c == '-' && ends(lexer, q)) || (is_space(c) && lexer.arrow_end(q).is_some())
                });
        }
        let mark = match line {
            Line::Plain => b'-',
            Line::Thick => b'=',
            Line::Dotted => b'.',
        };
        let begins = |d: Option<u8>| d == Some(mark) || (line == Line::Dotted && d == Some(b'-'));
        // One dash does not end the text on a plain line.
        let ends = |lexer: &Self, q: usize| line != Line::Plain || lexer.at(q + 1) == Some(b'-');
        if begins(self.link_char(self.p))
            && let Some(end) = self.link_end(self.p, line)
        {
            self.pop();
            return self.emit(T::Link, end);
        }
        if c == char::from(mark) && ends(self, self.p) {
            return false;
        }
        self.emit_until(T::EdgeText, |lexer, q, c| match c {
            '"' => true,
            c if c == char::from(mark) => ends(lexer, q),
            c if matches!(c, 'x' | 'o' | '<') || (line == Line::Dotted && c == '-') || is_space(c) => {
                begins(lexer.link_char(q)) && lexer.link_end(q, line).is_some()
            }
            _ => false,
        })
    }

    fn text(&mut self, c: char) -> bool {
        let next = self.at(self.p + 1);
        match (c, next) {
            ('"', _) => self.quote(),
            ('(' | '[' | '{', _) => self.opener(),
            (']', Some(b')')) => self.close(T::StadiumEnd, 2),
            (']', Some(b']')) => self.close(T::SubroutineEnd, 2),
            (']', _) => self.close(T::Sqe, 1),
            (')', Some(b']')) => self.close(T::CylinderEnd, 2),
            (')', Some(b')')) if self.at(self.p + 2) == Some(b')') => self.close(T::DoubleCircleEnd, 3),
            (')', _) => self.close(T::Pe, 1),
            ('|', _) => self.close(T::Pipe, 1),
            ('}', _) => self.close(T::DiamondStop, 1),
            ('%', _) if self.agent => self.skip_comment(),
            _ => {
                ((c == '~' || is_space(c)) && self.invisible_link())
                    || self.emit_until(T::Text, |lexer, _, c| {
                        matches!(c, '[' | ']' | '(' | ')' | '{' | '}' | '|' | '"') || (c == '%' && lexer.agent)
                    })
            }
        }
    }

    fn ellipse_text(&mut self, c: char) -> bool {
        if c == '"' {
            return self.quote();
        }
        if (c == '~' || is_space(c)) && self.invisible_link() {
            return true;
        }
        match (c, self.at(self.p + 1)) {
            ('-' | '/' | ')', Some(b')')) => self.close(T::EllipseEnd, 2),
            ('(' | '[' | '{', _) => self.opener(),
            (')' | ']' | '}', _) => false,
            ('%', _) if self.skip_comment() => true,
            _ => self.emit_until(T::Text, |lexer, q, c| match c {
                '%' => lexer.comment_end(q).is_some(),
                '"' | '(' | ')' | '[' | ']' | '{' | '}' => true,
                '-' | '/' => lexer.at(q + 1) == Some(b')'),
                '~' => lexer.invisible_end(q).is_some(),
                c => is_space(c) && lexer.invisible_end(q).is_some(),
            }),
        }
    }

    fn trap_text(&mut self, c: char) -> bool {
        if c == '"' {
            return self.quote();
        }
        if (c == '~' || is_space(c)) && self.invisible_link() {
            return true;
        }
        match (c, self.at(self.p + 1)) {
            ('/', Some(b']')) => self.close(T::InvTrapEnd, 2),
            ('(' | '\\' | ']' | ')' | '?' | '=', Some(b']')) => self.close(T::TrapEnd, 2),
            ('(' | '[' | '{', _) => self.opener(),
            ('\\' | '/', _) => self.emit(T::Text, self.p + 1),
            (']' | ')' | '}', _) => false,
            ('%', _) if self.agent => self.skip_comment(),
            _ => self.emit_until(T::Text, |lexer, _, c| {
                matches!(c, '\\' | '[' | ']' | '(' | ')' | '{' | '}' | '/') || (c == '%' && lexer.agent)
            }),
        }
    }

    // The direction after the word that starts the diagram.
    fn dir(&mut self, c: char) -> bool {
        if c == '"' {
            return self.quote();
        }
        let q = self.skip_space(self.p);
        if let Some(at) = self.src[self.p..q].rfind('\n') {
            return self.close(T::NoDir, at + 1);
        }
        let named = ["LR", "RL", "TB", "BT", "TD", "BR", "v"];
        let word = named.iter().find(|dir| self.src[q..].starts_with(**dir) && !self.is_word_at(q + dir.len()));
        if let Some(length) = word.map(|dir| dir.len()).or(matches!(self.at(q), Some(b'<' | b'>' | b'^')).then_some(1)) {
            return self.close(T::Dir, q + length - self.p);
        }
        self.invisible_link() || self.opener()
    }

    // Reads one token, or what lies between two. Returns whether it could.
    fn next(&mut self) -> bool {
        let Some(c) = char_at(self.src, self.p) else { return false };
        let one = self.p + 1;
        match self.state {
            S::Initial => self.initial(c),
            S::Dir => self.dir(c),
            S::Text => self.text(c),
            S::EllipseText => self.ellipse_text(c),
            S::TrapText => self.trap_text(c),
            S::EdgeText => self.edge_text(c, Line::Plain),
            S::ThickEdgeText => self.edge_text(c, Line::Thick),
            S::DottedEdgeText => self.edge_text(c, Line::Dotted),
            S::String => match (c, self.at(one)) {
                ('"', Some(b'`')) => self.enter(S::MdString, one + 1),
                ('"', _) => self.leave(one),
                _ => self.emit_to(T::Str, "\""),
            },
            S::MdString => match (c, self.at(one)) {
                ('`', Some(b'"')) => self.leave(one + 1),
                ('`', _) => false,
                ('"', _) => self.quote(),
                _ => self.emit_until(T::MdStr, |_, _, c| matches!(c, '`' | '"')),
            },
            S::AccTitle | S::AccDescr => {
                let kind = if self.state == S::AccTitle { T::AccTitleValue } else { T::AccDescrValue };
                self.pop();
                self.emit_to(kind, "\n")
            }
            S::AccDescrMultiline if c == '}' => self.leave(one),
            S::AccDescrMultiline => self.emit_to(T::AccDescrMultilineValue, "}"),
            S::Click if c == '"' => self.quote(),
            S::Click if is_space(c) => self.leave(self.p + c.len_utf8()),
            S::Click => self.emit_until(T::Click, |_, _, c| is_space(c)),
            S::CallbackName if c == '(' => {
                let end = self.skip_space(one);
                if self.at(end) == Some(b')') {
                    return self.leave(end + 1);
                }
                self.pop();
                self.enter(S::CallbackArgs, one)
            }
            S::CallbackName => self.emit_to(T::CallbackName, "("),
            S::CallbackArgs if c == ')' => self.leave(one),
            S::CallbackArgs => self.emit_to(T::CallbackArgs, ")"),
            S::ShapeData => match c {
                '"' => self.open(S::ShapeDataStr, T::ShapeData, 1),
                '}' => self.leave(one),
                '^' => false,
                _ => self.emit_until(T::ShapeData, |_, _, c| matches!(c, '}' | '^' | '"')),
            },
            S::ShapeDataStr if c == '"' => self.close(T::ShapeData, 1),
            S::ShapeDataStr => {
                let end = index_of(self.src, "\"", self.p).unwrap_or(self.src.len());
                let breaks = regex!(format!(r"\n[{}]*", js::SPACE));
                self.add(T::ShapeData, breaks.replace_all(&self.src[self.p..end], "<br/>"));
                self.p = end;
                true
            }
        }
    }
}

// The place of the first character from `from` on that `stops`, or the end.
fn index_where(src: &str, from: usize, stops: impl Fn(char) -> bool) -> usize {
    src[from..].find(stops).map_or(src.len(), |at| from + at)
}
