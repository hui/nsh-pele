use super::builder::{label_svg, num};
use crate::js;
use crate::layout::compound::CNode;
use crate::text::label::Label;
use crate::types::IconResolver;
use crate::util::hash::HashMap;

/// The x of every route point, by its rounded y: the edges that cross a cluster's top border.
#[derive(Default)]
pub struct Crossings(HashMap<i64, Vec<f64>>);

impl Crossings {
    pub fn mark(&mut self, route: &[[f64; 3]]) {
        for &[x, y, _] in route {
            self.0.entry(js::round(y) as i64).or_default().push(x);
        }
    }

    // Those on the top border of a cluster, between its sides.
    fn on_top(&self, c: &CNode) -> Option<impl Iterator<Item = f64> + Clone> {
        let left = c.x - c.w / 2.0;
        let right = left + c.w;
        let xs = self.0.get(&(js::round(c.y - c.h / 2.0) as i64))?;
        Some(xs.iter().copied().filter(move |&x| x > left && x < right))
    }

    /// Picks where a cluster title sits along the top edge so that edges entering there do not cross it.
    pub fn title_x(&self, c: &CNode, width: f64, pad: f64) -> f64 {
        if width == 0.0 {
            return c.x;
        }
        let left = c.x - c.w / 2.0;
        let half = width / 2.0;
        let candidates = [left + pad - 6.0 + half, c.x, left + c.w - pad + 6.0 - half];
        let Some(xs) = self.on_top(c) else { return candidates[0] };
        let mut best = candidates[0];
        let mut best_gap = -1.0;
        for x in candidates {
            let gap = xs.clone().map(|cx| (cx - x).abs() - half).fold(f64::INFINITY, f64::min);
            if gap >= 6.0 {
                return x;
            }
            if gap > best_gap + 0.5 {
                best_gap = gap;
                best = x;
            }
        }
        best
    }

    /// Whether an edge that enters at the top runs through a title placed at `x`.
    pub fn cross_title(&self, c: &CNode, width: f64, x: f64) -> bool {
        width > 0.0 && self.on_top(c).is_some_and(|mut xs| xs.any(|cx| (cx - x).abs() < width / 2.0 + 4.0))
    }
}

/// A title that an edge runs through, to be drawn over the edges: the text, on an outline in the
/// color of the cluster behind it, so that only the line is seen to stop short of the letters.
/// `nodes` and `index` find how many clusters deep the title is, each of which tints the background.
/// `id` is written as it is.
pub fn struck_title(
    label: &Label, (x, y): (f64, f64), attrs: &str, id: &str, nodes: &[CNode], index: usize, icons: Option<&IconResolver>,
) -> String {
    let depth = std::iter::successors(Some(index), |&p| nodes[p].parent).take(8).count();
    // Each cluster is half its fill over what is behind it.
    let share = num(100.0 * (1.0 - 0.5f64.powi(depth as i32)));
    let outline = text!(
        r#" fill="none" stroke="color-mix(in srgb,var(--_a) {share}%,var(--_bg))" stroke-width="5" stroke-linejoin="round""#
    );
    text!(
        r#"<g class="pele-cluster-title" data-id="{id}">{}{}</g>"#,
        label_svg(label, x, y, &outline, icons),
        label_svg(label, x, y, attrs, icons)
    )
}
