use crate::js;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum T {
    End,
    Error,
    DirectionTb,
    DirectionBt,
    DirectionRl,
    DirectionLr,
    Title,
    AccDescription,
    AccTitle,
    AccTitleValue,
    AccDescr,
    AccDescrValue,
    AccDescrMultilineValue,
    Newline,
    C4Context,
    C4Container,
    C4Component,
    C4Dynamic,
    C4Deployment,
    Person,
    PersonExt,
    System,
    SystemDb,
    SystemQueue,
    SystemExt,
    SystemExtDb,
    SystemExtQueue,
    Container,
    ContainerDb,
    ContainerQueue,
    ContainerExt,
    ContainerExtDb,
    ContainerExtQueue,
    Component,
    ComponentDb,
    ComponentQueue,
    ComponentExt,
    ComponentExtDb,
    ComponentExtQueue,
    EnterpriseBoundary,
    SystemBoundary,
    Boundary,
    ContainerBoundary,
    Node,
    NodeL,
    NodeR,
    Rel,
    BiRel,
    RelU,
    RelD,
    RelL,
    RelR,
    RelB,
    RelIndex,
    UpdateElStyle,
    UpdateRelStyle,
    UpdateLayoutConfig,
    EofInStruct,
    AttributeEmpty,
    Str,
    StrKey,
    StrValue,
    LBrace,
    RBrace,
    Eof,
}

impl T {
    pub fn name(self) -> &'static str {
        match self {
            T::End => "$end",
            T::Error => "INVALID",
            T::DirectionTb => "direction_tb",
            T::DirectionBt => "direction_bt",
            T::DirectionRl => "direction_rl",
            T::DirectionLr => "direction_lr",
            T::Title => "title",
            T::AccDescription => "accDescription",
            T::AccTitle => "acc_title",
            T::AccTitleValue => "acc_title_value",
            T::AccDescr => "acc_descr",
            T::AccDescrValue => "acc_descr_value",
            T::AccDescrMultilineValue => "acc_descr_multiline_value",
            T::Newline => "NEWLINE",
            T::C4Context => "C4_CONTEXT",
            T::C4Container => "C4_CONTAINER",
            T::C4Component => "C4_COMPONENT",
            T::C4Dynamic => "C4_DYNAMIC",
            T::C4Deployment => "C4_DEPLOYMENT",
            T::Person => "PERSON",
            T::PersonExt => "PERSON_EXT",
            T::System => "SYSTEM",
            T::SystemDb => "SYSTEM_DB",
            T::SystemQueue => "SYSTEM_QUEUE",
            T::SystemExt => "SYSTEM_EXT",
            T::SystemExtDb => "SYSTEM_EXT_DB",
            T::SystemExtQueue => "SYSTEM_EXT_QUEUE",
            T::Container => "CONTAINER",
            T::ContainerDb => "CONTAINER_DB",
            T::ContainerQueue => "CONTAINER_QUEUE",
            T::ContainerExt => "CONTAINER_EXT",
            T::ContainerExtDb => "CONTAINER_EXT_DB",
            T::ContainerExtQueue => "CONTAINER_EXT_QUEUE",
            T::Component => "COMPONENT",
            T::ComponentDb => "COMPONENT_DB",
            T::ComponentQueue => "COMPONENT_QUEUE",
            T::ComponentExt => "COMPONENT_EXT",
            T::ComponentExtDb => "COMPONENT_EXT_DB",
            T::ComponentExtQueue => "COMPONENT_EXT_QUEUE",
            T::EnterpriseBoundary => "ENTERPRISE_BOUNDARY",
            T::SystemBoundary => "SYSTEM_BOUNDARY",
            T::Boundary => "BOUNDARY",
            T::ContainerBoundary => "CONTAINER_BOUNDARY",
            T::Node => "NODE",
            T::NodeL => "NODE_L",
            T::NodeR => "NODE_R",
            T::Rel => "REL",
            T::BiRel => "BIREL",
            T::RelU => "REL_U",
            T::RelD => "REL_D",
            T::RelL => "REL_L",
            T::RelR => "REL_R",
            T::RelB => "REL_B",
            T::RelIndex => "REL_INDEX",
            T::UpdateElStyle => "UPDATE_EL_STYLE",
            T::UpdateRelStyle => "UPDATE_REL_STYLE",
            T::UpdateLayoutConfig => "UPDATE_LAYOUT_CONFIG",
            T::EofInStruct => "EOF_IN_STRUCT",
            T::AttributeEmpty => "ATTRIBUTE_EMPTY",
            T::Str => "STR",
            T::StrKey => "STR_KEY",
            T::StrValue => "STR_VALUE",
            T::LBrace => "LBRACE",
            T::RBrace => "RBRACE",
            T::Eof => "EOF",
        }
    }
}

