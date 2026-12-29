mod agent;

use super::Dialect;
use super::shapes::canonical;
use crate::error::{PeleError, Result};
use crate::js;
use crate::regex;
use crate::svg::root::Accessible;
use crate::util::url::safe_url;
use crate::util::yaml::parse_yaml;
use crate::value::{Config, Value};
use crate::util::hash::{HashMap, HashSet};

#[derive(Debug, Clone, PartialEq, Default)]
pub struct FlowText {
    pub text: String,
    pub markdown: bool,
}

impl FlowText {
    // The text without the quotes around it.
    fn unquoted(&self) -> String {
        let text = js::trim(&self.text);
        text.strip_prefix('"').and_then(|text| text.strip_suffix('"')).unwrap_or(text).into()
    }
}

#[derive(Debug, Clone, Default)]
pub struct FlowNode {
    pub id: String,
    pub label: FlowText,
    /// The name of its shape, or of the brackets it was written with.
    pub shape: Option<String>,
    pub styles: Vec<String>,
    pub classes: Vec<String>,
    pub link: Option<String>,
    pub link_target: Option<String>,
    pub icon: Option<String>,
    pub form: Option<String>,
    pub pos: Option<String>,
    pub img: Option<String>,
    pub constraint: Option<String>,
    pub asset_width: Option<f64>,
    pub asset_height: Option<f64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Stroke {
    #[default]
    Normal,
    Thick,
    Dotted,
    Invisible,
}

#[derive(Debug, Clone, Default)]
pub struct FlowEdge {
    pub id: String,
    pub start: String,
    pub end: String,
    pub label: FlowText,
    pub stroke: Stroke,
    /// The marker at either end.
    pub arrows: (&'static str, &'static str),
    /// The least number of ranks it spans.
    pub length: i32,
    pub styles: Vec<String>,
    pub classes: Vec<String>,
    /// Empty for the curve that the diagram uses.
    pub curve: String,
}

impl FlowEdge {
    // Sets the curve that metadata names.
    fn set_curve(&mut self, metadata: Option<&Config>) {
        if let Some(curve) = metadata.and_then(|doc| doc.get("curve")) {
            self.curve = match curve {
                Value::String(name) => name.clone(),
                // Any other value is a curve with no name, which is drawn as a smooth one.
                _ if curve.truthy() => "unnamed".into(),
                _ => String::new(),
            };
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct FlowClass {
    styles: Vec<String>,
    text_styles: Vec<String>,
}

#[derive(Debug, Clone, Default)]
pub struct FlowSubgraph {
    pub id: String,
    pub nodes: Vec<String>,
    pub title: FlowText,
    pub classes: Vec<String>,
    pub dir: Option<String>,
    pub collapsed: bool,
}

/// A link between nodes, as its line says to draw it.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Link {
    pub id: Option<String>,
    pub text: Option<FlowText>,
    pub stroke: Stroke,
    pub arrows: (&'static str, &'static str),
    pub length: i32,
}

impl Link {
    /// Reads the line of a link, or of its two halves around its text.
    pub fn read(end: &str, start: Option<&str>) -> Link {
        let marker = |c: Option<char>| match c {
            Some('x') => "arrow_cross",
            Some('>' | '<') => "arrow_point",
            Some('o') => "arrow_circle",
            _ => "none",
        };
        let end = js::trim(end);
        let tip = marker(end.chars().next_back());
        let mut line = &end[..end.len() - end.chars().next_back().map_or(0, char::len_utf8)];
        let mut double = false;
        if tip != "none" && marker(end.chars().next()) == tip && !end.starts_with('>') {
            double = true;
            line = &line[1..];
        }
        let dots = line.matches('.').count();
        let stroke = match line.as_bytes().first() {
            _ if dots > 0 => Stroke::Dotted,
            Some(b'=') => Stroke::Thick,
            Some(b'~') => Stroke::Invisible,
            _ => Stroke::Normal,
        };
        let length = if dots > 0 { dots } else { line.len().saturating_sub(1) }.min(10) as i32;
        if let Some(start) = start {
            let start = js::trim(start);
            let tail = marker(start.chars().next());
            let begun = if start.contains('.') {
                Stroke::Dotted
            } else if start.contains('=') {
                Stroke::Thick
            } else {
                Stroke::Normal
            };
            // Halves that do not belong together make a plain arrow.
            if begun != stroke || (tail != "none" && (tail != tip || double)) {
                return Link { arrows: ("none", "arrow_point"), length: 1, ..Link::default() };
            }
            double |= tail != "none";
        }
        let arrows = if stroke == Stroke::Invisible { ("none", "none") } else { (if double { tip } else { "none" }, tip) };
        Link { stroke, arrows, length, ..Link::default() }
    }
}

/// A flowchart as it was read.
#[derive(Default)]
pub struct FlowDb {
    pub dialect: Dialect,
    pub title: Option<String>,
    pub accessible: Accessible,
    pub direction: String,
    pub nodes: Vec<FlowNode>,
    pub edges: Vec<FlowEdge>,
    pub subgraphs: Vec<FlowSubgraph>,
    pub default_edge_styles: Vec<String>,
    pub default_curve: String,
    pub tooltips: HashMap<String, String>,
    classes: HashMap<String, FlowClass>,
    node_at: HashMap<String, usize>,
    edge_at: HashMap<String, usize>,
    subgraph_at: HashMap<String, usize>,
    members: HashSet<String>,
    /// The nodes of an agentflow that no flow holds.
    globals: HashSet<String>,
    connectors: HashSet<String>,
    /// How many edges run from one node to another.
    pairs: HashMap<(String, String), usize>,
    subgraph_count: usize,
    max_edges: usize,
    inherit_dir: bool,
}

impl FlowDb {
    pub fn new(dialect: Dialect, max_edges: usize, inherit_dir: bool) -> Self {
        FlowDb { dialect, max_edges, inherit_dir, ..FlowDb::default() }
    }

    pub fn subgraph(&self, id: &str) -> Option<usize> {
        self.subgraph_at.get(id).copied()
    }

    /// The styles that a list of classes gives.
    pub fn class_styles<'a>(&'a self, names: impl IntoIterator<Item = &'a str>) -> Vec<String> {
        let classes = names.into_iter().filter_map(|name| self.classes.get(name));
        classes.flat_map(|class| class.styles.iter().chain(&class.text_styles)).map(|style| js::trim(style).to_string()).collect()
    }

    // The node with an id, which is added if there is none. An edge's id names no node.
    fn vertex(&mut self, id: &str) -> Option<&mut FlowNode> {
        // Mermaid reserves this id in an agentflow.
        let reserved = self.dialect == Dialect::Agentflow && id == "connectors";
        if js::trim(id).is_empty() || reserved || self.edge_at.contains_key(id) {
            return None;
        }
        let at = *self.node_at.entry(id.into()).or_insert_with(|| {
            let label = FlowText { text: id.into(), markdown: false };
            self.nodes.push(FlowNode { id: id.into(), label, ..FlowNode::default() });
            self.nodes.len() - 1
        });
        self.nodes.get_mut(at)
    }

    pub fn add_vertex(&mut self, id: &str, drawn: Option<(FlowText, &str)>, styles: Vec<String>) {
        let Some(node) = self.vertex(id) else { return };
        if let Some((label, shape)) = drawn {
            node.label = FlowText { text: label.unquoted(), markdown: label.markdown };
            node.shape = Some(shape.into());
        }
        node.styles.extend(styles);
    }

    /// Applies the metadata in `@{ … }` after an id.
    pub fn add_data(&mut self, id: &str, metadata: &str) -> Result<()> {
        if js::trim(id).is_empty() {
            return Ok(());
        }
        let yaml = if metadata.contains('\n') { text!("{metadata}\n") } else { text!("{{\n{metadata}\n}}") };
        let doc = parse_yaml(&yaml).map_err(|error| PeleError::syntax(text!("Metadata of \"{id}\" is not valid YAML. {error}")))?;
        let doc = doc.as_object();
        if let (Some(at), Some(doc)) = (self.subgraph(id), doc) {
            if let Some(view) = doc.get("view") {
                self.subgraphs[at].collapsed = view.as_str() == Some("collapsed");
            }
            return Ok(());
        }
        if let Some(&at) = self.edge_at.get(id) {
            self.edges[at].set_curve(doc);
            return Ok(());
        }
        let Some(node) = self.vertex(id) else { return Ok(()) };
        let Some(doc) = doc else { return Ok(()) };
        let given = |key: &str| doc.get(key).filter(|value| value.truthy());
        if let Some(shape) = given("shape").map(Value::string) {
            if shape != shape.to_lowercase() || shape.contains('_') {
                return Err(PeleError::semantic(text!("No such shape: {shape}. Shape names should be lowercase.")));
            }
            if canonical(&shape).is_none() {
                return Err(PeleError::semantic(text!("No such shape: {shape}.")));
            }
            node.shape = Some(shape);
        }
        if let Some(label) = given("label") {
            let markdown = !matches!(doc.str("labelType"), Some("string" | "text"));
            node.label = FlowText { text: label.string(), markdown };
        }
        // A picture says enough without the id under it.
        let unlabelled = doc.str("label").is_none_or(|label| js::trim(label).is_empty());
        for (key, slot) in [("icon", &mut node.icon), ("img", &mut node.img)] {
            if let Some(value) = given(key) {
                *slot = Some(value.string());
                if unlabelled && node.label.text == id {
                    node.label.text.clear();
                }
            }
        }
        for (key, slot) in [("form", &mut node.form), ("pos", &mut node.pos), ("constraint", &mut node.constraint)] {
            if let Some(value) = given(key) {
                *slot = Some(value.string());
            }
        }
        for (key, slot) in [("w", &mut node.asset_width), ("h", &mut node.asset_height)] {
            if let Some(value) = given(key) {
                *slot = Some(value.number());
            }
        }
        Ok(())
    }

    pub fn add_link(&mut self, starts: &[String], ends: &[String], link: &Link) -> Result<()> {
        for start in starts {
            for end in ends {
                let named = Some(start) == starts.last() && Some(end) == ends.first();
                self.add_single_link(start, end, link, link.id.as_deref().filter(|_| named))?;
            }
        }
        Ok(())
    }

    fn add_single_link(&mut self, start: &str, end: &str, link: &Link, id: Option<&str>) -> Result<()> {
        if self.edges.len() >= self.max_edges {
            return Err(PeleError::limit(text!("Edge limit exceeded. The limit is {}.", self.max_edges)));
        }
        let count = self.pairs.entry((start.into(), end.into())).or_insert(0);
        let id = match id.filter(|id| !id.is_empty() && !self.edge_at.contains_key(*id)) {
            Some(id) => id.to_string(),
            None => text!("L_{start}_{end}_{}", if *count == 0 { 0 } else { *count + 1 }),
        };
        *count += 1;
        self.edge_at.entry(id.clone()).or_insert(self.edges.len());
        self.edges.push(FlowEdge {
            id,
            start: start.into(),
            end: end.into(),
            label: link.text.as_ref().map_or(FlowText::default(), |text| FlowText { text: text.unquoted(), markdown: text.markdown }),
            stroke: link.stroke,
            arrows: link.arrows,
            length: link.length,
            curve: self.default_curve.clone(),
            ..FlowEdge::default()
        });
        Ok(())
    }

    fn numbered_edge(&mut self, position: &str) -> Result<&mut FlowEdge> {
        let last = self.edges.len() as i64 - 1;
        position.parse().ok().and_then(|at: usize| self.edges.get_mut(at)).ok_or_else(|| {
            PeleError::semantic(text!(
                "The index {position} for linkStyle is out of bounds. Valid indices for linkStyle are between 0 and {last}. (Help: Ensure that the index is within the range of existing edges.)"
            ))
        })
    }

    /// Sets the curve of the edges at `positions`, or of those to come when there are none.
    pub fn curve_links(&mut self, positions: &[String], curve: &str) -> Result<()> {
        if positions.is_empty() {
            self.default_curve = curve.into();
        }
        for position in positions {
            self.numbered_edge(position)?.curve = curve.into();
        }
        Ok(())
    }

    /// Sets the style of the edges at `positions`, or of every edge when there are none.
    pub fn style_links(&mut self, positions: &[String], mut styles: Vec<String>) -> Result<()> {
        if positions.is_empty() {
            self.default_edge_styles = styles;
            return Ok(());
        }
        if !styles.iter().any(|style| style.starts_with("fill")) {
            styles.push("fill:none".into());
        }
        for position in positions {
            self.numbered_edge(position)?.styles = styles.clone();
        }
        Ok(())
    }

    pub fn add_class(&mut self, ids: &str, styles: &[String]) {
        // An escaped comma belongs to a value.
        let styles = styles.join(",").replace("\\,", "§§§").replace(',', ";").replace("§§§", ",");
        for id in ids.split(',') {
            let class = self.classes.entry(id.into()).or_default();
            for style in styles.split(';') {
                if style.contains("color") {
                    class.text_styles.push(style.replacen("fill", "bgFill", 1));
                }
                class.styles.push(style.into());
            }
        }
    }

    pub fn set_direction(&mut self, dir: &str) {
        self.direction = match js::trim(dir) {
            "<" => "RL",
            "^" => "BT",
            ">" => "LR",
            "v" | "TD" => "TB",
            dir => dir,
        }
        .into();
    }

    pub fn set_class(&mut self, ids: &str, class: &str) {
        for id in ids.split(',') {
            if let Some(&at) = self.node_at.get(id) {
                self.nodes[at].classes.push(class.into());
            }
            if let Some(&at) = self.edge_at.get(id) {
                self.edges[at].classes.push(class.into());
            }
            if let Some(&at) = self.subgraph_at.get(id) {
                self.subgraphs[at].classes.push(class.into());
            }
        }
    }

    pub fn set_tooltip(&mut self, ids: &str, tooltip: &str) {
        for id in ids.split(',') {
            self.tooltips.insert(id.into(), tooltip.into());
        }
    }

    pub fn set_link(&mut self, ids: &str, link: &str, target: Option<String>) {
        let url = js::trim(link);
        for id in ids.split(',') {
            if let Some(&at) = self.node_at.get(id) {
                self.nodes[at].link = (!url.is_empty()).then(|| safe_url(url));
                self.nodes[at].link_target = target.clone();
            }
        }
        self.set_class(ids, "clickable");
    }

    /// Sets the description. Returns the text as it was written.
    pub fn describe(&mut self, text: &str) -> String {
        let text = js::trim(text);
        let indents = regex!(format!(r"\n[{}]+", js::SPACE));
        self.accessible.descr = Some(indents.replace_all(text, "\n").into_owned());
        text.into()
    }

    /// Adds a subgraph and returns its id. `title` is given when it has one besides its id.
    pub fn add_subgraph(&mut self, id: Option<FlowText>, title: Option<FlowText>, nodes: Vec<String>, dir: Option<&str>) -> String {
        // An id with spaces in it is only a title.
        let id_text = id.as_ref().filter(|id| title.is_some() || !id.text.contains(js::is_space));
        let id_text = id_text.map_or_else(|| text!("subGraph{}", self.subgraph_count), |id| js::trim(&id.text).to_string());
        let title = title.or(id).map_or(FlowText::default(), |title| FlowText { text: js::trim(&title.text).into(), ..title });
        self.place_subgraph(&id_text, title, nodes, dir);
        id_text
    }

    // Adds a subgraph, or the nodes to the one that has its id. Returns where that one is.
    fn place_subgraph(&mut self, id: &str, title: FlowText, nodes: Vec<String>, dir: Option<&str>) -> Option<usize> {
        self.subgraph_count += 1;
        // A node belongs to the first subgraph that lists it, and a subgraph never contains itself.
        let (members, globals) = (&mut self.members, &self.globals);
        let own = nodes.into_iter().filter(|node| {
            !js::trim(node).is_empty() && node != id && !globals.contains(node) && members.insert(node.clone())
        });
        if let Some(&at) = self.subgraph_at.get(id) {
            self.subgraphs[at].nodes.extend(own);
            return Some(at);
        }
        let own = own.collect();
        let dir = dir.or(self.inherit_dir.then_some(self.direction.as_str())).map(String::from);
        self.subgraph_at.insert(id.into(), self.subgraphs.len());
        self.subgraphs.push(FlowSubgraph { id: id.into(), nodes: own, title, dir, ..FlowSubgraph::default() });
        None
    }
}
