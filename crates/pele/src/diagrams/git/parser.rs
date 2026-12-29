use super::{CommitType, Direction};
use crate::diagrams::common::tokens::{
    ACC_DESCR, ACC_TITLE, DIRECTIVE, END, Memo, NEWLINE, Reader, SINGLE_LINE_COMMENT, STRING, Titles, TokenType, WHITESPACE, YAML,
    digits, string_value, title_before,
};
use crate::error::Result;
use crate::js;

const T_CHERRY_PICK: usize = 0;
const T_GIT_GRAPH_COLON: usize = 1;
const T_HIGHLIGHT: usize = 2;
const T_GIT_GRAPH: usize = 3;
const T_CHECKOUT: usize = 4;
const T_REVERSE: usize = 5;
const T_PARENT: usize = 6;
const T_COMMIT: usize = 7;
const T_NORMAL: usize = 8;
const T_BRANCH: usize = 9;
const T_ORDER: usize = 10;
const T_SWITCH: usize = 11;
const T_TYPE: usize = 12;
const T_MERGE: usize = 13;
const T_MSG: usize = 14;
const T_TAG: usize = 15;
const T_ID: usize = 16;
const T_LR: usize = 17;
const T_TB: usize = 18;
const T_BT: usize = 19;
const T_COLON: usize = 20;
const T_ACC_DESCR: usize = 21;
const T_ACC_TITLE: usize = 22;
const T_TITLE: usize = 23;
const T_INT: usize = 24;
const T_STRING: usize = 25;
const T_NEWLINE: usize = 26;
const T_REFERENCE: usize = 31;

// A keyword that is the start of a longer name is part of that name: `commits` is a branch.
const fn word(name: &'static str) -> TokenType {
    TokenType::text(name).or_longer(&[T_REFERENCE])
}

static TOKENS: [TokenType; 32] = [
    word("cherry-pick"),
    TokenType::text("gitGraph:"),
    word("HIGHLIGHT"),
    TokenType::keyword("gitGraph").or_longer(&[T_REFERENCE]),
    word("checkout"),
    word("REVERSE"),
    TokenType::text("parent:"),
    word("commit"),
    word("NORMAL"),
    word("branch"),
    TokenType::text("order:"),
    word("switch"),
    TokenType::text("type:"),
    word("merge"),
    TokenType::text("msg:"),
    TokenType::text("tag:"),
    TokenType::text("id:"),
    word("LR"),
    word("TB"),
    word("BT"),
    TokenType::text(":"),
    ACC_DESCR,
    ACC_TITLE,
    TokenType::scan("TITLE", |src, at, _| title_before(src, at, |rest| !name_rest(rest))),
    TokenType::scan("INT", int),
    STRING,
    NEWLINE,
    WHITESPACE,
    YAML,
    DIRECTIVE,
    SINGLE_LINE_COMMENT,
    TokenType::scan("REFERENCE", reference),
];

fn is_name(c: char) -> bool {
    js::is_word(c) || c == '-'
}

// `[-./\w]*[-\w]` at the start of `rest`.
fn name_rest(rest: &str) -> bool {
    rest.chars().take_while(|&c| is_name(c) || c == '.' || c == '/').any(is_name)
}

// `\w([-\./\w]*[-\w])?`
fn reference(src: &str, at: usize, _: &mut Memo) -> Option<usize> {
    js::char_at(src, at).filter(|&c| js::is_word(c))?;
    let mut end = at + 1;
    for (n, c) in src[at + 1..].char_indices() {
        if is_name(c) {
            end = at + 1 + n + 1;
        } else if c != '.' && c != '/' {
            break;
        }
    }
    Some(end)
}

// `0|[1-9][0-9]*(?!\.)`
fn int(src: &str, at: usize, _: &mut Memo) -> Option<usize> {
    if src[at..].starts_with('0') {
        return Some(at + 1);
    }
    let end = digits(src, at);
    let end = if src[end..].starts_with('.') { end.saturating_sub(1) } else { end };
    (end > at).then_some(end)
}

pub(super) enum Statement {
    Commit { id: Option<String>, message: Option<String>, tags: Vec<String>, kind: Option<CommitType> },
    Branch { name: String, order: Option<f64> },
    Merge { branch: String, id: Option<String>, tags: Vec<String>, kind: Option<CommitType> },
    Checkout(String),
    CherryPick { id: Option<String>, tags: Vec<String>, parent: Option<String> },
}

pub(super) struct GitAst {
    pub direction: Option<Direction>,
    pub titles: Titles,
    pub statements: Vec<Statement>,
}

