//! What an agentflow adds to a flowchart: flows, connectors, globals and its own metadata.

use super::{FlowDb, FlowNode, FlowText};
use crate::diagrams::flowchart::shapes::canonical;
use crate::error::{PeleError, Place, Result};
use crate::js;
use crate::regex;
use crate::util::yaml::parse_yaml;
use crate::value::{Config, Value};

// The author-facing names for the shapes that carry meaning.
fn resolve_alias(shape: &str) -> &str {
    match shape {
        "task" => "roundedRect",
        "tool" => "subroutine",
        "input" => "lean-right",
        "decision" => "diamond",
        "refdoc" => "lin-doc",
        "action" => "hexagon",
        "round" => "rect",
        _ => shape,
    }
}

// Removes the comma that ends a line of a multi-line metadata body, which block YAML does not allow.
// Commas inside quoted scalars, flow collections and block scalars are content and stay.
fn strip_trailing_commas(body: &str) -> String {
    let indent = |line: &str| line[..line.len() - js::trim_start(line).len()].chars().count();
    let mut quote = None;
    let mut depth = 0usize;
    let mut block_indent = None;
    let mut out: Vec<String> = Vec::new();
    for line in body.split('\n') {
        if let Some(block) = block_indent {
            if js::trim(line).is_empty() || indent(line) > block {
                out.push(line.into());
                continue;
            }
            block_indent = None;
        }
        let mut comment = line.len();
        let mut before = None;
        let mut chars = line.char_indices();
        while let Some((at, c)) = chars.next() {
            match (quote, c) {
                (Some('"'), '\\') => _ = chars.next(),
                (Some(open), _) => quote = Some(open).filter(|&open| c != open),
                (None, '"' | '\'') => quote = Some(c),
                (None, '#') if matches!(before, None | Some(' ' | '\t')) => {
                    comment = at;
                    break;
                }
                (None, '[' | '{') => depth += 1,
                (None, ']' | '}') => depth = depth.saturating_sub(1),
                _ => {}
            }
            before = Some(c);
        }
        let (code, comment) = line.split_at(comment);
        let kept = if quote.is_some() || depth > 0 {
            None
        } else if regex!(format!(r":[{s}]*[>|][0-9+-]*[{s}]*$", s = js::SPACE)).is_match(code) {
            block_indent = Some(indent(line));
            None
        } else {
            let end = code.trim_end_matches([' ', '\t']);
            end.strip_suffix(',').map(|kept| text!("{kept}{}{comment}", &code[end.len()..]))
        };
        out.push(kept.unwrap_or_else(|| line.into()));
    }
    out.join("\n")
}

fn read_metadata(yaml: &str) -> std::result::Result<Value, String> {
    if !yaml.contains('\n') {
        return parse_yaml(&text!("{{\n{yaml}\n}}"));
    }
    parse_yaml(&text!("{yaml}\n")).or_else(|error| {
        // Block YAML rejects the comma-separated style of the single-line form, so try once more without the commas.
        let stripped = strip_trailing_commas(yaml);
        if stripped == yaml { Err(error) } else { parse_yaml(&(stripped + "\n")).map_err(|_| error) }
    })
}

