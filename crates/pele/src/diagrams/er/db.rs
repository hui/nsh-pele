use super::{Attribute, ClassDef, DocItem, Entity, ErDiagram, RelSpec, Relationship, Subgraph};
use crate::js;
use crate::svg::root::Accessible;
use crate::util::hash::{HashMap, HashSet};

#[derive(Default)]
pub struct Db {
    direction: Option<&'static str>,
    entities: Vec<Entity>,
    entity_at: HashMap<String, usize>,
    relationships: Vec<Relationship>,
    classes: HashMap<String, ClassDef>,
    subgraphs: Vec<Subgraph>,
    subgraph_at: HashMap<String, usize>,
    claimed: HashSet<String>,
    acc: Accessible,
}

impl Db {
    pub fn add_entity(&mut self, name: &str, alias: &str) -> &mut Entity {
        let at = match self.entity_at.get(name) {
            Some(&at) => {
                let entity = &mut self.entities[at];
                if entity.alias.is_empty() && !alias.is_empty() {
                    entity.alias = alias.into();
                }
                at
            }
            None => {
                let at = self.entities.len();
                self.entities.push(Entity {
                    id: text!("entity-{name}-{at}"),
                    label: name.into(),
                    alias: alias.into(),
                    attributes: Vec::new(),
                    css_classes: "default".into(),
                    css_styles: Vec::new(),
                });
                self.entity_at.insert(name.into(), at);
                at
            }
        };
        &mut self.entities[at]
    }

    pub fn add_attributes(&mut self, name: &str, attributes: Vec<Attribute>) {
        self.add_entity(name, "").attributes.extend(attributes);
    }

    fn end(&mut self, name: &str) -> String {
        if self.subgraph_at.contains_key(name) { name.into() } else { self.add_entity(name, "").id.clone() }
    }

    pub fn add_relationship(&mut self, a: &str, role: &str, b: &str, spec: RelSpec) {
        let entity_a = self.end(a);
        let entity_b = self.end(b);
        self.relationships.push(Relationship { entity_a, role_a: role.into(), entity_b, spec });
    }

    pub fn set_direction(&mut self, dir: &'static str) {
        self.direction = Some(dir);
    }

    pub fn add_css_styles(&mut self, ids: &[&str], styles: &[String]) {
        for id in ids {
            if let Some(&at) = self.entity_at.get(*id) {
                self.entities[at].css_styles.extend(styles.iter().cloned());
            }
            if let Some(&at) = self.subgraph_at.get(*id) {
                self.subgraphs[at].css_styles.extend(styles.iter().cloned());
            }
        }
    }

    pub fn add_class(&mut self, ids: &[&str], styles: &[String]) {
        for id in ids {
            let def = self.classes.entry(id.to_string()).or_default();
            for style in styles {
                if style.contains("color") {
                    def.text_styles.push(style.replacen("fill", "bgFill", 1));
                }
                def.styles.push(style.clone());
            }
        }
    }

    pub fn set_class(&mut self, ids: &[&str], class_names: &[&str]) {
        for id in ids {
            if let Some(&at) = self.entity_at.get(*id) {
                for name in class_names {
                    let classes = &mut self.entities[at].css_classes;
                    classes.push(' ');
                    classes.push_str(name);
                }
            }
            if let Some(&at) = self.subgraph_at.get(*id) {
                self.subgraphs[at].classes.extend(class_names.iter().map(|name| name.to_string()));
            }
        }
    }

    pub fn add_sub_graph(&mut self, id: &str, list: Vec<DocItem>, title: &str) -> String {
        let id = js::trim(id).to_string();
        let mut seen = HashSet::default();
        let mut nodes = Vec::new();
        let mut dir = None;
        for item in list {
            let item = match item {
                DocItem::Dir(value) => {
                    dir = Some(value);
                    continue;
                }
                DocItem::Name(item) => item,
            };
            let trimmed = js::trim(&item);
            if trimmed.is_empty() || !seen.insert(trimmed.to_string()) {
                continue;
            }
            // A node belongs to the first subgraph that lists it.
            if !self.claimed.contains(&item) {
                nodes.push(item);
            }
        }
        for node in &nodes {
            self.claimed.insert(node.clone());
        }
        self.subgraph_at.insert(id.clone(), self.subgraphs.len());
        self.subgraphs.push(Subgraph {
            id: id.clone(),
            nodes,
            title: js::trim(title).into(),
            classes: Vec::new(),
            css_styles: Vec::new(),
            dir,
        });
        id
    }

    pub fn set_acc_title(&mut self, text: &str) {
        self.acc.title = Some(js::trim_start(text).into());
    }

    pub fn set_acc_description(&mut self, text: &str) {
        let mut out = String::with_capacity(text.len());
        let mut rest = text;
        while let Some(at) = rest.find('\n') {
            out.push_str(&rest[..=at]);
            rest = js::trim_start(&rest[at + 1..]);
        }
        self.acc.descr = Some(out + rest);
    }

    pub fn finish(self, title: Option<String>) -> ErDiagram {
        ErDiagram {
            direction: self.direction.unwrap_or("TB"),
            entities: self.entities,
            relationships: self.relationships,
            classes: self.classes,
            subgraphs: self.subgraphs,
            title,
            acc: self.acc,
        }
    }
}
