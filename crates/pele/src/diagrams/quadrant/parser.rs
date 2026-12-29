use super::db::{Quadrant, QuadrantText, trimmed};
use super::lexer::{Token, tokenize};
use super::tokens::T;
use crate::error::{PeleError, Result, lexical_error, syntax_error};
use crate::js;

fn is_word(t: T) -> bool {
    matches!(
        t,
        T::Punctuation | T::Amp | T::Num | T::Alpha | T::Comma | T::Plus | T::Equals | T::Mult | T::Dot | T::Brkt | T::Underscore | T::UnicodeText
    )
}

fn is_id(t: T) -> bool {
    matches!(t, T::Alpha | T::Num | T::Minus | T::Comma | T::Colon | T::Amp | T::Brkt | T::Mult | T::UnicodeText)
}

fn is_style(t: T) -> bool {
    matches!(t, T::Alpha | T::Num | T::Colon | T::Space | T::Brkt | T::Minus)
}

fn is_eol(t: T) -> bool {
    matches!(t, T::Newline | T::Semi | T::Eof)
}

fn is_text(t: T) -> bool {
    t == T::Str || t == T::MdStr || is_word(t)
}

const TEXT_TOKENS: &str = "'STR', 'MD_STR', 'ALPHA', 'NUM', 'UNICODE_TEXT', 'PUNCTUATION'";

struct Parser<'a> {
    src: &'a str,
    tokens: Vec<Token>,
    i: usize,
}

impl<'a> Parser<'a> {
    fn kind(&self) -> T {
        self.tokens.get(self.i).map_or(T::End, |token| token.kind)
    }

    fn take(&mut self) -> &'a str {
        let token = &self.tokens[self.i];
        self.i += 1;
        &self.src[token.start..token.end]
    }

    fn fail(&self, expected: &str) -> PeleError {
        let Some(token) = self.tokens.get(self.i).or(self.tokens.last()) else { return lexical_error(self.src, 0) };
        if token.kind == T::Error {
            return lexical_error(self.src, token.start);
        }
        syntax_error(self.src, token.start, &text!("Expecting {expected}, got '{}'", token.kind.name()))
    }

    fn expect(&mut self, kind: T) -> Result<&'a str> {
        if self.kind() != kind {
            return Err(self.fail(&text!("'{}'", kind.name())));
        }
        Ok(self.take())
    }

    fn text(&mut self) -> Result<QuadrantText> {
        let first = self.kind();
        if !is_text(first) {
            return Err(self.fail(TEXT_TOKENS));
        }
        let mut text = self.take().to_string();
        while is_word(self.kind()) || matches!(self.kind(), T::Space | T::Minus) {
            text += self.take();
        }
        Ok(QuadrantText { text, markdown: first == T::MdStr })
    }

    fn styles(&mut self) -> Result<Vec<String>> {
        let mut out = Vec::new();
        loop {
            if !is_style(self.kind()) {
                return Err(self.fail("'ALPHA', 'NUM', 'COLON', 'SPACE', 'BRKT', 'MINUS'"));
            }
            let mut style = self.take().to_string();
            while is_style(self.kind()) {
                style += self.take();
            }
            out.push(js::trim(&style).to_string());
            if self.kind() != T::Comma {
                return Ok(out);
            }
            self.i += 1;
        }
    }
}

pub fn parse_quadrant(src: &str, db: &mut Quadrant) -> Result<()> {
    let mut p = Parser { src, tokens: tokenize(src), i: 0 };
    while is_eol(p.kind()) || p.kind() == T::Space {
        p.i += 1;
    }
    p.expect(T::Quadrant)?;

    while p.kind() != T::End {
        while p.kind() == T::Space {
            p.i += 1;
        }
        let t = p.kind();
        match t {
            T::Classdef => {
                p.i += 1;
                p.expect(T::Space)?;
                if !is_id(p.kind()) {
                    return Err(p.fail("'ALPHA', 'NUM', 'UNICODE_TEXT'"));
                }
                let mut id = p.take().to_string();
                while is_id(p.kind()) {
                    id += p.take();
                }
                p.expect(T::Space)?;
                let styles = p.styles()?;
                db.add_class(id, &styles)?;
            }
            T::XAxis | T::YAxis => {
                p.i += 1;
                let mut from = p.text()?;
                let mut to = None;
                if p.kind() == T::Delimiter {
                    p.i += 1;
                    if is_text(p.kind()) {
                        to = Some(p.text()?);
                    } else {
                        from.text += " ⟶ ";
                    }
                }
                let (low, high) = if t == T::XAxis { (&mut db.x_axis_left, &mut db.x_axis_right) } else { (&mut db.y_axis_bottom, &mut db.y_axis_top) };
                *low = Some(trimmed(from));
                if let Some(to) = to {
                    *high = Some(trimmed(to));
                }
            }
            T::Quadrant1 | T::Quadrant2 | T::Quadrant3 | T::Quadrant4 => {
                p.i += 1;
                let k = match t {
                    T::Quadrant1 => 0,
                    T::Quadrant2 => 1,
                    T::Quadrant3 => 2,
                    _ => 3,
                };
                db.quadrants[k] = Some(trimmed(p.text()?));
            }
            T::Title => {
                p.i += 1;
                db.title = Some(js::trim(p.expect(T::TitleValue)?).into());
            }
            T::AccTitle => {
                p.i += 1;
                db.set_acc_title(js::trim(p.expect(T::AccTitleValue)?));
            }
            T::AccDescr => {
                p.i += 1;
                db.set_acc_description(js::trim(p.expect(T::AccDescrValue)?));
            }
            T::AccDescrMultilineValue => {
                let text = js::trim(p.take());
                db.set_acc_description(text);
            }
            _ if is_text(t) => {
                let label = p.text()?;
                let class_name = if p.kind() == T::ClassName { p.take().to_string() } else { String::new() };
                p.expect(T::PointStart)?;
                let x = p.expect(T::PointX)?;
                let y = p.expect(T::PointY)?;
                let styles = if is_style(p.kind()) { p.styles()? } else { Vec::new() };
                db.add_point(label, class_name, x, y, &styles)?;
            }
            _ => {}
        }
        if !is_eol(p.kind()) {
            return Err(p.fail("'NEWLINE', 'SEMI', 'EOF'"));
        }
        p.i += 1;
    }
    Ok(())
}
