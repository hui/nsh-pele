use super::json::Json;
use super::{ActorType, Animation, Arrow, BoundaryType, Relationship, RelationshipType, Shape, Text, Usecase};
use crate::js;

pub struct JsonRow {
    // Blank on the second and later values of an array.
    pub key: String,
    pub value: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NodeShape {
    Actor(ActorType),
    Ellipse,
    Business,
    Rect,
    Note,
    JsonTable,
    Boundary(BoundaryType),
}

pub struct GraphNode<'a> {
    pub id: &'a str,
    pub label: Text,
    pub shape: NodeShape,
    pub padding: f64,
    pub css_classes: String,
    pub css_styles: &'a [String],
    pub compiled: Vec<String>,
    pub business: bool,
    pub icon: Option<&'a str>,
    pub stereotype: Option<&'a str>,
    pub parent_id: Option<&'a str>,
    pub json_rows: Option<Vec<JsonRow>>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EdgeType {
    Relationship(RelationshipType),
    Note,
}

impl EdgeType {
    pub fn name(self) -> &'static str {
        match self {
            EdgeType::Relationship(kind) => kind.name(),
            EdgeType::Note => "note",
        }
    }

    pub fn semantic(self) -> bool {
        matches!(self, EdgeType::Relationship(RelationshipType::Include | RelationshipType::Extend))
    }
}

pub struct GraphEdge<'a> {
    pub id: String,
    pub start: &'a str,
    pub end: &'a str,
    pub kind: EdgeType,
    pub dotted: bool,
    pub arrow_start: &'static str,
    pub arrow_end: &'static str,
    pub label: Option<Text>,
    pub classes: String,
    pub style: &'a [String],
    pub compiled: Vec<String>,
    pub animate: bool,
    pub minlen: i32,
    // The dotted line from a note to what it is about.
    pub internal: bool,
}

pub struct UsecaseGraph<'a> {
    pub nodes: Vec<GraphNode<'a>>,
    pub edges: Vec<GraphEdge<'a>>,
}

// Start and end markers for each arrow type.
fn arrow_markers(arrow: Arrow) -> (&'static str, &'static str) {
    match arrow {
        Arrow::Solid => ("none", "arrow_point"),
        Arrow::Back => ("arrow_point", "none"),
        Arrow::Line => ("none", "none"),
        Arrow::Circle => ("none", "arrow_circle"),
        Arrow::Cross => ("none", "arrow_cross"),
        Arrow::CircleReversed => ("arrow_circle", "none"),
        Arrow::CrossReversed => ("arrow_cross", "none"),
    }
}

fn markers(relationship: &Relationship) -> (&'static str, &'static str) {
    match relationship.kind {
        RelationshipType::Generalization => ("none", "extension"),
        RelationshipType::Association => arrow_markers(relationship.arrow),
        _ => arrow_markers(Arrow::Solid),
    }
}

fn scalar(value: &Json) -> String {
    match value {
        Json::String(s) => s.clone(),
        Json::Null => "null".into(),
        Json::Bool(b) => b.to_string(),
        Json::Number(n) => js::string(*n),
        Json::Array(_) | Json::Object(_) => String::new(),
    }
}

// One row for each leaf of a JSON object, depth first in the order the keys were written.
// Nesting is kept on a stack of its own, so depth is limited by memory and not by the call stack.
pub fn flatten_json_rows(value: &Json) -> Vec<JsonRow> {
    let mut rows = Vec::new();
    let mut stack: Vec<(&Json, String)> = vec![(value, String::new())];
    while let Some((current, path)) = stack.pop() {
        let mut children: Vec<(&Json, String)> = Vec::new();
        match current {
            Json::Array(items) => {
                if items.is_empty() {
                    rows.push(JsonRow { key: path, value: "[]".into() });
                } else if items.iter().all(|item| !matches!(item, Json::Array(_) | Json::Object(_))) {
                    for (i, item) in items.iter().enumerate() {
                        rows.push(JsonRow { key: if i == 0 { path.clone() } else { String::new() }, value: scalar(item) });
                    }
                } else {
                    children.extend(items.iter().enumerate().map(|(i, item)| (item, text!("{path}[{i}]"))));
                }
            }
            Json::Object(entries) => {
                if entries.is_empty() {
                    rows.push(JsonRow { key: path.clone(), value: "{}".into() });
                }
                for (key, item) in entries {
                    children.push((item, if path.is_empty() { key.clone() } else { text!("{path}.{key}") }));
                }
            }
            _ => rows.push(JsonRow { key: path, value: scalar(current) }),
        }
        stack.extend(children.into_iter().rev());
    }
    rows
}

fn class_list(names: &[&str]) -> String {
    names.iter().filter(|name| !name.is_empty()).copied().collect::<Vec<_>>().join(" ")
}

