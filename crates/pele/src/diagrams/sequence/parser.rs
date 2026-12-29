use super::db::{Central, FrameKind, Head, Kind, LineStyle, Placement, SeqDb, SeqText, Stmt, parse_box_data, parse_message};
use super::lexer::{T, Token, tokenize};
use crate::error::{PeleError, Result, lexical_error, syntax_error};
use crate::js;

fn signal(t: T) -> Option<LineStyle> {
    use Head::*;
    Some(match t {
        T::SolidOpenArrow => LineStyle::new(false, None, 1, false),
        T::DottedOpenArrow => LineStyle::new(true, None, 1, false),
        T::SolidArrow => LineStyle::new(false, Arrow, 1, false),
        T::DottedArrow => LineStyle::new(true, Arrow, 1, false),
        T::BidirectionalSolidArrow => LineStyle::new(false, Arrow, 2, false),
        T::BidirectionalDottedArrow => LineStyle::new(true, Arrow, 2, false),
        T::SolidCross => LineStyle::new(false, Cross, 1, false),
        T::DottedCross => LineStyle::new(true, Cross, 1, false),
        T::SolidPoint => LineStyle::new(false, Open, 1, false),
        T::DottedPoint => LineStyle::new(true, Open, 1, false),
        T::SolidArrowTop => LineStyle::new(false, HalfSolid, 1, false),
        T::SolidArrowBottom => LineStyle::new(false, HalfSolid, 1, true),
        T::StickArrowTop => LineStyle::new(false, HalfStick, 1, false),
        T::StickArrowBottom => LineStyle::new(false, HalfStick, 1, true),
        T::SolidArrowTopDotted => LineStyle::new(true, HalfSolid, 1, false),
        T::SolidArrowBottomDotted => LineStyle::new(true, HalfSolid, 1, true),
        T::StickArrowTopDotted => LineStyle::new(true, HalfStick, 1, false),
        T::StickArrowBottomDotted => LineStyle::new(true, HalfStick, 1, true),
        T::SolidArrowTopReverse => LineStyle::new(false, HalfSolid, 0, false),
        T::SolidArrowBottomReverse => LineStyle::new(false, HalfSolid, 0, true),
        T::StickArrowTopReverse => LineStyle::new(false, HalfStick, 0, false),
        T::StickArrowBottomReverse => LineStyle::new(false, HalfStick, 0, true),
        T::SolidArrowTopReverseDotted => LineStyle::new(true, HalfSolid, 0, false),
        T::SolidArrowBottomReverseDotted => LineStyle::new(true, HalfSolid, 0, true),
        T::StickArrowTopReverseDotted => LineStyle::new(true, HalfStick, 0, false),
        T::StickArrowBottomReverseDotted => LineStyle::new(true, HalfStick, 0, true),
        _ => return Option::None,
    })
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum K {
    Top,
    Box,
    Frame(FrameKind),
}

const SIGNAL_TOKENS: &str =
    "'SOLID_OPEN_ARROW', 'DOTTED_OPEN_ARROW', 'SOLID_ARROW', 'DOTTED_ARROW', 'SOLID_CROSS', 'DOTTED_CROSS', 'SOLID_POINT', 'DOTTED_POINT'";

struct Parser<'a> {
    src: &'a str,
    tokens: Vec<Token<'a>>,
    i: usize,
    out: Vec<Stmt>,
}

impl<'a> Parser<'a> {
    fn kind_at(&self, i: usize) -> T {
        self.tokens.get(i).map_or(T::End, |t| t.kind)
    }

    fn kind(&self) -> T {
        self.kind_at(self.i)
    }

