use crate::diagrams::common::scan::{line_end, word_at};
use crate::js;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum T {
    End,
    Error,
    Title,
    AccTitle,
    AccTitleValue,
    AccDescr,
    AccDescrValue,
    AccDescrMultilineValue,
    DirectionTb,
    DirectionBt,
    DirectionRl,
    DirectionLr,
    Newline,
    Eof,
    Rd,
    StructStart,
    StructStop,
    StyleSeparator,
    Colonsep,
    Id,
    Text,
    Risk,
    VerifyMthd,
    Requirement,
    FunctionalRequirement,
    InterfaceRequirement,
    PerformanceRequirement,
    PhysicalRequirement,
    DesignConstraint,
    LowRisk,
    MedRisk,
    HighRisk,
    VerifyAnalysis,
    VerifyDemonstration,
    VerifyInspection,
    VerifyTest,
    Element,
    Contains,
    Copies,
    Derives,
    Satisfies,
    Verifies,
    Refines,
    Traces,
    Type,
    DocRef,
    Style,
    ClassDef,
    Class,
    Alpha,
    Colon,
    Semicolon,
    Percent,
    Minus,
    Brkt,
    EndArrowL,
    EndArrowR,
    Line,
    QString,
    UnqString,
    Comma,
}

impl T {
    pub fn name(self) -> &'static str {
        match self {
            T::End => "$end",
            T::Error => "INVALID",
            T::Title => "title",
            T::AccTitle => "acc_title",
            T::AccTitleValue => "acc_title_value",
            T::AccDescr => "acc_descr",
            T::AccDescrValue => "acc_descr_value",
            T::AccDescrMultilineValue => "acc_descr_multiline_value",
            T::DirectionTb => "direction_tb",
            T::DirectionBt => "direction_bt",
            T::DirectionRl => "direction_rl",
            T::DirectionLr => "direction_lr",
            T::Newline => "NEWLINE",
            T::Eof => "EOF",
            T::Rd => "RD",
            T::StructStart => "STRUCT_START",
            T::StructStop => "STRUCT_STOP",
            T::StyleSeparator => "STYLE_SEPARATOR",
            T::Colonsep => "COLONSEP",
            T::Id => "ID",
            T::Text => "TEXT",
            T::Risk => "RISK",
            T::VerifyMthd => "VERIFYMTHD",
            T::Requirement => "REQUIREMENT",
            T::FunctionalRequirement => "FUNCTIONAL_REQUIREMENT",
            T::InterfaceRequirement => "INTERFACE_REQUIREMENT",
            T::PerformanceRequirement => "PERFORMANCE_REQUIREMENT",
            T::PhysicalRequirement => "PHYSICAL_REQUIREMENT",
            T::DesignConstraint => "DESIGN_CONSTRAINT",
            T::LowRisk => "LOW_RISK",
            T::MedRisk => "MED_RISK",
            T::HighRisk => "HIGH_RISK",
            T::VerifyAnalysis => "VERIFY_ANALYSIS",
            T::VerifyDemonstration => "VERIFY_DEMONSTRATION",
            T::VerifyInspection => "VERIFY_INSPECTION",
            T::VerifyTest => "VERIFY_TEST",
            T::Element => "ELEMENT",
            T::Contains => "CONTAINS",
            T::Copies => "COPIES",
            T::Derives => "DERIVES",
            T::Satisfies => "SATISFIES",
            T::Verifies => "VERIFIES",
            T::Refines => "REFINES",
            T::Traces => "TRACES",
            T::Type => "TYPE",
            T::DocRef => "DOCREF",
            T::Style => "STYLE",
            T::ClassDef => "CLASSDEF",
            T::Class => "CLASS",
            T::Alpha => "ALPHA",
            T::Colon => "COLON",
            T::Semicolon => "SEMICOLON",
            T::Percent => "PERCENT",
            T::Minus => "MINUS",
            T::Brkt => "BRKT",
            T::EndArrowL => "END_ARROW_L",
            T::EndArrowR => "END_ARROW_R",
            T::Line => "LINE",
            T::QString => "qString",
            T::UnqString => "unqString",
            T::Comma => "COMMA",
        }
    }

    /// What a keyword stands for in the model.
    pub fn value(self) -> &'static str {
        match self {
            T::Requirement => "Requirement",
            T::FunctionalRequirement => "Functional Requirement",
            T::InterfaceRequirement => "Interface Requirement",
            T::PerformanceRequirement => "Performance Requirement",
            T::PhysicalRequirement => "Physical Requirement",
            T::DesignConstraint => "Design Constraint",
            T::LowRisk => "Low",
            T::MedRisk => "Medium",
            T::HighRisk => "High",
            T::VerifyAnalysis => "Analysis",
            T::VerifyDemonstration => "Demonstration",
            T::VerifyInspection => "Inspection",
            T::VerifyTest => "Test",
            T::Contains => "contains",
            T::Copies => "copies",
            T::Derives => "derives",
            T::Satisfies => "satisfies",
            T::Verifies => "verifies",
            T::Refines => "refines",
            T::Traces => "traces",
            _ => "",
        }
    }
}

