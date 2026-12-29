use super::{StyleData, Subset, TextNode, Venn, compare16};
use crate::error::{PeleError, Result};
use crate::js;

// Mermaid takes one pair of quotes off an id, label or style value.
pub fn normalize_text(text: &str) -> &str {
    let trimmed = js::trim(text);
    if trimmed.len() >= 2 && trimmed.starts_with('"') && trimmed.ends_with('"') { &trimmed[1..trimmed.len() - 1] } else { trimmed }
}

fn normalize_ids(ids: &[&str]) -> Vec<String> {
    let mut sets: Vec<String> = ids.iter().map(|id| normalize_text(id).to_string()).collect();
    sets.sort_by(|a, b| compare16(a, b));
    sets
}

fn label_of(label: Option<&str>) -> Option<String> {
    label.filter(|label| !label.is_empty()).map(|label| normalize_text(label).to_string())
}

/// The model, and what the parser keeps while it reads.
pub struct Db<'v> {
    pub venn: &'v mut Venn,
    known: crate::util::hash::HashSet<String>,
    current: Option<Vec<String>>,
}

impl<'v> Db<'v> {
    pub fn new(venn: &'v mut Venn) -> Self {
        Db { venn, known: Default::default(), current: None }
    }

    // A set without a size gets 10, and an overlap of n sets 10 / n².
    pub fn add_subset_data(&mut self, ids: &[&str], label: Option<&str>, size: Option<f64>) {
        let sets = normalize_ids(ids);
        self.current = Some(sets.clone());
        if let [only] = sets.as_slice() {
            self.known.insert(only.clone());
        }
        let size = size.unwrap_or(10.0 / (ids.len() as f64).powi(2));
        self.venn.subsets.push(Subset { sets, size, label: label_of(label) });
    }

    pub fn add_text_data(&mut self, ids: &[&str], id: &str, label: Option<&str>) {
        self.venn.text_nodes.push(TextNode { sets: normalize_ids(ids), id: normalize_text(id).into(), label: label_of(label) });
    }

    pub fn add_style_data(&mut self, ids: &[&str], data: Vec<(&str, String)>) {
        let mut styles: Vec<(String, String)> = Vec::new();
        for (key, value) in data {
            let value = if value.is_empty() { value } else { normalize_text(&value).to_string() };
            match styles.iter_mut().find(|(k, _)| k == key) {
                Some(slot) => slot.1 = value,
                None => styles.push((key.into(), value)),
            }
        }
        self.venn.styles.push(StyleData { targets: normalize_ids(ids), styles });
    }

    pub fn validate_union_identifiers(&self, ids: &[&str]) -> Result<()> {
        let unknown: Vec<&str> = ids.iter().map(|id| normalize_text(id)).filter(|id| !self.known.contains(*id)).collect();
        if !unknown.is_empty() {
            return Err(PeleError::semantic(text!("unknown set identifier: {}", unknown.join(", "))));
        }
        Ok(())
    }

    pub fn current_sets(&self) -> Option<&[String]> {
        self.current.as_deref()
    }
}