    fn text(&self) -> &'a str {
        self.tokens.get(self.i).map_or("", |t| t.text)
    }

    fn fail(&self, expected: &str) -> PeleError {
        let start = self.tokens.get(self.i).map_or(self.src.len(), |t| t.start);
        let t = self.kind();
        if t == T::Error {
            return lexical_error(self.src, start);
        }
        syntax_error(self.src, start, &text!("Expecting {expected}, got '{}'", t.name()))
    }

    fn expect(&mut self, kind: T) -> Result<&'a str> {
        if self.kind() != kind {
            return Err(self.fail(&text!("'{}'", kind.name())));
        }
        let text = self.text();
        self.i += 1;
        Ok(text)
    }

    fn actor(&mut self) -> Result<String> {
        if !matches!(self.kind(), T::Actor | T::Link) {
            return Err(self.fail("'ACTOR'"));
        }
        let text = self.text().to_string();
        self.i += 1;
        Ok(text)
    }

    fn mention(&mut self, actor: &str) {
        self.out.push(Stmt::Participant { actor: actor.into(), draw: None, description: None, config: None });
    }

    fn text2(&mut self) -> Result<SeqText> {
        let txt = js::trim(self.expect(T::Txt)?);
        Ok(parse_message(txt.get(1..).unwrap_or_default()))
    }

    fn participant(&mut self, create: bool) -> Result<()> {
        let t = self.kind();
        self.i += 1;
        if t == T::Destroy {
            let actor = self.actor()?;
            self.expect(T::Newline)?;
            self.out.push(if create {
                Stmt::Create { actor, draw: None, description: None, config: None }
            } else {
                Stmt::Destroy(actor)
            });
            return Ok(());
        }
        let actor = self.actor()?;
        let mut config = None;
        if self.kind() == T::ConfigStart && self.kind_at(self.i - 1) == T::Actor {
            self.i += 1;
            let content = self.expect(T::ConfigContent)?;
            self.expect(T::ConfigEnd)?;
            config = Some(js::trim(content).to_string());
        }
        let draw = Some(if t == T::Participant { "participant" } else { "actor" });
        let mut description = None;
        match self.kind() {
            T::As => {
                self.i += 1;
                let alias = self.expect(T::RestOfLine)?;
                self.expect(T::Newline)?;
                description = Some(parse_message(alias));
            }
            T::Newline => self.i += 1,
            _ => return Err(self.fail("'AS', 'NEWLINE'")),
        }
        self.out.push(if create {
            Stmt::Create { actor, draw, description, config }
        } else {
            Stmt::Participant { actor, draw, description, config }
        });
        Ok(())
    }

    fn signal(&mut self, from: String) -> Result<()> {
        let mut central_from = false;
        if self.kind() == T::Central {
            central_from = true;
            self.i += 1;
        }
        let Some(style) = signal(self.kind()) else { return Err(self.fail(SIGNAL_TOKENS)) };
        self.i += 1;
        let mark = self.kind();
        if mark == T::Central || (!central_from && matches!(mark, T::Plus | T::Minus)) {
            self.i += 1;
        }
        let to = self.actor()?;
        let msg = self.text2()?;
        self.mention(&from);
        self.mention(&to);
        let mut extra = Vec::new();
        let central = if central_from {
            let dual = mark == T::Central;
            if dual {
                extra.push(Stmt::Signal { actor: to.clone(), kind: Kind::CentralConnection });
            }
            extra.push(Stmt::Signal { actor: from.clone(), kind: Kind::CentralConnectionReverse });
            if dual { Central::Both } else { Central::From }
        } else if mark == T::Plus {
            extra.push(Stmt::Signal { actor: to.clone(), kind: Kind::ActiveStart });
            Central::No
        } else if mark == T::Minus {
            extra.push(Stmt::Signal { actor: from.clone(), kind: Kind::ActiveEnd });
            Central::No
        } else if mark == T::Central {
            extra.push(Stmt::Signal { actor: to.clone(), kind: Kind::CentralConnection });
            Central::To
        } else {
            Central::No
        };
        self.out.push(Stmt::Message { from, to, style, msg, central });
        self.out.extend(extra);
        Ok(())
    }

    // `properties` is the only menu that changes the drawing.
    fn menu(&mut self, properties: bool) -> Result<()> {
        self.i += 1;
        let who = self.actor()?;
        self.mention(&who);
        let text = self.text2()?;
        if properties {
            self.out.push(Stmt::Properties { actor: who, text });
        }
        Ok(())
    }

    fn note(&mut self) -> Result<()> {
        self.i += 1;
        let t = self.kind();
        if t == T::Over {
            self.i += 1;
            let first = self.actor()?;
            let mut second = first.clone();
            self.mention(&first);
            if self.kind() == T::Comma {
                self.i += 1;
                second = self.actor()?;
                self.mention(&second);
            }
            let text = self.text2()?;
            self.out.push(Stmt::Note { from: first, to: second, placement: Placement::Over, text });
            return Ok(());
        }
        if t != T::LeftOf && t != T::RightOf {
            return Err(self.fail("'over', 'left_of', 'right_of'"));
        }
        self.i += 1;
        let who = self.actor()?;
        self.mention(&who);
        let placement = if t == T::LeftOf { Placement::LeftOf } else { Placement::RightOf };
        let text = self.text2()?;
        self.out.push(Stmt::Note { from: who.clone(), to: who, placement, text });
        Ok(())
    }

    fn autonumber(&mut self) -> Result<()> {
        self.i += 1;
        let (mut start, mut step, mut visible) = (0.0, 0.0, true);
        if self.kind() == T::Num {
            start = js::number(self.text());
            self.i += 1;
            step = 1.0;
            if self.kind() == T::Num {
                step = js::number(self.text());
                self.i += 1;
            }
        } else if self.kind() == T::Off {
            self.i += 1;
            visible = false;
        }
        if self.kind() != T::Newline {
            return Err(self.fail("'NEWLINE', 'NUM', 'off'"));
        }
        self.i += 1;
        self.out.push(Stmt::Autonumber { start, step, visible });
        Ok(())
    }

    fn close(&mut self, frame: K) {
        self.out.push(if frame == K::Box { Stmt::BoxEnd } else { Stmt::Frame { kind: Kind::FrameEnd, text: None } });
    }
}

