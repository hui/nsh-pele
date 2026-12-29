use crate::js;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum T {
    End,
    Error,
    Invalid,
    Newline,
    Sd,
    Create,
    Box,
    RestOfLine,
    EndKw,
    Autonumber,
    Num,
    Off,
    Activate,
    Deactivate,
    Title,
    LegacyTitle,
    AccTitle,
    AccTitleValue,
    AccDescr,
    AccDescrValue,
    AccDescrMultilineValue,
    Loop,
    Rect,
    Opt,
    Alt,
    Par,
    ParOver,
    Critical,
    Break,
    Option,
    And,
    Else,
    Participant,
    As,
    ParticipantActor,
    Destroy,
    Note,
    Over,
    Links,
    Link,
    Properties,
    Details,
    Comma,
    LeftOf,
    RightOf,
    Plus,
    Minus,
    Central,
    Actor,
    ConfigStart,
    ConfigContent,
    ConfigEnd,
    Txt,
    SolidOpenArrow,
    DottedOpenArrow,
    SolidArrow,
    BidirectionalSolidArrow,
    DottedArrow,
    BidirectionalDottedArrow,
    SolidCross,
    DottedCross,
    SolidPoint,
    DottedPoint,
    SolidArrowTop,
    SolidArrowBottom,
    StickArrowTop,
    StickArrowBottom,
    SolidArrowTopDotted,
    SolidArrowBottomDotted,
    StickArrowTopDotted,
    StickArrowBottomDotted,
    SolidArrowTopReverse,
    SolidArrowBottomReverse,
    StickArrowTopReverse,
    StickArrowBottomReverse,
    SolidArrowTopReverseDotted,
    SolidArrowBottomReverseDotted,
    StickArrowTopReverseDotted,
    StickArrowBottomReverseDotted,
}