// Every keyword is matched without regard to case and must end at a word boundary.
fn keyword(word: &str) -> Option<T> {
    Some(match word.to_ascii_lowercase().as_str() {
        "requirementdiagram" => T::Rd,
        "id" => T::Id,
        "text" => T::Text,
        "risk" => T::Risk,
        "verifymethod" => T::VerifyMthd,
        "requirement" => T::Requirement,
        "functionalrequirement" => T::FunctionalRequirement,
        "interfacerequirement" => T::InterfaceRequirement,
        "performancerequirement" => T::PerformanceRequirement,
        "physicalrequirement" => T::PhysicalRequirement,
        "designconstraint" => T::DesignConstraint,
        "low" => T::LowRisk,
        "medium" => T::MedRisk,
        "high" => T::HighRisk,
        "analysis" => T::VerifyAnalysis,
        "demonstration" => T::VerifyDemonstration,
        "inspection" => T::VerifyInspection,
        "test" => T::VerifyTest,
        "element" => T::Element,
        "contains" => T::Contains,
        "copies" => T::Copies,
        "derives" => T::Derives,
        "satisfies" => T::Satisfies,
        "verifies" => T::Verifies,
        "refines" => T::Refines,
        "traces" => T::Traces,
        "type" => T::Type,
        "docref" => T::DocRef,
        "style" => T::Style,
        "classdef" => T::ClassDef,
        "class" => T::Class,
        _ => return None,
    })
}

const DIRECTIONS: [T; 4] = [T::DirectionTb, T::DirectionBt, T::DirectionRl, T::DirectionLr];
const LONGEST_KEYWORD: usize = 22;

#[derive(Clone, Copy, PartialEq, Eq)]
enum S {
    Initial,
    String,
    Style,
    AccTitle,
    AccDescr,
    AccDescrMultiline,
}

#[derive(Default)]
pub struct Tokens<'a> {
    pub types: Vec<T>,
    pub texts: Vec<&'a str>,
    pub starts: Vec<usize>,
}

fn is_word_byte(b: &[u8], at: usize) -> bool {
    b.get(at).is_some_and(|&c| js::is_word(char::from(c)))
}

fn space_at(src: &str, at: usize) -> Option<char> {
    js::char_at(src, at).filter(|&c| js::is_space(c))
}

fn skip_spaces(src: &str, mut at: usize) -> usize {
    while let Some(c) = space_at(src, at) {
        at += c.len_utf8();
    }
    at
}

// `accTitle\s*:\s*`, `accDescr\s*:\s*` or `accDescr\s*\{\s*` at `at`.
fn acc(src: &str, at: usize, word: &str, sep: u8) -> Option<usize> {
    if !word_at(src, at, word) {
        return None;
    }
    let q = skip_spaces(src, at + word.len());
    (src.as_bytes().get(q) == Some(&sep)).then(|| skip_spaces(src, q + 1))
}

