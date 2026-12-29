use super::{Descr, StateStmt, StateType, Stmt};
use crate::error::{PeleError, Result};
use crate::js;
use crate::util::hash::HashMap;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Shape {
    Rect,
    RectWithTitle,
    StateStart,
    StateEnd,
    Choice,
    Fork,
    Join,
    Divider,
    RoundedWithTitle,
    Note,
    NoteGroup,
}

#[derive(Debug, Clone)]
pub struct StateNode {
    pub id: String,
    pub shape: Option<Shape>,
    pub label: String,
    pub description: Vec<String>,
    pub css_classes: String,
    pub compiled: Vec<String>,
    pub css_styles: Vec<String>,
    pub is_group: bool,
    pub parent: Option<String>,
    // The direction inside a composite: its last `direction` statement, or TB.
    pub dir: Option<&'static str>,
    pub note_for: Option<String>,
}

// Labels are markdown throughout, as in Mermaid.
#[derive(Debug, Clone)]
pub struct StateEdge {
    pub id: String,
    pub start: String,
    pub end: String,
    pub label: String,
    pub dashed: bool,
}

#[derive(Debug, Default)]
pub struct StateGraph {
    pub nodes: Vec<StateNode>,
    pub edges: Vec<StateEdge>,
}

/// What the root document's statements say about a state.
#[derive(Debug, Default)]
pub struct Known {
    pub classes: Vec<String>,
    pub styles: Vec<String>,
}

struct Draft {
    shape: Option<Shape>,
    description: Descr,
    css_classes: String,
    css_styles: Vec<String>,
    group: bool,
    dir: Option<&'static str>,
}

fn direction(doc: &[Stmt]) -> &'static str {
    let mut dir = "TB";
    for item in doc {
        if let Stmt::Dir(value) = item {
            dir = value;
        }
    }
    dir
}

fn flat(descr: &Descr) -> Vec<String> {
    match descr {
        Descr::One(text) => vec![text.clone()],
        Descr::Many(list) => list.clone(),
    }
}

struct Builder<'a> {
    states: &'a HashMap<String, Known>,
    classes: &'a HashMap<String, Vec<String>>,
    nodes: Vec<StateNode>,
    edges: Vec<StateEdge>,
    by_id: HashMap<String, usize>,
    drafts: HashMap<String, Draft>,
    counter: usize,
}

