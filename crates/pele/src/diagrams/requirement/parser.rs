use super::db::Db;
use super::lexer::{T, Tokens, tokenize};
use crate::error::{PeleError, Result, lexical_error, syntax_error};
use crate::js;

const REQUIREMENTS: [T; 6] = [
    T::Requirement,
    T::FunctionalRequirement,
    T::InterfaceRequirement,
    T::PerformanceRequirement,
    T::PhysicalRequirement,
    T::DesignConstraint,
];
const RISKS: [T; 3] = [T::LowRisk, T::MedRisk, T::HighRisk];
const METHODS: [T; 4] = [T::VerifyAnalysis, T::VerifyDemonstration, T::VerifyInspection, T::VerifyTest];
const RELATIONSHIPS: [T; 7] = [T::Contains, T::Copies, T::Derives, T::Satisfies, T::Verifies, T::Refines, T::Traces];
const STATEMENT: [T; 21] = [
    T::Newline,
    T::Eof,
    T::AccTitle,
    T::AccDescr,
    T::AccDescrMultilineValue,
    T::DirectionTb,
    T::DirectionBt,
    T::DirectionRl,
    T::DirectionLr,
    T::Requirement,
    T::FunctionalRequirement,
    T::InterfaceRequirement,
    T::PerformanceRequirement,
    T::PhysicalRequirement,
    T::DesignConstraint,
    T::Element,
    T::ClassDef,
    T::Class,
    T::Style,
    T::UnqString,
    T::QString,
];

fn is_style_part(t: T) -> bool {
    matches!(t, T::Alpha | T::Colon | T::Brkt | T::Minus | T::Semicolon)
}

struct Parser<'a> {
    src: &'a str,
    tokens: Tokens<'a>,
    i: usize,
}

impl<'a> Parser<'a> {
    fn kind(&self) -> T {
        self.tokens.types.get(self.i).copied().unwrap_or(T::End)
    }

    fn text(&mut self) -> &'a str {
        let text = self.tokens.texts.get(self.i).copied().unwrap_or("");
        self.i += 1;
        text
    }

    // Fails with Jison's wording, naming the token types that were expected.
    fn fail(&self, expected: &[T]) -> PeleError {
        let at = self.tokens.starts.get(self.i).copied().unwrap_or(self.src.len());
        let t = self.kind();
        if t == T::Error {
            return lexical_error(self.src, at);
        }
        let expected: Vec<String> = expected.iter().map(|t| text!("'{}'", t.name())).collect();
        syntax_error(self.src, at, &text!("Expecting {}, got '{}'", expected.join(", "), t.name()))
    }

    fn expect(&mut self, kind: T) -> Result<&'a str> {
        if self.kind() != kind {
            return Err(self.fail(&[kind]));
        }
        Ok(self.text())
    }

    // The value of the next token if it is one of the given keywords.
    fn keyword(&mut self, of: &[T]) -> Result<&'static str> {
        let t = self.kind();
        if !of.contains(&t) {
            return Err(self.fail(of));
        }
        self.i += 1;
        Ok(t.value())
    }

    fn string(&mut self) -> Result<&'a str> {
        if !matches!(self.kind(), T::UnqString | T::QString) {
            return Err(self.fail(&[T::QString, T::UnqString]));
        }
        Ok(self.text())
    }

    fn directive(&mut self, db: &mut Db) -> Result<bool> {
        match self.kind() {
            T::AccTitle => {
                self.i += 1;
                db.set_acc_title(js::trim(self.expect(T::AccTitleValue)?));
            }
            T::AccDescr => {
                self.i += 1;
                db.set_acc_description(js::trim(self.expect(T::AccDescrValue)?));
            }
            T::AccDescrMultilineValue => {
                let text = self.text();
                db.set_acc_description(js::trim(text));
            }
            _ => return Ok(false),
        }
        Ok(true)
    }

    fn id_list(&mut self) -> Result<Vec<&'a str>> {
        let mut list = Vec::new();
        loop {
            if !matches!(self.kind(), T::Alpha | T::UnqString | T::QString) {
                return Err(self.fail(&[T::QString, T::UnqString, T::Alpha]));
            }
            list.push(self.text());
            if self.kind() != T::Comma {
                return Ok(list);
            }
            self.i += 1;
        }
    }

    fn styles(&mut self) -> Result<Vec<String>> {
        let mut styles = Vec::new();
        loop {
            if !is_style_part(self.kind()) {
                return Err(self.fail(&[T::Alpha, T::Colon, T::Semicolon, T::Minus, T::Brkt]));
            }
            let mut style = self.text().to_string();
            while is_style_part(self.kind()) {
                style += self.text();
            }
            styles.push(style);
            if self.kind() != T::Comma {
                return Ok(styles);
            }
            self.i += 1;
        }
    }

    fn class_list(&mut self) -> Result<Option<Vec<&'a str>>> {
        let mut classes = None;
        match self.kind() {
            T::StyleSeparator => {
                self.i += 1;
                classes = Some(self.id_list()?);
                self.expect(T::StructStart)?;
            }
            T::StructStart => self.i += 1,
            _ => return Err(self.fail(&[T::StructStart, T::StyleSeparator])),
        }
        self.expect(T::Newline)?;
        Ok(classes)
    }

    // Reads a body up to its closing brace. The grammar is right recursive, so Mermaid applies
    // the fields last to first and the first of two repeated fields wins.
    fn body(&mut self, db: &mut Db, requirement: bool) -> Result<()> {
        let mut fields = Vec::new();
        loop {
            let t = self.kind();
            match t {
                T::StructStop => {
                    self.i += 1;
                    break;
                }
                T::Newline => {
                    self.i += 1;
                    continue;
                }
                T::Id | T::Text | T::Risk | T::VerifyMthd if requirement => {}
                T::Type | T::DocRef if !requirement => {}
                _ if requirement => return Err(self.fail(&[T::Id, T::Text, T::Risk, T::VerifyMthd, T::Newline, T::StructStop])),
                _ => return Err(self.fail(&[T::Type, T::DocRef, T::Newline, T::StructStop])),
            }
            self.i += 1;
            self.expect(T::Colonsep)?;
            let value = match t {
                T::Risk => self.keyword(&RISKS)?,
                T::VerifyMthd => self.keyword(&METHODS)?,
                _ => self.string()?,
            };
            fields.push((t, value));
            self.expect(T::Newline)?;
        }
        for &(field, value) in fields.iter().rev() {
            match field {
                T::Id => db.set_new_req_id(value),
                T::Text => db.set_new_req_text(value),
                T::Risk => db.set_new_req_risk(value),
                T::VerifyMthd => db.set_new_req_verify_method(value),
                T::Type => db.set_new_element_type(value),
                _ => db.set_new_element_doc_ref(value),
            }
        }
        Ok(())
    }
}