// Resolves a parsed use case diagram into what is drawn: every actor, use case, note, JSON table
// and boundary as a node with its class styles, and every relationship and note connector as an
// edge with its markers. Ports getData from Mermaid's use case DB.
pub fn build_usecase_graph(model: &Usecase) -> UsecaseGraph<'_> {
    let mut nodes = Vec::new();
    let mut edges = Vec::new();

    // A later class wins a property but keeps the place the property first took.
    let compiled = |class_names: &[String]| -> Vec<String> {
        let mut out: Vec<(String, String)> = Vec::new();
        for name in std::iter::once("default").chain(class_names.iter().map(String::as_str)) {
            let Some(definition) = model.class_defs.get(name) else { continue };
            for raw in definition {
                let style = js::trim(raw);
                let property = js::trim(style.find(':').map_or(style, |colon| &style[..colon]));
                if property.is_empty() {
                    continue;
                }
                match out.iter_mut().find(|(p, _)| p == property) {
                    Some(slot) => slot.1 = style.into(),
                    None => out.push((property.into(), style.into())),
                }
            }
        }
        out.into_iter().map(|(_, style)| style).collect()
    };
    let joined = |base: &[&str], extra: &[String]| {
        let mut names: Vec<&str> = base.to_vec();
        names.extend(extra.iter().map(String::as_str));
        class_list(&names)
    };

    for actor in &model.actors {
        let kind = text!("usecase-actor-{}", actor.kind.name());
        nodes.push(GraphNode {
            id: &actor.id,
            label: actor.label.clone(),
            shape: NodeShape::Actor(actor.kind),
            padding: 10.0,
            css_classes: joined(&["default", "usecase-actor", &kind, if actor.business { "usecase-business" } else { "" }], &actor.classes),
            css_styles: &actor.styles,
            compiled: compiled(&actor.classes),
            business: actor.business,
            icon: actor.icon.as_deref().filter(|icon| !icon.is_empty()),
            stereotype: actor.stereotype.as_deref().filter(|s| !s.is_empty()),
            parent_id: actor.parent_id.as_deref().filter(|p| !p.is_empty()),
            json_rows: None,
        });
    }
    for use_case in &model.use_cases {
        let ellipse = use_case.shape == Shape::Ellipse;
        let shape_class = if ellipse { "usecase-ellipse" } else { "usecase-rect" };
        nodes.push(GraphNode {
            id: &use_case.id,
            label: use_case.label.clone(),
            shape: if !ellipse {
                NodeShape::Rect
            } else if use_case.business {
                NodeShape::Business
            } else {
                NodeShape::Ellipse
            },
            padding: if ellipse { 20.0 } else { 10.0 },
            css_classes: joined(
                &["default", "usecase-element", shape_class, if use_case.business { "usecase-business" } else { "" }],
                &use_case.classes,
            ),
            css_styles: &use_case.styles,
            compiled: compiled(&use_case.classes),
            business: use_case.business,
            icon: None,
            stereotype: use_case.stereotype.as_deref().filter(|s| !s.is_empty()),
            parent_id: use_case.parent_id.as_deref().filter(|p| !p.is_empty()),
            json_rows: None,
        });
    }
    for note in &model.notes {
        nodes.push(GraphNode {
            id: &note.id,
            label: note.label.clone(),
            shape: NodeShape::Note,
            padding: 10.0,
            css_classes: "default usecase-note".into(),
            css_styles: &[],
            compiled: compiled(&[]),
            business: false,
            icon: None,
            stereotype: None,
            parent_id: None,
            json_rows: None,
        });
    }
    for json in &model.json_nodes {
        nodes.push(GraphNode {
            id: &json.id,
            label: Text { text: json.id.clone(), markdown: false },
            shape: NodeShape::JsonTable,
            padding: 10.0,
            css_classes: joined(&["default", "usecase-json-table"], &json.classes),
            css_styles: &json.styles,
            compiled: compiled(&json.classes),
            business: false,
            icon: None,
            stereotype: None,
            parent_id: None,
            json_rows: Some(flatten_json_rows(&json.value)),
        });
    }
    for boundary in &model.boundaries {
        let kind = match boundary.kind {
            BoundaryType::Rect => "system-boundary-rect",
            BoundaryType::Package => "system-boundary-package",
        };
        nodes.push(GraphNode {
            id: &boundary.id,
            label: boundary.label.clone(),
            shape: NodeShape::Boundary(boundary.kind),
            padding: 20.0,
            css_classes: joined(&["default", "system-boundary", kind], &boundary.classes),
            css_styles: &boundary.styles,
            compiled: compiled(&boundary.classes),
            business: false,
            icon: None,
            stereotype: None,
            parent_id: None,
            json_rows: None,
        });
    }

    for relationship in &model.relationships {
        let kind = EdgeType::Relationship(relationship.kind);
        let (arrow_start, arrow_end) = markers(relationship);
        let animated = relationship.animate || relationship.animation.is_some();
        let animation = match relationship.animation {
            Some(Animation::Slow) => "edge-animation-slow",
            _ => "edge-animation-fast",
        };
        let type_class = text!("relationship-{}", relationship.kind.name());
        let mut names = vec!["default", "relationship", type_class.as_str()];
        names.extend(relationship.classes.iter().map(String::as_str));
        if animated {
            names.push(animation);
        }
        // Include and extend are labelled with their kind, whatever label the relationship carries.
        let label = if kind.semantic() {
            Some(Text { text: relationship.kind.name().into(), markdown: false })
        } else if relationship.kind == RelationshipType::Association {
            relationship.label.clone().filter(|label| !label.text.is_empty())
        } else {
            None
        };
        edges.push(GraphEdge {
            id: relationship.id.clone(),
            start: &relationship.source,
            end: &relationship.target,
            kind,
            dotted: kind.semantic(),
            arrow_start,
            arrow_end,
            label,
            classes: class_list(&names),
            style: &relationship.styles,
            compiled: compiled(&relationship.classes),
            animate: relationship.animate,
            minlen: relationship.minlen,
            internal: false,
        });
    }
    for note in &model.notes {
        edges.push(GraphEdge {
            id: text!("{}-edge", note.id),
            start: &note.id,
            end: &note.target,
            kind: EdgeType::Note,
            dotted: true,
            arrow_start: "none",
            arrow_end: "none",
            label: None,
            classes: "default relationship relationship-note".into(),
            style: &[],
            compiled: compiled(&[]),
            animate: false,
            minlen: 1,
            internal: true,
        });
    }
    UsecaseGraph { nodes, edges }
}
