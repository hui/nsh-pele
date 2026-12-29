use super::db::{Attr, C4Db};
use super::lexer::{T, Token, tokenize};
use crate::error::{PeleError, Result, lexical_error, syntax_error};
use crate::js;

const HEADERS: &str =
    "'direction_tb', 'direction_bt', 'direction_rl', 'direction_lr', 'C4_CONTEXT', 'C4_CONTAINER', 'C4_COMPONENT', 'C4_DYNAMIC', 'C4_DEPLOYMENT'";
const ATTRIBUTES: &str = "'STR', 'STR_KEY', 'ATTRIBUTE', 'ATTRIBUTE_EMPTY'";

#[derive(Clone, Copy, PartialEq, Eq)]
enum P {
    // A statement is required.
    Item,
    // Only a diagram statement may come next: the first one in a boundary, or one written straight after a title.
    Diagram,
    ItemOrEnd,
    AfterOther,
    AfterDiagram,
}

fn is_other(t: T) -> bool {
    matches!(t, T::Title | T::AccDescription | T::AccTitle | T::AccDescr | T::AccDescrMultilineValue)
}

fn is_diagram(t: T) -> bool {
    (T::Person..=T::UpdateLayoutConfig).contains(&t)
}

// Mermaid's typeC4Shape for each shape keyword.
fn kind_of(t: T) -> &'static str {
    match t {
        T::Person => "person",
        T::PersonExt => "external_person",
        T::System => "system",
        T::SystemDb => "system_db",
        T::SystemQueue => "system_queue",
        T::SystemExt => "external_system",
        T::SystemExtDb => "external_system_db",
        T::SystemExtQueue => "external_system_queue",
        T::Container => "container",
        T::ContainerDb => "container_db",
        T::ContainerQueue => "container_queue",
        T::ContainerExt => "external_container",
        T::ContainerExtDb => "external_container_db",
        T::ContainerExtQueue => "external_container_queue",
        T::Component => "component",
        T::ComponentDb => "component_db",
        T::ComponentQueue => "component_queue",
        T::ComponentExt => "external_component",
        T::ComponentExtDb => "external_component_db",
        _ => "external_component_queue",
    }
}

struct Parser<'a> {
    src: &'a str,
    tokens: Vec<Token>,
    i: usize,
}

impl<'a> Parser<'a> {
    fn kind(&self) -> T {
        self.tokens.get(self.i).map_or(T::End, |t| t.kind)
    }