impl T {
    /// The name as Mermaid's grammar spells it, for error messages.
    pub fn name(self) -> &'static str {
        match self {
            T::End => "$end",
            T::Error | T::Invalid => "INVALID",
            T::Newline => "NEWLINE",
            T::Sd => "SD",
            T::Create => "create",
            T::Box => "box",
            T::RestOfLine => "restOfLine",
            T::EndKw => "end",
            T::Autonumber => "autonumber",
            T::Num => "NUM",
            T::Off => "off",
            T::Activate => "activate",
            T::Deactivate => "deactivate",
            T::Title => "title",
            T::LegacyTitle => "legacy_title",
            T::AccTitle => "acc_title",
            T::AccTitleValue => "acc_title_value",
            T::AccDescr => "acc_descr",
            T::AccDescrValue => "acc_descr_value",
            T::AccDescrMultilineValue => "acc_descr_multiline_value",
            T::Loop => "loop",
            T::Rect => "rect",
            T::Opt => "opt",
            T::Alt => "alt",
            T::Par => "par",
            T::ParOver => "par_over",
            T::Critical => "critical",
            T::Break => "break",
            T::Option => "option",
            T::And => "and",
            T::Else => "else",
            T::Participant => "participant",
            T::As => "AS",
            T::ParticipantActor => "participant_actor",
            T::Destroy => "destroy",
            T::Note => "note",
            T::Over => "over",
            T::Links => "links",
            T::Link => "link",
            T::Properties => "properties",
            T::Details => "details",
            T::Comma => ",",
            T::LeftOf => "left_of",
            T::RightOf => "right_of",
            T::Plus => "+",
            T::Minus => "-",
            T::Central => "()",
            T::Actor => "ACTOR",
            T::ConfigStart => "CONFIG_START",
            T::ConfigContent => "CONFIG_CONTENT",
            T::ConfigEnd => "CONFIG_END",
            T::Txt => "TXT",
            T::SolidOpenArrow => "SOLID_OPEN_ARROW",
            T::DottedOpenArrow => "DOTTED_OPEN_ARROW",
            T::SolidArrow => "SOLID_ARROW",
            T::BidirectionalSolidArrow => "BIDIRECTIONAL_SOLID_ARROW",
            T::DottedArrow => "DOTTED_ARROW",
            T::BidirectionalDottedArrow => "BIDIRECTIONAL_DOTTED_ARROW",
            T::SolidCross => "SOLID_CROSS",
            T::DottedCross => "DOTTED_CROSS",
            T::SolidPoint => "SOLID_POINT",
            T::DottedPoint => "DOTTED_POINT",
            T::SolidArrowTop => "SOLID_ARROW_TOP",
            T::SolidArrowBottom => "SOLID_ARROW_BOTTOM",
            T::StickArrowTop => "STICK_ARROW_TOP",
            T::StickArrowBottom => "STICK_ARROW_BOTTOM",
            T::SolidArrowTopDotted => "SOLID_ARROW_TOP_DOTTED",
            T::SolidArrowBottomDotted => "SOLID_ARROW_BOTTOM_DOTTED",
            T::StickArrowTopDotted => "STICK_ARROW_TOP_DOTTED",
            T::StickArrowBottomDotted => "STICK_ARROW_BOTTOM_DOTTED",
            T::SolidArrowTopReverse => "SOLID_ARROW_TOP_REVERSE",
            T::SolidArrowBottomReverse => "SOLID_ARROW_BOTTOM_REVERSE",
            T::StickArrowTopReverse => "STICK_ARROW_TOP_REVERSE",
            T::StickArrowBottomReverse => "STICK_ARROW_BOTTOM_REVERSE",
            T::SolidArrowTopReverseDotted => "SOLID_ARROW_TOP_REVERSE_DOTTED",
            T::SolidArrowBottomReverseDotted => "SOLID_ARROW_BOTTOM_REVERSE_DOTTED",
            T::StickArrowTopReverseDotted => "STICK_ARROW_TOP_REVERSE_DOTTED",
            T::StickArrowBottomReverseDotted => "STICK_ARROW_BOTTOM_REVERSE_DOTTED",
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
    Id,
    Alias,
    Line,
    Config,
    AccTitle,
    AccDescr,
    AccDescrMultiline,
}

const ACTOR_START: u8 = 1;
const ACTOR_REST: u8 = 2;
const ID: u8 = 4;
const ID_WIDE: u8 = 8;
const LINE: u8 = 16;
const MENU: u8 = 32;

// Character classes of Mermaid's lexer rules, for ASCII. Other characters are tested by is_space.
const CLASS: [u8; 128] = {
    const fn has(set: &[u8], c: u8) -> bool {
        let mut i = 0;
        while i < set.len() {
            if set[i] == c {
                return true;
            }
            i += 1;
        }
        false
    }
    let mut table = [0u8; 128];
    let mut c = 0u8;
    while c < 128 {
        let ws = c == 32 || (c >= 9 && c <= 13);
        let mut bits = 0;
        if !has(b"/\\+()<->:\n,;", c) {
            bits |= ACTOR_START;
        }
        if !has(b"+<->:\n,;", c) {
            bits |= ACTOR_REST;
        }
        if !has(b"<>:\n,;@", c) {
            bits |= ID_WIDE | if ws { 0 } else { ID };
        }
        if !has(b"#\n;", c) {
            bits |= LINE;
        }
        if !has(b"/\\+()<>:\n,;-", c) && !ws {
            bits |= MENU;
        }
        table[c as usize] = bits;
        c += 1;
    }
    table
};

struct Lexer<'a> {
    src: &'a str,
    b: &'a [u8],
    n: usize,
    tokens: Vec<Token<'a>>,
    stack: Vec<S>,
    state: S,
    p: usize,
    next_nl: Option<usize>,
}

impl<'a> Lexer<'a> {
    fn at(&self, q: usize) -> u8 {
        self.b.get(q).copied().unwrap_or(0xff)
    }

    fn step_char(&self, q: usize) -> usize {
        q + js::char_at(self.src, q).map_or(1, char::len_utf8)
    }

    fn is_space(&self, q: usize) -> bool {
        js::char_at(self.src, q).is_some_and(js::is_space)
    }

    fn emit(&mut self, kind: T, s: usize, e: usize) {
        self.tokens.push(Token { kind, text: &self.src[s..e], start: s });
        self.p = e;
    }

