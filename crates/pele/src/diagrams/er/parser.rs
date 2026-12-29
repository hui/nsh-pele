use super::db::Db;
use super::lexer::{T, Tokens, tokenize};
use super::{Attribute, Cardinality, DocItem, RelSpec};
use crate::error::{PeleError, Result, lexical_error, syntax_error};
use crate::js;

const DIRECTIONS: [&str; 4] = ["TB", "BT", "RL", "LR"];

const NAME: &str = "'UNICODE_TEXT', 'NUM', 'ENTITY_NAME', 'DECIMAL_NUM', 'ENTITY_ONE'";
const CARDS: &str = "'ZERO_OR_ONE', 'ZERO_OR_MORE', 'ONE_OR_MORE', 'ONLY_ONE', 'MD_PARENT'";
const LINE: &str = "'EOF', 'NEWLINE', 'title', 'acc_title', 'acc_descr', 'acc_descr_multiline_value', 'SUBGRAPH', 'direction_tb', \
'direction_bt', 'direction_rl', 'direction_lr', 'CLASSDEF', 'CLASS', 'STYLE', 'UNICODE_TEXT', 'NUM', 'ENTITY_NAME', 'DECIMAL_NUM', 'ENTITY_ONE'";

fn cardinality(t: T) -> Option<Cardinality> {
    Some(match t {
        T::ZeroOrOne => Cardinality::ZeroOrOne,
        T::ZeroOrMore => Cardinality::ZeroOrMore,
        T::OneOrMore => Cardinality::OneOrMore,
        T::OnlyOne => Cardinality::OnlyOne,
        T::MdParent => Cardinality::MdParent,
        _ => return None,
    })
}

fn is_name(t: T) -> bool {
    matches!(t, T::UnicodeText | T::EntityName | T::Num | T::DecimalNum | T::EntityOne)
}

fn is_style_component(t: T) -> bool {
    matches!(t, T::StyleText | T::Num | T::Colon | T::Brkt)
}

// Without the quotes around it.
fn unquoted(text: &str) -> &str {
    text.get(1..text.len().saturating_sub(1)).unwrap_or("")
}

struct Frame {
    id: String,
    title: String,
    // What Mermaid's grammar hands to addSubGraph: the value of every statement inside. Besides entity
    // names that includes accessibility text and the keywords `style`, `class` and `classDef`.
    list: Vec<DocItem>,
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

    fn fail(&self, expected: &str) -> PeleError {
        let at = self.tokens.starts.get(self.i).copied().unwrap_or(self.src.len());
        let t = self.kind();
        if t == T::Error {
            return lexical_error(self.src, at);
        }
        let got = if t == T::Char { self.tokens.texts.get(self.i).copied().unwrap_or("") } else { t.name() };
        syntax_error(self.src, at, &text!("Expecting {expected}, got '{got}'"))
    }