fn name(r: &mut Reader) -> Result<String> {
    match r.kind() {
        T_REFERENCE => Ok(r.take().into()),
        T_STRING => Ok(string_value(r.take())),
        _ => Err(r.fail("a branch name")),
    }
}

fn string(r: &mut Reader) -> Result<String> {
    Ok(string_value(r.expect(T_STRING)?))
}

fn commit_type(r: &mut Reader) -> Result<CommitType> {
    let kind = match r.kind() {
        T_NORMAL => CommitType::Normal,
        T_REVERSE => CommitType::Reverse,
        T_HIGHLIGHT => CommitType::Highlight,
        _ => return Err(r.fail("NORMAL, REVERSE, or HIGHLIGHT")),
    };
    r.i += 1;
    Ok(kind)
}

pub(super) fn parse_git(src: &str) -> Result<GitAst> {
    let mut r = Reader::new(src, &TOKENS)?;
    let mut ast = GitAst { direction: None, titles: Titles::default(), statements: Vec::new() };

    r.skip(T_NEWLINE);
    if !r.accept(T_GIT_GRAPH_COLON) {
        r.expect(T_GIT_GRAPH)?;
        let direction = match r.kind() {
            T_LR => Some(Direction::LR),
            T_TB => Some(Direction::TB),
            T_BT => Some(Direction::BT),
            _ => None,
        };
        match direction {
            Some(direction) if r.peek(1) == T_COLON => {
                ast.direction = Some(direction);
                r.i += 2;
            }
            _ => _ = r.accept(T_COLON),
        }
    }

    while r.kind() != END {
        let statement = match r.kind() {
            T_NEWLINE => {
                r.i += 1;
                continue;
            }
            T_ACC_DESCR => {
                ast.titles.set_acc_descr(r.take());
                r.end_of_line(T_NEWLINE)?;
                continue;
            }
            T_ACC_TITLE => {
                ast.titles.set_acc_title(r.take());
                r.end_of_line(T_NEWLINE)?;
                continue;
            }
            T_TITLE => {
                ast.titles.set_title(r.take());
                r.end_of_line(T_NEWLINE)?;
                continue;
            }
            T_COMMIT => {
                r.i += 1;
                let (mut id, mut message, mut tags, mut kind) = (None, None, Vec::new(), None);
                loop {
                    if r.accept(T_ID) {
                        id = Some(string(&mut r)?);
                    } else if r.accept(T_TAG) {
                        tags.push(string(&mut r)?);
                    } else if r.accept(T_TYPE) {
                        kind = Some(commit_type(&mut r)?);
                    } else if r.accept(T_MSG) || r.kind() == T_STRING {
                        message = Some(string(&mut r)?);
                    } else {
                        break;
                    }
                }
                Statement::Commit { id, message, tags, kind }
            }
            T_BRANCH => {
                r.i += 1;
                let name = name(&mut r)?;
                let order = if r.accept(T_ORDER) { Some(js::parse_int(r.expect(T_INT)?, 10)) } else { None };
                Statement::Branch { name, order }
            }
            T_MERGE => {
                r.i += 1;
                let branch = name(&mut r)?;
                let (mut id, mut tags, mut kind) = (None, Vec::new(), None);
                loop {
                    if r.accept(T_ID) {
                        id = Some(string(&mut r)?);
                    } else if r.accept(T_TAG) {
                        tags.push(string(&mut r)?);
                    } else if r.accept(T_TYPE) {
                        kind = Some(commit_type(&mut r)?);
                    } else {
                        break;
                    }
                }
                Statement::Merge { branch, id, tags, kind }
            }
            T_CHECKOUT | T_SWITCH => {
                r.i += 1;
                Statement::Checkout(name(&mut r)?)
            }
            T_CHERRY_PICK => {
                r.i += 1;
                let (mut id, mut tags, mut parent) = (None, Vec::new(), None);
                loop {
                    if r.accept(T_ID) {
                        id = Some(string(&mut r)?);
                    } else if r.accept(T_TAG) {
                        tags.push(string(&mut r)?);
                    } else if r.accept(T_PARENT) {
                        parent = Some(string(&mut r)?);
                    } else {
                        break;
                    }
                }
                Statement::CherryPick { id, tags, parent }
            }
            _ => return Err(r.fail("a statement, a title, or a line break")),
        };
        r.end_of_line(T_NEWLINE)?;
        ast.statements.push(statement);
    }
    Ok(ast)
}
