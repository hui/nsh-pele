use super::db::ClassDb;
use super::lexer::{Lexed, tokenize};
use super::tokens::T;
use super::{ClassRelation, End};
use crate::error::{PeleError, Result, lexical_error, syntax_error};

fn is_alphanum(t: T) -> bool {
    matches!(t, T::UnicodeText | T::Alpha | T::Minus)
}

fn is_style_part(t: T) -> bool {
    matches!(t, T::Alpha | T::Colon | T::Brkt | T::Style | T::Pct | T::Label)
}

// Mermaid's relation types.
fn end_type(t: T) -> Option<End> {
    match t {
        T::Aggregation => Some(End::Aggregation),
        T::Extension => Some(End::Extension),
        T::Composition => Some(End::Composition),
        T::Dependency => Some(End::Dependency),
        T::Lollipop => Some(End::Lollipop),
        _ => None,
    }
}

const NAME_TOKENS: &str = "'UNICODE_TEXT', 'NUM', 'ALPHA', 'MINUS', 'BQUOTE_STR'";

struct Frame {
    id: String,
    classes: Vec<String>,
    notes: Vec<usize>,
}

struct Parser<'a, 'd> {
    src: &'a str,
    lexed: Lexed<'a>,
    i: usize,
    db: &'d mut ClassDb,
}