    fn expect(&mut self, kind: T) -> Result<&'a str> {
        if self.kind() != kind {
            return Err(self.fail(&text!("'{}'", kind.name())));
        }
        Ok(self.text())
    }

    fn separator(&mut self) -> Result<()> {
        if !matches!(self.kind(), T::Newline | T::Semi | T::Eof) {
            return Err(self.fail("'EOF', 'NEWLINE', 'SEMI'"));
        }
        self.i += 1;
        Ok(())
    }

    fn entity_name(&mut self) -> Result<&'a str> {
        let t = self.kind();
        if !is_name(t) {
            return Err(self.fail(NAME));
        }
        let text = self.text();
        Ok(if t == T::EntityName { unquoted(text) } else { text })
    }

    fn id_list(&mut self) -> Result<Vec<&'a str>> {
        let mut ids = Vec::new();
        loop {
            if !matches!(self.kind(), T::UnicodeText | T::StyleText) {
                return Err(self.fail("'UNICODE_TEXT', 'STYLE_TEXT'"));
            }
            ids.push(self.text());
            if self.kind() != T::Comma {
                return Ok(ids);
            }
            self.i += 1;
        }
    }

    fn styles(&mut self) -> Result<Vec<String>> {
        let mut styles = Vec::new();
        loop {
            if !is_style_component(self.kind()) {
                return Err(self.fail("'STYLE_TEXT', 'COLON', 'NUM', 'BRKT'"));
            }
            let mut style = self.text().to_string();
            while is_style_component(self.kind()) {
                style += self.text();
            }
            styles.push(style);
            if self.kind() != T::Comma {
                return Ok(styles);
            }
            self.i += 1;
        }
    }

    fn rel_spec(&mut self, card_b: Cardinality) -> Result<RelSpec> {
        self.i += 1;
        let identifying = match self.kind() {
            T::Identifying => true,
            T::NonIdentifying => false,
            _ => return Err(self.fail("'NON_IDENTIFYING', 'IDENTIFYING'")),
        };
        self.i += 1;
        let Some(card_a) = cardinality(self.kind()) else { return Err(self.fail(CARDS)) };
        self.i += 1;
        Ok(RelSpec { card_a, identifying, card_b })
    }

    fn role(&mut self) -> Result<&'a str> {
        let t = self.kind();
        if !matches!(t, T::Word | T::EntityName | T::UnicodeText) {
            return Err(self.fail("'UNICODE_TEXT', 'ENTITY_NAME', 'WORD'"));
        }
        let text = self.text();
        Ok(if t == T::UnicodeText { text } else { unquoted(text) })
    }

    fn is_char(&self, ch: &str) -> bool {
        self.kind() == T::Char && self.tokens.texts.get(self.i) == Some(&ch)
    }

    fn attributes(&mut self) -> Result<Vec<Attribute>> {
        let mut list = Vec::new();
        loop {
            let mut kind = self.expect(T::AttributeWord)?.to_string();
            if self.is_char("?") {
                kind += self.text();
            }
            if self.kind() != T::AttributeWord {
                return Err(self.fail(if kind.ends_with('?') { "'ATTRIBUTE_WORD'" } else { "'ATTRIBUTE_WORD', '?'" }));
            }
            let name = self.text().to_string();
            let mut keys = Vec::new();
            if self.kind() == T::AttributeKey {
                keys.push(self.text().to_string());
                while self.is_char(",") {
                    self.i += 1;
                    keys.push(self.expect(T::AttributeKey)?.to_string());
                }
            }
            let comment = if self.kind() == T::Comment { unquoted(self.text()).to_string() } else { String::new() };
            list.push(Attribute { kind, name, keys, comment });
            if self.kind() == T::BlockStop {
                break;
            }
        }
        Ok(list)
    }

    // Parses an optional `{ ... }` block; None when there is none or it is empty.
    fn block(&mut self) -> Result<Option<Vec<Attribute>>> {
        if self.kind() != T::BlockStart {
            return Ok(None);
        }
        self.i += 1;
        if self.kind() == T::BlockStop {
            self.i += 1;
            return Ok(None);
        }
        let list = self.attributes()?;
        self.i += 1;
        Ok(Some(list))
    }

    fn entity_statement(&mut self, db: &mut Db) -> Result<Vec<&'a str>> {
        let a = self.entity_name()?;
        let mut t = self.kind();
        if t == T::Sqs {
            self.i += 1;
            let alias = self.entity_name()?;
            self.expect(T::Sqe)?;
            let mut classes = None;
            if self.kind() == T::StyleSeparator {
                self.i += 1;
                classes = Some(self.id_list()?);
            }
            let attrs = self.block()?;
            db.add_entity(a, alias);
            if let Some(attrs) = attrs {
                db.add_attributes(a, attrs);
            }
            if let Some(classes) = classes {
                db.set_class(&[a], &classes);
            }
            return Ok(vec![a]);
        }
        let mut classes = None;
        if t == T::StyleSeparator {
            self.i += 1;
            classes = Some(self.id_list()?);
            t = self.kind();
        }
        if let Some(card_b) = cardinality(t) {
            let spec = self.rel_spec(card_b)?;
            let b = self.entity_name()?;
            let mut classes_b = None;
            if self.kind() == T::StyleSeparator {
                self.i += 1;
                classes_b = Some(self.id_list()?);
            }
            self.expect(T::Colon)?;
            let label = self.role()?;
            db.add_entity(a, "");
            db.add_entity(b, "");
            db.add_relationship(a, label, b, spec);
            if let Some(classes) = classes {
                db.set_class(&[a], &classes);
            }
            if let Some(classes) = classes_b {
                db.set_class(&[b], &classes);
            }
            return Ok(vec![a, b]);
        }
        let attrs = self.block()?;
        db.add_entity(a, "");
        if let Some(attrs) = attrs {
            db.add_attributes(a, attrs);
        }
        if let Some(classes) = classes {
            db.set_class(&[a], &classes);
        }
        Ok(vec![a])
    }
}

