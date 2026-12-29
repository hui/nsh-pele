use super::parser::Ast;
use crate::error::{PeleError, Result, locate};
use crate::js;
use crate::svg::root::Accessible;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Ui,
    Processor,
    Command,
    ReadModel,
    Event,
}

impl Kind {
    fn named(name: &str) -> Kind {
        match name {
            "ui" => Kind::Ui,
            "pcr" | "processor" => Kind::Processor,
            "rmo" | "readmodel" => Kind::ReadModel,
            "cmd" | "command" => Kind::Command,
            _ => Kind::Event,
        }
    }

    pub fn class(self) -> &'static str {
        match self {
            Kind::Ui => "ui",
            Kind::Processor => "processor",
            Kind::Command => "command",
            Kind::ReadModel => "readmodel",
            Kind::Event => "event",
        }
    }

    // [first index, label, label prefix for a namespace]
    fn group(self) -> (usize, &'static str, &'static str) {
        match self {
            Kind::Ui | Kind::Processor => (0, "UI/Automation", "UI/A: "),
            Kind::Event => (200, "Events", "Stream: "),
            Kind::Command | Kind::ReadModel => (100, "Command/Read Model", "C/RM: "),
        }
    }
}

pub struct Lane {
    // Mermaid's ordering key: 0 for UI/Automation, 100 for Command/Read Model, 200 for Events,
    // and the next free number after those for each namespace.
    index: usize,
    pub label: String,
}

pub struct EmBox {
    // The frame number as written, such as "01".
    pub id: String,
    pub kind: Kind,
    pub name: String,
    pub reset: bool,
    // Index into `lanes`.
    pub lane: usize,
    // Example data from the frame or from the data block it refers to.
    pub data: String,
}

pub struct Specification {
    pub frame: String,
    pub given: Vec<String>,
    pub when: Vec<String>,
    pub then: Vec<String>,
}

pub struct EventModel {
    pub title: Option<String>,
    pub acc: Accessible,
    pub boxes: Vec<EmBox>,
    // Sorted from top to bottom.
    pub lanes: Vec<Lane>,
    // Indices into `boxes` of the source and the target.
    pub relations: Vec<(usize, usize)>,
    // The frame of each note and its text.
    pub notes: Vec<(String, String)>,
    pub specifications: Vec<Specification>,
}

// The text between the outer braces, without the indentation its lines share.
fn block_text(raw: &str) -> String {
    let open = raw.find('{');
    let close = raw.rfind('}');
    let inner = match (open, close) {
        (Some(open), Some(close)) if close > open => &raw[open + 1..close],
        (None, _) if js::len16(raw) >= 2 => {
            let first = raw.chars().next().map_or(0, char::len_utf8);
            let last = raw.chars().next_back().map_or(0, char::len_utf8);
            raw.get(first..raw.len() - last).unwrap_or_default()
        }
        _ => "",
    };
    let inner = inner.replace('\r', "");
    let mut lines: Vec<&str> = inner.split('\n').collect();
    while lines.first().is_some_and(|line| js::trim(line).is_empty()) {
        lines.remove(0);
    }
    while lines.last().is_some_and(|line| js::trim(line).is_empty()) {
        lines.pop();
    }
    let indent = lines.iter().filter(|line| !js::trim(line).is_empty()).map(|line| js::len16(line) - js::len16(js::trim_start(line))).min();
    // Only whitespace is cut, and each of its characters is one code unit.
    let indent = indent.unwrap_or(usize::MAX);
    let lines: Vec<&str> = lines
        .iter()
        .map(|line| js::trim_end(line.char_indices().nth(indent).map_or("", |(at, _)| &line[at..])))
        .collect();
    lines.join("\n")
}

