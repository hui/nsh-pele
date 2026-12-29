use super::builder::{Annotation, Axes, Class, Flow, Force, Link, Note, NodeUpdate, Trend, WardleyBuilder};
use super::parser::{LabelAst, WardleyAst};
use crate::error::{PeleError, Result};
use crate::js;
use crate::svg::root::Accessible;

pub struct WardleyModel {
    pub title: Option<String>,
    pub acc: Accessible,
    pub map: WardleyBuilder,
}

// Values up to 1 are fractions; larger ones are already percentages.
fn to_percent(value: f64, context: &str) -> Result<f64> {
    let normalized = if value <= 1.0 { value * 100.0 } else { value };
    if normalized < 0.0 || normalized > 100.0 {
        return Err(PeleError::semantic(text!(
            "{context} must be between 0-1 (decimal) or 0-100 (percentage). Received: {}",
            js::string(value)
        )));
    }
    Ok(normalized)
}

fn to_coordinates(visibility: f64, evolution: f64, context: &str) -> Result<(f64, f64)> {
    let x = to_percent(evolution, &text!("{context} evolution"))?;
    Ok((x, to_percent(visibility, &text!("{context} visibility"))?))
}

fn flow_from_port(port: Option<&str>) -> Option<Flow> {
    match port? {
        "+<>" => Some(Flow::Bidirectional),
        "+<" => Some(Flow::Backward),
        "+>" => Some(Flow::Forward),
        _ => None,
    }
}

fn flow_from_arrow(arrow: Option<&str>) -> (Option<Flow>, Option<String>) {
    let Some(arrow) = arrow.filter(|arrow| arrow.starts_with('+')) else { return (None, None) };
    let end = js::index_of(arrow, "'", 2);
    let label = match end {
        Some(end) if arrow.as_bytes().get(1) == Some(&b'\'') => Some(arrow[2..end].to_string()),
        _ => None,
    };
    let flow = if arrow.contains("<>") {
        Some(Flow::Bidirectional)
    } else if arrow.contains('<') {
        Some(Flow::Backward)
    } else if arrow.contains('>') {
        Some(Flow::Forward)
    } else {
        None
    };
    (flow, label)
}

fn offsets(label: &Option<LabelAst>) -> (Option<f64>, Option<f64>) {
    label.as_ref().map_or((None, None), |label| (Some(label.x), Some(label.y)))
}

// Mermaid's populateDb: fills the builder from the syntax tree, in Mermaid's order.
fn populate(ast: &WardleyAst, db: &mut WardleyBuilder) -> Result<()> {
    if let Some(size) = ast.size {
        db.size = Some(size);
    }

    if let Some(stages) = &ast.evolution {
        db.axes = Some(Axes {
            stages: stages
                .iter()
                .map(|stage| match stage.second_name.as_deref().filter(|name| !name.is_empty()) {
                    Some(second) => text!("{} / {}", js::trim(&stage.name), js::trim(second)),
                    None => js::trim(&stage.name).to_string(),
                })
                .collect(),
            stage_boundaries: stages.iter().filter_map(|stage| stage.boundary).collect(),
        });
    }

    for (name, visibility, evolution) in &ast.anchors {
        let (x, y) = to_coordinates(*visibility, *evolution, &text!("Anchor \"{name}\""))?;
        db.add_node(NodeUpdate {
            id: name.clone(),
            label: name.clone(),
            x,
            y,
            class: Class::Anchor,
            label_offset_x: None,
            label_offset_y: None,
            inertia: None,
            source_strategy: None,
        });
    }

    for component in &ast.components {
        let (x, y) = to_coordinates(component.visibility, component.evolution, &text!("Component \"{}\"", component.name))?;
        let (label_offset_x, label_offset_y) = offsets(&component.label);
        db.add_node(NodeUpdate {
            id: component.name.clone(),
            label: component.name.clone(),
            x,
            y,
            class: Class::Component,
            label_offset_x,
            label_offset_y,
            inertia: Some(component.inertia),
            source_strategy: Some(component.strategy.clone()),
        });
    }

    for (text, visibility, evolution) in &ast.notes {
        let (x, y) = to_coordinates(*visibility, *evolution, &text!("Note \"{text}\""))?;
        db.notes.push(Note { text: text.clone(), x, y });
    }

    for (parent, components) in &ast.pipelines {
        let Some(y) = db.node(parent).map(|node| node.y) else {
            return Err(PeleError::semantic(text!("Pipeline \"{parent}\" must reference an existing component with coordinates.")));
        };
        db.start_pipeline(parent);
        for component in components {
            let id = text!("{parent}_{}", component.name);
            let (label_offset_x, label_offset_y) = offsets(&component.label);
            let x = to_percent(component.evolution, &text!("Pipeline component \"{}\" evolution", component.name))?;
            db.add_node(NodeUpdate {
                id: id.clone(),
                label: component.name.clone(),
                x,
                y,
                class: Class::PipelineComponent,
                label_offset_x,
                label_offset_y,
                inertia: Some(false),
                source_strategy: Some(None),
            });
            db.add_pipeline_component(parent, &id);
        }
    }

    for link in &ast.links {
        let dashed = link.arrow.as_deref().is_some_and(|arrow| arrow.contains("-.->") || arrow.contains(".-."));
        let (arrow_flow, arrow_label) = flow_from_arrow(link.arrow.as_deref());
        let flow = flow_from_port(link.from_port.as_deref()).or(flow_from_port(link.to_port.as_deref())).or(arrow_flow);
        let (source, target) = (db.resolve_node_id(&link.from), db.resolve_node_id(&link.to));
        db.links.push(Link { source, target, dashed, label: arrow_label.or_else(|| link.link_label.clone()), flow });
    }

    for (component, target) in &ast.evolves {
        if let Some(y) = db.node(component).map(|node| node.y) {
            let target_x = to_percent(*target, &text!("Evolve target for \"{component}\""))?;
            db.add_trend(Trend { node_id: component.clone(), target_x, target_y: y });
        }
    }

    if let Some(&(x, y)) = ast.annotations.first() {
        db.annotations_box = Some(to_coordinates(x, y, "Annotations box")?);
    }

    for annotation in &ast.annotation {
        let (x, y) = to_coordinates(annotation.x, annotation.y, &text!("Annotation {}", js::string(annotation.number)))?;
        db.annotations.push(Annotation { number: annotation.number, x, y, text: annotation.text.clone() });
    }

    for (forces, list, kind) in [(&mut db.accelerators, &ast.accelerators, "Accelerator"), (&mut db.deaccelerators, &ast.deaccelerators, "Deaccelerator")]
    {
        for force in list {
            let (x, y) = to_coordinates(force.x, force.y, &text!("{kind} \"{}\"", force.name))?;
            forces.push(Force { name: force.name.clone(), x, y });
        }
    }
    Ok(())
}

pub fn build_wardley(ast: WardleyAst, title: Option<String>) -> Result<WardleyModel> {
    let mut map = WardleyBuilder::default();
    populate(&ast, &mut map)?;
    let (title, acc) = ast.titles.finish(title);
    Ok(WardleyModel { title, acc, map })
}
