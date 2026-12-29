use super::json::Json;
use super::lexer::{line_column, location_text, usecase_error};
use super::{
    Actor, ActorType, Animation, Arrow, BoundaryType, JsonNode, Relationship, RelationshipType, Shape, SystemBoundary, Text, UseCase,
    Usecase, UsecaseNote,
};
use crate::error::{ErrorCode, PeleError, Result};
use crate::js;
use crate::regex;
use crate::svg::root::Accessible;
use crate::util::hash::HashMap;

// Start and end offsets in the source, end exclusive.
pub type Span = (usize, usize);

#[derive(Debug, Clone)]
pub struct DraftLabel {
    pub text: String,
    pub markdown: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Value {
    Str(String),
    Bool(bool),
}

// keySpan is also where an error about the property points.
#[derive(Debug, Clone)]
pub struct DraftProperty {
    pub key: String,
    pub value: Value,
    pub key_span: Span,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Actor,
    Usecase,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SymbolKind {
    Actor,
    Usecase,
    Boundary,
    Json,
    Edge,
}

impl SymbolKind {
    fn name(self) -> &'static str {
        match self {
            SymbolKind::Actor => "actor",
            SymbolKind::Usecase => "usecase",
            SymbolKind::Boundary => "boundary",
            SymbolKind::Json => "json",
            SymbolKind::Edge => "edge",
        }
    }
}

impl From<Kind> for SymbolKind {
    fn from(kind: Kind) -> Self {
        match kind {
            Kind::Actor => SymbolKind::Actor,
            Kind::Usecase => SymbolKind::Usecase,
        }
    }
}

// What every mention of an id carries: where it is, and whether the id was made from a label.
#[derive(Debug, Clone)]
pub struct Named {
    pub id: String,
    pub label: DraftLabel,
    pub span: Span,
    pub generated: bool,
}

pub struct DraftElement {
    pub named: Named,
    pub kind: Kind,
    /// The index of the boundary it is declared in.
    pub parent: Option<usize>,
    pub shape: Option<Shape>,
    pub metadata: Option<Vec<DraftProperty>>,
    pub stereotype: Option<String>,
    pub classes: Vec<String>,
}

pub struct DraftBoundary {
    pub named: Named,
    pub classes: Vec<String>,
}

pub struct DraftJson {
    pub id: String,
    pub value: Json,
    pub span: Span,
    pub classes: Vec<String>,
}

pub struct DraftEndpoint {
    pub named: Named,
    // Whether this mention declares the element, and whether it carries a `:::` suffix.
    pub declares: bool,
    pub classed: bool,
}

pub struct DraftRelationship {
    pub source: DraftEndpoint,
    pub target: DraftEndpoint,
    pub span: Span,
    pub id: Option<(String, Span)>,
    pub kind: RelationshipType,
    pub arrow: Arrow,
    pub label: Option<DraftLabel>,
    pub minlen: i32,
}

pub struct DraftNote {
    pub target: String,
    pub span: Span,
    pub label: DraftLabel,
}

pub struct DraftMetadata {
    pub target: String,
    pub span: Span,
    pub properties: Vec<DraftProperty>,
}

pub struct DraftClasses {
    pub targets: Vec<(String, Span)>,
    pub classes: Vec<String>,
}

pub struct DraftStyle {
    pub target: String,
    pub span: Span,
    pub styles: Vec<String>,
}

pub struct DraftClassDef {
    pub ids: Vec<String>,
    pub styles: Vec<String>,
}

// Everything the parser read, in source order, before any of it is resolved.
#[derive(Default)]
pub struct Drafts {
    pub elements: Vec<DraftElement>,
    pub boundaries: Vec<DraftBoundary>,
    pub jsons: Vec<DraftJson>,
    pub relationships: Vec<DraftRelationship>,
    pub notes: Vec<DraftNote>,
    pub metadata: Vec<DraftMetadata>,
    pub classes: Vec<DraftClasses>,
    pub styles: Vec<DraftStyle>,
    pub class_defs: Vec<DraftClassDef>,
    pub direction: Option<String>,
    pub acc_title: String,
    pub acc_description: String,
}

struct Origin {
    kind: SymbolKind,
    span: Span,
    generated: bool,
    // The label a generated id was derived from.
    label: Option<String>,
}

struct ElementState {
    kind: Kind,
    named: Named,
    parent: Option<usize>,
    shape: Option<Shape>,
    stereotype: Option<String>,
    stereotype_span: Option<Span>,
    classes: Vec<String>,
    actor_type: Option<ActorType>,
    icon: Option<String>,
    business: Option<bool>,
}

struct BoundaryState {
    named: Named,
    classes: Vec<String>,
    kind: Option<BoundaryType>,
}

fn push_unique(target: &mut Vec<String>, values: &[String]) {
    for value in values {
        if !target.contains(value) {
            target.push(value.clone());
        }
    }
}

// Which kind of element the keys of a metadata block could only belong to, for the error message.
fn infer_kind(properties: &[DraftProperty]) -> Option<&'static str> {
    let mut possible = vec!["actor", "usecase", "boundary", "edge"];
    for DraftProperty { key, value, .. } in properties {
        match key.as_str() {
            "icon" => possible = vec!["actor"],
            "animate" | "animation" => possible = vec!["edge"],
            "type" => {
                possible = match value {
                    Value::Str(v) if v == "rect" || v == "package" => vec!["boundary"],
                    Value::Str(v) if v == "normal" || v == "hollow" || v == "awesome" => vec!["actor"],
                    _ => vec![],
                }
            }
            "business" => possible.retain(|&k| k != "boundary" && k != "edge"),
            _ => return None,
        }
    }
    if possible.len() == 1 { Some(possible[0]) } else { None }
}

