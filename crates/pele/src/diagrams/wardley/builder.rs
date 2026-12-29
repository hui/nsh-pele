#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Class {
    Anchor,
    Component,
    PipelineComponent,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Flow {
    Forward,
    Backward,
    Bidirectional,
}

// Coordinates are percentages: x is evolution, y is visibility.
#[derive(Debug, Clone)]
pub struct Node {
    pub id: String,
    pub label: String,
    pub x: f64,
    pub y: f64,
    pub class: Option<Class>,
    pub label_offset_x: Option<f64>,
    pub label_offset_y: Option<f64>,
    pub in_pipeline: bool,
    pub is_pipeline_parent: bool,
    pub inertia: bool,
    // `build`, `buy`, `outsource` or `market`.
    pub source_strategy: Option<String>,
}

/// What a statement sets on a node. A field left `None` keeps what the node had.
pub struct NodeUpdate {
    pub id: String,
    pub label: String,
    pub x: f64,
    pub y: f64,
    pub class: Class,
    pub label_offset_x: Option<f64>,
    pub label_offset_y: Option<f64>,
    // Anchors leave these as they were; components and pipeline components set them.
    pub inertia: Option<bool>,
    pub source_strategy: Option<Option<String>>,
}

pub struct Link {
    pub source: String,
    pub target: String,
    pub dashed: bool,
    pub label: Option<String>,
    pub flow: Option<Flow>,
}

pub struct Trend {
    pub node_id: String,
    pub target_x: f64,
    pub target_y: f64,
}

pub struct Pipeline {
    pub node_id: String,
    pub component_ids: Vec<String>,
}

pub struct Annotation {
    pub number: f64,
    pub x: f64,
    pub y: f64,
    pub text: String,
}

pub struct Note {
    pub text: String,
    pub x: f64,
    pub y: f64,
}

pub struct Force {
    pub name: String,
    pub x: f64,
    pub y: f64,
}

pub struct Axes {
    pub stages: Vec<String>,
    // Right edge of each stage, from 0 to 1.
    pub stage_boundaries: Vec<f64>,
}

#[derive(Default)]
pub struct WardleyBuilder {
    pub nodes: Vec<Node>,
    pub links: Vec<Link>,
    pub trends: Vec<Trend>,
    pub pipelines: Vec<Pipeline>,
    pub annotations: Vec<Annotation>,
    pub notes: Vec<Note>,
    pub accelerators: Vec<Force>,
    pub deaccelerators: Vec<Force>,
    pub annotations_box: Option<(f64, f64)>,
    pub axes: Option<Axes>,
    pub size: Option<(f64, f64)>,
}

impl WardleyBuilder {
    // A node added again keeps its class and label offsets unless the new one sets them.
    pub fn add_node(&mut self, node: NodeUpdate) {
        let index = match self.nodes.iter().position(|n| n.id == node.id) {
            Some(index) => index,
            None => {
                self.nodes.push(Node {
                    id: node.id.clone(),
                    label: node.label.clone(),
                    x: 0.0,
                    y: 0.0,
                    class: None,
                    label_offset_x: None,
                    label_offset_y: None,
                    in_pipeline: false,
                    is_pipeline_parent: false,
                    inertia: false,
                    source_strategy: None,
                });
                self.nodes.len() - 1
            }
        };
        let existing = &mut self.nodes[index];
        existing.label = node.label;
        existing.x = node.x;
        existing.y = node.y;
        existing.class = Some(node.class);
        existing.label_offset_x = node.label_offset_x.or(existing.label_offset_x);
        existing.label_offset_y = node.label_offset_y.or(existing.label_offset_y);
        if let Some(inertia) = node.inertia {
            existing.inertia = inertia;
        }
        if let Some(strategy) = node.source_strategy {
            existing.source_strategy = strategy;
        }
    }

    pub fn add_trend(&mut self, trend: Trend) {
        match self.trends.iter_mut().find(|t| t.node_id == trend.node_id) {
            Some(found) => *found = trend,
            None => self.trends.push(trend),
        }
    }

    pub fn start_pipeline(&mut self, node_id: &str) {
        let pipeline = Pipeline { node_id: node_id.to_string(), component_ids: Vec::new() };
        match self.pipelines.iter_mut().find(|p| p.node_id == node_id) {
            Some(found) => *found = pipeline,
            None => self.pipelines.push(pipeline),
        }
        if let Some(node) = self.node_mut(node_id) {
            node.is_pipeline_parent = true;
        }
    }

    pub fn add_pipeline_component(&mut self, pipeline_node_id: &str, component_id: &str) {
        if let Some(pipeline) = self.pipelines.iter_mut().find(|p| p.node_id == pipeline_node_id) {
            pipeline.component_ids.push(component_id.to_string());
        }
        if let Some(node) = self.node_mut(component_id) {
            node.in_pipeline = true;
        }
    }

    pub fn node(&self, id: &str) -> Option<&Node> {
        self.nodes.iter().find(|n| n.id == id)
    }

    fn node_mut(&mut self, id: &str) -> Option<&mut Node> {
        self.nodes.iter_mut().find(|n| n.id == id)
    }

    // A name is a node id, or else the label of the first node that has it. Pipeline components
    // have ids like "Parent_Child" and are linked by label.
    pub fn resolve_node_id(&self, name: &str) -> String {
        let found = self.node(name).or_else(|| self.nodes.iter().find(|n| n.label == name));
        found.map_or(name, |n| &n.id).to_string()
    }
}