fn keyword(word: &str) -> Option<T> {
    Some(match word {
        "C4Context" => T::C4Context,
        "C4Container" => T::C4Container,
        "C4Component" => T::C4Component,
        "C4Dynamic" => T::C4Dynamic,
        "C4Deployment" => T::C4Deployment,
        "Person" => T::Person,
        "Person_Ext" => T::PersonExt,
        "System" => T::System,
        "SystemDb" => T::SystemDb,
        "SystemQueue" => T::SystemQueue,
        "System_Ext" => T::SystemExt,
        "SystemDb_Ext" => T::SystemExtDb,
        "SystemQueue_Ext" => T::SystemExtQueue,
        "Container" => T::Container,
        "ContainerDb" => T::ContainerDb,
        "ContainerQueue" => T::ContainerQueue,
        "Container_Ext" => T::ContainerExt,
        "ContainerDb_Ext" => T::ContainerExtDb,
        "ContainerQueue_Ext" => T::ContainerExtQueue,
        "Component" => T::Component,
        "ComponentDb" => T::ComponentDb,
        "ComponentQueue" => T::ComponentQueue,
        "Component_Ext" => T::ComponentExt,
        "ComponentDb_Ext" => T::ComponentExtDb,
        "ComponentQueue_Ext" => T::ComponentExtQueue,
        "Enterprise_Boundary" => T::EnterpriseBoundary,
        "System_Boundary" => T::SystemBoundary,
        "Boundary" => T::Boundary,
        "Container_Boundary" => T::ContainerBoundary,
        "Deployment_Node" | "Node" => T::Node,
        "Node_L" => T::NodeL,
        "Node_R" => T::NodeR,
        "Rel" => T::Rel,
        "BiRel" => T::BiRel,
        "Rel_Up" | "Rel_U" => T::RelU,
        "Rel_Down" | "Rel_D" => T::RelD,
        "Rel_Left" | "Rel_L" => T::RelL,
        "Rel_Right" | "Rel_R" => T::RelR,
        "Rel_Back" => T::RelB,
        "RelIndex" => T::RelIndex,
        "UpdateElementStyle" => T::UpdateElStyle,
        "UpdateRelStyle" => T::UpdateRelStyle,
        "UpdateLayoutConfig" => T::UpdateLayoutConfig,
        _ => return None,
    })
}

pub struct Token {
    pub kind: T,
    pub start: usize,
    pub end: usize,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum S {
    Initial,
    Struct,
    Attribute,
    String,
    StringKv,
    StringKvKey,
    StringKvValue,
    Acc,
    AccDescrMultiline,
}

const DIRECTIONS: [(&str, T); 4] = [("TB", T::DirectionTb), ("BT", T::DirectionBt), ("RL", T::DirectionRl), ("LR", T::DirectionLr)];

struct Lexer<'a> {
    src: &'a str,
    b: &'a [u8],
    n: usize,
    tokens: Vec<Token>,
    p: usize,
}

