use super::graph::{Known, build_state_graph};
use super::{Link, StateDiagram, StateStmt, StateType, Stmt};
use crate::error::Result;
use crate::js;
use crate::svg::root::Accessible;
use crate::util::hash::HashMap;

// Mermaid's StateDB in its version 2 form, which is what Mermaid uses for both `stateDiagram`
// and `stateDiagram-v2`. The legacy version, which numbers `[*]` states, is not ported.
#[derive(Default)]
pub struct Db {
    divider_count: usize,
    acc: Accessible,
    states: HashMap<String, Known>,
    classes: HashMap<String, Vec<String>>,
    links: HashMap<String, Link>,
}

impl Db {
    pub fn divider_id(&mut self) -> String {
        self.divider_count += 1;
        text!("divider-id-{}", self.divider_count)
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

    // Turns a document split by `--` into one region per part.
    fn regions(&mut self, doc: &mut Vec<Stmt>) {
        let is_divider = |item: &Stmt| matches!(item, Stmt::State(s) if s.kind == Some(StateType::Divider) && s.doc.is_none());
        if !doc.iter().any(is_divider) {
            return;
        }
        let mut regions = Vec::new();
        let mut current = Vec::new();
        for item in std::mem::take(doc) {
            match item {
                Stmt::State(mut divider) if divider.kind == Some(StateType::Divider) && divider.doc.is_none() => {
                    divider.doc = Some(std::mem::take(&mut current));
                    regions.push(Stmt::State(divider));
                }
                item => current.push(item),
            }
        }
        // Mermaid names the region after the last divider with a random id; here it continues the
        // divider numbering. Mermaid also leaves a document that ends with a divider ungrouped and
        // then fails to draw it; here the regions before that divider are kept.
        if !current.is_empty() {
            let mut last = StateStmt::new(self.divider_id(), Some(StateType::Divider));
            last.doc = Some(current);
            regions.push(Stmt::State(last));
        }
        *doc = regions;
    }

    // Mermaid's docTranslator: gives each `[*]` an id scoped to its parent, and turns a document
    // split by `--` into one region per part.
    fn translate(&mut self, root: &mut Vec<Stmt>) {
        fn rename(state: &mut StateStmt, parent: &str, first: bool) {
            if state.id == "[*]" {
                state.id = text!("{parent}{}", if first { "_start" } else { "_end" });
                state.start = Some(first);
            } else {
                state.id = js::trim(&state.id).into();
            }
        }
        self.regions(root);
        let mut pending: Vec<(String, std::slice::IterMut<Stmt>)> = vec![("root".into(), root.iter_mut())];
        while let Some((parent, items)) = pending.last_mut() {
            let Some(item) = items.next() else {
                pending.pop();
                continue;
            };
            let parent = parent.clone();
            match item {
                Stmt::Relation { state1, state2, .. } => {
                    rename(state1, &parent, true);
                    rename(state2, &parent, false);
                }
                Stmt::State(state) => {
                    rename(state, &parent, true);
                    if let Some(doc) = &mut state.doc {
                        self.regions(doc);
                        pending.push((state.id.clone(), doc.iter_mut()));
                    }
                }
                _ => {}
            }
        }
    }

    fn ensure(&mut self, id: &str) {
        let id = js::trim(id);
        if !self.states.contains_key(id) {
            self.states.insert(id.into(), Known::default());
        }
    }

    // The states a comma-separated list of ids names, created where they do not exist yet. As in
    // Mermaid, an id is looked up as written and trimmed only when it has to be created.
    fn named(&mut self, ids: &str) -> Vec<String> {
        let mut out = Vec::new();
        for id in ids.split(',') {
            if self.states.contains_key(id) {
                out.push(id.to_string());
            } else {
                self.ensure(id);
                out.push(js::trim(id).to_string());
            }
        }
        out
    }

    fn set_css_class(&mut self, ids: &str, name: &str) {
        for id in self.named(ids) {
            if let Some(state) = self.states.get_mut(&id) {
                state.classes.push(name.into());
            }
        }
    }

    fn add_style_class(&mut self, id: &str, attributes: &str) {
        let found = self.classes.entry(id.into()).or_default();
        if attributes.is_empty() {
            return;
        }
        for attrib in attributes.split(',') {
            found.push(js::trim(&attrib.replacen(';', "", 1)).into());
        }
    }

    // Only the root document's statements become states and classes here; the statements inside
    // composites are read when the graph is built.
    fn extract(&mut self, doc: &[Stmt]) {
        for item in doc {
            match item {
                Stmt::State(state) => self.ensure(&state.id),
                Stmt::Relation { state1, state2, .. } => {
                    for state in [state1, state2] {
                        self.ensure(&state.id);
                        let id = js::trim(&state.id).to_string();
                        for name in &state.classes {
                            self.set_css_class(&id, js::trim(name));
                        }
                    }
                }
                Stmt::ClassDef { id, classes } => self.add_style_class(js::trim(id), classes),
                Stmt::Style { id, style_class } => {
                    let styles: Vec<String> = style_class.split(',').map(|s| js::trim(&s.replace(';', "")).to_string()).collect();
                    for id in self.named(js::trim(id)) {
                        if let Some(state) = self.states.get_mut(&id) {
                            state.styles = styles.clone();
                        }
                    }
                }
                Stmt::ApplyClass { id, style_class } => self.set_css_class(js::trim(id), style_class),
                Stmt::Click { id, url, tooltip } => {
                    self.links.insert(id.clone(), Link { url: url.clone(), tooltip: tooltip.clone() });
                }
                Stmt::Text | Stmt::Dir(_) => {}
            }
        }
    }

    pub fn finish(mut self, mut doc: Vec<Stmt>, title: Option<String>) -> Result<StateDiagram> {
        self.translate(&mut doc);
        self.extract(&doc);
        let graph = build_state_graph(&doc, &self.states, &self.classes)?;
        // The direction the root document is laid out in: its last `direction` statement.
        let mut direction = "TB";
        for item in &doc {
            if let Stmt::Dir(value) = item {
                direction = value;
            }
        }
        Ok(StateDiagram { direction, graph, links: self.links, title, acc: self.acc })
    }
}
