use super::{Element, Relation, Requirement, RequirementDiagram, Styled};
use crate::error::{PeleError, Result};
use crate::js;
use crate::svg::root::Accessible;
use crate::util::hash::HashMap;

// Applying a class copies its declarations onto each node, so a short text can ask for
// hundreds of millions of copies. Past this many the diagram is refused.
const MAX_STYLE_COPIES: usize = 1_000_000;

#[derive(Default)]
pub struct Db {
    direction: Option<&'static str>,
    requirements: Vec<Requirement>,
    requirement_at: HashMap<String, usize>,
    elements: Vec<Element>,
    element_at: HashMap<String, usize>,
    relations: Vec<Relation>,
    classes: Vec<Vec<String>>,
    class_at: HashMap<String, usize>,
    acc: Accessible,
    // The grammar reports a body's fields before the requirement or element they belong to.
    new_id: String,
    new_text: String,
    new_risk: String,
    new_verify_method: String,
    new_element_type: String,
    new_doc_ref: String,
    style_copies: usize,
}

fn copy<S: AsRef<str>>(copies: &mut usize, target: &mut Vec<String>, styles: &[S]) -> Result<()> {
    *copies += styles.len();
    if *copies > MAX_STYLE_COPIES {
        return Err(PeleError::limit("Requirement diagram applies too many style declarations."));
    }
    target.extend(styles.iter().map(|s| s.as_ref().to_string()));
    Ok(())
}

/// `text.replace(/\n\s+/g, '\n')`.
pub fn collapse_indents(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find('\n') {
        out.push_str(&rest[..=at]);
        rest = js::trim_start(&rest[at + 1..]);
    }
    out + rest
}

fn styled() -> Styled {
    Styled { css_styles: Vec::new(), classes: vec!["default".into()] }
}

impl Db {
    pub fn set_direction(&mut self, dir: &'static str) {
        self.direction = Some(dir);
    }

    pub fn add_requirement(&mut self, name: &str, kind: &'static str) {
        if !self.requirement_at.contains_key(name) {
            self.requirement_at.insert(name.into(), self.requirements.len());
            self.requirements.push(Requirement {
                name: name.into(),
                kind,
                id: std::mem::take(&mut self.new_id),
                text: std::mem::take(&mut self.new_text),
                risk: std::mem::take(&mut self.new_risk),
                verify_method: std::mem::take(&mut self.new_verify_method),
                styled: styled(),
            });
        }
        self.new_id.clear();
        self.new_text.clear();
        self.new_risk.clear();
        self.new_verify_method.clear();
    }

    pub fn set_new_req_id(&mut self, id: &str) {
        self.new_id = id.into();
    }

    pub fn set_new_req_text(&mut self, text: &str) {
        self.new_text = text.into();
    }

    pub fn set_new_req_risk(&mut self, risk: &str) {
        self.new_risk = risk.into();
    }

    pub fn set_new_req_verify_method(&mut self, verify_method: &str) {
        self.new_verify_method = verify_method.into();
    }

    pub fn add_element(&mut self, name: &str) {
        if !self.element_at.contains_key(name) {
            self.element_at.insert(name.into(), self.elements.len());
            self.elements.push(Element {
                name: name.into(),
                kind: std::mem::take(&mut self.new_element_type),
                doc_ref: std::mem::take(&mut self.new_doc_ref),
                styled: styled(),
            });
        }
        self.new_element_type.clear();
        self.new_doc_ref.clear();
    }

    pub fn set_new_element_type(&mut self, kind: &str) {
        self.new_element_type = kind.into();
    }

    pub fn set_new_element_doc_ref(&mut self, doc_ref: &str) {
        self.new_doc_ref = doc_ref.into();
    }

    pub fn add_relationship(&mut self, kind: &'static str, src: &str, dst: &str) {
        self.relations.push(Relation { kind, src: src.into(), dst: dst.into() });
    }

    fn node(&mut self, id: &str) -> Option<&mut Styled> {
        if let Some(&at) = self.requirement_at.get(id) {
            return Some(&mut self.requirements[at].styled);
        }
        self.element_at.get(id).map(|&at| &mut self.elements[at].styled)
    }

    pub fn set_css_style(&mut self, ids: &[&str], styles: &[String]) -> Result<()> {
        for id in ids {
            let mut copies = self.style_copies;
            // Mermaid stops at the first unknown id, leaving the rest of the list unstyled.
            let Some(node) = self.node(id) else { return Ok(()) };
            for s in styles {
                copy(&mut copies, &mut node.css_styles, &s.split(',').collect::<Vec<_>>())?;
            }
            self.style_copies = copies;
        }
        Ok(())
    }

    pub fn set_class(&mut self, ids: &[&str], class_names: &[&str]) -> Result<()> {
        for id in ids {
            let mut copies = self.style_copies;
            let classes = &self.classes;
            let class_at = &self.class_at;
            let node = match self.requirement_at.get(*id) {
                Some(&at) => &mut self.requirements[at].styled,
                None => match self.element_at.get(*id) {
                    Some(&at) => &mut self.elements[at].styled,
                    None => continue,
                },
            };
            for name in class_names {
                node.classes.push(name.to_string());
                if let Some(&at) = class_at.get(*name) {
                    copy(&mut copies, &mut node.css_styles, &classes[at])?;
                }
            }
            self.style_copies = copies;
        }
        Ok(())
    }

    pub fn define_class(&mut self, ids: &[&str], style: &[String]) -> Result<()> {
        for id in ids {
            let at = match self.class_at.get(*id) {
                Some(&at) => at,
                None => {
                    self.class_at.insert(id.to_string(), self.classes.len());
                    self.classes.push(Vec::new());
                    self.classes.len() - 1
                }
            };
            self.classes[at].extend(style.iter().cloned());
            let split: Vec<&str> = style.iter().flat_map(|s| s.split(',')).collect();
            let nodes = self.requirements.iter_mut().map(|r| &mut r.styled).chain(self.elements.iter_mut().map(|e| &mut e.styled));
            for node in nodes {
                if node.classes.iter().any(|c| c == id) {
                    copy(&mut self.style_copies, &mut node.css_styles, &split)?;
                }
            }
        }
        Ok(())
    }

    pub fn set_acc_title(&mut self, text: &str) {
        self.acc.title = Some(js::trim_start(text).into());
    }

    pub fn set_acc_description(&mut self, text: &str) {
        self.acc.descr = Some(collapse_indents(text));
    }

    pub fn finish(self, title: Option<String>) -> RequirementDiagram {
        RequirementDiagram {
            direction: self.direction.unwrap_or("TB"),
            requirements: self.requirements,
            elements: self.elements,
            relations: self.relations,
            title,
            acc: self.acc,
        }
    }
}