    fn emit_text(&mut self, kind: T, s: usize, e: usize, text: &'a str) {
        self.tokens.push(Token { kind, text, start: s });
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

    fn eol(&mut self, q: usize) -> usize {
        match self.next_nl {
            Some(nl) if nl >= q => nl,
            _ => {
                let nl = js::index_of(self.src, "\n", q).unwrap_or(self.n);
                self.next_nl = Some(nl);
                nl
            }
        }
    }

    fn has(&self, q: usize, bit: u8) -> bool {
        let c = self.at(q);
        if c < 128 {
            return CLASS[c as usize] & bit != 0;
        }
        if bit == ID || bit == MENU { !self.is_space(q) } else { true }
    }

    // Matches a lowercase literal without regard to the case of the source.
    fn ci(&self, q: usize, word: &str) -> bool {
        word.bytes().enumerate().all(|(k, w)| {
            let c = self.at(q + k);
            if w.is_ascii_lowercase() { c | 32 == w } else { c == w }
        })
    }

    fn word(&self, lit: &str) -> bool {
        self.ci(self.p, lit) && !js::is_word(self.at(self.p + lit.len()) as char)
    }

    fn skip_ws(&self, mut q: usize) -> usize {
        while q < self.n && self.is_space(q) {
            q = self.step_char(q);
        }
        q
    }

    fn skip_same_line(&mut self) -> bool {
        let mut q = self.p;
        while q < self.n && self.at(q) != b'\n' && self.is_space(q) {
            q = self.step_char(q);
        }
        if q == self.p {
            return false;
        }
        self.p = q;
        true
    }

    fn line_run(&self, mut q: usize) -> usize {
        while q < self.n && self.has(q, LINE) {
            q = self.step_char(q);
        }
        q
    }

    fn begin(&mut self, kind: T, len: usize, next: S) {
        self.emit(kind, self.p, self.p + len);
        self.push(next);
    }

    fn keyword(&mut self, lit: &str, kind: T, next: Option<S>) -> bool {
        if !self.word(lit) {
            return false;
        }
        self.emit(kind, self.p, self.p + lit.len());
        if let Some(next) = next {
            self.push(next);
        }
        true
    }

    // The actor menu keywords count only when spaces and the start of a name follow.
    fn menu(&mut self, lit: &str, kind: T) -> bool {
        if !self.ci(self.p, lit) {
            return false;
        }
        let mut q = self.p + lit.len();
        if !matches!(self.at(q), b' ' | b'\t') {
            return false;
        }
        while matches!(self.at(q), b' ' | b'\t') {
            q += 1;
        }
        if q >= self.n || !self.has(q, MENU) {
            return false;
        }
        self.emit(kind, self.p, self.p + lit.len());
        true
    }

    fn arrow_ahead(&self, q: usize) -> bool {
        let c = self.at(q);
        let d = self.at(q + 1);
        if c == b'-' {
            if matches!(d, b'x' | b'X' | b')' | b'\\' | b'/' | b'-') {
                return true;
            }
            let e = self.at(q + 2);
            return d == b'|' && matches!(e, b'\\' | b'/');
        }
        if c == b'/' || c == b'\\' {
            return (d == b'|' || d == c) && self.at(q + 2) == b'-';
        }
        c == b'(' && d == b')'
    }

    fn actor(&mut self) {
        let p = self.p;
        let mut q = self.step_char(p);
        while q < self.n && self.has(q, ACTOR_START) {
            q = self.step_char(q);
        }
        while q < self.n && !self.arrow_ahead(q) {
            let mut r = q;
            while self.at(r) == b'-' {
                r += 1;
            }
            if r >= self.n || !self.has(r, ACTOR_REST) {
                break;
            }
            r = self.step_char(r);
            while r < self.n && self.has(r, ACTOR_REST) {
                r = self.step_char(r);
            }
            q = r;
        }
        self.emit_text(T::Actor, p, q, js::trim(&self.src[p..q]));
    }

    fn number(&mut self) -> bool {
        let p = self.p;
        let mut q = p;
        while self.at(q).is_ascii_digit() {
            q += 1;
        }
        let whole = q > p;
        if self.at(q) == b'.' && self.at(q + 1).is_ascii_digit() {
            let r = if self.at(q + 2).is_ascii_digit() { q + 3 } else { q + 2 };
            if matches!(self.at(r), b' ' | b'\n') {
                self.emit(T::Num, p, r);
                return true;
            }
        }
        if whole && matches!(self.at(q), b' ' | b'\n') {
            self.emit(T::Num, p, q);
            return true;
        }
        false
    }

    fn dash(&mut self) {
        let p = self.p;
        let d = self.at(p + 1);
        let e = self.at(p + 2);
        let (kind, len) = match (d, e) {
            (b'>', b'>') => (T::SolidArrow, 3),
            (b'>', _) => (T::SolidOpenArrow, 2),
            (b'x' | b'X', _) => (T::SolidCross, 2),
            (b')', _) => (T::SolidPoint, 2),
            (b'|', b'\\') => (T::SolidArrowTop, 3),
            (b'|', b'/') => (T::SolidArrowBottom, 3),
            (b'\\', b'\\') => (T::StickArrowTop, 3),
            (b'/', b'/') => (T::StickArrowBottom, 3),
            (b'-', _) => {
                let f = self.at(p + 3);
                match (e, f) {
                    (b'>', b'>') => (T::DottedArrow, 4),
                    (b'>', _) => (T::DottedOpenArrow, 3),
                    (b'x' | b'X', _) => (T::DottedCross, 3),
                    (b')', _) => (T::DottedPoint, 3),
                    (b'|', b'\\') => (T::SolidArrowTopDotted, 4),
                    (b'|', b'/') => (T::SolidArrowBottomDotted, 4),
                    (b'\\', b'\\') => (T::StickArrowTopDotted, 4),
                    (b'/', b'/') => (T::StickArrowBottomDotted, 4),
                    _ => (T::Minus, 1),
                }
            }
            _ => (T::Minus, 1),
        };
        self.emit(kind, p, p + len);
    }

    fn reverse(&mut self, c: u8) -> bool {
        let p = self.p;
        let d = self.at(p + 1);
        if (d != b'|' && d != c) || self.at(p + 2) != b'-' {
            return false;
        }
        let dotted = self.at(p + 3) == b'-';
        let top = c == b'/';
        let kind = match (d == b'|', dotted, top) {
            (true, true, true) => T::SolidArrowTopReverseDotted,
            (true, true, false) => T::SolidArrowBottomReverseDotted,
            (true, false, true) => T::SolidArrowTopReverse,
            (true, false, false) => T::SolidArrowBottomReverse,
            (false, true, true) => T::StickArrowTopReverseDotted,
            (false, true, false) => T::StickArrowBottomReverseDotted,
            (false, false, true) => T::StickArrowTopReverse,
            (false, false, false) => T::StickArrowBottomReverse,
        };
        self.emit(kind, p, p + if dotted { 4 } else { 3 });
        true
    }

    fn title(&mut self) -> bool {
        if !self.ci(self.p, "title") {
            return false;
        }
        let mut q = self.p + 5;
        let legacy = self.at(q) == b':';
        if legacy {
            q += 1;
        }
        let mut e = q;
        while e < self.n && self.at(e) != b'\n' && self.is_space(e) {
            e = self.step_char(e);
        }
        if e == self.n || self.at(e) == b'\n' {
            self.p = e;
            return true;
        }
        if !self.is_space(q) || self.at(q) == b'\r' || !self.has(self.step_char(q), LINE) {
            return false;
        }
        let end = self.line_run(self.step_char(q));
        self.emit(if legacy { T::LegacyTitle } else { T::Title }, self.p, end);
        true
    }

    fn acc(&mut self) -> bool {
        let descr = self.ci(self.p, "accdescr");
        if !descr && !self.ci(self.p, "acctitle") {
            return false;
        }
        let q = self.skip_ws(self.p + 8);
        let c = self.at(q);
        if c == b':' {
            let end = self.skip_ws(q + 1);
            self.emit(if descr { T::AccDescr } else { T::AccTitle }, self.p, end);
            self.push(if descr { S::AccDescr } else { S::AccTitle });
            return true;
        }
        if descr && c == b'{' {
            self.p = self.skip_ws(q + 1);
            self.push(S::AccDescrMultiline);
            return true;
        }
        false
    }

    fn keywords(&mut self, c: u8) -> bool {
        match c | 32 {
            b'a' => {
                self.keyword("actor", T::ParticipantActor, Some(S::Id))
                    || self.keyword("alt", T::Alt, Some(S::Line))
                    || self.keyword("and", T::And, Some(S::Line))
                    || self.keyword("activate", T::Activate, Some(S::Id))
                    || self.acc()
                    || self.keyword("autonumber", T::Autonumber, None)
            }
            b'b' => self.keyword("box", T::Box, Some(S::Line)) || self.keyword("break", T::Break, Some(S::Line)),
            b'c' => self.keyword("create", T::Create, None) || self.keyword("critical", T::Critical, Some(S::Line)),
            b'd' => {
                self.keyword("destroy", T::Destroy, Some(S::Id))
                    || self.menu("details", T::Details)
                    || self.keyword("deactivate", T::Deactivate, Some(S::Id))
            }
            b'e' => self.keyword("else", T::Else, Some(S::Line)) || self.keyword("end", T::EndKw, None),
            b'l' => {
                self.keyword("loop", T::Loop, Some(S::Line))
                    || self.keyword("left of", T::LeftOf, None)
                    || self.menu("links", T::Links)
                    || self.menu("link", T::Link)
            }
            b'n' => self.keyword("note", T::Note, None),
            b'o' => {
                self.keyword("opt", T::Opt, Some(S::Line))
                    || self.keyword("option", T::Option, Some(S::Line))
                    || self.keyword("over", T::Over, None)
                    || self.keyword("off", T::Off, None)
            }
            b'p' => {
                self.keyword("participant", T::Participant, Some(S::Id))
                    || self.keyword("par", T::Par, Some(S::Line))
                    || self.keyword("par_over", T::ParOver, Some(S::Line))
                    || self.menu("properties", T::Properties)
            }
            b'r' => self.keyword("rect", T::Rect, Some(S::Line)) || self.keyword("right of", T::RightOf, None),
            b's' => self.keyword("sequencediagram", T::Sd, None),
            b't' => self.title(),
            _ => false,
        }
    }

    fn initial(&mut self) {
        let p = self.p;
        let c = self.at(p);
        if c == b'\n' {
            let mut q = p + 1;
            while self.at(q) == b'\n' {
                q += 1;
            }
            self.emit(T::Newline, p, q);
            return;
        }
        if self.is_space(p) {
            self.p = self.skip_ws(self.step_char(p));
            return;
        }
        if c == b'#' || (c == b'%' && self.at(p + 1) != b'{') {
            self.p = self.eol(p);
            return;
        }
        if (c.is_ascii_digit() || c == b'.') && self.number() {
            return;
        }
        if c.is_ascii_alphabetic() && self.keywords(c) {
            return;
        }
        if c == b',' {
            self.emit(T::Comma, p, p + 1);
        } else if c == b';' {
            self.emit(T::Newline, p, p + 1);
        } else if self.has(p, ACTOR_START) {
            self.actor();
        } else if c == b'-' {
            self.dash();
        } else if c == b'<' && self.src[p..].starts_with("<<->>") {
            self.emit(T::BidirectionalSolidArrow, p, p + 5);
        } else if c == b'<' && self.src[p..].starts_with("<<-->>") {
            self.emit(T::BidirectionalDottedArrow, p, p + 6);
        } else if (c == b'/' || c == b'\\') && self.reverse(c) {
        } else if c == b':' {
            let end = self.line_run(p + 1);
            self.emit(T::Txt, p, end);
        } else if c == b'+' {
            self.emit(T::Plus, p, p + 1);
        } else if c == b'(' && self.at(p + 1) == b')' {
            self.emit(T::Central, p, p + 2);
        } else {
            let end = self.step_char(p);
            self.emit(T::Invalid, p, end);
        }
    }

    fn alias_ahead(&self, w: usize, from: usize) -> bool {
        w > from && self.ci(w, "as") && self.is_space(w + 2)
    }

    // A participant name, up to an alias, a config object, or the end of the statement.
    fn id(&mut self) -> bool {
        if self.skip_same_line() {
            return true;
        }
        let p = self.p;
        let c = self.at(p);
        if c == b'#' {
            self.p = self.eol(p);
            return true;
        }
        if c == b'@' && self.at(p + 1) == b'{' {
            self.begin(T::ConfigStart, 2, S::Config);
            return true;
        }
        let mut a = p;
        while a < self.n && self.has(a, ID) {
            a = self.step_char(a);
        }
        if a > p {
            let w = self.skip_ws(a);
            if self.at(w) == b'@' && self.at(w + 1) == b'{' {
                self.emit(T::Actor, p, a);
                return true;
            }
            if self.alias_ahead(w, a) {
                self.emit(T::Actor, p, a);
                self.push(S::Alias);
                return true;
            }
        }
        let mut b = a;
        while b < self.n && self.has(b, ID_WIDE) {
            b = self.step_char(b);
        }
        if b > p {
            let end = self.at(b);
            // Before any other delimiter the name must be followed by a comment, so it ends at the last one.
            let mut cut = b;
            if b < self.n && end != b'\n' && end != b';' {
                cut -= 1;
                while cut > p && self.at(cut) != b'#' {
                    cut -= 1;
                }
            }
            if cut > p {
                self.emit_text(T::Actor, p, cut, js::trim(&self.src[p..cut]));
                self.pop();
                return true;
            }
        }
        if self.at(b) == b'<' {
            let e = self.eol(p);
            self.emit(T::Invalid, p, e);
            self.pop();
            return true;
        }
        if c != b'\n' {
            let e = self.eol(p);
            self.emit_text(T::Invalid, p, e, js::trim(&self.src[p..e]));
            self.pop();
            return true;
        }
        false
    }

    fn step(&mut self) -> bool {
        match self.state {
            S::Initial => {
                self.initial();
                true
            }
            S::Id => self.id(),
            S::Alias => {
                if self.skip_same_line() {
                    return true;
                }
                if self.at(self.p) == b'#' {
                    self.p = self.eol(self.p);
                    return true;
                }
                self.pop();
                self.pop();
                if self.word("as") {
                    self.begin(T::As, 2, S::Line);
                } else {
                    self.emit(T::Newline, self.p, self.p);
                }
                true
            }
            S::Line => {
                if self.skip_same_line() {
                    return true;
                }
                if self.at(self.p) == b'#' {
                    self.p = self.eol(self.p);
                    return true;
                }
                let end = self.line_run(self.p);
                self.emit(T::RestOfLine, self.p, end);
                self.pop();
                true
            }
            S::Config => {
                let p = self.p;
                if self.at(p) != b'}' {
                    let q = js::index_of(self.src, "}", p).unwrap_or(self.n);
                    self.emit(T::ConfigContent, p, q);
                } else {
                    let w = self.skip_ws(p + 1);
                    let alias = self.alias_ahead(w, p + 1);
                    self.emit(T::ConfigEnd, p, p + 1);
                    self.pop();
                    if alias {
                        self.push(S::Alias);
                    } else {
                        self.pop();
                    }
                }
                true
            }
            S::AccTitle | S::AccDescr => {
                let kind = if self.state == S::AccTitle { T::AccTitleValue } else { T::AccDescrValue };
                let e = self.eol(self.p);
                self.emit(kind, self.p, e);
                self.pop();
                true
            }
            S::AccDescrMultiline => {
                let p = self.p;
                if self.at(p) == b'}' {
                    self.p += 1;
                    self.pop();
                } else {
                    let q = js::index_of(self.src, "}", p).unwrap_or(self.n);
                    self.emit(T::AccDescrMultilineValue, p, q);
                }
                true
            }
        }
    }
}

pub fn tokenize(src: &str) -> Vec<Token<'_>> {
    let n = src.len();
    let mut l =
        Lexer { src, b: src.as_bytes(), n, tokens: Vec::new(), stack: Vec::new(), state: S::Initial, p: 0, next_nl: None };
    while l.p < n {
        if !l.step() {
            l.tokens.push(Token { kind: T::Error, text: "", start: l.p });
            return l.tokens;
        }
    }
    // Mermaid's lexer tries its rules once more on the empty remainder before reporting the end.
    let last = match l.state {
        S::Initial | S::Alias => Some(T::Newline),
        S::Line => Some(T::RestOfLine),
        S::AccTitle => Some(T::AccTitleValue),
        S::AccDescr => Some(T::AccDescrValue),
        S::AccDescrMultiline => Some(T::AccDescrMultilineValue),
        S::Id | S::Config => None,
    };
    if let Some(kind) = last {
        l.emit(kind, n, n);
    }
    l.tokens.push(Token { kind: T::End, text: "", start: n });
    l.tokens
}