pub fn build_event_model(ast: Ast, src: &str, title: Option<String>) -> Result<EventModel> {
    let mut ids: Vec<&str> = Vec::new();
    for frame in &ast.frames {
        if ids.contains(&frame.name.as_str()) {
            let line = locate(src, frame.offset).line;
            let mut error = PeleError::semantic(text!("Duplicate event modeling frame ID \"{}\" on line {line}", frame.name));
            error.line = line;
            return Err(error);
        }
        ids.push(&frame.name);
    }

    let data = |name: &str| ast.data.iter().find(|(n, _)| n == name).map(|(_, value)| value);

    // One lane per group, and one more per namespace within a group.
    let mut lanes: Vec<((usize, Option<String>), Lane)> = Vec::new();
    let mut next: Vec<(usize, usize)> = Vec::new();
    let mut lane = |kind: Kind, namespace: Option<&str>| {
        let (first, label, prefix) = kind.group();
        if let Some(found) = lanes.iter().position(|((group, name), _)| *group == first && name.as_deref() == namespace) {
            return found;
        }
        let mut index = first;
        if namespace.is_some() {
            index = match next.iter_mut().find(|(group, _)| *group == first) {
                Some((_, slot)) => {
                    *slot += 1;
                    *slot - 1
                }
                None => {
                    next.push((first, first + 2));
                    first + 1
                }
            };
        }
        let label = namespace.map_or(label.to_string(), |namespace| prefix.to_string() + namespace);
        lanes.push(((first, namespace.map(String::from)), Lane { index, label }));
        lanes.len() - 1
    };

    let mut boxes: Vec<EmBox> = Vec::new();
    let mut relations = Vec::new();
    for (index, frame) in ast.frames.iter().enumerate() {
        // Only a two-part name has a namespace.
        let parts: Vec<&str> = frame.entity.split('.').collect();
        let namespace = if parts.len() == 2 { Some(parts[0]) } else { None };
        let kind = Kind::named(&frame.entity_type);
        let mut text = frame.inline.as_deref().map(block_text);
        if let Some(block) = frame.data_reference.as_deref().and_then(data) {
            text = Some(block_text(block));
        }
        let name = if parts.len() == 2 { parts[1] } else { &frame.entity };
        let reset = frame.reset;
        let lane = lane(kind, namespace);
        boxes.push(EmBox { id: frame.name.clone(), kind, name: name.to_string(), reset, lane, data: text.unwrap_or_default() });
        let target = boxes.len() - 1;

        if !frame.sources.is_empty() {
            // Sources connect in frame order, and only frames that already have a box.
            for (source, b) in boxes.iter().enumerate() {
                if frame.sources.contains(&b.id) {
                    relations.push((source, target));
                }
            }
        } else if index > 0 && !reset {
            // Otherwise the nearest earlier frame in another lane feeds this one.
            if let Some(source) = (0..index).rev().find(|&i| boxes[i].lane != lane) {
                relations.push((source, target));
            }
        }
    }

    // Sorted by index, each box's lane is renumbered by its place in that order.
    let mut order: Vec<usize> = (0..lanes.len()).collect();
    order.sort_by_key(|&i| lanes[i].1.index);
    let mut place = vec![0; lanes.len()];
    for (at, &i) in order.iter().enumerate() {
        place[i] = at;
    }
    for b in &mut boxes {
        b.lane = place[b.lane];
    }
    let mut lanes: Vec<Option<Lane>> = lanes.into_iter().map(|(_, lane)| Some(lane)).collect();
    let lanes: Vec<Lane> = order.iter().filter_map(|&i| lanes[i].take()).collect();

    let (title, acc) = ast.titles.finish(title);
    Ok(EventModel {
        title,
        acc,
        boxes,
        lanes,
        relations,
        notes: ast.notes.iter().map(|(frame, text)| (frame.clone(), block_text(text))).collect(),
        specifications: ast
            .gwts
            .into_iter()
            .map(|gwt| Specification { frame: gwt.frame, given: gwt.given, when: gwt.when, then: gwt.then })
            .collect(),
    })
}