fn str_value(value: &Value) -> Option<&str> {
    if let Value::Str(s) = value { Some(s) } else { None }
}

fn bool_value(value: &Value) -> Option<bool> {
    if let Value::Bool(b) = value { Some(*b) } else { None }
}

struct Resolver<'a> {
    src: &'a str,
    drafts: &'a Drafts,
    symbols: HashMap<String, Origin>,
    elements: Vec<ElementState>,
    element_at: HashMap<String, usize>,
    boundaries: Vec<BoundaryState>,
    boundary_at: HashMap<String, usize>,
    // The offset at which each id is first mentioned, which decides the order of the model.
    first: HashMap<String, usize>,
}

impl Resolver<'_> {
    fn at(&self, span: Span) -> String {
        location_text(self.src, span.0, span.1)
    }

    fn error(&self, message: String, span: Span) -> PeleError {
        usecase_error(message, ErrorCode::Semantic, line_column(self.src, span.0))
    }

    fn fail(&self, message: &str, span: Span) -> PeleError {
        self.error(text!("{message} at {}", self.at(span)), span)
    }

    fn conflict(
        &self,
        message: &str,
        current: Span,
        previous: Span,
        current_label: Option<&str>,
        previous_label: Option<&str>,
    ) -> PeleError {
        let suffix = |label: Option<&str>| label.map_or(String::new(), |label| text!(" (label \"{label}\")"));
        self.error(
            text!(
                "{message} at {}{}; previous declaration at {}{}",
                self.at(current),
                suffix(current_label),
                self.at(previous),
                suffix(previous_label)
            ),
            current,
        )
    }

    fn invalid(&self, id: &str, kind: &str, property: &DraftProperty) -> PeleError {
        self.fail(&text!("Metadata property '{}' is invalid for {kind} '{id}'", property.key), property.key_span)
    }

    fn mention(&mut self, id: &str, offset: usize) {
        let slot = self.first.entry(id.into()).or_insert(offset);
        if offset < *slot {
            *slot = offset;
        }
    }

    fn rank(&self, id: &str) -> usize {
        self.first.get(id).copied().unwrap_or(0)
    }

    fn register(&mut self, named: &Named, kind: SymbolKind) {
        self.symbols
            .insert(named.id.clone(), Origin { kind, span: named.span, generated: named.generated, label: Some(named.label.text.clone()) });
    }

    // An id means one thing in the whole diagram, and an id made from a label may be declared once.
    fn claim(&self, draft: &Named, kind: SymbolKind) -> Result<()> {
        let Some(origin) = self.symbols.get(&draft.id) else { return Ok(()) };
        let label = draft.generated.then_some(draft.label.text.as_str());
        let origin_label = if origin.generated { origin.label.as_deref() } else { None };
        if origin.kind != kind {
            let message = text!("ID '{}' is declared as both {} and {}", draft.id, origin.kind.name(), kind.name());
            return Err(self.conflict(&message, draft.span, origin.span, label, origin_label));
        }
        if origin.generated || draft.generated {
            let message = text!("Generated ID '{}' collides with another declaration", draft.id);
            return Err(self.conflict(&message, draft.span, origin.span, label, origin_label));
        }
        Ok(())
    }

    fn unique(&mut self, id: &str, kind: SymbolKind, span: Span) -> Result<()> {
        if let Some(previous) = self.symbols.get(id) {
            let message = text!("ID '{id}' is declared more than once ({} and {})", previous.kind.name(), kind.name());
            let label = if previous.generated { previous.label.as_deref() } else { None };
            return Err(self.conflict(&message, span, previous.span, None, label));
        }
        self.symbols.insert(id.into(), Origin { kind, span, generated: false, label: None });
        Ok(())
    }

    // A metadata statement replaces what a declaration said; two declarations have to agree.
    fn element_metadata(&mut self, at: usize, properties: Option<&[DraftProperty]>, replace: bool) -> Result<()> {
        for property in properties.unwrap_or_default() {
            let state = &self.elements[at];
            let (key, value) = (property.key.as_str(), &property.value);
            let clash = |previous: Option<Value>| {
                if !replace && previous.is_some_and(|previous| previous != *value) {
                    let message = text!("Actor '{}' has conflicting {key} metadata", state.named.id);
                    return Err(self.conflict(&message, property.key_span, state.named.span, None, None));
                }
                Ok(())
            };
            if state.kind == Kind::Actor {
                let actor_type = str_value(value).and_then(|v| match v {
                    "normal" => Some(ActorType::Normal),
                    "hollow" => Some(ActorType::Hollow),
                    "awesome" => Some(ActorType::Awesome),
                    _ => None,
                });
                if let Some(kind) = actor_type.filter(|_| key == "type") {
                    clash(state.actor_type.map(|t| Value::Str(t.name().into())))?;
                    self.elements[at].actor_type = Some(kind);
                } else if let Some(icon) = str_value(value).filter(|_| key == "icon") {
                    clash(state.icon.clone().map(Value::Str))?;
                    let icon = icon.to_string();
                    self.elements[at].icon = Some(icon);
                } else if let Some(business) = bool_value(value).filter(|_| key == "business") {
                    clash(state.business.map(Value::Bool))?;
                    self.elements[at].business = Some(business);
                } else {
                    return Err(self.invalid(&state.named.id, "actor", property));
                }
            } else if let Some(business) = bool_value(value).filter(|_| key == "business") {
                if !replace && state.business.is_some_and(|b| b != business) {
                    let message = text!("Use case '{}' has conflicting business metadata", state.named.id);
                    return Err(self.conflict(&message, property.key_span, state.named.span, None, None));
                }
                self.elements[at].business = Some(business);
            } else {
                return Err(self.invalid(&state.named.id, "usecase", property));
            }
        }
        Ok(())
    }

    fn parent_id(&self, parent: Option<usize>) -> Option<&str> {
        parent.map(|p| self.drafts.boundaries[p].named.id.as_str()).filter(|id| !id.is_empty())
    }

    fn declare_element(&mut self, draft: &DraftElement) -> Result<()> {
        self.claim(&draft.named, draft.kind.into())?;
        let parent = draft.parent.filter(|_| self.parent_id(draft.parent).is_some());
        let Some(&at) = self.element_at.get(&draft.named.id) else {
            self.elements.push(ElementState {
                kind: draft.kind,
                named: draft.named.clone(),
                parent,
                shape: draft.shape,
                stereotype: draft.stereotype.clone(),
                stereotype_span: draft.stereotype.as_ref().map(|_| draft.named.span),
                classes: draft.classes.clone(),
                actor_type: None,
                icon: None,
                business: None,
            });
            let at = self.elements.len() - 1;
            self.element_metadata(at, draft.metadata.as_deref(), false)?;
            self.element_at.insert(draft.named.id.clone(), at);
            self.register(&draft.named, draft.kind.into());
            return Ok(());
        };
        let existing = &self.elements[at];
        let id = &draft.named.id;
        if existing.named.label.text != draft.named.label.text || existing.named.label.markdown != draft.named.label.markdown {
            return Err(self.conflict(&text!("ID '{id}' has conflicting labels"), draft.named.span, existing.named.span, None, None));
        }
        if let (Some(a), Some(b)) = (draft.shape, existing.shape)
            && a != b
        {
            return Err(self.conflict(
                &text!("Use case '{id}' has conflicting shapes"),
                draft.named.span,
                existing.named.span,
                None,
                None,
            ));
        }
        // A boundary whose title makes an empty id is no parent, but it still takes the place of one.
        if let (Some(p), Some(e)) = (parent, existing.parent.filter(|_| self.parent_id(existing.parent).is_some()))
            && self.parent_id(Some(p)) != self.parent_id(Some(e))
        {
            let message = text!("Element '{id}' belongs to more than one system boundary");
            let (a, b) = (self.drafts.boundaries[p].named.span, self.drafts.boundaries[e].named.span);
            return Err(self.conflict(&message, a, b, None, None));
        }
        if let (Some(a), Some(b)) = (draft.stereotype.as_deref(), existing.stereotype.as_deref())
            && a != b
        {
            let message = text!("Element '{id}' has conflicting stereotypes");
            return Err(self.conflict(&message, draft.named.span, existing.stereotype_span.unwrap_or(existing.named.span), None, None));
        }
        let existing = &mut self.elements[at];
        existing.shape = existing.shape.or(draft.shape);
        existing.parent = existing.parent.or(draft.parent);
        if existing.stereotype.is_none() {
            existing.stereotype = draft.stereotype.clone();
        }
        if existing.stereotype_span.is_none() {
            existing.stereotype_span = draft.stereotype.as_ref().map(|_| draft.named.span);
        }
        push_unique(&mut existing.classes, &draft.classes);
        self.element_metadata(at, draft.metadata.as_deref(), false)
    }

    fn declare_boundary(&mut self, draft: &DraftBoundary) -> Result<()> {
        self.claim(&draft.named, SymbolKind::Boundary)?;
        if let Some(&at) = self.boundary_at.get(&draft.named.id) {
            let existing = &self.boundaries[at];
            if existing.named.label.text != draft.named.label.text || existing.named.label.markdown != draft.named.label.markdown {
                let message = text!("Boundary '{}' has conflicting titles", draft.named.id);
                return Err(self.conflict(&message, draft.named.span, existing.named.span, None, None));
            }
            push_unique(&mut self.boundaries[at].classes, &draft.classes);
            return Ok(());
        }
        self.boundary_at.insert(draft.named.id.clone(), self.boundaries.len());
        self.boundaries.push(BoundaryState { named: draft.named.clone(), classes: draft.classes.clone(), kind: None });
        self.register(&draft.named, SymbolKind::Boundary);
        Ok(())
    }

    // An end of a relationship that nothing declares becomes a use case.
    fn endpoint(&mut self, end: &DraftEndpoint) -> Result<SymbolKind> {
        if end.classed && !end.declares {
            let message = text!("Relationship endpoint '{}' uses ::: without declaring the node", end.named.id);
            return Err(self.fail(&message, end.named.span));
        }
        if let Some(origin) = self.symbols.get(&end.named.id) {
            return Ok(origin.kind);
        }
        self.element_at.insert(end.named.id.clone(), self.elements.len());
        self.elements.push(ElementState {
            kind: Kind::Usecase,
            named: end.named.clone(),
            parent: None,
            shape: Some(Shape::Ellipse),
            stereotype: None,
            stereotype_span: None,
            classes: Vec::new(),
            actor_type: None,
            icon: None,
            business: None,
        });
        self.register(&end.named, SymbolKind::Usecase);
        self.mention(&end.named.id, end.named.span.0);
        Ok(SymbolKind::Usecase)
    }
}