impl Lexer<'_> {
    fn at(&self, q: usize) -> u8 {
        self.b.get(q).copied().unwrap_or(0xff)
    }

    fn space_at(&self, q: usize) -> Option<char> {
        js::char_at(self.src, q).filter(|&c| js::is_space(c))
    }

    fn emit(&mut self, kind: T, s: usize, e: usize) {
        self.tokens.push(Token { kind, start: s, end: e });
        self.p = e;
    }

    fn skip_ws(&self, mut q: usize) -> usize {
        while let Some(c) = self.space_at(q) {
            q += c.len_utf8();
        }
        q
    }

    fn up_to(&self, ch: &str, from: usize) -> usize {
        js::index_of(self.src, ch, from).unwrap_or(self.n)
    }

    // `word\s[^#\n;]+`
    fn statement(&mut self, word: &str, kind: T) -> bool {
        let p = self.p;
        if !self.src[p..].starts_with(word) {
            return false;
        }
        let Some(space) = self.space_at(p + word.len()) else { return false };
        let from = p + word.len() + space.len_utf8();
        let mut q = from;
        while q < self.n && !matches!(self.b[q], b'#' | b'\n' | b';') {
            q += 1;
        }
        if q == from {
            return false;
        }
        self.emit(kind, p, q);
        true
    }

    // `.*direction\s+XX[^\n]*` from p: the last `direction` before the end of the line wins, as the
    // greedy `.*` backs up to it.
    fn direction(&self, line_end: usize, word: &str) -> Option<usize> {
        let p = self.p;
        let mut found = None;
        let mut from = p;
        while let Some(at) = js::index_of(self.src, "direction", from).filter(|&at| at < line_end) {
            let spaces = self.skip_ws(at + 9);
            if spaces > at + 9 && self.src[spaces..].starts_with(word) {
                found = Some(spaces + 2);
            }
            from = at + 1;
        }
        found.map(|after| self.up_to("\n", after))
    }
}

