use super::members::{ClassMember, Kind};
use super::{ClassInterface, ClassNode, ClassNote, ClassRelation, End, NamespaceNode};
use crate::js;
use crate::regex;
use crate::text::entities::decode_entities;
use crate::util::url::sanitize_url;
use crate::util::hash::{HashMap, HashSet};

// Mermaid looks up ids that start with a digit under this prefix, so they never match a class.
const DOM_ID_PREFIX: &str = "classId-";

/// The class name and the generic type of `Name~T~`.
pub fn split_name(id: &str) -> (&str, &str) {
    match id.find('~') {
        Some(at) if at > 0 => {
            let rest = &id[at + 1..];
            (&id[..at], rest.find('~').map_or(rest, |end| &rest[..end]))
        }
        _ => (id, ""),
    }
}

fn lookup_id(id: &str) -> String {
    if id.starts_with(|c: char| c.is_ascii_digit()) {
        split_name(&text!("{DOM_ID_PREFIX}{id}")).0.into()
    } else {
        split_name(id).0.into()
    }
}

#[derive(Default)]
pub struct ClassDb {
    pub direction: String,
    pub classes: Vec<ClassNode>,
    class_at: HashMap<String, usize>,
    pub relations: Vec<ClassRelation>,
    pub notes: Vec<ClassNote>,
    pub namespaces: Vec<NamespaceNode>,
    namespace_at: HashMap<String, usize>,
    pub interfaces: Vec<ClassInterface>,
    pub style_classes: HashMap<String, Vec<String>>,
    pub title: Option<String>,
    pub acc_title: Option<String>,
    pub acc_descr: Option<String>,
    namespace_stack: Vec<String>,
    with_css_class: HashMap<String, (Vec<usize>, HashSet<usize>)>,
}

impl ClassDb {
    pub fn namespace(&self, id: &str) -> Option<&NamespaceNode> {
        self.namespace_at.get(id).map(|&i| &self.namespaces[i])
    }

    pub fn add_class(&mut self, id: &str) -> usize {
        let (name, kind) = split_name(id);
        if let Some(&at) = self.class_at.get(name) {
            return at;
        }
        let at = self.classes.len();
        self.classes.push(ClassNode {
            id: name.into(),
            kind: kind.into(),
            label: name.into(),
            css_classes: "default".into(),
            methods: Vec::new(),
            members: Vec::new(),
            annotations: Vec::new(),
            styles: Vec::new(),
            parent: None,
            link: None,
            link_target: None,
            tooltip: None,
        });
        self.class_at.insert(name.into(), at);
        self.tag(at, "default");
        at
    }

    fn tag(&mut self, node: usize, css_class: &str) {
        let (list, set) = self.with_css_class.entry(css_class.into()).or_default();
        if set.insert(node) {
            list.push(node);
        }
    }

    pub fn set_class_label(&mut self, id: &str, label: &str) {
        let at = self.add_class(id);
        self.classes[at].label = label.into();
    }

    pub fn add_relation(&mut self, mut relation: ClassRelation) {
        let (type1, type2) = (relation.type1, relation.type2);
        if type1 == Some(End::Lollipop) && type2.is_none() {
            self.add_class(&relation.id2);
            relation.id1 = self.add_interface(&relation.id1, &relation.id2);
        } else if type2 == Some(End::Lollipop) && type1.is_none() {
            self.add_class(&relation.id1);
            relation.id2 = self.add_interface(&relation.id2, &relation.id1);
        } else {
            self.add_class(&relation.id1);
            self.add_class(&relation.id2);
        }
        relation.id1 = split_name(&relation.id1).0.into();
        relation.id2 = split_name(&relation.id2).0.into();
        relation.title1 = js::trim(&relation.title1).into();
        relation.title2 = js::trim(&relation.title2).into();
        self.relations.push(relation);
    }

    fn add_interface(&mut self, label: &str, class_id: &str) -> String {
        let id = text!("interface{}", self.interfaces.len());
        self.interfaces.push(ClassInterface { id: id.clone(), label: label.into(), class_id: class_id.into() });
        id
    }

    pub fn add_annotation(&mut self, class_name: &str, annotation: &str) {
        let at = self.add_class(class_name);
        self.classes[at].annotations.push(annotation.into());
    }

    pub fn add_member(&mut self, class_name: &str, member: &str) {
        let at = self.add_class(class_name);
        let node = &mut self.classes[at];
        let text = js::trim(member);
        if text.starts_with("<<") && text.ends_with(">>") {
            node.annotations.push(text[2..text.len() - 2].into());
        } else if text.find(')').is_some_and(|at| at > 0) {
            let parsed = ClassMember::new(text, Kind::Method);
            if parsed.kind == Kind::Method { node.methods.push(parsed) } else { node.members.push(parsed) }
        } else if !text.is_empty() {
            node.members.push(ClassMember::new(text, Kind::Attribute));
        }
    }

    pub fn add_members(&mut self, class_name: &str, mut members: Vec<&str>) {
        members.reverse();
        for member in members {
            self.add_member(class_name, member);
        }
    }

    pub fn add_note(&mut self, text: &str, class_name: Option<String>) -> usize {
        let index = self.notes.len();
        self.notes.push(ClassNote { id: text!("note{index}"), class: class_name, text: text.into(), index, parent: None });
        index
    }

