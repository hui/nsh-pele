use crate::js;
use std::cell::{Cell, RefCell};
use std::rc::Rc;

pub type Result<T, E = PeleError> = std::result::Result<T, E>;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ErrorCode {
    UnsupportedDiagram,
    Syntax,
    Semantic,
    Limit,
}

impl ErrorCode {
    pub fn as_str(self) -> &'static str {
        match self {
            ErrorCode::UnsupportedDiagram => "unsupported-diagram",
            ErrorCode::Syntax => "syntax",
            ErrorCode::Semantic => "semantic",
            ErrorCode::Limit => "limit",
        }
    }
}

/// Why a diagram cannot be rendered.
#[derive(Debug, Clone, PartialEq)]
pub struct PeleError {
    pub message: String,
    pub code: ErrorCode,
    /// The diagram type, such as `flowchart`, once it is known.
    pub kind: Option<&'static str>,
    pub mermaid_type: Option<&'static str>,
    /// Counted from 1; 0 when the error has no place in the source.
    pub line: usize,
    /// In UTF-16 code units, counted from 1.
    pub column: usize,
    pub snippet: String,
}

impl PeleError {
    pub fn new(code: ErrorCode, message: impl Into<String>) -> Self {
        PeleError { message: message.into(), code, kind: None, mermaid_type: None, line: 0, column: 0, snippet: String::new() }
    }

    pub fn syntax(message: impl Into<String>) -> Self {
        Self::new(ErrorCode::Syntax, message)
    }

    pub fn semantic(message: impl Into<String>) -> Self {
        Self::new(ErrorCode::Semantic, message)
    }

    pub fn limit(message: impl Into<String>) -> Self {
        Self::new(ErrorCode::Limit, message)
    }

    pub fn at(mut self, place: Place) -> Self {
        self.line = place.line;
        self.column = place.column;
        self.snippet = place.snippet;
        self
    }
}

impl std::fmt::Display for PeleError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for PeleError {}

const MAX_NESTING: usize = 256;

thread_local! {
    static DEPTH: Cell<usize> = const { Cell::new(0) };
    static ORIGIN: RefCell<Option<Origin>> = const { RefCell::new(None) };
}

/// Runs one level of a recursion whose depth the source decides. The original reports a stack
/// overflow as this error; here an overflow would end the process, so the depth is counted.
pub fn nested<T>(run: impl FnOnce() -> Result<T>) -> Result<T> {
    struct Leave;
    impl Drop for Leave {
        fn drop(&mut self) {
            DEPTH.set(DEPTH.get() - 1);
        }
    }
    if DEPTH.get() >= MAX_NESTING {
        return Err(PeleError::limit("Diagram is nested too deeply."));
    }
    DEPTH.set(DEPTH.get() + 1);
    let _leave = Leave;
    run()
}

/// An input range replaced by `len` output bytes.
#[derive(Debug, Clone, Copy)]
pub struct Edit {
    pub from: usize,
    pub to: usize,
    pub len: usize,
}

fn step_input(edits: &[Edit], at: usize) -> usize {
    let mut shift = 0isize;
    for e in edits {
        let start = (e.from as isize - shift) as usize;
        if at < start {
            break;
        }
        if at < start + e.len {
            return e.from + (at - start).min((e.to - e.from).saturating_sub(1));
        }
        shift += (e.to - e.from) as isize - e.len as isize;
    }
    (at as isize + shift) as usize
}

pub fn input_offset(steps: &[Vec<Edit>], at: usize) -> usize {
    steps.iter().rev().fold(at, |at, edits| step_input(edits, at))
}

struct Origin {
    parsed: String,
    find: Rc<dyn Fn(usize) -> (String, usize)>,
}

/// Reports positions in the original source while `run` parses.
pub fn locating_in<T>(parsed: &str, find: Rc<dyn Fn(usize) -> (String, usize)>, run: impl FnOnce() -> T) -> T {
    struct Restore(Option<Origin>);
    impl Drop for Restore {
        fn drop(&mut self) {
            ORIGIN.set(self.0.take());
        }
    }
    let _restore = Restore(ORIGIN.replace(Some(Origin { parsed: parsed.into(), find })));
    run()
}

/// Maps only when `src` is exactly the text being parsed.
pub fn written(src: &str, offset: usize) -> (String, usize) {
    let find = ORIGIN.with_borrow(|origin| origin.as_ref().filter(|o| o.parsed == src).map(|o| o.find.clone()));
    let (text, mut at) = match find {
        Some(find) => find(offset),
        None => (src.to_string(), offset),
    };
    at = at.min(text.len());
    while !text.is_char_boundary(at) {
        at -= 1;
    }
    (text, at)
}

#[derive(Debug, Clone, PartialEq)]
pub struct Place {
    pub line: usize,
    pub column: usize,
    pub snippet: String,
}

/// The place of byte `offset` of `src`.
pub fn locate(src: &str, offset: usize) -> Place {
    // Keep EOF errors on the last content line.
    let content = js::trim_end(src);
    let (src, offset) = match content.char_indices().next_back() {
        Some((last, _)) if offset >= content.len() => {
            let (text, at) = written(src, last);
            let next = at + js::char_at(&text, at).map_or(0, char::len_utf8);
            (text, next)
        }
        _ => written(src, offset),
    };
    let line = src[..offset].matches('\n').count() + 1;
    let start = src[..offset].rfind('\n').map_or(0, |at| at + 1);
    let end = js::index_of(&src, "\n", offset).unwrap_or(src.len());
    let column = js::len16(&src[start..offset]) + 1;
    Place { line, column, snippet: text!("{}\n{}^", &src[start..end], "-".repeat(column - 1)) }
}

fn located(src: &str, offset: usize, message: impl FnOnce(&Place) -> String) -> PeleError {
    let place = locate(src, offset);
    PeleError::syntax(message(&place)).at(place)
}

/// The original's `syntaxError(type, src, offset, detail)`; the type is filled in by the caller of the parser.
pub fn syntax_error(src: &str, offset: usize, detail: &str) -> PeleError {
    located(src, offset, |p| text!("Parse error on line {}:\n{}\n{detail}", p.line, p.snippet))
}

/// The original's `syntaxError(…, lexical = true)`.
pub fn lexical_error(src: &str, offset: usize) -> PeleError {
    located(src, offset, |p| text!("Lexical error on line {}. Unrecognized text.\n{}", p.line, p.snippet))
}
