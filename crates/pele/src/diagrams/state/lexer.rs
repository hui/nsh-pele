use crate::diagrams::common::scan::word_at;
use crate::js;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum T {
    End,
    Error,
    Nl,
    Sd,
    Descr,
    Arrow,
    HideEmpty,
    Scale,
    Width,
    CompositState,
    StructStart,
    StructStop,
    StateDescr,
    As,
    Id,
    Fork,
    Join,
    Choice,
    Concurrent,
    Note,
    NoteText,
    AccTitle,
    AccTitleValue,
    AccDescr,
    AccDescrValue,
    AccDescrMultilineValue,
    Click,
    String,
    Href,
    ClassDef,
    ClassDefId,
    DefaultClassDefId,
    ClassDefStyleOpts,
    Default,
    Style,
    StyleIds,
    StyleDefStyleOpts,
    Class,
    ClassEntityIds,
    StyleClass,
    DirectionTb,
    DirectionBt,
    DirectionRl,
    DirectionLr,
    EdgeState,
    StyleSeparator,
    LeftOf,
    RightOf,
    Invalid,
}

impl T {
    pub fn name(self) -> &'static str {
        match self {
            T::End => "$end",
            T::Error | T::Invalid => "INVALID",
            T::Nl => "NL",
            T::Sd => "SD",
            T::Descr => "DESCR",
            T::Arrow => "-->",
            T::HideEmpty => "HIDE_EMPTY",
            T::Scale => "scale",
            T::Width => "WIDTH",
            T::CompositState => "COMPOSIT_STATE",
            T::StructStart => "STRUCT_START",
            T::StructStop => "STRUCT_STOP",
            T::StateDescr => "STATE_DESCR",
            T::As => "AS",
            T::Id => "ID",
            T::Fork => "FORK",
            T::Join => "JOIN",
            T::Choice => "CHOICE",
            T::Concurrent => "CONCURRENT",
            T::Note => "note",
            T::NoteText => "NOTE_TEXT",
            T::AccTitle => "acc_title",
            T::AccTitleValue => "acc_title_value",
            T::AccDescr => "acc_descr",
            T::AccDescrValue => "acc_descr_value",
            T::AccDescrMultilineValue => "acc_descr_multiline_value",
            T::Click => "CLICK",
            T::String => "STRING",
            T::Href => "HREF",
            T::ClassDef => "classDef",
            T::ClassDefId => "CLASSDEF_ID",
            T::DefaultClassDefId => "DEFAULT_CLASSDEF_ID",
            T::ClassDefStyleOpts => "CLASSDEF_STYLEOPTS",
            T::Default => "DEFAULT",
            T::Style => "style",
            T::StyleIds => "STYLE_IDS",
            T::StyleDefStyleOpts => "STYLEDEF_STYLEOPTS",
            T::Class => "class",
            T::ClassEntityIds => "CLASSENTITY_IDS",
            T::StyleClass => "STYLECLASS",
            T::DirectionTb => "direction_tb",
            T::DirectionBt => "direction_bt",
            T::DirectionRl => "direction_rl",
            T::DirectionLr => "direction_lr",
            T::EdgeState => "EDGE_STATE",
            T::StyleSeparator => "STYLE_SEPARATOR",
            T::LeftOf => "left_of",
            T::RightOf => "right_of",
        }
    }
}

const DIRECTIONS: [T; 4] = [T::DirectionTb, T::DirectionBt, T::DirectionRl, T::DirectionLr];

#[derive(Clone, Copy, PartialEq, Eq)]
enum S {
    Initial,
    Struct,
    State,
    StateString,
    StateId,
    Scale,
    AccTitle,
    AccDescr,
    AccDescrMultiline,
    ClassDef,
    ClassDefId,
    Class,
    ClassStyle,
    Style,
    StyleDefStyles,
    Note,
    NoteId,
    NoteText,
    FloatingNote,
    FloatingNoteId,
}

