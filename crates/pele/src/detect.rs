use crate::js;

/// A diagram's type, by Pele's name and by the one Mermaid reports, such as `flowchart-v2` for `graph TD`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Detected {
    pub kind: &'static str,
    pub mermaid_type: &'static str,
}

// What follows the keyword.
#[derive(Clone, Copy)]
enum Then {
    Any,
    // `\b`
    Boundary,
    // Whitespace, the end, or this character.
    SpaceOr(char),
    Space,
}

use Then::{Any, Boundary, Space, SpaceOr};

// Mermaid's detectors, in the order Mermaid registers them. The first match wins.
const DETECTORS: &[(&str, &str, &[&str], bool, Then)] = &[
    ("flowchart", "flowchart-elk", &["flowchart-elk"], false, Any),
    ("mindmap", "mindmap", &["mindmap"], false, Any),
    ("architecture", "architecture", &["architecture"], false, Any),
    ("agentflow", "agentflow", &["agentflow-beta"], false, Boundary),
    ("c4", "c4", &["C4Context", "C4Container", "C4Component", "C4Dynamic", "C4Deployment"], false, Any),
    ("kanban", "kanban", &["kanban"], false, Any),
    ("class", "classDiagram", &["classDiagram"], false, Any),
    ("er", "er", &["erDiagram"], false, Any),
    ("gantt", "gantt", &["gantt"], false, Any),
    ("info", "info", &["info"], false, Any),
    ("pie", "pie", &["pie"], false, Any),
    ("requirement", "requirement", &["requirement"], false, Any),
    ("sequence", "sequence", &["sequenceDiagram"], false, Any),
    ("swimlane", "swimlane", &["swimlane-beta"], false, Boundary),
    ("flowchart", "flowchart-v2", &["graph", "flowchart"], false, Any),
    ("timeline", "timeline", &["timeline"], false, Any),
    ("gitGraph", "gitGraph", &["gitGraph"], false, Any),
    ("state", "stateDiagram", &["stateDiagram"], false, Any),
    ("journey", "journey", &["journey"], false, Any),
    ("quadrantChart", "quadrantChart", &["quadrantChart"], false, Any),
    ("sankey", "sankey", &["sankey"], false, Any),
    ("packet", "packet", &["packet"], false, Any),
    ("xychart", "xychart", &["xychart"], false, Any),
    ("block", "block", &["block"], false, Any),
    ("eventmodeling", "eventmodeling", &["eventmodeling"], false, Any),
    ("treeView", "treeView", &["treeView-beta"], false, Any),
    ("radar", "radar", &["radar-beta"], false, Any),
    ("ishikawa", "ishikawa", &["ishikawa"], true, Boundary),
    ("treemap", "treemap", &["treemap"], false, Any),
    ("railroad", "railroad", &["railroad-beta"], true, Any),
    ("railroad", "railroadEbnf", &["railroad-ebnf-beta"], true, Any),
    ("railroad", "railroadAbnf", &["railroad-abnf-beta"], true, Any),
    ("railroad", "railroadPeg", &["railroad-peg-beta"], true, Any),
    ("venn", "venn", &["venn-beta"], false, Any),
    ("wardley", "wardley", &["wardley-beta"], true, Any),
    ("cynefin", "cynefin", &["cynefin-beta"], false, SpaceOr(':')),
    ("usecase", "usecase", &["usecase-beta"], false, Space),
];

/// The type of a diagram whose source has been preprocessed.
pub fn detect_diagram(cleaned: &str) -> Option<Detected> {
    let text = js::trim_start(cleaned);
    let starts = |keyword: &str, any_case: bool, then: Then| {
        let Some((head, rest)) = text.split_at_checked(keyword.len()) else { return false };
        let next = rest.chars().next();
        let same = if any_case { head.eq_ignore_ascii_case(keyword) } else { head == keyword };
        same && match then {
            Any => true,
            Boundary => !next.is_some_and(js::is_word),
            Space => next.is_none_or(js::is_space),
            SpaceOr(other) => next.is_none_or(|c| js::is_space(c) || c == other),
        }
    };
    DETECTORS
        .iter()
        .find(|(_, _, keywords, any_case, then)| keywords.iter().any(|k| starts(k, *any_case, *then)))
        .map(|&(kind, mermaid_type, ..)| Detected { kind, mermaid_type })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_keyword_and_what_follows_it_decide_the_type() {
        let name = |s| detect_diagram(s).map(|d| d.mermaid_type);
        assert_eq!(name("\n  graph TD"), Some("flowchart-v2"));
        assert_eq!(name("flowchart-elk TD"), Some("flowchart-elk"));
        assert_eq!(name("Ishikawa-beta"), Some("ishikawa"));
        assert_eq!(name("ishikawas"), None);
        assert_eq!(name("RAILROAD-PEG-beta"), Some("railroadPeg"));
        assert_eq!(name("Pie"), None);
        assert_eq!(name("cynefin-beta:"), Some("cynefin"));
        assert_eq!(name("usecase-beta:"), None);
        assert_eq!(name("usecase-beta"), Some("usecase"));
    }
}
