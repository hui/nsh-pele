use crate::diagrams::common::tokens::{
    ACC_DESCR, ACC_TITLE, DIRECTIVE, END, Memo, Reader, SINGLE_LINE_COMMENT, Titles, TokenType, YAML, literal, title_before,
};
use crate::error::Result;
use crate::js;

const fn word(text: &'static str) -> TokenType {
    // Langium gives every keyword that is also an identifier the identifier as a longer alternative.
    TokenType::text(text).or_longer(&[T_ID])
}

const fn named(name: &'static str, token: TokenType) -> TokenType {
    TokenType { name, ..token }
}

const T_KEYWORD: usize = 0;
const T_RESETFRAME: usize = 1;
const T_READMODEL: usize = 2;
const T_PROCESSOR: usize = 3;
const T_TIMEFRAME: usize = 4;
const T_COMMAND: usize = 5;
const T_ENTITY: usize = 6;
const T_EVENT: usize = 7;
const T_JSOBJ: usize = 8;
const T_FIGMA: usize = 9;
const T_GIVEN: usize = 10;
const T_JSON: usize = 11;
const T_SALT: usize = 12;
const T_HTML: usize = 13;
const T_TEXT: usize = 14;
const T_DATA: usize = 15;
const T_NOTE: usize = 16;
const T_WHEN: usize = 17;
const T_THEN: usize = 18;
const T_RMO: usize = 19;
const T_CMD: usize = 20;
const T_EVT: usize = 21;
const T_PCR: usize = 22;
const T_URI: usize = 23;
const T_ARROW: usize = 24;
const T_GWT: usize = 25;
const T_UI: usize = 26;
const T_MD: usize = 27;
const T_TF: usize = 28;
const T_OPEN: usize = 29;
const T_CLOSE: usize = 30;
const T_RF: usize = 31;
const T_TICK: usize = 32;
const T_DOT: usize = 33;
const T_ID: usize = 34;
const T_FRAME_ID: usize = 35;
const T_INLINE: usize = 36;
const T_BLOCK: usize = 37;
const T_ACC_DESCR: usize = 38;
const T_ACC_TITLE: usize = 39;
const T_TITLE: usize = 40;

static TOKENS: [TokenType; 47] = [
    TokenType::keyword("eventmodeling").or_longer(&[T_ID]),
    word("resetframe"),
    word("readmodel"),
    word("processor"),
    word("timeframe"),
    word("command"),
    word("entity"),
    word("event"),
    word("jsobj"),
    word("figma"),
    word("given"),
    word("json"),
    word("salt"),
    word("html"),
    word("text"),
    word("data"),
    word("note"),
    word("when"),
    word("then"),
    word("rmo"),
    word("cmd"),
    word("evt"),
    word("pcr"),
    word("uri"),
    TokenType::text("->>"),
    word("gwt"),
    word("ui"),
    word("md"),
    word("tf"),
    TokenType::text("[["),
    TokenType::text("]]"),
    word("rf"),
    TokenType::text("`"),
    TokenType::text("."),
    TokenType::scan("EM_ID", id),
    TokenType::scan("EM_FID", frame_id),
    TokenType::scan("EM_DATA_INLINE", inline),
    TokenType::scan("EM_DATA_BLOCK", block),
    named("EM_ACC_DESCR", ACC_DESCR),
    named("EM_ACC_TITLE", ACC_TITLE),
    TokenType::scan("EM_TITLE", |src, at, _| title_before(src, at, |rest| !rest.starts_with(|c: char| js::is_word(c)))),
    TokenType::scan("EM_WS", |src, at, _| Some(src.len() - js::trim_start(&src[at..]).len())).hidden(),
    named("EM_YAML", YAML),
    named("EM_DIRECTIVE", DIRECTIVE),
    named("EM_SINGLE_LINE_COMMENT", SINGLE_LINE_COMMENT),
    TokenType::scan("EM_ML_COMMENT", |src, at, _| js::index_of(src, "*/", literal(src, at, "/*")?).map(|end| end + 2)).hidden(),
    TokenType::scan("EM_SL_COMMENT", |src, at, _| {
        let text = literal(src, at, "//")?;
        Some(src[text..].find(['\n', '\r']).map_or(src.len(), |n| text + n))
    })
    .hidden(),
];