pub struct Tokens<'a> {
    pub types: Vec<T>,
    pub texts: Vec<&'a str>,
    pub starts: Vec<usize>,
    // Set when lexing stopped on the grammar's own error rather than on unrecognized text.
    pub error: Option<String>,
}

// Finds the next match of a pattern at or after a position, remembering the answer so that
// asking at each token costs one scan of the text in total.
#[derive(Default)]
struct Finder {
    from: usize,
    next: Option<Option<usize>>,
}

impl Finder {
    fn find(&mut self, q: usize, search: impl FnOnce(usize) -> Option<usize>) -> Option<usize> {
        let stale = match self.next {
            None => true,
            Some(next) => q < self.from || next.is_some_and(|next| q > next),
        };
        if stale {
            self.next = Some(search(q));
            self.from = q;
        }
        self.next.flatten()
    }
}

// `direction`, ignoring case.
fn find_direction(src: &str, from: usize) -> Option<usize> {
    let mut at = from;
    while let Some(d) = src.get(at..).and_then(|rest| rest.find(['d', 'D'])).map(|d| d + at) {
        if word_at(src, d, "direction") {
            return Some(d);
        }
        at = d + 1;
    }
    None
}

// `<<(?:fork|join|choice)>>|\[\[(?:fork|join|choice)\]\]`, ignoring case.
fn find_stereotype(src: &str, from: usize) -> Option<usize> {
    let mut at = from;
    while let Some(d) = src.get(at..).and_then(|rest| rest.find(['<', '['])).map(|d| d + at) {
        let (open, close) = if src.as_bytes()[d] == b'<' { ("<<", ">>") } else { ("[[", "]]") };
        if src[d..].starts_with(open)
            && ["fork", "join", "choice"].iter().any(|w| word_at(src, d + 2, w) && src[d + 2 + w.len()..].starts_with(close))
        {
            return Some(d);
        }
        at = d + 1;
    }
    None
}

fn is_word_at(src: &str, at: usize) -> bool {
    src.as_bytes().get(at).is_some_and(|&c| js::is_word(char::from(c)))
}

fn ws_end(src: &str, mut at: usize) -> usize {
    while let Some(c) = js::char_at(src, at).filter(|&c| js::is_space(c)) {
        at += c.len_utf8();
    }
    at
}

fn word_end(src: &str, mut at: usize) -> usize {
    while is_word_at(src, at) {
        at += 1;
    }
    at
}

fn eol(src: &str, at: usize) -> usize {
    js::index_of(src, "\n", at).unwrap_or(src.len())
}

// The end of `count` UTF-16 code units from `at`, or of the character that the last one is in.
fn units(src: &str, at: usize, count: usize) -> usize {
    let mut end = at;
    let mut taken = 0;
    for c in src[at..].chars() {
        if taken >= count {
            break;
        }
        taken += c.len_utf16();
        end += c.len_utf8();
    }
    end
}

struct Lexer<'a> {
    src: &'a str,
    types: Vec<T>,
    texts: Vec<&'a str>,
    starts: Vec<usize>,
    stack: Vec<S>,
    state: S,
    p: usize,
    next_direction: Finder,
    next_stereotype: Finder,
    next_line_end: Finder,
    next_percent: Finder,
    next_brace: Finder,
    // The last `direction <dir>` of each kind on the line being lexed, and where its keyword ends.
    dir_span: Option<(usize, usize)>,
    dir_at: [Option<usize>; 4],
    dir_end: [usize; 4],
    // The same for <<fork>>, <<join>>, <<choice>> and their [[ ]] spellings.
    stereo_span: Option<(usize, usize)>,
    stereo_at: [Option<usize>; 6],
    error: Option<String>,
}

impl<'a> Lexer<'a> {
    fn emit(&mut self, kind: T, s: usize, e: usize) {
        self.emit_text(kind, &self.src[s..e], s, e);
    }

    fn emit_text(&mut self, kind: T, text: &'a str, s: usize, e: usize) {
        self.types.push(kind);
        self.texts.push(text);
        self.starts.push(s);
        self.p = e;
    }

