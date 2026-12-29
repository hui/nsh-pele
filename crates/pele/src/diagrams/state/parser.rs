use super::db::Db;
use super::lexer::{T, Tokens, tokenize};
use super::{Descr, Note, StateStmt, StateType, Stmt};
use crate::error::{PeleError, Result, lexical_error, locate, syntax_error};
use crate::js;

const STATEMENT: &str = "'NL', 'ID', 'HIDE_EMPTY', 'scale', 'COMPOSIT_STATE', 'STATE_DESCR', 'FORK', 'JOIN', 'CHOICE', 'CONCURRENT', 'note', \
'acc_title', 'acc_descr', 'acc_descr_multiline_value', 'CLICK', 'classDef', 'style', 'class', 'direction_tb', \
'direction_bt', 'direction_rl', 'direction_lr', 'EDGE_STATE'";

// An empty description counts as none.
fn description(text: &str) -> Option<Descr> {
    (!text.is_empty()).then(|| Descr::One(text.into()))
}

fn trim_colon(text: &str) -> &str {
    js::trim(text.strip_prefix(':').unwrap_or(text))
}

struct Parser<'a> {
    src: &'a str,
    tokens: Tokens<'a>,
    i: usize,
}

impl<'a> Parser<'a> {
    fn kind(&self) -> T {
        self.peek(0)
    }

    fn peek(&self, ahead: usize) -> T {
        self.tokens.types.get(self.i + ahead).copied().unwrap_or(T::End)
    }

    fn text(&mut self) -> &'a str {
        let text = self.tokens.texts.get(self.i).copied().unwrap_or("");
        self.i += 1;
        text
    }

    fn fail(&self, expected: &str) -> PeleError {
        let at = self.tokens.starts.get(self.i).copied().unwrap_or(self.src.len());
        let t = self.kind();
        if t == T::Error {
            if let Some(error) = &self.tokens.error {
                return PeleError::syntax(error.clone()).at(locate(self.src, at));
            }
            return lexical_error(self.src, at);
        }
        syntax_error(self.src, at, &text!("Expecting {expected}, got '{}'", t.name()))
    }

    fn expect(&mut self, kind: T) -> Result<&'a str> {
        if self.kind() != kind {
            return Err(self.fail(&text!("'{}'", kind.name())));
        }
        Ok(self.text())
    }

    fn id_statement(&mut self) -> Result<StateStmt> {
        if !matches!(self.kind(), T::Id | T::EdgeState) {
            return Err(self.fail("'ID', 'EDGE_STATE'"));
        }
        let mut state = StateStmt::new(js::trim(self.text()), Some(StateType::Default));
        if self.kind() == T::StyleSeparator {
            self.i += 1;
            state.classes.push(js::trim(self.expect(T::Id)?).into());
        }
        Ok(state)
    }
}