const TIME_FRAME: [usize; 2] = [T_TF, T_TIMEFRAME];
const RESET_FRAME: [usize; 2] = [T_RF, T_RESETFRAME];
const ENTITY_TYPE: [usize; 9] = [T_RMO, T_READMODEL, T_UI, T_CMD, T_COMMAND, T_EVT, T_EVENT, T_PCR, T_PROCESSOR];
const DATA_TYPE: [usize; 8] = [T_JSON, T_JSOBJ, T_FIGMA, T_SALT, T_URI, T_MD, T_HTML, T_TEXT];

// `[_a-zA-Z][\w_]*`
fn id(src: &str, at: usize, _: &mut Memo) -> Option<usize> {
    let b = &src.as_bytes()[at..];
    (b[0] == b'_' || b[0].is_ascii_alphabetic()).then(|| at + b.iter().take_while(|&&c| js::is_word(char::from(c))).count())
}

// `\d{1,3}`
fn frame_id(src: &str, at: usize, _: &mut Memo) -> Option<usize> {
    let n = src.as_bytes()[at..].iter().take(3).take_while(|c| c.is_ascii_digit()).count();
    (n > 0).then_some(at + n)
}

// `\{(.*)\}|"(.*)"|'(.*)'`
fn inline(src: &str, at: usize, _: &mut Memo) -> Option<usize> {
    let close = match src.as_bytes()[at] {
        b'{' => '}',
        b'"' => '"',
        b'\'' => '\'',
        _ => return None,
    };
    let rest = &src[at + 1..];
    let line = &rest[..rest.find(js::is_line_end).unwrap_or(rest.len())];
    line.rfind(close).map(|end| at + 1 + end + 1)
}

// `(?:\r?\n|(?!\S))`
fn ends_block(src: &str, at: usize) -> Option<usize> {
    literal(src, at, "\n").or_else(|| literal(src, at, "\r\n")).or_else(|| js::char_at(src, at).is_none_or(js::is_space).then_some(at))
}

// `\{[\t ]*\r?\n(?:[\S\s]*?\r?\n)?\}(?:\r?\n|(?!\S))`
fn block(src: &str, at: usize, _: &mut Memo) -> Option<usize> {
    let open = literal(src, at, "{")?;
    let blanks = open + src[open..].len() - src[open..].trim_start_matches([' ', '\t']).len();
    let body = literal(src, blanks, "\n").or_else(|| literal(src, blanks, "\r\n"))?;
    let mut from = body;
    while let Some(fence) = js::index_of(src, "\n}", from) {
        if let Some(end) = ends_block(src, fence + 2) {
            return Some(end);
        }
        from = fence + 1;
    }
    literal(src, body, "}").and_then(|at| ends_block(src, at))
}

pub struct Frame {
    pub reset: bool,
    pub name: String,
    pub entity_type: String,
    pub entity: String,
    pub sources: Vec<String>,
    pub data_reference: Option<String>,
    pub inline: Option<String>,
    // Offset of the frame in the source, for error messages.
    pub offset: usize,
}

pub struct Gwt {
    pub frame: String,
    pub given: Vec<String>,
    pub when: Vec<String>,
    pub then: Vec<String>,
}

#[derive(Default)]
pub struct Ast {
    pub titles: Titles,
    pub frames: Vec<Frame>,
    // Named data blocks, as written.
    pub data: Vec<(String, String)>,
    // The frame of each note and its block, as written.
    pub notes: Vec<(String, String)>,
    pub gwts: Vec<Gwt>,
}