    fn push(&mut self, s: S) {
        self.stack.push(self.state);
        self.state = s;
    }

    fn pop(&mut self) {
        if let Some(s) = self.stack.pop() {
            self.state = s;
        }
    }

    fn byte(&self, at: usize) -> Option<u8> {
        self.src.as_bytes().get(at).copied()
    }

    fn word(&self, w: &str, at: usize) -> bool {
        word_at(self.src, at, w)
    }

    fn line_end(&mut self, q: usize) -> usize {
        let src = self.src;
        self.next_line_end.find(q, |q| src[q..].find(['\n', '\r', '\u{2028}', '\u{2029}']).map(|at| at + q)).unwrap_or(src.len())
    }

    // Rules `.*direction\s+TB[^\n]*` and its three siblings: the first kind, in grammar order,
    // found between q and the end of its line.
    fn direction(&mut self, q: usize) -> Option<usize> {
        let src = self.src;
        if self.dir_span.is_none_or(|(from, to)| q < from || q > to) {
            let first = self.next_direction.find(q, |q| find_direction(src, q));
            let end = if first.is_none() { src.len() } else { self.line_end(q) };
            self.dir_span = Some((q, end));
            self.dir_at = [None; 4];
            let mut found = first;
            while let Some(d) = found.filter(|&d| d < end) {
                let w = ws_end(src, d + 9);
                if w > d + 9
                    && let Some(kind) = ["tb", "bt", "rl", "lr"].iter().position(|k| self.word(k, w))
                {
                    self.dir_at[kind] = Some(d);
                    self.dir_end[kind] = w + 2;
                }
                found = self.next_direction.find(d + 1, |q| find_direction(src, q));
            }
        }
        (0..4).find(|&kind| self.dir_at[kind].is_some_and(|at| at >= q))
    }

    fn stereotype(&mut self, q: usize) -> Option<usize> {
        let src = self.src;
        if self.stereo_span.is_none_or(|(from, to)| q < from || q > to) {
            let first = self.next_stereotype.find(q, |q| find_stereotype(src, q));
            let end = if first.is_none() { src.len() } else { self.line_end(q) };
            self.stereo_span = Some((q, end));
            self.stereo_at = [None; 6];
            let mut found = first;
            while let Some(d) = found.filter(|&d| d < end) {
                let letter = self.byte(d + 2).unwrap_or(0) | 32;
                let kind = if self.byte(d) == Some(b'<') { 0 } else { 3 } + if letter == b'f' { 0 } else if letter == b'j' { 1 } else { 2 };
                self.stereo_at[kind] = Some(d);
                found = self.next_stereotype.find(d + 1, |q| find_stereotype(src, q));
            }
        }
        (0..6).find(|&kind| self.stereo_at[kind].is_some_and(|at| at >= q))
    }

    // The grammar's processId(): an id ends at an inline `%%`, and a text that starts with one is dropped.
    fn emit_id(&mut self, s: usize, e: usize) -> bool {
        let src = self.src;
        match self.next_percent.find(s, |q| js::index_of(src, "%%", q)) {
            Some(at) if at + 2 <= e => {
                if at == s {
                    self.p = e;
                    return false;
                }
                self.emit(T::Id, s, at);
            }
            _ => self.emit(T::Id, s, e),
        }
        true
    }

