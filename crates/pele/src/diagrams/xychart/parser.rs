use super::db::{Kind, XyChart};
use super::lexer::{T, Token, tokenize};
use crate::error::{PeleError, Result, lexical_error, syntax_error};
use crate::js;

fn is_word(t: T) -> bool {
    matches!(t, T::Amp | T::Num | T::Alpha | T::Plus | T::Equals | T::Mult | T::Dot | T::Brkt | T::Minus | T::Underscore)
}

fn is_eol(t: T) -> bool {
    matches!(t, T::Newline | T::Semi | T::Eof)
}

fn is_text(t: T) -> bool {
    t == T::Str || is_word(t)
}

struct Parser<'a> {
    src: &'a str,
    tokens: Vec<Token<'a>>,
    i: usize,
}

impl<'a> Parser<'a> {
    fn kind(&self) -> T {
        self.tokens.get(self.i).map_or(T::End, |t| t.kind)
    }

    fn fail(&self, expected: &str) -> PeleError {
        let start = self.tokens.get(self.i).map_or(self.src.len(), |t| t.start);
        match self.kind() {
            T::Error => lexical_error(self.src, start),
            t => syntax_error(self.src, start, &text!("Expecting {expected}, got '{}'", t.name())),
        }
    }

    fn take(&mut self) -> &'a str {
        let text = self.tokens.get(self.i).map_or("", |t| t.text);
        self.i += 1;
        text
    }

    fn expect(&mut self, kind: T) -> Result<&'a str> {
        if self.kind() != kind {
            return Err(self.fail(&text!("'{}'", kind.name())));
        }
        Ok(self.take())
    }

    fn text(&mut self) -> Result<String> {
        if !is_text(self.kind()) {
            return Err(self.fail("'STR', 'ALPHA', 'NUM'"));
        }
        let quoted = self.kind() == T::Str;
        let mut s = self.take().to_string();
        if !quoted {
            while is_word(self.kind()) {
                s.push_str(self.take());
            }
        }
        Ok(s)
    }

    fn number(&mut self) -> Result<f64> {
        self.expect(T::NumberWithDecimal).map(js::number)
    }

    fn range(&mut self) -> Result<(f64, f64)> {
        let min = self.number()?;
        self.expect(T::ArrowDelimiter)?;
        Ok((min, self.number()?))
    }

    fn points(&mut self) -> Result<Vec<(f64, String)>> {
        let mut out = Vec::new();
        self.expect(T::SquareBracesStart)?;
        loop {
            let value = self.number()?;
            let label = if self.kind() == T::Str { self.take().to_string() } else { String::new() };
            out.push((value, label));
            if self.kind() != T::Comma {
                break;
            }
            self.i += 1;
        }
        self.expect(T::SquareBracesEnd)?;
        Ok(out)
    }
}

pub fn parse_xychart(src: &str, db: &mut XyChart) -> Result<()> {
    let mut p = Parser { src, tokens: tokenize(src), i: 0 };

    loop {
        if is_eol(p.kind()) {
            p.i += 1;
        } else if p.kind() != T::Xychart {
            break;
        } else {
            p.i += 1;
            if p.kind() == T::ChartOrientation {
                db.set_orientation(p.take());
            }
        }
    }

    while p.kind() != T::End {
        let t = p.kind();
        p.i += 1;
        match t {
            T::Title => db.title = Some(js::trim(&p.text()?).into()),
            T::XAxis | T::YAxis => {
                let title = if is_text(p.kind()) { Some(p.text()?) } else { None };
                if t == T::XAxis && p.kind() == T::SquareBracesStart {
                    let mut categories = Vec::new();
                    loop {
                        p.i += 1;
                        categories.push(p.text()?);
                        if p.kind() != T::Comma {
                            break;
                        }
                    }
                    p.expect(T::SquareBracesEnd)?;
                    db.set_x_axis_band(categories);
                } else if p.kind() == T::NumberWithDecimal || title.is_none() {
                    let (min, max) = p.range()?;
                    if t == T::XAxis {
                        db.set_x_axis_range(min, max);
                    } else {
                        db.set_y_axis_range(min, max);
                    }
                }
                let title = title.unwrap_or_default();
                if t == T::XAxis {
                    db.set_x_axis_title(&title);
                } else {
                    db.set_y_axis_title(&title);
                }
            }
            T::Line | T::Bar => {
                let title = if p.kind() == T::SquareBracesStart { String::new() } else { p.text()? };
                let data = p.points()?;
                db.add_plot(if t == T::Line { Kind::Line } else { Kind::Bar }, &title, data);
            }
            T::AccTitle => db.set_acc_title(js::trim(p.expect(T::AccTitleValue)?)),
            T::AccDescr => db.set_acc_description(js::trim(p.expect(T::AccDescrValue)?)),
            T::AccDescrMultilineValue => {
                let text = p.tokens[p.i - 1].text;
                db.set_acc_description(js::trim(text));
            }
            _ => {
                p.i -= 1;
                return Err(p.fail("'title', 'X_AXIS', 'Y_AXIS', 'LINE', 'BAR', 'acc_title', 'acc_descr', 'acc_descr_multiline_value'"));
            }
        }
        while is_eol(p.kind()) {
            p.i += 1;
        }
    }
    Ok(())
}
