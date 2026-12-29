use crate::js;
use crate::util::hash::HashMap;

/// A positional argument, or a `$key="value"` one.
#[derive(Debug, Clone, PartialEq)]
pub enum Attr {
    Str(String),
    Named { key: String, value: String },
}

/// A shape or a boundary. Fields that nothing draws are not kept.
#[derive(Debug, Clone, Default)]
pub struct Element {
    pub alias: String,
    pub label: String,
    pub parent: Option<usize>,
    pub type_: Option<String>,
    pub descr: Option<String>,
    pub techn: Option<String>,
    pub sprite: Option<String>,
    pub tags: Option<String>,
    pub link: Option<String>,
    pub bg_color: Option<String>,
    pub font_color: Option<String>,
    pub border_color: Option<String>,
    pub shape: Option<String>,
    // Mermaid's typeC4Shape: person, external_system_db, container_queue and so on.
    pub kind: String,
    // Set on deployment nodes: node, nodeL or nodeR.
    pub node_type: Option<&'static str>,
}

#[derive(Debug, Clone, Default)]
pub struct Rel {
    pub kind: &'static str,
    pub from: String,
    pub to: String,
    // A named argument written where an end belongs.
    pub from_named: bool,
    pub to_named: bool,
    pub label: String,
    pub techn: Option<String>,
    pub descr: Option<String>,
    pub link: Option<String>,
    pub text_color: Option<String>,
    pub line_color: Option<String>,
    pub offset_x: Option<f64>,
    pub offset_y: Option<f64>,
}

/// What a named argument sets.
trait Target {
    fn field(&mut self, key: &str) -> Option<&mut Option<String>>;
    fn label_mut(&mut self) -> &mut String;
    fn offset(&mut self, _key: &str, _value: f64) -> bool {
        false
    }
}

impl Target for Element {
    fn field(&mut self, key: &str) -> Option<&mut Option<String>> {
        Some(match key {
            "type" => &mut self.type_,
            "descr" => &mut self.descr,
            "techn" => &mut self.techn,
            "sprite" => &mut self.sprite,
            "tags" => &mut self.tags,
            "link" => &mut self.link,
            "bgColor" => &mut self.bg_color,
            "fontColor" => &mut self.font_color,
            "borderColor" => &mut self.border_color,
            "shape" => &mut self.shape,
            _ => return None,
        })
    }

    fn label_mut(&mut self) -> &mut String {
        &mut self.label
    }
}

impl Target for Rel {
    fn field(&mut self, key: &str) -> Option<&mut Option<String>> {
        Some(match key {
            "descr" => &mut self.descr,
            "techn" => &mut self.techn,
            "link" => &mut self.link,
            "textColor" => &mut self.text_color,
            "lineColor" => &mut self.line_color,
            _ => return None,
        })
    }

    fn label_mut(&mut self) -> &mut String {
        &mut self.label
    }

    fn offset(&mut self, key: &str, value: f64) -> bool {
        match key {
            "offsetX" => self.offset_x = Some(value),
            "offsetY" => self.offset_y = Some(value),
            _ => return false,
        }
        true
    }
}

/// `parseInt(s)`, which reads `0x` as hexadecimal.
fn parse_int(s: &str) -> f64 {
    let t = js::trim_start(s);
    let unsigned = t.strip_prefix(['+', '-']).unwrap_or(t);
    js::parse_int(s, if unsigned.starts_with("0x") || unsigned.starts_with("0X") { 16 } else { 10 })
}

// Mermaid assigns a named argument to whatever property it names, structural ones included.
// Here it reaches only the fields that are drawn.
fn named(target: &mut impl Target, key: &str, value: &str) {
    if matches!(key, "offsetX" | "offsetY") && target.offset(key, parse_int(value)) {
        return;
    }
    if key == "label" {
        *target.label_mut() = value.into();
    } else if let Some(field) = target.field(key) {
        *field = Some(value.into());
    }
}

// A positional argument fills the field of its slot. A named one fills the field it names, whichever slot it is in.
fn put(target: &mut impl Target, field: &str, attr: Option<&Attr>) {
    match attr {
        None => {}
        Some(Attr::Str(value)) => {
            if let Some(slot) = target.field(field) {
                *slot = Some(value.clone());
            }
        }
        Some(Attr::Named { key, value }) => named(target, key, value),
    }
}

fn text(target: &mut impl Target, field: &str, attr: Option<&Attr>) {
    if attr.is_none() {
        if let Some(slot) = target.field(field) {
            slot.get_or_insert_with(String::new);
        }
    } else {
        put(target, field, attr);
    }
}

fn label(target: &mut impl Target, attr: Option<&Attr>) {
    match attr {
        Some(Attr::Named { key, value }) => {
            *target.label_mut() = String::new();
            named(target, key, value);
        }
        Some(Attr::Str(value)) => *target.label_mut() = value.clone(),
        None => *target.label_mut() = String::new(),
    }
}