    fn done(mut self, kind: T) -> Tokens<'a> {
        self.types.push(kind);
        self.texts.push("");
        self.starts.push(self.p);
        Tokens { types: self.types, texts: self.texts, starts: self.starts, error: self.error }
    }

    fn is_space_at(&self, at: usize) -> bool {
        js::char_at(self.src, at).is_some_and(js::is_space)
    }

    // Spaces up to a line feed.
    fn skip_blanks(&self, at: usize) -> usize {
        let mut j = at;
        while let Some(c) = js::char_at(self.src, j).filter(|&c| c != '\n' && js::is_space(c)) {
            j += c.len_utf8();
        }
        j
    }

    fn comment_at(&self, c: u8) -> bool {
        c == b'#' || (c == b'%' && self.byte(self.p + 1) == Some(b'%') && self.byte(self.p + 2) != Some(b'{'))
    }

    // Returns the tokens when lexing ends at an error.
    fn top(&mut self, c: u8) -> Option<T> {
        let src = self.src;
        let n = src.len();
        let p = self.p;
        let root = self.state == S::Initial;
        let lc = c | 32;
        if root {
            if lc == b'c' && self.word("click", p) && !is_word_at(src, p + 5) {
                self.emit(T::Click, p, p + 5);
                return None;
            }
            if lc == b'h' && self.word("href", p) && !is_word_at(src, p + 4) {
                self.emit(T::Href, p, p + 4);
                return None;
            }
            if c == b'"'
                && let Some(close) = js::index_of(src, "\"", p + 1)
            {
                self.emit(T::String, p, close + 1);
                return None;
            }
            if lc == b'd' && self.word("default", p) && !is_word_at(src, p + 7) {
                self.emit(T::Default, p, p + 7);
                return None;
            }
            if let Some(kind) = self.direction(p) {
                self.emit(DIRECTIONS[kind], p, eol(src, self.dir_end[kind]));
                return None;
            }
            if c == b'\n' {
                let mut j = p + 1;
                while self.byte(j) == Some(b'\n') {
                    j += 1;
                }
                self.emit(T::Nl, p, j);
                return None;
            }
            if self.is_space_at(p) {
                self.p = ws_end(src, p);
                return None;
            }
        } else if c != b'\n' && self.is_space_at(p) {
            self.p = self.skip_blanks(p);
            return None;
        }
        if self.comment_at(c) {
            self.p = eol(src, p);
            return None;
        }
        if lc == b's' {
            if root && self.word("scale", p) {
                let e = ws_end(src, p + 5);
                if e > p + 5 {
                    self.emit(T::Scale, p, e);
                    self.push(S::Scale);
                    return None;
                }
            }
            if self.word("style", p) {
                let e = ws_end(src, p + 5);
                if e > p + 5 {
                    self.emit(T::Style, p, e);
                    self.push(S::Style);
                    return None;
                }
            }
            if self.word("state", p) {
                let e = ws_end(src, p + 5);
                if e > p + 5 {
                    self.p = e;
                    self.push(S::State);
                    return None;
                }
                if root && self.word("diagram", p + 5) {
                    let from = if self.word("-v2", p + 12) { p + 15 } else { p + 12 };
                    let e = ws_end(src, from);
                    if e > from {
                        self.emit(T::Sd, p, e);
                        return None;
                    }
                }
            }
        } else if lc == b'c' {
            if self.word("class", p) {
                let def = self.word("def", p + 5);
                let from = if def { p + 8 } else { p + 5 };
                let e = ws_end(src, from);
                if e > from {
                    self.emit(if def { T::ClassDef } else { T::Class }, p, e);
                    self.push(if def { S::ClassDef } else { S::Class });
                    return None;
                }
            }
        } else if lc == b'a' && root && (self.word("acctitle", p) || self.word("accdescr", p)) {
            let title = self.byte(p + 3).unwrap_or(0) | 32 == b't';
            let q = ws_end(src, p + 8);
            match self.byte(q) {
                Some(b':') => {
                    self.emit(if title { T::AccTitle } else { T::AccDescr }, p, ws_end(src, q + 1));
                    self.push(if title { S::AccTitle } else { S::AccDescr });
                    return None;
                }
                Some(b'{') if !title => {
                    self.p = ws_end(src, q + 1);
                    self.push(S::AccDescrMultiline);
                    return None;
                }
                _ => {}
            }
        }
        if root {
            if c == b'{' {
                self.emit(T::StructStart, p, p + 1);
                self.push(S::Struct);
                return None;
            }
        } else {
            if let Some(kind) = self.direction(p) {
                self.emit(DIRECTIONS[kind], p, eol(src, self.dir_end[kind]));
                return None;
            }
            if c == b'}' {
                self.emit(T::StructStop, p, p + 1);
                self.pop();
                return None;
            }
            if c == b'\n' {
                self.p += 1;
                return None;
            }
        }
        if lc == b'n' && self.word("note", p) {
            let e = ws_end(src, p + 4);
            if e > p + 4 {
                self.emit(T::Note, p, e);
                self.push(S::Note);
                return None;
            }
        }
        if root && lc == b'h' && self.word("hide empty description", p) && !is_word_at(src, p + 22) {
            self.emit(T::HideEmpty, p, p + 22);
            return None;
        }
        if src[p..].starts_with("[*]") {
            self.emit(T::EdgeState, p, p + 3);
            return None;
        }
        let j = src[p..].find(|d: char| d == ':' || d == '-' || d == '{' || js::is_space(d)).map_or(n, |at| at + p);
        if j > p {
            self.emit_id(p, j);
            return None;
        }
        if c == b':' {
            let b = src.as_bytes();
            let mut j = p + 1;
            while j < n {
                let d = b[j];
                if d == b'\n' || d == b';' {
                    break;
                }
                if d == b':' {
                    if j + 1 >= n || matches!(b[j + 1], b':' | b'\n' | b';') {
                        break;
                    }
                    j += 1;
                }
                j += 1;
            }
            let j = j.min(n);
            if j > p + 1 {
                self.emit_text(T::Descr, js::trim(&src[p..j]), p, j);
                return None;
            }
            if self.byte(p + 1) == Some(b':') && self.byte(p + 2) == Some(b':') {
                self.emit(T::StyleSeparator, p, p + 3);
                return None;
            }
        } else if c == b'-' && self.byte(p + 1) == Some(b'-') {
            if self.byte(p + 2) == Some(b'>') {
                self.emit(T::Arrow, p, p + 3);
                return None;
            }
            if !root {
                self.emit(T::Concurrent, p, p + 2);
                return None;
            }
        }
        if !root {
            return Some(T::Error);
        }
        self.emit(T::Invalid, p, p + 1);
        None
    }

    fn in_state(&mut self, c: u8) -> Option<T> {
        let src = self.src;
        let n = src.len();
        let p = self.p;
        if c != b'\n' && self.is_space_at(p) {
            self.p = self.skip_blanks(p);
            return None;
        }
        if self.comment_at(c) {
            self.p = eol(src, p);
            return None;
        }
        if let Some(kind) = self.stereotype(p) {
            let at = self.stereo_at[kind].unwrap_or(p);
            let choice = kind == 2 || kind == 5;
            let token = if choice {
                T::Choice
            } else if kind % 3 == 0 {
                T::Fork
            } else {
                T::Join
            };
            self.emit_text(token, js::trim(&src[p..at]), p, at + if choice { 10 } else { 8 });
            self.pop();
            return None;
        }
        if c == b'"' {
            self.p += 1;
            self.push(S::StateString);
            return None;
        }
        let q = if c == b'\n' { ws_end(src, p) } else { p };
        if self.word("as", q) {
            let e = ws_end(src, q + 2);
            if e > q + 2 {
                self.emit(T::As, p, e);
                self.push(S::StateId);
                return None;
            }
        }
        if c == b'\n' {
            self.p += 1;
            self.pop();
            return None;
        }
        if c == b'{' {
            self.emit(T::StructStart, p, p + 1);
            self.pop();
            self.push(S::Struct);
            return None;
        }
        if js::is_word(char::from(c)) {
            let first = word_end(src, p);
            let second = ws_end(src, first);
            if second > first && is_word_at(src, second) {
                let brace = self.next_brace.find(second + 1, |q| js::index_of(src, "{", q));
                if let Some(brace) = brace
                    && brace < self.line_end(second)
                {
                    self.error = Some(text!("Error: State name must be a single word. Found: \"{}\"", js::trim(&src[p..=brace])));
                    return Some(T::Error);
                }
            }
        }
        let first = js::char_at(src, p).map_or(1, char::len_utf8);
        let j = src[p + first..].find(|d: char| d == '{' || js::is_space(d)).map_or(n, |at| at + p + first);
        self.emit(T::CompositState, p, j);
        None
    }

    // Returns false at a note that never ends.
    fn note_text(&mut self) -> bool {
        let src = self.src;
        let n = src.len();
        let p = self.p;
        let q = ws_end(src, p);
        if self.byte(q) == Some(b':') {
            let j = src[q + 1..].find([':', '\n', ';']).map_or(n, |at| at + q + 1);
            if j > q + 1 {
                // Mermaid drops two characters here, expecting " :"; with no space before the colon
                // the first character of the note goes too.
                self.emit_text(T::NoteText, js::trim(&src[units(src, p, 2).min(j)..j]), p, j);
                self.pop();
                return true;
            }
        }
        let mut k = js::index_of(src, "\n", p);
        let mut e = 0;
        while let Some(at) = k {
            e = ws_end(src, at);
            if self.word("end note", e) && !is_word_at(src, e + 8) {
                break;
            }
            k = js::index_of(src, "\n", e);
        }
        if k.is_none() {
            return false;
        }
        let end = (e + 8).min(n);
        self.emit_text(T::NoteText, js::trim(&src[p..e]), p, end);
        self.pop();
        true
    }
}