impl Builder<'_> {
    fn insert(&mut self, mut node: StateNode) {
        // The two literal ids are what DOMPurify leaves of `<<fork>>` and `<<choice>>` in Mermaid; kept for parity.
        if node.id.is_empty() || node.id == "</join></fork>" || node.id == "</choice>" {
            return;
        }
        if !node.css_classes.is_empty() {
            // One copy, however many classes: a state named in a class statement many times has a long list.
            for name in node.css_classes.split(' ') {
                if let Some(styles) = self.classes.get(name) {
                    node.compiled.extend(styles.iter().cloned());
                }
            }
        }
        match self.by_id.get(&node.id) {
            Some(&at) => {
                let existing = &mut self.nodes[at];
                node.parent = node.parent.or(existing.parent.take());
                node.note_for = node.note_for.or(existing.note_for.take());
                *existing = node;
            }
            None => {
                self.by_id.insert(node.id.clone(), self.nodes.len());
                self.nodes.push(node);
            }
        }
    }

    fn visit(&mut self, parent: Option<&StateStmt>, item: &StateStmt, alt: bool) {
        let id = item.id.as_str();
        if id == "root" {
            return;
        }
        let known = self.states.get(id);
        let class_str = known.map_or(String::new(), |known| known.classes.join(" "));
        let styles = known.map_or(Vec::new(), |known| known.styles.clone());

        let draft = self.drafts.entry(id.to_string()).or_insert_with(|| {
            let mut shape = Some(Shape::Rect);
            match item.start {
                Some(true) => shape = Some(Shape::StateStart),
                Some(false) => shape = Some(Shape::StateEnd),
                None => {}
            }
            if item.kind != Some(StateType::Default) {
                shape = item.kind.map(|kind| match kind {
                    StateType::Fork => Shape::Fork,
                    StateType::Join => Shape::Join,
                    StateType::Choice => Shape::Choice,
                    _ => Shape::Divider,
                });
            }
            Draft {
                shape,
                description: Descr::One(id.to_string()),
                css_classes: text!("{class_str} statediagram-state"),
                css_styles: styles.clone(),
                group: false,
                dir: None,
            }
        });

        if let Some(described) = &item.description {
            match &mut draft.description {
                Descr::Many(list) => {
                    draft.shape = Some(Shape::RectWithTitle);
                    list.extend(flat(described));
                }
                Descr::One(text) if !text.is_empty() => {
                    draft.shape = Some(Shape::RectWithTitle);
                    let mut list = if text == id { Vec::new() } else { vec![text.clone()] };
                    list.extend(flat(described));
                    draft.description = Descr::Many(list);
                }
                Descr::One(_) => {
                    draft.shape = Some(Shape::Rect);
                    draft.description = described.clone();
                }
            }
        }
        let length = match &draft.description {
            Descr::One(text) => js::len16(text),
            Descr::Many(list) => list.len(),
        };
        if length == 1 && draft.shape == Some(Shape::RectWithTitle) {
            draft.shape = Some(if draft.group { Shape::RoundedWithTitle } else { Shape::Rect });
        }

        if let Some(doc) = item.doc.as_ref().filter(|_| !draft.group) {
            draft.group = true;
            draft.dir = Some(direction(doc));
            draft.shape = Some(if item.kind == Some(StateType::Divider) { Shape::Divider } else { Shape::RoundedWithTitle });
            draft.css_classes = text!("{} statediagram-cluster {}", draft.css_classes, if alt { "statediagram-cluster-alt" } else { "" });
        }

        let (label, description) = match &draft.description {
            Descr::Many(list) => (list.first().cloned().unwrap_or_default(), list.iter().skip(1).cloned().collect()),
            Descr::One(text) => (text.clone(), Vec::new()),
        };
        let css_classes = draft.css_classes.clone();
        let node = StateNode {
            id: id.to_string(),
            shape: draft.shape,
            label: if draft.shape == Some(Shape::Divider) { String::new() } else { label },
            description,
            css_classes: css_classes.clone(),
            compiled: Vec::new(),
            css_styles: draft.css_styles.clone(),
            is_group: draft.group,
            parent: parent.filter(|parent| parent.id != "root").map(|parent| parent.id.clone()),
            dir: draft.dir,
            note_for: None,
        };

        let Some(note) = &item.note else {
            self.insert(node);
            return;
        };
        // Mermaid puts each note in a group of its own, named after the state. Pele keeps that
        // group in the model and lays the note out beside its state instead.
        let aside = |aside_id: String, shape: Shape, css_classes: String, is_group: bool| StateNode {
            id: aside_id,
            shape: Some(shape),
            label: note.text.clone(),
            description: Vec::new(),
            css_classes,
            compiled: Vec::new(),
            css_styles: Vec::new(),
            is_group,
            parent: None,
            dir: None,
            note_for: None,
        };
        let mut note_node = aside(text!("{id}----note-{}", self.counter), Shape::Note, "statediagram-note".into(), false);
        self.counter += 1;
        let group_id = text!("{id}----parent");
        note_node.parent = Some(group_id.clone());
        note_node.note_for = Some(id.to_string());
        let note_id = note_node.id.clone();
        self.insert(aside(group_id, Shape::NoteGroup, css_classes, true));
        self.insert(note_node);
        self.insert(node);
        let (from, to) = if note.position == "left of" { (note_id, id.to_string()) } else { (id.to_string(), note_id) };
        self.edges.push(StateEdge { id: text!("{from}-{to}"), start: from, end: to, label: String::new(), dashed: true });
    }
}

// Mermaid's dataFetcher: walks the documents and resolves them into the nodes and edges that are drawn.
pub fn build_state_graph(root: &[Stmt], states: &HashMap<String, Known>, classes: &HashMap<String, Vec<String>>) -> Result<StateGraph> {
    let mut b = Builder {
        states,
        classes,
        nodes: Vec::new(),
        edges: Vec::new(),
        by_id: HashMap::default(),
        drafts: HashMap::default(),
        counter: 0,
    };
    let mut stack: Vec<(Option<&StateStmt>, std::slice::Iter<Stmt>, bool)> = vec![(None, root.iter(), true)];
    while let Some((parent, items, alt)) = stack.last_mut() {
        let (parent, alt) = (*parent, *alt);
        let Some(item) = items.next() else {
            stack.pop();
            continue;
        };
        match item {
            Stmt::State(state) => {
                b.visit(parent, state, alt);
                if let Some(doc) = &state.doc {
                    stack.push((Some(state), doc.iter(), !alt));
                }
            }
            Stmt::Relation { state1, state2, description } => {
                b.visit(parent, state1, alt);
                b.visit(parent, state2, alt);
                b.edges.push(StateEdge {
                    id: text!("edge{}", b.counter),
                    start: state1.id.clone(),
                    end: state2.id.clone(),
                    label: description.clone().unwrap_or_default(),
                    dashed: false,
                });
                b.counter += 1;
            }
            _ => {}
        }
    }

    if let Some(node) = b.nodes.iter().find(|node| node.is_group && !node.description.is_empty()) {
        return Err(PeleError::semantic(text!(
            "Group nodes can only have label. Remove the additional description for node [{}]",
            node.id
        )));
    }
    Ok(StateGraph { nodes: b.nodes, edges: b.edges })
}
