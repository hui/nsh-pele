mod common;
#[cfg(any(every_diagram, feature = "agentflow"))]
mod agentflow;
#[cfg(any(every_diagram, feature = "architecture"))]
mod architecture;
#[cfg(any(every_diagram, feature = "block"))]
mod block;
#[cfg(any(every_diagram, feature = "c4"))]
mod c4;
#[cfg(any(every_diagram, feature = "class"))]
mod class;
#[cfg(any(every_diagram, feature = "cynefin"))]
mod cynefin;
#[cfg(any(every_diagram, feature = "er"))]
mod er;
#[cfg(any(every_diagram, feature = "eventmodeling"))]
mod eventmodeling;
#[cfg(any(every_diagram, feature = "flowchart"))]
mod flowchart;
#[cfg(any(every_diagram, feature = "gantt"))]
mod gantt;
#[cfg(any(every_diagram, feature = "git"))]
mod git;
#[cfg(any(every_diagram, feature = "info"))]
mod info;
#[cfg(any(every_diagram, feature = "ishikawa"))]
mod ishikawa;
#[cfg(any(every_diagram, feature = "journey"))]
mod journey;
#[cfg(any(every_diagram, feature = "kanban"))]
mod kanban;
#[cfg(any(every_diagram, feature = "mindmap"))]
mod mindmap;
#[cfg(any(every_diagram, feature = "packet"))]
mod packet;
#[cfg(any(every_diagram, feature = "pie"))]
mod pie;
#[cfg(any(every_diagram, feature = "quadrant"))]
mod quadrant;
#[cfg(any(every_diagram, feature = "radar"))]
mod radar;
#[cfg(any(every_diagram, feature = "railroad"))]
mod railroad;
#[cfg(any(every_diagram, feature = "requirement"))]
mod requirement;
#[cfg(any(every_diagram, feature = "sankey"))]
mod sankey;
#[cfg(any(every_diagram, feature = "sequence"))]
mod sequence;
#[cfg(any(every_diagram, feature = "state"))]
mod state;
#[cfg(any(every_diagram, feature = "swimlane"))]
mod swimlane;
#[cfg(any(every_diagram, feature = "timeline"))]
mod timeline;
#[cfg(any(every_diagram, feature = "treemap"))]
mod treemap;
#[cfg(any(every_diagram, feature = "treeview"))]
mod treeview;
#[cfg(any(every_diagram, feature = "usecase"))]
mod usecase;
#[cfg(any(every_diagram, feature = "venn"))]
mod venn;
#[cfg(any(every_diagram, feature = "wardley"))]
mod wardley;
#[cfg(any(every_diagram, feature = "xychart"))]
mod xychart;

use crate::core::Diagram;

/// The implementation of a diagram type, by its name in `detect`.
pub fn find(kind: &str) -> Option<&'static Diagram> {
    Some(match kind {
        #[cfg(any(every_diagram, feature = "agentflow"))]
        "agentflow" => &agentflow::DIAGRAM,
        #[cfg(any(every_diagram, feature = "architecture"))]
        "architecture" => &architecture::DIAGRAM,
        #[cfg(any(every_diagram, feature = "block"))]
        "block" => &block::DIAGRAM,
        #[cfg(any(every_diagram, feature = "c4"))]
        "c4" => &c4::DIAGRAM,
        #[cfg(any(every_diagram, feature = "class"))]
        "class" => &class::DIAGRAM,
        #[cfg(any(every_diagram, feature = "cynefin"))]
        "cynefin" => &cynefin::DIAGRAM,
        #[cfg(any(every_diagram, feature = "er"))]
        "er" => &er::DIAGRAM,
        #[cfg(any(every_diagram, feature = "eventmodeling"))]
        "eventmodeling" => &eventmodeling::DIAGRAM,
        #[cfg(any(every_diagram, feature = "flowchart"))]
        "flowchart" => &flowchart::DIAGRAM,
        #[cfg(any(every_diagram, feature = "gantt"))]
        "gantt" => &gantt::DIAGRAM,
        #[cfg(any(every_diagram, feature = "git"))]
        "gitGraph" => &git::DIAGRAM,
        #[cfg(any(every_diagram, feature = "info"))]
        "info" => &info::DIAGRAM,
        #[cfg(any(every_diagram, feature = "ishikawa"))]
        "ishikawa" => &ishikawa::DIAGRAM,
        #[cfg(any(every_diagram, feature = "journey"))]
        "journey" => &journey::DIAGRAM,
        #[cfg(any(every_diagram, feature = "kanban"))]
        "kanban" => &kanban::DIAGRAM,
        #[cfg(any(every_diagram, feature = "mindmap"))]
        "mindmap" => &mindmap::DIAGRAM,
        #[cfg(any(every_diagram, feature = "packet"))]
        "packet" => &packet::DIAGRAM,
        #[cfg(any(every_diagram, feature = "pie"))]
        "pie" => &pie::DIAGRAM,
        #[cfg(any(every_diagram, feature = "quadrant"))]
        "quadrantChart" => &quadrant::DIAGRAM,
        #[cfg(any(every_diagram, feature = "radar"))]
        "radar" => &radar::DIAGRAM,
        #[cfg(any(every_diagram, feature = "railroad"))]
        "railroad" => &railroad::DIAGRAM,
        #[cfg(any(every_diagram, feature = "requirement"))]
        "requirement" => &requirement::DIAGRAM,
        #[cfg(any(every_diagram, feature = "sankey"))]
        "sankey" => &sankey::DIAGRAM,
        #[cfg(any(every_diagram, feature = "sequence"))]
        "sequence" => &sequence::DIAGRAM,
        #[cfg(any(every_diagram, feature = "state"))]
        "state" => &state::DIAGRAM,
        #[cfg(any(every_diagram, feature = "swimlane"))]
        "swimlane" => &swimlane::DIAGRAM,
        #[cfg(any(every_diagram, feature = "timeline"))]
        "timeline" => &timeline::DIAGRAM,
        #[cfg(any(every_diagram, feature = "treemap"))]
        "treemap" => &treemap::DIAGRAM,
        #[cfg(any(every_diagram, feature = "treeview"))]
        "treeView" => &treeview::DIAGRAM,
        #[cfg(any(every_diagram, feature = "usecase"))]
        "usecase" => &usecase::DIAGRAM,
        #[cfg(any(every_diagram, feature = "venn"))]
        "venn" => &venn::DIAGRAM,
        #[cfg(any(every_diagram, feature = "wardley"))]
        "wardley" => &wardley::DIAGRAM,
        #[cfg(any(every_diagram, feature = "xychart"))]
        "xychart" => &xychart::DIAGRAM,
        _ => return None,
    })
}