    fn text(&self, at: usize) -> &'a str {
        self.tokens.get(at).map_or("", |t| &self.src[t.start..t.end])
    }

    fn fail(&self, expected: &str) -> PeleError {
        let start = self.tokens.get(self.i).map_or(self.src.len(), |t| t.start);
        let t = self.kind();
        if t == T::Error {
            return lexical_error(self.src, start);
        }
        syntax_error(self.src, start, &text!("Expecting {expected}, got '{}'", t.name()))
    }

    fn expect(&mut self, kind: T) -> Result<()> {
        if self.kind() != kind {
            return Err(self.fail(&text!("'{}'", kind.name())));
        }
        self.i += 1;
        Ok(())
    }

    fn attributes(&mut self) -> Result<Vec<Attr>> {
        let mut attrs = Vec::new();
        loop {
            match self.kind() {
                T::Str => {
                    attrs.push(Attr::Str(js::trim(self.text(self.i)).to_string()));
                    self.i += 1;
                }
                T::AttributeEmpty => {
                    attrs.push(Attr::Str(String::new()));
                    self.i += 1;
                }
                T::StrKey => {
                    self.i += 1;
                    if self.kind() != T::StrValue {
                        return Err(self.fail("'STR_VALUE'"));
                    }
                    let key = js::trim(self.text(self.i - 1)).to_string();
                    let value = js::trim(self.text(self.i)).to_string();
                    attrs.push(Attr::Named { key, value });
                    self.i += 1;
                }
                _ => break,
            }
        }
        if attrs.is_empty() {
            return Err(self.fail(ATTRIBUTES));
        }
        Ok(attrs)
    }

    // The text after a keyword and the one space character that follows it.
    fn after(&self, word: usize) -> &'a str {
        let text = self.text(self.i);
        let space = js::char_at(text, word).map_or(0, char::len_utf8);
        text.get(word + space..).unwrap_or_default()
    }

    fn other(&mut self, t: T, db: &mut C4Db) -> Result<()> {
        match t {
            T::Title => {
                db.title = Some(self.after(5).to_string());
                self.i += 1;
            }
            T::AccDescription => {
                db.set_acc_description(self.after(14));
                self.i += 1;
            }
            T::AccDescrMultilineValue => {
                db.set_acc_description(js::trim(self.text(self.i)));
                self.i += 1;
            }
            _ => {
                self.i += 1;
                if t == T::AccTitle {
                    if self.kind() != T::AccTitleValue {
                        return Err(self.fail("'acc_title_value'"));
                    }
                    // The grammar hands `accTitle:` to setTitle, so it becomes the visible title.
                    db.title = Some(js::trim(self.text(self.i)).to_string());
                } else {
                    if self.kind() != T::AccDescrValue {
                        return Err(self.fail("'acc_descr_value'"));
                    }
                    db.set_acc_description(js::trim(self.text(self.i)));
                }
                self.i += 1;
            }
        }
        Ok(())
    }

    // Returns true when the statement opens a boundary.
    fn diagram(&mut self, t: T, db: &mut C4Db) -> Result<bool> {
        self.i += 1;
        let mut attrs = self.attributes()?;
        if t <= T::SystemExtQueue {
            db.add_person_or_system(kind_of(t), attrs);
        } else if t <= T::ComponentExtQueue {
            db.add_container(kind_of(t), attrs);
        } else if t <= T::NodeR {
            let at = attrs.len().min(2);
            match t {
                T::EnterpriseBoundary => attrs.insert(at, Attr::Str("ENTERPRISE".into())),
                T::SystemBoundary => attrs.insert(at, Attr::Str("SYSTEM".into())),
                T::ContainerBoundary => attrs.insert(at, Attr::Str("CONTAINER".into())),
                _ => {}
            }
            match t {
                T::Node => db.add_deployment_node("node", attrs),
                T::NodeL => db.add_deployment_node("nodeL", attrs),
                T::NodeR => db.add_deployment_node("nodeR", attrs),
                T::ContainerBoundary => db.add_boundary(attrs, "container"),
                _ => db.add_boundary(attrs, "system"),
            }
            match self.kind() {
                T::LBrace => {
                    self.i += 1;
                    self.expect(T::Newline)?;
                }
                T::Newline => {
                    self.i += 1;
                    self.expect(T::LBrace)?;
                    if self.kind() == T::Newline {
                        self.i += 1;
                    }
                }
                _ => return Err(self.fail("'NEWLINE', 'LBRACE'")),
            }
            return Ok(true);
        } else if t <= T::RelIndex {
            // RelIndex takes a sequence number first, which Mermaid ignores.
            if t == T::RelIndex {
                attrs.remove(0);
            }
            let kind = match t {
                T::BiRel => "birel",
                T::RelU => "rel_u",
                T::RelD => "rel_d",
                T::RelL => "rel_l",
                T::RelR => "rel_r",
                T::RelB => "rel_b",
                _ => "rel",
            };
            db.add_rel(kind, attrs);
        } else if t == T::UpdateElStyle {
            db.update_el_style(&attrs);
        } else if t == T::UpdateRelStyle {
            db.update_rel_style(&attrs);
        } else {
            db.update_layout_config(&attrs);
        }
        Ok(false)
    }
}

/// Accepts what the parser Jison generates from c4Diagram.jison accepts, and calls the model
/// builder in the order its semantic actions do. Boundaries nest through a counter, not recursion.
pub fn parse_c4(src: &str, db: &mut C4Db) -> Result<()> {
    let mut p = Parser { src, tokens: tokenize(src), i: 0 };
    if !(T::C4Context..=T::C4Deployment).contains(&p.kind()) {
        return Err(p.fail(HEADERS));
    }
    p.i += 1;
    p.expect(T::Newline)?;

    let mut depth = 0usize;
    let mut state = P::Item;
    loop {
        let t = p.kind();
        if state == P::AfterOther || state == P::AfterDiagram {
            if t == T::Newline {
                p.i += 1;
                state = P::ItemOrEnd;
                continue;
            }
            if state == P::AfterOther && is_diagram(t) {
                state = P::Diagram;
                continue;
            }
        } else if is_diagram(t) {
            if p.diagram(t, db)? {
                depth += 1;
                state = P::Diagram;
            } else {
                state = P::AfterDiagram;
            }
            continue;
        } else if is_other(t) && state != P::Diagram {
            p.other(t, db)?;
            state = P::AfterOther;
            continue;
        } else if state != P::ItemOrEnd {
            return Err(p.fail("'title', 'accDescription', 'acc_title', 'acc_descr', 'acc_descr_multiline_value', 'PERSON', 'REL'"));
        }

        if depth > 0 {
            if t != T::RBrace {
                return Err(p.fail("'NEWLINE', 'RBRACE'"));
            }
            p.i += 1;
            db.pop_boundary();
            depth -= 1;
            state = P::AfterDiagram;
        } else {
            if t != T::Eof {
                return Err(p.fail("'NEWLINE', 'EOF'"));
            }
            p.i += 1;
            p.expect(T::End)?;
            db.c4_type = Some(p.text(0).to_string());
            return Ok(());
        }
    }
}