/// Follows the lexer Jison compiles from c4Diagram.jison: its rule order, its start conditions,
/// and what it returns once the input runs out in each of them.
pub fn tokenize(src: &str) -> Vec<Token> {
    let n = src.len();
    let mut l = Lexer { src, b: src.as_bytes(), n, tokens: Vec::new(), p: 0 };
    let mut state = S::Initial;
    let mut acc_value = T::AccTitleValue;
    let mut done = false;
    // Where the next `direction` is, once searched for.
    let mut dir_next: Option<Option<usize>> = None;
    let mut line_end: Option<usize> = None;
    let mut dir_failed = 0;

    loop {
        // Jison notes the end of input one call before it reports it, so a rule that matches
        // nothing gets one last turn.
        if done {
            l.emit(T::End, n, n);
            break;
        }
        let p = l.p;
        if p >= n {
            done = true;
        }
        let c = l.at(p);

        match state {
            S::Initial => {
                if p >= n {
                    l.emit(T::Eof, n, n);
                    continue;
                }
                if dir_next != Some(None) && p >= dir_failed {
                    if dir_next.is_none_or(|next| next.is_some_and(|at| at < p)) {
                        dir_next = Some(js::index_of(src, "direction", p));
                    }
                    if let Some(Some(next)) = dir_next {
                        let end = match line_end {
                            Some(end) if end >= p => end,
                            _ => {
                                let end = src[p..].find(['\n', '\r', '\u{2028}', '\u{2029}']).map_or(n, |at| at + p);
                                line_end = Some(end);
                                end
                            }
                        };
                        if next < end {
                            if let Some((after, kind)) =
                                DIRECTIONS.iter().find_map(|&(word, kind)| l.direction(end, word).map(|after| (after, kind)))
                            {
                                l.emit(kind, p, after);
                                continue;
                            }
                            // No direction statement starts anywhere in the rest of this line either.
                            dir_failed = end;
                        }
                    }
                }
                if c == b't' {
                    // `title[^\S\r\n]*(?=[\r\n]|$)\s*`: line breaks are consumed too, as the grammar rejects blank statements.
                    if src[p..].starts_with("title") {
                        let mut q = p + 5;
                        while let Some(s) = l.space_at(q).filter(|&s| s != '\r' && s != '\n') {
                            q += s.len_utf8();
                        }
                        if q >= n || matches!(l.at(q), b'\r' | b'\n') {
                            l.p = l.skip_ws(q);
                            continue;
                        }
                    }
                    if l.statement("title", T::Title) {
                        continue;
                    }
                }
                if c == b'a' {
                    if l.statement("accDescription", T::AccDescription) {
                        continue;
                    }
                    let title = src[p..].starts_with("accTitle");
                    if title || src[p..].starts_with("accDescr") {
                        let q = l.skip_ws(p + 8);
                        let d = l.at(q);
                        if d == b':' {
                            let end = l.skip_ws(q + 1);
                            l.emit(if title { T::AccTitle } else { T::AccDescr }, p, end);
                            acc_value = if title { T::AccTitleValue } else { T::AccDescrValue };
                            state = S::Acc;
                            continue;
                        }
                        if d == b'{' && !title {
                            l.p = l.skip_ws(q + 1);
                            state = S::AccDescrMultiline;
                            continue;
                        }
                    }
                }
                if c == b'%' && l.at(p + 1) == b'%' {
                    // A comment takes the line breaks after it, so no NEWLINE follows.
                    let mut q = l.up_to("\n", p + 2);
                    while q < n && matches!(l.b[q], b'\n' | b'\r') {
                        q += 1;
                    }
                    l.p = q;
                    continue;
                }
                if l.space_at(p).is_some() {
                    let mut q = p;
                    let mut last = None;
                    while let Some(s) = l.space_at(q) {
                        if s == '\n' {
                            last = Some(q);
                        }
                        q += s.len_utf8();
                    }
                    match last {
                        Some(last) => l.emit(T::Newline, p, last + 1),
                        None => l.p = q,
                    }
                    continue;
                }
                if c == b'{' {
                    l.emit(T::LBrace, p, p + 1);
                    continue;
                }
                if c == b'}' {
                    l.emit(T::RBrace, p, p + 1);
                    continue;
                }
                if js::is_word(c as char) {
                    let mut q = p + 1;
                    while q < n && js::is_word(l.b[q] as char) {
                        q += 1;
                    }
                    if let Some(kind) = keyword(&src[p..q]) {
                        if kind > T::C4Deployment {
                            state = S::Struct;
                        }
                        l.emit(kind, p, q);
                        continue;
                    }
                }
                l.emit(T::Error, p, p);
                break;
            }
            S::Struct => {
                if p >= n {
                    l.emit(T::EofInStruct, n, n);
                } else if c == b'(' {
                    let mut q = p + 1;
                    while l.at(q) == b' ' {
                        q += 1;
                    }
                    if l.at(q) == b',' {
                        l.emit(T::AttributeEmpty, p, q + 1);
                    } else {
                        l.p += 1;
                    }
                    state = S::Attribute;
                } else if c == b')' {
                    l.p += 1;
                    state = S::Initial;
                } else {
                    l.emit(T::Error, p, p);
                    break;
                }
            }
            S::Attribute => {
                if p >= n {
                    continue;
                }
                if c == b')' {
                    l.p += 1;
                    state = S::Initial;
                } else if c == b',' {
                    if l.at(p + 1) == b',' {
                        l.emit(T::AttributeEmpty, p, p + 2);
                    } else {
                        l.p += 1;
                    }
                } else {
                    let mut q = p;
                    while l.at(q) == b' ' {
                        q += 1;
                    }
                    match l.at(q) {
                        b'"' if l.at(q + 1) == b'"' => l.emit(T::AttributeEmpty, p, q + 2),
                        b'"' => {
                            l.p = q + 1;
                            state = S::String;
                        }
                        b'$' => {
                            l.p = q + 1;
                            state = S::StringKv;
                        }
                        // An unquoted value runs to the next comma, through closing parentheses and line breaks.
                        _ => {
                            let end = l.up_to(",", p);
                            l.emit(T::Str, p, end);
                        }
                    }
                }
            }
            S::String => {
                if c == b'"' {
                    l.p += 1;
                    state = S::Attribute;
                } else {
                    let end = l.up_to("\"", p);
                    l.emit(T::Str, p, end);
                }
            }
            S::StringKv => {
                let end = l.up_to("=", p);
                l.emit(T::StrKey, p, end);
                state = S::StringKvKey;
            }
            S::StringKvKey => {
                if p >= n {
                    continue;
                }
                let mut q = p + 1;
                if c == b'=' {
                    while l.at(q) == b' ' {
                        q += 1;
                    }
                }
                if c != b'=' || l.at(q) != b'"' {
                    l.emit(T::Error, p, p);
                    break;
                }
                l.p = q + 1;
                state = S::StringKvValue;
            }
            S::StringKvValue => {
                if p >= n {
                    continue;
                }
                if c == b'"' {
                    l.p += 1;
                    state = S::Attribute;
                } else {
                    let end = l.up_to("\"", p);
                    l.emit(T::StrValue, p, end);
                }
            }
            S::Acc => {
                let end = l.up_to("\n", p);
                l.emit(acc_value, p, end);
                state = S::Initial;
            }
            S::AccDescrMultiline => {
                if c == b'}' {
                    l.p += 1;
                    state = S::Initial;
                } else {
                    let end = l.up_to("}", p);
                    l.emit(T::AccDescrMultilineValue, p, end);
                }
            }
        }
    }
    l.tokens
}