impl FlowDb {
    /// Applies the metadata in `@{ … }` after an id. `place` says where the metadata is.
    pub fn add_agent_data(&mut self, id: &str, metadata: &str, place: impl Fn() -> Place) -> Result<()> {
        if js::trim(id).is_empty() {
            return Ok(());
        }
        let unpictured = || Place { snippet: String::new(), ..place() };
        let doc = read_metadata(metadata).map_err(|error| {
            let place = unpictured();
            let message = text!("Metadata of \"{id}\" is not valid YAML. {error} ({}:{})", place.line, place.column);
            PeleError::syntax(message).at(place)
        })?;
        let doc = if doc == Value::Null { Value::Object(Config::new()) } else { doc };
        let fields = doc.as_object();
        if let Some(at) = self.subgraph(id).filter(|_| doc.truthy()) {
            if let Some(view) = fields.and_then(|fields| fields.get("view")) {
                self.subgraphs[at].collapsed = view.as_str() == Some("collapsed");
            }
            return Ok(());
        }
        if self.connectors.contains(id) && doc.truthy() {
            return Ok(());
        }
        if let Some(&at) = self.edge_at.get(id).filter(|_| id != "connectors") {
            self.edges[at].set_curve(fields);
            return Ok(());
        }
        let Some(node) = self.vertex(id) else { return Ok(()) };
        let Some(fields) = fields else { return Ok(()) };
        if let Some(shape) = fields.get("shape").filter(|shape| shape.truthy()) {
            let unknown = |shape: &str, help: &str| Err(PeleError::semantic(text!("No such shape: {shape}.{help}")).at(unpictured()));
            let Some(authored) = shape.as_str() else { return unknown(&shape.json(), "") };
            if authored != authored.to_lowercase() || authored.contains('_') {
                return unknown(authored, " Shape names should be lowercase.");
            }
            let shape = resolve_alias(authored);
            // Mermaid looks a name up on a plain object, so `constructor` passes too.
            if canonical(shape).is_none() && shape != "constructor" {
                return unknown(shape, "");
            }
            node.shape = Some(shape.into());
        }
        if let Some(label) = fields.get("label").filter(|label| label.truthy()) {
            let markdown = !matches!(fields.str("labelType"), Some("string" | "text"));
            node.label = FlowText { text: label.string(), markdown };
        }
        Ok(())
    }

    /// Adds a flow and returns its id. The title and direction of a repeated id win.
    pub fn add_flow(&mut self, id: Option<FlowText>, title: Option<FlowText>, nodes: Vec<String>, dir: Option<&str>) -> String {
        let id = id.map_or_else(|| text!("subGraph{}", self.subgraph_count), |id| js::trim(&id.text).into());
        let title = title.map_or(FlowText::default(), |title| FlowText { text: js::trim(&title.text).into(), ..title });
        let text = title.text.clone();
        if let Some(at) = self.place_subgraph(&id, title, nodes, dir) {
            let flow = &mut self.subgraphs[at];
            if !text.is_empty() {
                flow.title.text = text;
            }
            if let Some(dir) = dir.or(self.inherit_dir.then_some(self.direction.as_str())) {
                flow.dir = Some(dir.into());
            }
        }
        id
    }

    /// Keeps nodes out of the flows that mention them.
    pub fn add_globals(&mut self, nodes: &[String]) {
        let mut released = false;
        for id in nodes.iter().map(|id| js::trim(id)).filter(|id| !id.is_empty()) {
            released |= self.members.remove(id);
            self.globals.insert(id.into());
        }
        if released {
            for flow in &mut self.subgraphs {
                flow.nodes.retain(|id| !self.globals.contains(id));
            }
        }
    }

    #[cfg(any(every_diagram, feature = "agentflow"))]
    pub fn is_connector(&self, id: &str) -> bool {
        self.connectors.contains(id)
    }

    /// Adds a connector, in place of a node with its id, and returns the id.
    pub fn add_connector(&mut self, id: &FlowText, title: Option<&FlowText>) -> String {
        let id = js::trim(&id.text);
        if id.is_empty() {
            return String::new();
        }
        let title = title.map_or("", |title| js::trim(&title.text));
        let known = !self.connectors.insert(id.into());
        let at = *self.node_at.entry(id.into()).or_insert_with(|| {
            self.nodes.push(FlowNode::default());
            self.nodes.len() - 1
        });
        if !known {
            let label = FlowText { text: if title.is_empty() { id } else { title }.into(), markdown: false };
            self.nodes[at] = FlowNode { id: id.into(), label, ..FlowNode::default() };
        } else if !title.is_empty() {
            self.nodes[at].label.text = title.into();
        }
        id.into()
    }
}