fn one<'a>(r: &mut Reader<'a>, set: &[usize], expected: &str) -> Result<&'a str> {
    if set.contains(&r.kind()) { Ok(r.take()) } else { Err(r.fail(expected)) }
}

pub fn parse_event_model(src: &str) -> Result<Ast> {
    let mut r = Reader::new(src, &TOKENS)?;
    let mut ast = Ast::default();
    let qualified_name = |r: &mut Reader| -> Result<String> {
        let mut name = r.expect(T_ID)?.to_string();
        while r.accept(T_DOT) {
            name.push('.');
            name += r.expect(T_ID)?;
        }
        Ok(name)
    };
    // The type is read and checked; nothing draws it.
    let data_type = |r: &mut Reader| -> Result<()> {
        if r.accept(T_TICK) {
            one(r, &DATA_TYPE, "a data type")?;
            r.expect(T_TICK)?;
        }
        Ok(())
    };
    let statements = |r: &mut Reader| -> Result<Vec<String>> {
        let mut out = Vec::new();
        loop {
            one(r, &ENTITY_TYPE, "an entity type")?;
            out.push(r.expect(T_ID)?.to_string());
            if !ENTITY_TYPE.contains(&r.kind()) {
                return Ok(out);
            }
        }
    };

    r.expect(T_KEYWORD)?;
    while r.kind() != END {
        let kind = r.kind();
        match kind {
            T_ACC_DESCR => ast.titles.set_acc_descr(r.take()),
            T_ACC_TITLE => ast.titles.set_acc_title(r.take()),
            T_TITLE => ast.titles.set_title(r.take()),
            T_ENTITY => {
                r.i += 1;
                qualified_name(&mut r)?;
            }
            _ if TIME_FRAME.contains(&kind) || RESET_FRAME.contains(&kind) => {
                let offset = r.starts[r.i];
                r.i += 1;
                let name = r.expect(T_FRAME_ID)?.to_string();
                let entity_type = one(&mut r, &ENTITY_TYPE, "an entity type")?.to_string();
                let entity = qualified_name(&mut r)?;
                let mut sources = Vec::new();
                while r.accept(T_ARROW) {
                    sources.push(r.expect(T_FRAME_ID)?.to_string());
                }
                let mut data_reference = None;
                if r.accept(T_OPEN) {
                    data_reference = Some(r.expect(T_ID)?.to_string());
                    r.expect(T_CLOSE)?;
                }
                let mut inline = None;
                if r.kind() == T_TICK || r.kind() == T_INLINE {
                    data_type(&mut r)?;
                    inline = Some(r.expect(T_INLINE)?.to_string());
                }
                let reset = RESET_FRAME.contains(&kind);
                ast.frames.push(Frame { reset, name, entity_type, entity, sources, data_reference, inline, offset });
            }
            T_DATA => {
                r.i += 1;
                let name = r.expect(T_ID)?.to_string();
                data_type(&mut r)?;
                ast.data.push((name, r.expect(T_BLOCK)?.to_string()));
            }
            T_NOTE => {
                r.i += 1;
                let frame = r.expect(T_FRAME_ID)?.to_string();
                data_type(&mut r)?;
                ast.notes.push((frame, r.expect(T_BLOCK)?.to_string()));
            }
            T_GWT => {
                r.i += 1;
                let frame = r.expect(T_FRAME_ID)?.to_string();
                r.expect(T_GIVEN)?;
                let given = statements(&mut r)?;
                let when = if r.accept(T_WHEN) { statements(&mut r)? } else { Vec::new() };
                r.expect(T_THEN)?;
                let then = statements(&mut r)?;
                ast.gwts.push(Gwt { frame, given, when, then });
            }
            _ => return Err(r.fail("a frame, an entity, a data block, a note, or a specification")),
        }
    }
    Ok(ast)
}