// Resolves what the parser read into a model, once the whole diagram is read: which ids are
// actors, use cases, boundaries, JSON nodes or edges, in what order they appear, and whether the
// statements about them agree. Ports Mermaid's UsecaseModelBuilder, with its messages.
pub fn resolve_usecase(src: &str, mut drafts: Drafts, title: Option<String>) -> Result<Usecase> {
    let jsons = std::mem::take(&mut drafts.jsons);
    let mut r = Resolver {
        src,
        drafts: &drafts,
        symbols: HashMap::default(),
        elements: Vec::new(),
        element_at: HashMap::default(),
        boundaries: Vec::new(),
        boundary_at: HashMap::default(),
        first: HashMap::default(),
    };

    enum Declaration<'d> {
        Element(&'d DraftElement),
        Boundary(&'d DraftBoundary),
        Json(&'d DraftJson),
        Edge(&'d str, Span),
    }
    let mut declarations: Vec<(usize, Declaration)> = Vec::new();
    for rel in &drafts.relationships {
        r.mention(&rel.source.named.id, rel.source.named.span.0);
        r.mention(&rel.target.named.id, rel.target.named.span.0);
    }
    for draft in &drafts.elements {
        r.mention(&draft.named.id, draft.named.span.0);
        declarations.push((draft.named.span.0, Declaration::Element(draft)));
    }
    for draft in &drafts.boundaries {
        r.mention(&draft.named.id, draft.named.span.0);
        declarations.push((draft.named.span.0, Declaration::Boundary(draft)));
    }
    for draft in &jsons {
        r.mention(&draft.id, draft.span.0);
        declarations.push((draft.span.0, Declaration::Json(draft)));
    }
    for rel in &drafts.relationships {
        if let Some((id, span)) = &rel.id {
            declarations.push((span.0, Declaration::Edge(id, *span)));
        }
    }
    declarations.sort_by_key(|d| d.0);
    for (_, declaration) in declarations {
        match declaration {
            Declaration::Element(draft) => r.declare_element(draft)?,
            Declaration::Boundary(draft) => r.declare_boundary(draft)?,
            Declaration::Json(draft) => r.unique(&draft.id, SymbolKind::Json, draft.span)?,
            Declaration::Edge(id, span) => r.unique(id, SymbolKind::Edge, span)?,
        }
    }

    let mut relationships: Vec<Relationship> = Vec::new();
    let mut edges: HashMap<String, usize> = HashMap::default();
    let mut anonymous = 0;
    for draft in &drafts.relationships {
        let (source, target) = (&draft.source.named, &draft.target.named);
        let source_kind = r.endpoint(&draft.source)?;
        let target_kind = r.endpoint(&draft.target)?;
        let related = |kind: SymbolKind| matches!(kind, SymbolKind::Actor | SymbolKind::Usecase | SymbolKind::Json);
        if !related(source_kind) {
            let message = text!("Relationship source '{}' cannot be {}", source.id, source_kind.name());
            return Err(r.conflict(&message, source.span, r.symbols[&source.id].span, None, None));
        }
        if !related(target_kind) {
            let message = text!("Relationship target '{}' cannot be {}", target.id, target_kind.name());
            return Err(r.conflict(&message, target.span, r.symbols[&target.id].span, None, None));
        }
        let kind = draft.kind;
        if matches!(kind, RelationshipType::Include | RelationshipType::Extend)
            && (source_kind != SymbolKind::Usecase || target_kind != SymbolKind::Usecase)
        {
            return Err(r.fail(&text!("{} relationship requires use-case endpoints", kind.name()), draft.span));
        }
        if kind == RelationshipType::Generalization && (source_kind == SymbolKind::Json || source_kind != target_kind) {
            return Err(r.fail("Generalization requires actor-to-actor or use-case-to-use-case endpoints", draft.span));
        }
        if kind == RelationshipType::Association
            && (source_kind == SymbolKind::Json || target_kind == SymbolKind::Json)
            && draft.arrow > Arrow::Line
        {
            let message = text!(
                "JSON relationship '{}' to '{}' permits only point, reversed-point, or markerless solid association",
                source.id, target.id
            );
            return Err(r.fail(&message, draft.span));
        }
        let id = match &draft.id {
            Some((id, _)) => id.clone(),
            None => {
                anonymous += 1;
                text!("edge-{}", anonymous - 1)
            }
        };
        edges.insert(id.clone(), relationships.len());
        relationships.push(Relationship {
            id,
            source: source.id.clone(),
            target: target.id.clone(),
            kind,
            arrow: draft.arrow,
            label: draft.label.as_ref().map(|label| Text { text: label.text.clone(), markdown: label.markdown }),
            minlen: draft.minlen,
            classes: Vec::new(),
            styles: Vec::new(),
            animate: false,
            animation: None,
        });
    }

    for DraftMetadata { target, span, properties } in &drafts.metadata {
        let Some(origin) = r.symbols.get(target) else {
            let implied = infer_kind(properties).map_or(String::new(), |kind| text!(" (metadata implies {kind})"));
            return Err(r.fail(&text!("Metadata target '{target}' is unresolved{implied}"), *span));
        };
        let kind = origin.kind;
        if matches!(kind, SymbolKind::Actor | SymbolKind::Usecase) {
            let at = r.element_at[target];
            r.element_metadata(at, Some(properties), true)?;
            continue;
        }
        let boundary = r.boundary_at.get(target).copied();
        let edge = edges.get(target).copied();
        for property in properties {
            let (key, value) = (property.key.as_str(), &property.value);
            match (kind, boundary, edge, key) {
                (SymbolKind::Boundary, Some(b), _, "type") if matches!(str_value(value), Some("rect" | "package")) => {
                    r.boundaries[b].kind = Some(if str_value(value) == Some("rect") { BoundaryType::Rect } else { BoundaryType::Package });
                }
                (SymbolKind::Edge, _, Some(e), "animate") if bool_value(value).is_some() => {
                    relationships[e].animate = bool_value(value) == Some(true);
                }
                (SymbolKind::Edge, _, Some(e), "animation") if matches!(str_value(value), Some("fast" | "slow")) => {
                    relationships[e].animation = Some(if str_value(value) == Some("fast") { Animation::Fast } else { Animation::Slow });
                    relationships[e].animate = true;
                }
                _ => return Err(r.invalid(target, kind.name(), property)),
            }
        }
    }
    for relationship in &mut relationships {
        if relationship.animation.is_some() {
            relationship.animate = true;
        }
    }

    for state in &r.elements {
        let span = state.named.span;
        let id = &state.named.id;
        let icon = state.icon.as_deref().filter(|icon| !icon.is_empty());
        if state.kind == Kind::Actor {
            if let Some(kind) = state.actor_type.filter(|&t| icon.is_some() && t != ActorType::Normal) {
                return Err(r.fail(&text!("Actor '{id}' cannot combine icon with type '{}'", kind.name()), span));
            }
            if state.business == Some(true) && (icon.is_some() || state.actor_type == Some(ActorType::Awesome)) {
                return Err(r.fail(&text!("Business actor '{id}' must use normal or hollow geometry"), span));
            }
        } else if state.shape == Some(Shape::Rect) && state.business == Some(true) {
            return Err(r.fail(&text!("Rectangular use case '{id}' cannot be a business use case"), span));
        }
    }

    let mut notes = Vec::new();
    for draft in &drafts.notes {
        let Some(origin) = r.symbols.get(&draft.target) else {
            return Err(r.fail(&text!("Note target '{}' is unresolved", draft.target), draft.span));
        };
        if !matches!(origin.kind, SymbolKind::Actor | SymbolKind::Usecase) {
            let message = text!("Note target '{}' must be an actor or use case, not {}", draft.target, origin.kind.name());
            return Err(r.conflict(&message, draft.span, origin.span, None, None));
        }
        let id = text!("note-{}", notes.len());
        notes.push(UsecaseNote {
            id,
            target: draft.target.clone(),
            label: Text { text: draft.label.text.clone(), markdown: draft.label.markdown },
        });
    }

    // Elements, boundaries and JSON nodes are in the order of the first mention of their ids.
    let mut order: Vec<usize> = (0..r.elements.len()).collect();
    order.sort_by_key(|&i| r.rank(&r.elements[i].named.id));
    let mut actors = Vec::new();
    let mut use_cases = Vec::new();
    for &i in &order {
        let state = &r.elements[i];
        let label = Text { text: state.named.label.text.clone(), markdown: state.named.label.markdown };
        let stereotype = state.stereotype.clone().filter(|s| !s.is_empty());
        let parent_id = r.parent_id(state.parent).map(String::from);
        if state.kind == Kind::Actor {
            let icon = state.icon.clone().filter(|icon| !icon.is_empty());
            actors.push(Actor {
                id: state.named.id.clone(),
                label,
                kind: if icon.is_some() { ActorType::Icon } else { state.actor_type.unwrap_or(ActorType::Normal) },
                icon,
                business: state.business.unwrap_or(false),
                stereotype,
                parent_id,
                classes: state.classes.clone(),
                styles: Vec::new(),
            });
        } else {
            use_cases.push(UseCase {
                id: state.named.id.clone(),
                label,
                shape: state.shape.unwrap_or(Shape::Ellipse),
                business: state.business.unwrap_or(false),
                stereotype,
                parent_id,
                classes: state.classes.clone(),
                styles: Vec::new(),
            });
        }
    }
    let mut boundary_order: Vec<usize> = (0..r.boundaries.len()).collect();
    boundary_order.sort_by_key(|&i| r.rank(&r.boundaries[i].named.id));
    let mut boundaries: Vec<SystemBoundary> = boundary_order
        .iter()
        .map(|&i| {
            let state = &r.boundaries[i];
            SystemBoundary {
                id: state.named.id.clone(),
                label: Text { text: state.named.label.text.clone(), markdown: state.named.label.markdown },
                kind: state.kind.unwrap_or(BoundaryType::Rect),
                classes: state.classes.clone(),
                styles: Vec::new(),
            }
        })
        .collect();
    let mut json_order: Vec<usize> = (0..jsons.len()).collect();
    json_order.sort_by_key(|&i| r.rank(&jsons[i].id));
    let mut slots: Vec<Option<DraftJson>> = jsons.into_iter().map(Some).collect();
    let mut json_nodes: Vec<JsonNode> = json_order
        .iter()
        .filter_map(|&i| slots[i].take())
        .map(|draft| JsonNode { id: draft.id, value: draft.value, classes: draft.classes, styles: Vec::new() })
        .collect();

    let mut class_defs: HashMap<String, Vec<String>> = HashMap::default();
    for definition in &drafts.class_defs {
        for id in &definition.ids {
            class_defs.insert(id.clone(), definition.styles.clone());
        }
    }

    // A class or style statement names an actor, a use case, a boundary, a JSON node or an edge.
    enum Target {
        Actor(usize),
        UseCase(usize),
        Boundary(usize),
        Json(usize),
        Edge(usize),
    }
    let stylable =
        |id: &str, span: Span, actors: &[Actor], use_cases: &[UseCase], boundaries: &[SystemBoundary], json_nodes: &[JsonNode]| {
            let found = match r.symbols.get(id).map(|o| o.kind) {
                Some(SymbolKind::Actor) => actors.iter().position(|a| a.id == id).map(Target::Actor),
                Some(SymbolKind::Usecase) => use_cases.iter().position(|u| u.id == id).map(Target::UseCase),
                Some(SymbolKind::Boundary) => boundaries.iter().position(|b| b.id == id).map(Target::Boundary),
                Some(SymbolKind::Json) => json_nodes.iter().position(|j| j.id == id).map(Target::Json),
                _ => edges.get(id).copied().map(Target::Edge),
            };
            found.ok_or_else(|| r.fail(&text!("Class/style target '{id}' is unresolved or anonymous"), span))
        };
    for assignment in &drafts.classes {
        for (id, span) in &assignment.targets {
            let classes = match stylable(id, *span, &actors, &use_cases, &boundaries, &json_nodes)? {
                Target::Actor(i) => &mut actors[i].classes,
                Target::UseCase(i) => &mut use_cases[i].classes,
                Target::Boundary(i) => &mut boundaries[i].classes,
                Target::Json(i) => &mut json_nodes[i].classes,
                Target::Edge(i) => &mut relationships[i].classes,
            };
            push_unique(classes, &assignment.classes);
        }
    }
    for assignment in &drafts.styles {
        let styles = match stylable(&assignment.target, assignment.span, &actors, &use_cases, &boundaries, &json_nodes)? {
            Target::Actor(i) => &mut actors[i].styles,
            Target::UseCase(i) => &mut use_cases[i].styles,
            Target::Boundary(i) => &mut boundaries[i].styles,
            Target::Json(i) => &mut json_nodes[i].styles,
            Target::Edge(i) => &mut relationships[i].styles,
        };
        styles.extend(assignment.styles.iter().cloned());
    }

    let descr = regex!(format!(r"\n[{}]+", js::SPACE)).replace_all(&drafts.acc_description, "\n").into_owned();
    Ok(Usecase {
        actors,
        use_cases,
        boundaries,
        relationships,
        notes,
        json_nodes,
        class_defs,
        direction: drafts.direction.clone().unwrap_or_else(|| "LR".into()),
        title,
        acc: Accessible { title: Some(drafts.acc_title.clone()), descr: Some(descr) },
    })
}
