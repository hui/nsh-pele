use super::Venn;
use super::db::Db;
use super::lexer::{T, VennLexer};
use crate::error::{PeleError, Result, lexical_error, syntax_error};
use crate::js;

const STATEMENT: &str = "'EOF', 'NEWLINE', 'TITLE', 'SET', 'UNION', 'TEXT', 'INDENT_TEXT', 'STYLE'";
const VALUE: &str = "'NUMERIC', 'IDENTIFIER', 'STRING', 'HEXCOLOR', 'RGBCOLOR', 'RGBACOLOR'";

// Ports Mermaid's venn grammar. A token is read only when the grammar has to look at one to
// decide, because the lexer asks the model whether an indented `text` continues a set, and the
// statements are what tell the model so.
struct Parser<'a> {
    src: &'a str,
    lexer: VennLexer<'a>,
    kind: Option<T>,
}

impl<'a> Parser<'a> {
    fn peek(&mut self) -> T {
        *self.kind.get_or_insert_with(|| self.lexer.next())
    }

    fn fail(&mut self, expected: &str) -> PeleError {
        let kind = self.peek();
        if kind == T::Error {
            return lexical_error(self.src, self.lexer.start);
        }
        syntax_error(self.src, self.lexer.start, &text!("Expecting {expected}, got '{}'", kind.name()))
    }

    fn take(&mut self) -> &'a str {
        self.kind = None;
        self.lexer.text
    }

    fn expect(&mut self, wanted: T) -> Result<&'a str> {
        if self.peek() != wanted {
            return Err(self.fail(&text!("'{}'", wanted.name())));
        }
        Ok(self.take())
    }

    fn identifier(&mut self) -> Result<&'a str> {
        if !matches!(self.peek(), T::Identifier | T::String) {
            return Err(self.fail("'IDENTIFIER', 'STRING'"));
        }
        Ok(self.take())
    }

    fn identifiers(&mut self) -> Result<Vec<&'a str>> {
        let mut list = vec![self.identifier()?];
        while self.peek() == T::Comma {
            self.take();
            list.push(self.identifier()?);
        }
        Ok(list)
    }

    fn subset(&mut self, db: &mut Db, ids: &[&str], union: bool) -> Result<()> {
        let label = if self.peek() == T::BracketLabel { Some(self.take()) } else { None };
        let mut size = None;
        if self.peek() == T::Colon {
            self.take();
            size = Some(js::parse_float(self.expect(T::Numeric)?));
        }
        if union {
            if ids.len() < 2 {
                return Err(PeleError::semantic("union requires multiple identifiers"));
            }
            db.validate_union_identifiers(ids)?;
        }
        db.add_subset_data(ids, label, size);
        self.lexer.indent = true;
        Ok(())
    }

    // The id of a text, and the label in brackets that an id which is not a number may carry.
    fn text(&mut self, db: &mut Db, sets: Option<&[&str]>) -> Result<()> {
        let kind = self.peek();
        if !matches!(kind, T::Identifier | T::String | T::Numeric) {
            return Err(self.fail("'NUMERIC', 'IDENTIFIER', 'STRING'"));
        }
        let id = self.take();
        let label = if kind != T::Numeric && self.peek() == T::BracketLabel { Some(self.take()) } else { None };
        let current: Vec<String>;
        let sets: Vec<&str> = match sets {
            Some(sets) => sets.to_vec(),
            None => {
                current = db.current_sets().ok_or_else(|| PeleError::semantic("text requires set"))?.to_vec();
                current.iter().map(String::as_str).collect()
            }
        };
        db.add_text_data(&sets, id, label);
        Ok(())
    }

    fn style(&mut self, db: &mut Db) -> Result<()> {
        let ids = self.identifiers()?;
        let mut styles = Vec::new();
        loop {
            let key = self.expect(T::Identifier)?;
            self.expect(T::Colon)?;
            let value = if self.peek() == T::String {
                self.take().to_string()
            } else {
                let mut parts = Vec::new();
                while matches!(self.peek(), T::Identifier | T::Numeric | T::HexColor | T::RgbColor | T::RgbaColor) {
                    parts.push(self.take());
                }
                if parts.is_empty() {
                    return Err(self.fail(VALUE));
                }
                parts.join(" ")
            };
            styles.push((key, value));
            if self.peek() != T::Comma {
                break;
            }
            self.take();
        }
        db.add_style_data(&ids, styles);
        Ok(())
    }
}

pub fn parse_venn(src: &str, venn: &mut Venn) -> Result<()> {
    let mut db = Db::new(venn);
    let mut p = Parser { src, lexer: VennLexer::new(src), kind: None };
    while p.peek() == T::Newline {
        p.take();
    }
    p.expect(T::Venn)?;
    loop {
        let statement = p.peek();
        if statement == T::Eof {
            return Ok(());
        }
        if statement < T::Newline || statement > T::Style || statement == T::Venn {
            return Err(p.fail(STATEMENT));
        }
        let text = p.take();
        match statement {
            T::Title => {
                let rest = &text[5..];
                let sep = rest.chars().next().map_or(0, char::len_utf8);
                db.venn.title = Some(rest[sep..].to_string());
            }
            T::Set => {
                let id = p.identifier()?;
                p.subset(&mut db, &[id], false)?;
            }
            T::Union => {
                let ids = p.identifiers()?;
                p.subset(&mut db, &ids, true)?;
            }
            T::Text => {
                let ids = p.identifiers()?;
                p.text(&mut db, Some(&ids))?;
            }
            T::IndentText => p.text(&mut db, None)?,
            _ => {
                if statement == T::Style {
                    p.style(&mut db)?;
                }
            }
        }
    }
}