// Where each `direction\s+(?:(TB)|(BT)|(RL)|LR)` starts and where it ends, by kind.
fn directions(src: &str) -> [Vec<(usize, usize)>; 4] {
    let mut found: [Vec<(usize, usize)>; 4] = Default::default();
    let b = src.as_bytes();
    let mut i = 0;
    while let Some(at) = src[i..].find(['d', 'D']).map(|at| at + i) {
        i = at + 1;
        if !word_at(src, at, "direction") {
            continue;
        }
        let q = skip_spaces(src, at + 9);
        if q == at + 9 {
            continue;
        }
        let kind = match b.get(q..q + 2).map(|w| [w[0].to_ascii_lowercase(), w[1].to_ascii_lowercase()]) {
            Some([b't', b'b']) => 0,
            Some([b'b', b't']) => 1,
            Some([b'r', b'l']) => 2,
            Some([b'l', b'r']) => 3,
            _ => continue,
        };
        found[kind].push((at, q + 2));
        i = q + 2;
    }
    found
}

// Produces the token stream of Mermaid's requirement lexer. Its rules are tried in order and
// the first match wins, so a line that holds a direction statement anywhere is one token.
pub fn tokenize(src: &str) -> Tokens<'_> {
    let n = src.len();
    let b = src.as_bytes();
    let mut out = Tokens::default();
    let mut stack: Vec<S> = Vec::new();
    let mut state = S::Initial;
    let mut p = 0;

    let dirs = directions(src);
    let any_dir = dirs.iter().any(|list| !list.is_empty());
    let mut dir_seen = [0usize; 4];
    let mut line_stop: Option<usize> = None;

    macro_rules! emit {
        ($kind:expr, $s:expr, $e:expr) => {{
            let (s, e) = ($s, $e);
            out.types.push($kind);
            out.texts.push(&src[s..e]);
            out.starts.push(s);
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
        () => {{
            if let Some(s) = stack.pop() {
                state = s;
            }
        }};
    }

    while p < n {
        let c = b[p];
        let mut ok = true;
        match state {
            S::Initial => 'rule: {
                if c | 32 == b't'
                    && word_at(src, p, "title")
                    && let Some(space) = space_at(src, p + 5)
                {
                    let from = p + 5 + space.len_utf8();
                    let q = src[from..].find(['#', '\n', ';']).map_or(n, |at| at + from);
                    if q > from {
                        emit!(T::Title, p, q);
                        break 'rule;
                    }
                }
                if c | 32 == b'a' && word_at(src, p, "acc") {
                    if let Some(e) = acc(src, p, "acctitle", b':') {
                        push!(S::AccTitle);
                        emit!(T::AccTitle, p, e);
                        break 'rule;
                    }
                    if let Some(e) = acc(src, p, "accdescr", b':') {
                        push!(S::AccDescr);
                        emit!(T::AccDescr, p, e);
                        break 'rule;
                    }
                    if let Some(e) = acc(src, p, "accdescr", b'{') {
                        push!(S::AccDescrMultiline);
                        p = e;
                        break 'rule;
                    }
                }
                if any_dir && !js::char_at(src, p).is_some_and(js::is_line_end) {
                    // `.*direction\s+XX[^\n]*`: the last such statement that starts on this line decides the token.
                    if line_stop.is_none_or(|stop| stop < p) {
                        let stop = src[p..].find(['\n', '\r', '\u{2028}', '\u{2029}']).map_or(n, |at| at + p);
                        line_stop = Some(stop);
                        for (k, list) in dirs.iter().enumerate() {
                            while dir_seen[k] < list.len() && list[dir_seen[k]].0 <= stop {
                                dir_seen[k] += 1;
                            }
                        }
                    }
                    let found = (0..4).find_map(|k| dir_seen[k].checked_sub(1).map(|j| dirs[k][j]).filter(|&(start, _)| start >= p).map(|d| (k, d)));
                    if let Some((k, (_, end))) = found {
                        emit!(DIRECTIONS[k], p, line_end(src, end));
                        break 'rule;
                    }
                }
                if c == b'\n' || (c == b'\r' && b.get(p + 1) == Some(&b'\n')) {
                    let mut q = p;
                    while q < n {
                        if b[q] == b'\n' {
                            q += 1;
                        } else if b[q] == b'\r' && b.get(q + 1) == Some(&b'\n') {
                            q += 2;
                        } else {
                            break;
                        }
                    }
                    emit!(T::Newline, p, q);
                    break 'rule;
                }
                if space_at(src, p).is_some() {
                    p = skip_spaces(src, p);
                    break 'rule;
                }
                if c == b'#' || c == b'%' {
                    p = line_end(src, p);
                    break 'rule;
                }
                if js::is_word(char::from(c)) {
                    let mut q = p + 1;
                    while is_word_byte(b, q) {
                        q += 1;
                    }
                    if q - p <= LONGEST_KEYWORD
                        && let Some(kind) = keyword(&src[p..q])
                    {
                        if matches!(kind, T::Style | T::ClassDef | T::Class) {
                            push!(S::Style);
                        }
                        emit!(kind, p, q);
                        break 'rule;
                    }
                    // Characters that end an unquoted string: `:,{<>-=` and line breaks.
                    let q = src[q..].find([':', ',', '\r', '\n', '{', '<', '>', '-', '=']).map_or(n, |at| at + q);
                    out.types.push(T::UnqString);
                    out.texts.push(js::trim(&src[p..q]));
                    out.starts.push(p);
                    p = q;
                    break 'rule;
                }
                match c {
                    b'{' => emit!(T::StructStart, p, p + 1),
                    b'}' => emit!(T::StructStop, p, p + 1),
                    b':' if b.get(p + 1) == Some(&b':') && b.get(p + 2) == Some(&b':') => emit!(T::StyleSeparator, p, p + 3),
                    b':' => emit!(T::Colonsep, p, p + 1),
                    b'<' if b.get(p + 1) == Some(&b'-') => emit!(T::EndArrowL, p, p + 2),
                    b'-' if b.get(p + 1) == Some(&b'>') => emit!(T::EndArrowR, p, p + 2),
                    b'-' => emit!(T::Line, p, p + 1),
                    b'"' => {
                        push!(S::String);
                        p += 1;
                    }
                    b',' => emit!(T::Comma, p, p + 1),
                    _ => ok = false,
                }
            }
            S::Style => {
                if js::is_word(char::from(c)) {
                    let mut q = p + 1;
                    while is_word_byte(b, q) {
                        q += 1;
                    }
                    emit!(T::Alpha, p, q);
                } else {
                    match c {
                        b':' => emit!(T::Colon, p, p + 1),
                        b';' => emit!(T::Semicolon, p, p + 1),
                        b'%' => emit!(T::Percent, p, p + 1),
                        b'-' => emit!(T::Minus, p, p + 1),
                        b'#' => emit!(T::Brkt, p, p + 1),
                        b' ' => p += 1,
                        b'"' => {
                            push!(S::String);
                            p += 1;
                        }
                        b'\n' => {
                            pop!();
                            p += 1;
                        }
                        b',' => emit!(T::Comma, p, p + 1),
                        _ => ok = false,
                    }
                }
            }
            S::String => {
                if c == b'"' {
                    pop!();
                    p += 1;
                } else {
                    emit!(T::QString, p, js::index_of(src, "\"", p).unwrap_or(n));
                }
            }
            S::AccTitle => {
                pop!();
                emit!(T::AccTitleValue, p, line_end(src, p));
            }
            S::AccDescr => {
                pop!();
                emit!(T::AccDescrValue, p, line_end(src, p));
            }
            S::AccDescrMultiline => {
                if c == b'}' {
                    pop!();
                    p += 1;
                } else {
                    emit!(T::AccDescrMultilineValue, p, js::index_of(src, "}", p).unwrap_or(n));
                }
            }
        }
        if !ok {
            out.types.push(T::Error);
            out.texts.push("");
            out.starts.push(p);
            return out;
        }
    }

    // At the end of input Jison still tries the rules that can match nothing, once.
    let last = match state {
        S::Initial => Some(T::Eof),
        S::String => Some(T::QString),
        S::AccTitle => Some(T::AccTitleValue),
        S::AccDescr => Some(T::AccDescrValue),
        S::AccDescrMultiline => Some(T::AccDescrMultilineValue),
        S::Style => None,
    };
    for kind in last.into_iter().chain([T::End]) {
        out.types.push(kind);
        out.texts.push("");
        out.starts.push(n);
    }
    out
}