pub struct C4Db {
    // The header keyword: C4Context, C4Container, C4Component, C4Dynamic or C4Deployment.
    pub c4_type: Option<String>,
    pub title: Option<String>,
    pub acc_descr: Option<String>,
    pub shapes: Vec<Element>,
    // The first boundary is the unnamed one that holds everything at the top level.
    pub boundaries: Vec<Element>,
    pub rels: Vec<Rel>,
    pub shape_in_row: f64,
    pub boundary_in_row: f64,
    shape_index: HashMap<String, usize>,
    // The top-level boundary is not listed, so a boundary a diagram names `global` is its own box.
    // In Mermaid it replaces the top level and nothing is drawn.
    boundary_index: HashMap<String, usize>,
    rel_index: HashMap<(String, String), usize>,
    current: usize,
    stack: Vec<usize>,
}

/// A shape or a boundary, by its place in its list.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Elem {
    Shape(usize),
    Boundary(usize),
}

impl Default for C4Db {
    fn default() -> Self {
        let global = Element { alias: "global".into(), label: "global".into(), type_: Some("global".into()), ..Element::default() };
        C4Db {
            c4_type: None,
            title: None,
            acc_descr: None,
            shapes: Vec::new(),
            boundaries: vec![global],
            rels: Vec::new(),
            shape_in_row: 4.0,
            boundary_in_row: 2.0,
            shape_index: HashMap::default(),
            boundary_index: HashMap::default(),
            rel_index: HashMap::default(),
            current: 0,
            stack: Vec::new(),
        }
    }
}

fn element(list: &mut Vec<Element>, index: &mut HashMap<String, usize>, alias: Option<&Attr>, title: Option<&Attr>) -> usize {
    let found = match alias {
        Some(Attr::Str(alias)) => index.get(alias).copied(),
        _ => None,
    };
    let at = found.unwrap_or_else(|| {
        let mut el = Element::default();
        match alias {
            Some(Attr::Str(alias)) => {
                el.alias = alias.clone();
                index.insert(alias.clone(), list.len());
            }
            Some(Attr::Named { key, value }) => named(&mut el, key, value),
            None => {}
        }
        list.push(el);
        list.len() - 1
    });
    label(&mut list[at], title);
    at
}

impl C4Db {
    pub fn set_acc_description(&mut self, descr: &str) {
        let mut out = String::with_capacity(descr.len());
        let mut rest = descr;
        while let Some(at) = rest.find('\n') {
            out += &rest[..=at];
            rest = js::trim_start(&rest[at + 1..]);
        }
        out += rest;
        self.acc_descr = Some(out);
    }

    // alias, label, ?descr, ?sprite, ?tags, $link
    pub fn add_person_or_system(&mut self, kind: &'static str, attrs: Vec<Attr>) {
        let at = element(&mut self.shapes, &mut self.shape_index, attrs.first(), attrs.get(1));
        text(&mut self.shapes[at], "descr", attrs.get(2));
        self.finish_shape(at, kind, &attrs, 3);
    }

    // alias, label, ?techn, ?descr, ?sprite, ?tags, $link
    pub fn add_container(&mut self, kind: &'static str, attrs: Vec<Attr>) {
        let at = element(&mut self.shapes, &mut self.shape_index, attrs.first(), attrs.get(1));
        text(&mut self.shapes[at], "techn", attrs.get(2));
        text(&mut self.shapes[at], "descr", attrs.get(3));
        self.finish_shape(at, kind, &attrs, 4);
    }

    fn finish_shape(&mut self, at: usize, kind: &'static str, attrs: &[Attr], from: usize) {
        let current = self.current;
        let shape = &mut self.shapes[at];
        put(shape, "sprite", attrs.get(from));
        put(shape, "tags", attrs.get(from + 1));
        put(shape, "link", attrs.get(from + 2));
        shape.kind = kind.into();
        shape.parent = Some(current);
    }

    fn boundary(&mut self, attrs: &[Attr], fallback: &str) -> usize {
        let at = element(&mut self.boundaries, &mut self.boundary_index, attrs.first(), attrs.get(1));
        let boundary = &mut self.boundaries[at];
        if attrs.get(2).is_none() {
            boundary.type_ = Some(fallback.into());
        } else {
            put(boundary, "type", attrs.get(2));
        }
        at
    }

    fn open(&mut self, at: usize) {
        self.boundaries[at].parent = Some(self.current);
        self.stack.push(self.current);
        self.current = at;
    }

    // alias, label, ?type, ?tags, $link
    pub fn add_boundary(&mut self, attrs: Vec<Attr>, fallback: &str) {
        let at = self.boundary(&attrs, fallback);
        put(&mut self.boundaries[at], "tags", attrs.get(3));
        put(&mut self.boundaries[at], "link", attrs.get(4));
        self.open(at);
    }