impl<'a> Parser<'a, '_> {
    fn at(&self, i: usize) -> T {
        self.lexed.types.get(i).copied().unwrap_or(T::End)
    }

    fn t(&self) -> T {
        self.at(self.i)
    }

    fn take(&mut self) -> &'a str {
        let text = self.lexed.texts.get(self.i).copied().unwrap_or_default();
        self.i += 1;
        text
    }

    fn fail(&self, expected: &str) -> PeleError {
        let t = self.t();
        let start = self.lexed.starts.get(self.i).copied().unwrap_or(self.src.len());
        if t == T::Error {
            return lexical_error(self.src, start);
        }
        syntax_error(self.src, start, &text!("Expecting {expected}, got '{}'", t.name()))
    }

    fn expect(&mut self, kind: T) -> Result<&'a str> {
        if self.t() != kind {
            return Err(self.fail(&text!("'{}'", kind.name())));
        }
        Ok(self.take())
    }

    fn alpha_num(&mut self) -> Result<&'a str> {
        if !is_alphanum(self.t()) {
            return Err(self.fail("'UNICODE_TEXT', 'NUM', 'ALPHA', 'MINUS'"));
        }
        Ok(self.take())
    }

    fn name(&mut self, generic: bool) -> Result<String> {
        let mut out = String::new();
        loop {
            if self.t() == T::BquoteStr {
                out += self.take();
                break;
            }
            if !is_alphanum(self.t()) {
                return Err(self.fail(NAME_TOKENS));
            }
            out += self.take();
            let t = self.t();
            if t == T::Dot {
                out.push('.');
                self.i += 1;
            } else if !is_alphanum(t) && t != T::BquoteStr {
                break;
            }
        }
        if generic && self.t() == T::GenericType {
            out = text!("{out}~{}~", self.take());
        }
        Ok(out)
    }

    fn class_label(&mut self) -> Result<&'a str> {
        self.i += 1;
        let label = self.expect(T::Str)?;
        self.expect(T::Sqe)?;
        Ok(label)
    }

    fn members(&mut self) -> Result<Vec<&'a str>> {
        if self.t() != T::Member {
            return Err(self.fail("'STRUCT_STOP', 'MEMBER'"));
        }
        let mut list = Vec::new();
        while self.t() == T::Member {
            list.push(self.take());
        }
        self.expect(T::StructStop)?;
        // The grammar collects members last to first, and addMembers turns them back.
        list.reverse();
        Ok(list)
    }

    fn body(&mut self, id: &str) -> Result<()> {
        if self.t() == T::StructStop {
            self.i += 1;
        } else {
            let members = self.members()?;
            self.db.add_members(id, members);
        }
        Ok(())
    }

    fn class_statement(&mut self) -> Result<String> {
        self.i += 1;
        let id = self.name(true)?;
        self.db.add_class(&id);
        if self.t() == T::Sqs {
            let label = self.class_label()?;
            self.db.set_class_label(&id, label);
        }
        match self.t() {
            T::StyleSeparator => {
                self.i += 1;
                let css = self.alpha_num()?;
                self.db.set_css_class(&id, css);
                if self.t() == T::StructStart {
                    self.i += 1;
                    let members = self.members()?;
                    self.db.add_members(&id, members);
                }
            }
            T::StructStart => {
                self.i += 1;
                self.body(&id)?;
            }
            T::AnnotationStart => {
                self.i += 1;
                let annotation = self.alpha_num()?;
                self.expect(T::AnnotationEnd)?;
                self.db.add_annotation(&id, annotation);
                if self.t() == T::StructStart {
                    self.i += 1;
                    self.body(&id)?;
                }
            }
            _ => {}
        }
        Ok(id)
    }

    fn note_statement(&mut self) -> Result<usize> {
        let t = self.t();
        self.i += 1;
        if t == T::Note {
            let text = self.expect(T::Str)?;
            return Ok(self.db.add_note(text, None));
        }
        let id = self.name(true)?;
        let text = self.expect(T::Str)?;
        Ok(self.db.add_note(text, Some(id)))
    }

    // Namespaces nest, so they are parsed with a stack of open ones.
    fn namespace_statement(&mut self) -> Result<()> {
        let mut open: Vec<Frame> = Vec::new();
        loop {
            self.i += 1;
            let ns = self.name(false)?;
            let id = if self.t() == T::Sqs {
                let label = self.class_label()?;
                self.db.add_namespace(&ns, Some(label))
            } else {
                self.db.add_namespace(&ns, None)
            };
            self.expect(T::StructStart)?;
            if self.t() == T::Newline {
                self.i += 1;
            }
            open.push(Frame { id, classes: Vec::new(), notes: Vec::new() });
            'items: loop {
                let t = self.t();
                if t == T::Namespace {
                    break;
                }
                if t == T::Class {
                    let class = self.class_statement()?;
                    open.last_mut().expect("an open namespace").classes.push(class);
                } else if t == T::Note || t == T::NoteFor {
                    let note = self.note_statement()?;
                    open.last_mut().expect("an open namespace").notes.push(note);
                } else {
                    return Err(self.fail("'NAMESPACE', 'CLASS', 'NOTE_FOR', 'NOTE'"));
                }
                loop {
                    if self.t() == T::Newline {
                        if matches!(self.at(self.i + 1), T::Namespace | T::Class | T::Note | T::NoteFor) {
                            self.i += 1;
                            continue 'items;
                        }
                        self.i += 1;
                    }
                    self.expect(T::StructStop)?;
                    let Some(done) = open.pop() else { break 'items };
                    self.db.add_classes_to_namespace(&done.id, &done.classes, &done.notes);
                    self.db.pop_namespace();
                    if open.is_empty() {
                        break 'items;
                    }
                }
            }
            if open.is_empty() {
                return Ok(());
            }
        }
    }

    fn relation_end(&mut self) -> Option<End> {
        let kind = end_type(self.t())?;
        self.i += 1;
        Some(kind)
    }

    fn class_or_relation(&mut self) -> Result<()> {
        let id1 = self.name(true)?;
        let t = self.t();
        if t == T::Label {
            let label = cleanup_label(self.take());
            self.db.add_member(&id1, &label);
            return Ok(());
        }
        let mut title1 = "none";
        if t == T::Str {
            title1 = self.take();
        } else if end_type(t).is_none() && t != T::Line && t != T::DottedLine {
            return Ok(());
        }
        let type1 = self.relation_end();
        let line = self.t();
        if line != T::Line && line != T::DottedLine {
            return Err(self.fail("'AGGREGATION', 'EXTENSION', 'COMPOSITION', 'DEPENDENCY', 'LOLLIPOP', 'LINE', 'DOTTED_LINE'"));
        }
        self.i += 1;
        let type2 = self.relation_end();
        let title2 = if self.t() == T::Str { self.take() } else { "none" };
        let id2 = self.name(true)?;
        let title = if self.t() == T::Label { Some(cleanup_label(self.take())) } else { None };
        self.db.add_relation(ClassRelation {
            id1,
            id2,
            title1: title1.into(),
            title2: title2.into(),
            title,
            type1,
            type2,
            dotted: line == T::DottedLine,
        });
        Ok(())
    }

    fn styles(&mut self) -> Result<Vec<String>> {
        let mut out = Vec::new();
        loop {
            if !is_style_part(self.t()) {
                return Err(self.fail("'ALPHA', 'NUM', 'COLON', 'UNIT', 'SPACE', 'BRKT', 'STYLE', 'PCT', 'LABEL'"));
            }
            let mut s = self.take().to_string();
            while is_style_part(self.t()) {
                s += self.take();
            }
            out.push(s);
            if self.t() != T::Comma {
                return Ok(out);
            }
            self.i += 1;
        }
    }

    fn tooltip(&mut self, id: &str) {
        if self.t() == T::Str {
            let tip = self.take();
            self.db.set_tooltip(id, Some(tip));
        }
    }

    fn link_statement(&mut self, id: &str) -> Result<()> {
        let href = self.expect(T::Str)?;
        let tip = if self.t() == T::Str { Some(self.take()) } else { None };
        let target = if self.t() == T::LinkTarget { Some(self.take()) } else { None };
        self.db.set_link(id, href, target);
        self.db.set_tooltip(id, tip);
        Ok(())
    }

    fn statement(&mut self) -> Result<()> {
        let t = self.t();
        match t {
            T::UnicodeText | T::Alpha | T::Minus | T::BquoteStr => self.class_or_relation()?,
            T::Namespace => self.namespace_statement()?,
            T::Class => _ = self.class_statement()?,
            T::Member => self.i += 1,
            T::AnnotationStart => {
                self.i += 1;
                let annotation = self.alpha_num()?;
                self.expect(T::AnnotationEnd)?;
                let id = self.name(true)?;
                self.db.add_annotation(&id, annotation);
            }
            T::Callback => {
                self.i += 1;
                let id = self.name(true)?;
                self.expect(T::Str)?;
                self.db.set_click_event(&id);
                self.tooltip(&id);
            }
            T::Link => {
                self.i += 1;
                let id = self.name(true)?;
                self.link_statement(&id)?;
            }
            T::Click => {
                self.i += 1;
                let id = self.name(true)?;
                if self.t() == T::Href {
                    self.i += 1;
                    return self.link_statement(&id);
                }
                self.expect(T::CallbackName)?;
                if self.t() == T::CallbackArgs {
                    self.i += 1;
                }
                self.db.set_click_event(&id);
                self.tooltip(&id);
            }
            T::Style => {
                self.i += 1;
                let id = self.expect(T::Alpha)?;
                let styles = self.styles()?;
                self.db.set_css_style(id, &styles);
            }
            T::CssClass => {
                self.i += 1;
                let ids = self.expect(T::Str)?;
                let class = self.expect(T::Alpha)?;
                self.db.set_css_class(ids, class);
            }
            T::Note | T::NoteFor => _ = self.note_statement()?,
            T::ClassDef => {
                self.i += 1;
                let mut ids = vec![self.expect(T::Alpha)?];
                while self.t() == T::Comma {
                    self.i += 1;
                    ids.push(self.expect(T::Alpha)?);
                }
                let styles = self.styles()?;
                self.db.define_class(&ids, &styles);
            }
            T::DirectionTb | T::DirectionBt | T::DirectionRl | T::DirectionLr => {
                self.i += 1;
                self.db.direction = match t {
                    T::DirectionTb => "TB",
                    T::DirectionBt => "BT",
                    T::DirectionRl => "RL",
                    _ => "LR",
                }
                .into();
            }
            T::AccTitle => {
                self.i += 1;
                let value = self.expect(T::AccTitleValue)?;
                self.db.set_acc_title(crate::js::trim(value));
            }
            T::AccDescr => {
                self.i += 1;
                let value = self.expect(T::AccDescrValue)?;
                self.db.set_acc_description(crate::js::trim(value));
            }
            T::AccDescrMultilineValue => {
                let value = self.take();
                self.db.set_acc_description(crate::js::trim(value));
            }
            _ => {
                return Err(self.fail(
                    "'acc_title', 'acc_descr', 'acc_descr_multiline_value', 'NAMESPACE', 'ANNOTATION_START', 'CLASS', 'MEMBER', 'NOTE_FOR', 'NOTE', 'CLASSDEF', 'direction_tb', 'CALLBACK', 'LINK', 'CLICK', 'STYLE', 'CSSCLASS', 'ALPHA', 'MINUS', 'BQUOTE_STR'",
                ));
            }
        }
        Ok(())
    }
}

fn cleanup_label(label: &str) -> String {
    crate::js::trim(label.strip_prefix(':').unwrap_or(label)).into()
}

pub fn parse_class_diagram(src: &str, db: &mut ClassDb) -> Result<()> {
    let mut p = Parser { src, lexed: tokenize(src), i: 0, db };
    // Mermaid's grammar also accepts statements with no `classDiagram` line before them.
    let header = p.t() == T::ClassDiagram;
    if header {
        p.i += 1;
        p.expect(T::Newline)?;
    }
    loop {
        p.statement()?;
        if p.t() != T::Newline {
            break;
        }
        p.i += 1;
        if matches!(p.t(), T::Eof | T::End) {
            break;
        }
    }
    if header {
        p.expect(T::Eof)?;
    }
    p.expect(T::End)?;
    Ok(())
}