pub fn parse_sequence(src: &str, db: &mut SeqDb) -> Result<()> {
    let mut p = Parser { src, tokens: tokenize(src), i: 0, out: Vec::new() };
    while p.kind() == T::Newline {
        p.i += 1;
    }
    p.expect(T::Sd)?;

    let mut stack: Vec<K> = Vec::new();
    let mut frame = K::Top;
    loop {
        let t = p.kind();
        if frame == K::Box {
            match t {
                T::Participant | T::ParticipantActor | T::Destroy => p.participant(false)?,
                T::Newline => p.i += 1,
                T::EndKw => {
                    p.i += 1;
                    p.close(frame);
                    frame = stack.pop().unwrap_or(K::Top);
                }
                _ => return Err(p.fail("'end', 'NEWLINE', 'participant', 'participant_actor', 'destroy'")),
            }
            continue;
        }
        match t {
            T::Newline | T::Invalid => p.i += 1,
            T::Participant | T::ParticipantActor | T::Destroy => p.participant(false)?,
            T::Create => {
                p.i += 1;
                if !matches!(p.kind(), T::Participant | T::ParticipantActor | T::Destroy) {
                    return Err(p.fail("'participant', 'participant_actor', 'destroy'"));
                }
                p.participant(true)?;
            }
            T::Actor => {
                let from = p.actor()?;
                p.signal(from)?;
                p.expect(T::Newline)?;
            }
            T::Link => {
                if matches!(p.kind_at(p.i + 1), T::Actor | T::Link) {
                    p.menu(false)?;
                } else {
                    let from = p.actor()?;
                    p.signal(from)?;
                }
                p.expect(T::Newline)?;
            }
            T::Links | T::Details | T::Properties => {
                p.menu(t == T::Properties)?;
                p.expect(T::Newline)?;
            }
            T::Note => {
                p.note()?;
                p.expect(T::Newline)?;
            }
            T::Autonumber => p.autonumber()?,
            T::Activate | T::Deactivate => {
                p.i += 1;
                let actor = p.actor()?;
                p.expect(T::Newline)?;
                let kind = if t == T::Activate { Kind::ActiveStart } else { Kind::ActiveEnd };
                p.out.push(Stmt::Signal { actor, kind });
            }
            T::Title | T::LegacyTitle => {
                let text = p.text();
                p.i += 1;
                let skip = if t == T::Title { 5 } else { 6 };
                let sep = js::char_at(text, skip).map_or(0, char::len_utf8);
                db.title = Some(text.get(skip + sep..).unwrap_or_default().to_string());
            }
            T::AccTitle => {
                p.i += 1;
                let value = js::trim(p.expect(T::AccTitleValue)?);
                db.set_acc_title(value);
            }
            T::AccDescr => {
                p.i += 1;
                let value = js::trim(p.expect(T::AccDescrValue)?);
                db.set_acc_description(value);
            }
            T::AccDescrMultilineValue => {
                let value = js::trim(p.text());
                p.i += 1;
                db.set_acc_description(value);
            }
            T::Loop | T::Rect | T::Opt | T::Break | T::Alt | T::Par | T::ParOver | T::Critical | T::Box => {
                p.i += 1;
                let text = p.expect(T::RestOfLine)?;
                stack.push(frame);
                let start = |kind: FrameKind| Stmt::Frame { kind: Kind::FrameStart(kind), text: Some(parse_message(text)) };
                let (next, statement) = match t {
                    T::Box => (K::Box, Stmt::BoxStart(parse_box_data(text))),
                    T::Loop => (K::Frame(FrameKind::Loop), start(FrameKind::Loop)),
                    T::Rect => (K::Frame(FrameKind::Rect), start(FrameKind::Rect)),
                    T::Opt => (K::Frame(FrameKind::Opt), start(FrameKind::Opt)),
                    T::Break => (K::Frame(FrameKind::Break), start(FrameKind::Break)),
                    T::Alt => (K::Frame(FrameKind::Alt), start(FrameKind::Alt)),
                    T::Critical => (K::Frame(FrameKind::Critical), start(FrameKind::Critical)),
                    _ => (K::Frame(FrameKind::Par), start(FrameKind::Par)),
                };
                p.out.push(statement);
                frame = next;
            }
            T::Else | T::And | T::Option => {
                let wanted = match t {
                    T::Else => FrameKind::Alt,
                    T::And => FrameKind::Par,
                    _ => FrameKind::Critical,
                };
                if frame != K::Frame(wanted) {
                    return Err(p.fail("'end'"));
                }
                p.i += 1;
                let text = p.expect(T::RestOfLine)?;
                p.out.push(Stmt::Frame { kind: Kind::Divider, text: Some(parse_message(text)) });
            }
            T::EndKw => {
                if frame == K::Top {
                    return Err(p.fail("'NEWLINE', 'EOF'"));
                }
                p.i += 1;
                p.close(frame);
                frame = stack.pop().unwrap_or(K::Top);
            }
            T::End => {
                if frame != K::Top {
                    return Err(p.fail("'end'"));
                }
                return db.apply(p.out);
            }
            _ => return Err(p.fail("'NEWLINE', 'ACTOR', 'participant', 'note', 'end'")),
        }
    }
}