    // alias, label, ?type, ?descr, ?sprite, ?tags, $link
    pub fn add_deployment_node(&mut self, node_type: &'static str, attrs: Vec<Attr>) {
        let at = self.boundary(&attrs, "node");
        let boundary = &mut self.boundaries[at];
        text(boundary, "descr", attrs.get(3));
        // Mermaid drops whatever is in the sprite slot, a named argument included.
        put(boundary, "sprite", attrs.get(4));
        put(boundary, "tags", attrs.get(5));
        put(boundary, "link", attrs.get(6));
        boundary.node_type = Some(node_type);
        self.open(at);
    }

    pub fn pop_boundary(&mut self) {
        self.current = self.stack.pop().unwrap_or(0);
    }

    // from, to, label, ?techn, ?descr, ?sprite, ?tags, $link
    pub fn add_rel(&mut self, kind: &'static str, attrs: Vec<Attr>) {
        let (Some(from), Some(to), Some(_)) = (attrs.first(), attrs.get(1), attrs.get(2)) else { return };
        let key = match (from, to) {
            (Attr::Str(from), Attr::Str(to)) => Some((from.clone(), to.clone())),
            _ => None,
        };
        let found = key.as_ref().and_then(|key| self.rel_index.get(key)).copied();
        let at = found.unwrap_or_else(|| {
            let mut rel = Rel { kind, ..Rel::default() };
            if let Some(key) = key {
                self.rel_index.insert(key, self.rels.len());
            }
            match from {
                Attr::Str(from) => rel.from = from.clone(),
                Attr::Named { .. } => rel.from_named = true,
            }
            match to {
                Attr::Str(to) => rel.to = to.clone(),
                Attr::Named { .. } => rel.to_named = true,
            }
            self.rels.push(rel);
            self.rels.len() - 1
        });
        let rel = &mut self.rels[at];
        rel.kind = kind;
        label(rel, attrs.get(2));
        text(rel, "techn", attrs.get(3));
        text(rel, "descr", attrs.get(4));
        put(rel, "sprite", attrs.get(5));
        put(rel, "tags", attrs.get(6));
        put(rel, "link", attrs.get(7));
    }

    pub fn element(&self, alias: &str) -> Option<Elem> {
        self.shape_index.get(alias).map(|&i| Elem::Shape(i)).or_else(|| self.boundary_index.get(alias).map(|&i| Elem::Boundary(i)))
    }

    // elementName, ?bgColor, ?fontColor, ?borderColor, ?shadowing, ?shape, ?sprite, ?techn, ?legendText, ?legendSprite
    pub fn update_el_style(&mut self, attrs: &[Attr]) {
        let Some(Attr::Str(alias)) = attrs.first() else { return };
        let el = match self.element(alias) {
            Some(Elem::Shape(i)) => &mut self.shapes[i],
            Some(Elem::Boundary(i)) => &mut self.boundaries[i],
            None => return,
        };
        for (slot, field) in ["bgColor", "fontColor", "borderColor", "shadowing", "shape", "sprite", "techn", "legendText", "legendSprite"]
            .iter()
            .enumerate()
        {
            put(el, field, attrs.get(slot + 1));
        }
    }

    // from, to, ?textColor, ?lineColor, ?offsetX, ?offsetY
    pub fn update_rel_style(&mut self, attrs: &[Attr]) {
        let (Some(Attr::Str(from)), Some(Attr::Str(to))) = (attrs.first(), attrs.get(1)) else { return };
        let Some(&at) = self.rel_index.get(&(from.clone(), to.clone())) else { return };
        let rel = &mut self.rels[at];
        put(rel, "textColor", attrs.get(2));
        put(rel, "lineColor", attrs.get(3));
        match attrs.get(4) {
            Some(Attr::Str(x)) => rel.offset_x = Some(parse_int(x)),
            Some(Attr::Named { key, value }) => named(rel, key, value),
            None => {}
        }
        match attrs.get(5) {
            Some(Attr::Str(y)) => rel.offset_y = Some(parse_int(y)),
            Some(Attr::Named { key, value }) => named(rel, key, value),
            None => {}
        }
    }

    // ?c4ShapeInRow, ?c4BoundaryInRow. As in Mermaid, the slot decides which one a value sets, not its name.
    pub fn update_layout_config(&mut self, attrs: &[Attr]) {
        let count = |attr: Option<&Attr>| match attr {
            None => f64::NAN,
            Some(Attr::Str(value) | Attr::Named { value, .. }) => parse_int(value),
        };
        let shapes = count(attrs.first());
        let boundaries = count(attrs.get(1));
        if shapes >= 1.0 {
            self.shape_in_row = shapes;
        }
        if boundaries >= 1.0 {
            self.boundary_in_row = boundaries;
        }
    }
}