    pub fn set_css_class(&mut self, ids: &str, class_name: &str) {
        for id in ids.split(',') {
            let Some(&at) = self.class_at.get(&lookup_id(id)) else { continue };
            let node = &mut self.classes[at];
            node.css_classes += " ";
            node.css_classes += class_name;
            for word in class_name.split(' ') {
                self.tag(at, word);
            }
        }
    }

    pub fn define_class(&mut self, ids: &[&str], style: &[String]) {
        for &id in ids {
            let styles = self.style_classes.entry(id.into()).or_default();
            styles.extend(style.iter().cloned());
            // Mermaid tests `cssClasses.includes(id)`, which also matches part of a longer name
            // (a classDef named `def` styles every class, through `default`). Whole names are compared here.
            let Some((tagged, _)) = self.with_css_class.get(id) else { continue };
            for &node in tagged {
                for s in style {
                    self.classes[node].styles.extend(s.split(',').map(String::from));
                }
            }
        }
    }

    pub fn set_tooltip(&mut self, ids: &str, tooltip: Option<&str>) {
        let Some(tooltip) = tooltip else { return };
        for id in ids.split(',') {
            if let Some(&at) = self.class_at.get(split_name(id).0) {
                self.classes[at].tooltip = Some(tooltip.into());
            }
        }
    }

    pub fn set_link(&mut self, ids: &str, link: &str, target: Option<&str>) {
        // Entity codes are resolved first, so that what is checked is what a browser would follow.
        let url = js::trim(&decode_entities(link)).to_string();
        for id in ids.split(',') {
            if let Some(&at) = self.class_at.get(&lookup_id(id)) {
                let node = &mut self.classes[at];
                node.link = (!url.is_empty()).then(|| sanitize_url(&url));
                node.link_target = Some(target.unwrap_or("_blank").into());
            }
        }
        self.set_css_class(ids, "clickable");
    }

    // Callbacks are never executed; the class is only marked clickable, as in Mermaid's strict mode.
    pub fn set_click_event(&mut self, ids: &str) {
        self.set_css_class(ids, "clickable");
    }

    pub fn set_acc_title(&mut self, text: &str) {
        self.acc_title = Some(js::trim_start(text).into());
    }

    pub fn set_acc_description(&mut self, text: &str) {
        self.acc_descr = Some(regex!(format!(r"\n[{}]+", js::SPACE)).replace_all(text, "\n").into_owned());
    }

    pub fn add_namespace(&mut self, id: &str, label: Option<&str>) -> String {
        let prefix = self.namespace_stack.last().cloned().unwrap_or_default();
        let qualified = if prefix.is_empty() { id.to_string() } else { text!("{prefix}.{id}") };
        self.namespace_stack.push(qualified.clone());
        let label = label.filter(|label| !label.is_empty());

        if let Some(&at) = self.namespace_at.get(&qualified) {
            let existing = &mut self.namespaces[at];
            existing.explicit = true;
            if let Some(label) = label {
                existing.label = label.into();
            }
            return qualified;
        }

        // The enclosing namespace and its ancestors exist already, so only the parts of `id` are walked.
        let mut parent_id = (!prefix.is_empty()).then_some(prefix.clone());
        let mut from = if prefix.is_empty() { 0 } else { prefix.len() + 1 };
        loop {
            let dot = js::index_of(&qualified, ".", from);
            let current = &qualified[..dot.unwrap_or(qualified.len())];
            match self.namespace_at.get(current) {
                None => {
                    let part = &qualified[from..dot.unwrap_or(qualified.len())];
                    self.namespace_at.insert(current.into(), self.namespaces.len());
                    self.namespaces.push(NamespaceNode {
                        id: current.into(),
                        label: label.filter(|_| dot.is_none()).unwrap_or(part).into(),
                        parent: parent_id.clone(),
                        explicit: dot.is_none(),
                    });
                }
                Some(&at) => {
                    let node = &mut self.namespaces[at];
                    if dot.is_none() {
                        node.explicit = true;
                    }
                    if parent_id.as_ref().is_some_and(|p| self.namespace_at.contains_key(p)) && node.parent.is_none() {
                        node.parent = parent_id.clone();
                    }
                }
            }
            let Some(dot) = dot else { return qualified };
            parent_id = Some(current.into());
            from = dot + 1;
        }
    }

    pub fn pop_namespace(&mut self) {
        self.namespace_stack.pop();
    }

    pub fn add_classes_to_namespace(&mut self, id: &str, class_names: &[String], notes: &[usize]) {
        if !self.namespace_at.contains_key(id) {
            return;
        }
        for name in class_names {
            if let Some(&at) = self.class_at.get(split_name(name).0) {
                self.classes[at].parent = Some(id.into());
            }
        }
        for &note in notes {
            if let Some(note) = self.notes.get_mut(note) {
                note.parent = Some(id.into());
            }
        }
    }

    pub fn set_css_style(&mut self, id: &str, styles: &[String]) {
        let Some(&at) = self.class_at.get(id) else { return };
        for s in styles {
            self.classes[at].styles.extend(s.split(',').map(String::from));
        }
    }
}