pub fn tokenize(src: &str) -> Tokens<'_> {
    let n = src.len();
    let mut lx = Lexer {
        src,
        types: Vec::new(),
        texts: Vec::new(),
        starts: Vec::new(),
        stack: Vec::new(),
        state: S::Initial,
        p: 0,
        next_direction: Finder::default(),
        next_stereotype: Finder::default(),
        next_line_end: Finder::default(),
        next_percent: Finder::default(),
        next_brace: Finder::default(),
        dir_span: None,
        dir_at: [None; 4],
        dir_end: [0; 4],
        stereo_span: None,
        stereo_at: [None; 6],
        error: None,
    };
    loop {
        let p = lx.p;
        if p >= n {
            // Jison tries the current state's rules once more on the empty remainder.
            let last = match lx.state {
                S::Initial => Some(T::Nl),
                S::AccTitle => Some(T::AccTitleValue),
                S::AccDescr => Some(T::AccDescrValue),
                S::AccDescrMultiline => Some(T::AccDescrMultilineValue),
                S::ClassDefId => Some(T::ClassDefStyleOpts),
                S::ClassStyle => Some(T::StyleClass),
                S::StyleDefStyles => Some(T::StyleDefStyleOpts),
                S::StateString => Some(T::StateDescr),
                S::FloatingNote => Some(T::NoteText),
                S::StateId | S::FloatingNoteId => Some(T::Id),
                _ => None,
            };
            if let Some(last) = last {
                lx.emit(last, n, n);
            }
            return lx.done(T::End);
        }

        let c = src.as_bytes()[p];
        let stop = match lx.state {
            S::Initial | S::Struct => lx.top(c),
            S::State => lx.in_state(c),
            S::StateString => {
                if c == b'"' {
                    lx.p += 1;
                    lx.pop();
                } else {
                    lx.emit(T::StateDescr, p, js::index_of(src, "\"", p).unwrap_or(n));
                }
                None
            }
            S::StateId => {
                let j = src[p..].find(['\n', '{']).map_or(n, |at| at + p);
                if lx.emit_id(p, j) {
                    lx.pop();
                }
                None
            }
            S::Scale => {
                if c.is_ascii_digit() {
                    let mut j = p + 1;
                    while lx.byte(j).is_some_and(|d| d.is_ascii_digit()) {
                        j += 1;
                    }
                    lx.emit(T::Width, p, j);
                    None
                } else {
                    let q = ws_end(src, p);
                    if q > p && lx.word("width", q) && !is_word_at(src, q + 5) {
                        lx.p = q + 5;
                        lx.pop();
                        None
                    } else {
                        Some(T::Error)
                    }
                }
            }
            S::AccTitle | S::AccDescr => {
                let kind = if lx.state == S::AccTitle { T::AccTitleValue } else { T::AccDescrValue };
                lx.emit(kind, p, eol(src, p));
                lx.pop();
                None
            }
            S::AccDescrMultiline => {
                if c == b'}' {
                    lx.p += 1;
                    lx.pop();
                } else {
                    lx.emit(T::AccDescrMultilineValue, p, js::index_of(src, "}", p).unwrap_or(n));
                }
                None
            }
            S::ClassDef => {
                let is_default = lx.word("default", p) && ws_end(src, p + 7) > p + 7;
                let j = if is_default { p + 7 } else { word_end(src, p) };
                let e = ws_end(src, j);
                if j == p || e == j {
                    Some(T::Error)
                } else {
                    lx.emit(if is_default { T::DefaultClassDefId } else { T::ClassDefId }, p, e);
                    lx.pop();
                    lx.push(S::ClassDefId);
                    None
                }
            }
            S::ClassDefId => {
                lx.emit(T::ClassDefStyleOpts, p, eol(src, p));
                lx.pop();
                None
            }
            S::Class => {
                let mut j = word_end(src, p);
                if j == p {
                    Some(T::Error)
                } else {
                    while lx.byte(j) == Some(b',') {
                        let k = ws_end(src, j + 1);
                        let e = word_end(src, k);
                        if e == k {
                            break;
                        }
                        j = e;
                    }
                    lx.emit(T::ClassEntityIds, p, j);
                    lx.pop();
                    lx.push(S::ClassStyle);
                    None
                }
            }
            S::ClassStyle => {
                lx.emit(T::StyleClass, p, eol(src, p));
                lx.pop();
                None
            }
            S::Style => {
                let mut j = p;
                while lx.byte(j).is_some_and(|d| js::is_word(char::from(d)) || d == b',') {
                    j += 1;
                }
                let e = ws_end(src, j);
                if j == p || e == j {
                    Some(T::Error)
                } else {
                    lx.emit(T::StyleIds, p, e);
                    lx.pop();
                    lx.push(S::StyleDefStyles);
                    None
                }
            }
            S::StyleDefStyles => {
                lx.emit(T::StyleDefStyleOpts, p, eol(src, p));
                lx.pop();
                None
            }
            S::Note => {
                if lx.word("left of", p) && !is_word_at(src, p + 7) {
                    lx.emit(T::LeftOf, p, p + 7);
                    lx.pop();
                    lx.push(S::NoteId);
                    None
                } else if lx.word("right of", p) && !is_word_at(src, p + 8) {
                    lx.emit(T::RightOf, p, p + 8);
                    lx.pop();
                    lx.push(S::NoteId);
                    None
                } else if c == b'"' {
                    lx.p += 1;
                    lx.pop();
                    lx.push(S::FloatingNote);
                    None
                } else {
                    Some(T::Error)
                }
            }
            S::NoteId => {
                let q = ws_end(src, p);
                let j = src[q..].find(|d: char| d == ':' || d == '-' || js::is_space(d)).map_or(n, |at| at + q);
                if j == q {
                    Some(T::Error)
                } else {
                    if lx.emit_id(p, j) {
                        lx.pop();
                        lx.push(S::NoteText);
                    }
                    None
                }
            }
            S::NoteText => (!lx.note_text()).then_some(T::Error),
            S::FloatingNote => {
                let q = ws_end(src, p);
                if lx.word("as", q) {
                    lx.emit(T::As, p, ws_end(src, q + 2));
                    lx.pop();
                    lx.push(S::FloatingNoteId);
                } else if c == b'"' {
                    lx.p += 1;
                } else {
                    lx.emit(T::NoteText, p, js::index_of(src, "\"", p).unwrap_or(n));
                }
                None
            }
            S::FloatingNoteId => {
                if lx.emit_id(p, eol(src, p)) {
                    lx.pop();
                }
                None
            }
        };
        if let Some(kind) = stop {
            return lx.done(kind);
        }
    }
}