pub fn parse_requirement(src: &str, db: &mut Db) -> Result<()> {
    let mut p = Parser { src, tokens: tokenize(src), i: 0 };

    while p.directive(db)? {
        if p.kind() == T::Newline {
            p.i += 1;
        }
    }
    if p.kind() != T::Rd {
        return Err(p.fail(&[T::Rd, T::AccTitle, T::AccDescr, T::AccDescrMultilineValue]));
    }
    p.i += 1;
    p.expect(T::Newline)?;

    loop {
        let t = p.kind();
        match t {
            T::Eof => return Ok(()),
            T::Newline => p.i += 1,
            T::AccTitle | T::AccDescr | T::AccDescrMultilineValue => {
                p.directive(db)?;
            }
            T::DirectionTb => {
                p.i += 1;
                db.set_direction("TB");
            }
            T::DirectionBt => {
                p.i += 1;
                db.set_direction("BT");
            }
            T::DirectionRl => {
                p.i += 1;
                db.set_direction("RL");
            }
            T::DirectionLr => {
                p.i += 1;
                db.set_direction("LR");
            }
            _ if REQUIREMENTS.contains(&t) => {
                let kind = p.keyword(&REQUIREMENTS)?;
                let name = p.string()?;
                let classes = p.class_list()?;
                p.body(db, true)?;
                db.add_requirement(name, kind);
                if let Some(classes) = classes {
                    db.set_class(&[name], &classes)?;
                }
            }
            T::Element => {
                p.i += 1;
                let name = p.string()?;
                let classes = p.class_list()?;
                p.body(db, false)?;
                db.add_element(name);
                if let Some(classes) = classes {
                    db.set_class(&[name], &classes)?;
                }
            }
            T::Style => {
                p.i += 1;
                let ids = p.id_list()?;
                let styles = p.styles()?;
                db.set_css_style(&ids, &styles)?;
            }
            T::ClassDef => {
                p.i += 1;
                let ids = p.id_list()?;
                let styles = p.styles()?;
                db.define_class(&ids, &styles)?;
            }
            T::Class => {
                p.i += 1;
                let ids = p.id_list()?;
                let classes = p.id_list()?;
                db.set_class(&ids, &classes)?;
            }
            T::UnqString | T::QString => {
                let id = p.text();
                let next = p.kind();
                match next {
                    T::StyleSeparator => {
                        p.i += 1;
                        let classes = p.id_list()?;
                        db.set_class(&[id], &classes)?;
                    }
                    T::EndArrowL | T::Line => {
                        p.i += 1;
                        let relationship = p.keyword(&RELATIONSHIPS)?;
                        p.expect(if next == T::Line { T::EndArrowR } else { T::Line })?;
                        let other = p.string()?;
                        if next == T::Line {
                            db.add_relationship(relationship, id, other);
                        } else {
                            db.add_relationship(relationship, other, id);
                        }
                    }
                    _ => return Err(p.fail(&[T::StyleSeparator, T::EndArrowL, T::Line])),
                }
            }
            _ => return Err(p.fail(&STATEMENT)),
        }
    }
}