pub fn parse_er(src: &str, db: &mut Db) -> Result<()> {
    let mut p = Parser { src, tokens: tokenize(src), i: 0 };
    p.expect(T::ErDiagram)?;
    // Subgraphs nest on this stack rather than on the call stack; the first frame is the diagram itself.
    let mut frames = vec![Frame { id: String::new(), title: String::new(), list: Vec::new() }];

    loop {
        let nested = frames.len() > 1;
        let t = p.kind();
        let Some(frame) = frames.last_mut() else { return Ok(()) };
        match t {
            T::Newline => p.i += 1,
            T::Eof => {
                p.i += 1;
                if nested {
                    return Err(p.fail(&text!("'END', {LINE}")));
                }
                return Ok(());
            }
            T::EndKw => {
                if !nested {
                    return Err(p.fail(LINE));
                }
                p.i += 1;
                let Some(done) = frames.pop() else { return Ok(()) };
                let id = db.add_sub_graph(&done.id, done.list, &done.title);
                if frames.len() > 1
                    && let Some(frame) = frames.last_mut()
                {
                    frame.list.push(DocItem::Name(id));
                }
            }
            T::Subgraph => {
                p.i += 1;
                let id = p.entity_name()?;
                let mut title = id.to_string();
                if p.kind() == T::Sqs {
                    p.i += 1;
                    title = p.entity_name()?.to_string();
                    while is_name(p.kind()) {
                        title += " ";
                        title += p.entity_name()?;
                    }
                    p.expect(T::Sqe)?;
                }
                p.separator()?;
                frames.push(Frame { id: id.to_string(), title, list: Vec::new() });
            }
            T::AccTitle => {
                p.i += 1;
                let value = js::trim(p.expect(T::AccTitleValue)?);
                db.set_acc_title(value);
                if nested {
                    frame.list.push(DocItem::Name(value.into()));
                }
            }
            T::AccDescr => {
                p.i += 1;
                let value = js::trim(p.expect(T::AccDescrValue)?);
                db.set_acc_description(value);
                if nested {
                    frame.list.push(DocItem::Name(value.into()));
                }
            }
            T::AccDescrMultilineValue => {
                let value = js::trim(p.text());
                db.set_acc_description(value);
                if nested {
                    frame.list.push(DocItem::Name(value.into()));
                }
            }
            T::DirectionTb | T::DirectionBt | T::DirectionRl | T::DirectionLr => {
                p.i += 1;
                let value = match t {
                    T::DirectionTb => DIRECTIONS[0],
                    T::DirectionBt => DIRECTIONS[1],
                    T::DirectionRl => DIRECTIONS[2],
                    _ => DIRECTIONS[3],
                };
                if nested {
                    frame.list.push(DocItem::Dir(value));
                } else {
                    db.set_direction(value);
                }
            }
            T::ClassDef => {
                let keyword = p.text();
                let ids = p.id_list()?;
                let styles = p.styles()?;
                p.separator()?;
                db.add_class(&ids, &styles);
                if nested {
                    frame.list.push(DocItem::Name(keyword.into()));
                }
            }
            T::Class => {
                let keyword = p.text();
                let ids = p.id_list()?;
                let classes = p.id_list()?;
                db.set_class(&ids, &classes);
                if nested {
                    frame.list.push(DocItem::Name(keyword.into()));
                }
            }
            T::Style => {
                let keyword = p.text();
                let ids = p.id_list()?;
                let styles = p.styles()?;
                p.separator()?;
                db.add_css_styles(&ids, &styles);
                if nested {
                    frame.list.push(DocItem::Name(keyword.into()));
                }
            }
            _ => {
                if !is_name(t) {
                    let expected = if nested { text!("'END', {LINE}") } else { LINE.into() };
                    return Err(p.fail(&expected));
                }
                let names = p.entity_statement(db)?;
                if nested {
                    frame.list.extend(names.into_iter().map(|name| DocItem::Name(name.into())));
                }
            }
        }
    }
}