pub fn parse_state(src: &str, db: &mut Db) -> Result<Vec<Stmt>> {
    let mut p = Parser { src, tokens: tokenize(src), i: 0 };

    while p.kind() == T::Nl {
        p.i += 1;
    }
    if p.kind() != T::Sd {
        return Err(p.fail("'NL', 'SD'"));
    }
    p.i += 1;

    // The documents being read, innermost last, each but the first with the composite it belongs to.
    let mut docs: Vec<Vec<Stmt>> = vec![Vec::new()];
    let mut open: Vec<StateStmt> = Vec::new();
    loop {
        let t = p.kind();
        let mut found: Option<Stmt> = None;
        // The grammar drops a statement whose value is the string it uses for a blank line.
        let text = |value: &str| (value != "nl").then_some(Stmt::Text);
        match t {
            T::Nl => p.i += 1,
            T::Id | T::EdgeState => {
                let mut first = p.id_statement()?;
                if p.kind() == T::Descr {
                    first.description = description(trim_colon(p.text()));
                    found = Some(Stmt::State(first));
                } else if p.kind() == T::Arrow {
                    p.i += 1;
                    let second = p.id_statement()?;
                    let description = (p.kind() == T::Descr).then(|| trim_colon(p.text()).to_string());
                    found = Some(Stmt::Relation { state1: first, state2: second, description });
                } else {
                    found = Some(Stmt::State(first));
                }
            }
            T::HideEmpty => found = text(p.text()),
            T::Scale => {
                let keyword = p.text();
                p.expect(T::Width)?;
                found = text(keyword);
            }
            T::CompositState => {
                let id = p.text();
                if p.kind() == T::StructStart {
                    p.i += 1;
                    open.push(StateStmt::new(id, Some(StateType::Default)));
                    docs.push(Vec::new());
                } else {
                    found = text(id);
                }
            }
            T::StateDescr => {
                let descr = p.text();
                p.expect(T::As)?;
                let id = p.expect(T::Id)?;
                if p.kind() == T::StructStart {
                    p.i += 1;
                    let mut state = StateStmt::new(id, Some(StateType::Default));
                    state.description = description(descr);
                    open.push(state);
                    docs.push(Vec::new());
                } else if let Some((id, rest)) = id.split_once(':') {
                    let second = rest.split(':').next().unwrap_or("");
                    let mut state = StateStmt::new(id, Some(StateType::Default));
                    state.description = Some(Descr::Many(vec![js::trim(descr).into(), second.into()]));
                    found = Some(Stmt::State(state));
                } else {
                    let mut state = StateStmt::new(id, Some(StateType::Default));
                    state.description = description(js::trim(descr));
                    found = Some(Stmt::State(state));
                }
            }
            T::Fork => found = Some(Stmt::State(StateStmt::new(p.text(), Some(StateType::Fork)))),
            T::Join => found = Some(Stmt::State(StateStmt::new(p.text(), Some(StateType::Join)))),
            T::Choice => found = Some(Stmt::State(StateStmt::new(p.text(), Some(StateType::Choice)))),
            T::Concurrent => {
                p.i += 1;
                found = Some(Stmt::State(StateStmt::new(db.divider_id(), Some(StateType::Divider))));
            }
            T::Note => {
                let keyword = p.text();
                if matches!(p.kind(), T::LeftOf | T::RightOf) {
                    let position = js::trim(p.text()).to_string();
                    let id = js::trim(p.expect(T::Id)?);
                    let note_text = js::trim(p.expect(T::NoteText)?).to_string();
                    let mut state = StateStmt::new(id, None);
                    state.note = Some(Note { position, text: note_text });
                    found = Some(Stmt::State(state));
                } else {
                    if p.kind() != T::NoteText {
                        return Err(p.fail("'NOTE_TEXT', 'left_of', 'right_of'"));
                    }
                    p.i += 1;
                    p.expect(T::As)?;
                    p.expect(T::Id)?;
                    found = text(keyword);
                }
            }
            T::DirectionTb | T::DirectionBt | T::DirectionRl | T::DirectionLr => {
                p.i += 1;
                found = Some(Stmt::Dir(match t {
                    T::DirectionTb => "TB",
                    T::DirectionBt => "BT",
                    T::DirectionRl => "RL",
                    _ => "LR",
                }));
            }
            T::AccTitle => {
                p.i += 1;
                let value = js::trim(p.expect(T::AccTitleValue)?);
                db.set_acc_title(value);
                found = text(value);
            }
            T::AccDescr => {
                p.i += 1;
                let value = js::trim(p.expect(T::AccDescrValue)?);
                db.set_acc_description(value);
                found = text(value);
            }
            T::AccDescrMultilineValue => {
                let value = js::trim(p.text());
                db.set_acc_description(value);
                found = text(value);
            }
            T::Click => {
                p.i += 1;
                let id = p.id_statement()?.id;
                let url;
                let mut tooltip = "";
                if p.kind() == T::Href {
                    p.i += 1;
                    url = p.expect(T::String)?;
                } else {
                    if p.kind() != T::String {
                        return Err(p.fail("'STRING', 'HREF'"));
                    }
                    url = p.text();
                    tooltip = p.expect(T::String)?;
                }
                p.expect(T::Nl)?;
                found = Some(Stmt::Click { id, url: url.into(), tooltip: tooltip.into() });
            }
            T::ClassDef => {
                p.i += 1;
                let id = js::trim(p.expect(T::ClassDefId)?).to_string();
                found = Some(Stmt::ClassDef { id, classes: js::trim(p.expect(T::ClassDefStyleOpts)?).into() });
            }
            T::Style => {
                p.i += 1;
                let id = js::trim(p.expect(T::StyleIds)?).to_string();
                found = Some(Stmt::Style { id, style_class: js::trim(p.expect(T::StyleDefStyleOpts)?).into() });
            }
            T::Class => {
                p.i += 1;
                let id = js::trim(p.expect(T::ClassEntityIds)?).to_string();
                found = Some(Stmt::ApplyClass { id, style_class: js::trim(p.expect(T::StyleClass)?).into() });
            }
            T::StructStop => {
                let Some(mut composite) = open.pop() else { return Err(p.fail(&text!("'$end', {STATEMENT}"))) };
                p.i += 1;
                composite.doc = docs.pop();
                found = Some(Stmt::State(composite));
            }
            T::End => {
                if !open.is_empty() {
                    return Err(p.fail(&text!("'STRUCT_STOP', {STATEMENT}")));
                }
                return Ok(docs.pop().unwrap_or_default());
            }
            _ => {
                let expected = if open.is_empty() { "'$end'" } else { "'STRUCT_STOP'" };
                return Err(p.fail(&text!("{expected}, {STATEMENT}")));
            }
        }
        if let (Some(stmt), Some(doc)) = (found, docs.last_mut()) {
            doc.push(stmt);
        }
    }
}
