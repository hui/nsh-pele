use super::db::normalize_text;
use super::layout::{Circle, Spot, find_spot, layout_circles, region_path};
use super::{Venn, json_list};
use crate::js;
use crate::svg::builder::{esc_text, label_svg, num};
use crate::svg::ink::ink;
use crate::svg::root::{Accessible, svg_document};
use crate::svg::theme::{ResolvedStyle, resolve_style, series_color};
use crate::svg::title::TITLE_ATTRS;
use crate::text::label::{Label, layout_label};
use crate::text::measurer::{TextMeasurer, style};
use crate::types::{RenderOptions, Rendered};
use crate::util::hash::HashMap;

const RADIUS: f64 = 100.0;
const MAX_GROWTH: f64 = 1.6;

struct Line {
    id: Option<String>,
    raw: String,
    size: f64,
    base: u32,
    label: Label,
}

struct Region {
    sets: Vec<String>,
    inside: Vec<usize>,
    spot: Spot,
    // What is written in the region: its label first, then its texts. The id is that of a text.
    lines: Vec<Line>,
    style: ResolvedStyle,
    // Whether its text is written across other circles.
    across: bool,
}

// One key for a list of set ids. Ids may hold any character, so they are not simply joined.
fn key_of(ids: &[String]) -> String {
    match ids {
        [only] => only.clone(),
        _ => json_list(ids),
    }
}

/// A `Map`: its keys stay in the order they were first set.
struct Ordered<V> {
    keys: HashMap<String, usize>,
    entries: Vec<(String, V)>,
}

impl<V> Ordered<V> {
    fn new() -> Self {
        Ordered { keys: HashMap::default(), entries: Vec::new() }
    }

    fn get(&self, key: &str) -> Option<&V> {
        self.keys.get(key).map(|&k| &self.entries[k].1)
    }

    fn get_mut(&mut self, key: &str) -> Option<&mut V> {
        self.keys.get(key).map(|&k| &mut self.entries[k].1)
    }

    fn entry(&mut self, key: String, make: impl FnOnce() -> V) -> &mut V {
        let len = self.entries.len();
        let k = *self.keys.entry(key.clone()).or_insert(len);
        if k == len {
            self.entries.push((key, make()));
        }
        &mut self.entries[k].1
    }

    fn set(&mut self, key: String, value: V) {
        match self.keys.get(&key) {
            Some(&k) => self.entries[k].1 = value,
            None => {
                self.keys.insert(key.clone(), self.entries.len());
                self.entries.push((key, value));
            }
        }
    }

    fn values(&self) -> impl Iterator<Item = &V> {
        self.entries.iter().map(|(_, v)| v)
    }
}

pub fn render_venn(model: &Venn, options: &RenderOptions) -> Rendered {
    let size = options.font_size.unwrap_or(16.0);
    let small = js::round(size * 0.875);
    let tiny = js::round(size * 0.8125);
    let measurer = options.measurer();
    let measurer: &dyn TextMeasurer = &*measurer;
    let pad = options.padding.unwrap_or(8.0);
    let no_style = resolve_style::<&str>(&[]);

    let circles = layout_circles(&model.subsets);
    let index: HashMap<&str, usize> = circles.iter().enumerate().map(|(i, c)| (c.id.as_str(), i)).collect();

    // Styles for the same targets add up, later declarations winning.
    let mut styles: Ordered<Vec<(String, String)>> = Ordered::new();
    for declared in &model.styles {
        let merged = styles.entry(key_of(&declared.targets), Vec::new);
        for (property, value) in &declared.styles {
            match merged.iter_mut().find(|(p, _)| p == property) {
                Some(slot) => slot.1 = value.clone(),
                None => merged.push((property.clone(), value.clone())),
            }
        }
    }
    let style_of = |key: &str| match styles.get(key) {
        None => no_style.clone(),
        Some(declared) => resolve_style(&declared.iter().map(|(p, v)| text!("{p}:{v}")).collect::<Vec<_>>()),
    };

    // Circles that touch each circle; only those can cut into a region of it.
    let mut neighbors: Vec<Vec<usize>> = vec![Vec::new(); circles.len()];
    for a in 0..circles.len() {
        for b in a + 1..circles.len() {
            if js::hypot(circles[a].x - circles[b].x, circles[a].y - circles[b].y) < circles[a].r + circles[b].r {
                neighbors[a].push(b);
                neighbors[b].push(a);
            }
        }
    }

    // One region for each set and each stated overlap; a later statement about the same sets replaces an earlier one.
    let mut stated: Ordered<&super::Subset> = Ordered::new();
    for subset in &model.subsets {
        stated.set(key_of(&subset.sets), subset);
    }
    let mut regions: Ordered<Region> = Ordered::new();
    for (key, subset) in &stated.entries {
        let mut sets: Vec<String> = Vec::new();
        for id in &subset.sets {
            if !sets.contains(id) {
                sets.push(id.clone());
            }
        }
        let inside: Vec<usize> = sets.iter().map(|id| index[id.as_str()]).collect();
        let mut smallest = inside[0];
        for &i in &inside {
            if circles[i].r < circles[smallest].r {
                smallest = i;
            }
        }
        let style = style_of(key);
        let text = subset.label.clone().or_else(|| (subset.sets.len() == 1).then(|| subset.sets[0].clone()));
        let base = if style.bold { style::BOLD } else { 0 } | if style.italic { style::ITALIC } else { 0 };
        let others: Vec<usize> = neighbors[smallest].iter().copied().filter(|i| !inside.contains(i)).collect();
        let mut spot = find_spot(&circles, &inside, &others);
        // A region that other circles cover, or all but cover, is written across them instead.
        let across = !others.is_empty() && spot.margin < circles[smallest].r * 0.2;
        if across {
            spot = find_spot(&circles, &inside, &[]);
        }
        let mut lines = Vec::new();
        if let Some(text) = text.filter(|text| !text.is_empty()) {
            let font_size = if sets.len() == 1 { size } else { small };
            let label = layout_label(&text, false, measurer, font_size, 4000.0, base);
            lines.push(Line { id: None, raw: text, size: font_size, base, label });
        }
        regions.set(key.clone(), Region { sets, inside, spot, lines, style, across });
    }
    for node in &model.text_nodes {
        let raw = node.label.clone().unwrap_or_else(|| node.id.clone());
        if let Some(region) = regions.get_mut(&key_of(&node.sets)) {
            let label = layout_label(&raw, false, measurer, tiny, 4000.0, 0);
            region.lines.push(Line { id: Some(node.id.clone()), raw, size: tiny, base: 0, label });
        }
    }

    // Lengths so far are in units of the layout. The scale gives the largest circle a set radius,
    // and grows, within limits, until every region holds what is written in it.
    let largest = circles.iter().fold(0.0, |largest, c| if c.r > largest { c.r } else { largest });
    let mut scale = if largest > 0.0 { RADIUS / largest } else { 1.0 };
    let mut growth: f64 = 1.0;
    for region in regions.values() {
        if region.spot.margin <= 0.0 {
            continue;
        }
        let mut width: f64 = 0.0;
        let mut height = 0.0;
        for line in &region.lines {
            width = js::max(width, line.label.width);
            height += line.label.height;
        }
        let need = js::hypot(width, height) / 2.0 + 4.0;
        growth = js::max(growth, js::min(need / (region.spot.margin * scale), MAX_GROWTH));
    }
    scale *= growth;

    // What is still too wide for its region is wrapped to it.
    for (_, region) in &mut regions.entries {
        let room = js::max(region.spot.margin * scale * 1.8, 72.0);
        for line in &mut region.lines {
            if line.label.width > room {
                line.label = layout_label(&line.raw, false, measurer, line.size, room, line.base);
            }
        }
    }

    let mut min_x = f64::INFINITY;
    let mut min_y = f64::INFINITY;
    let mut max_x = f64::NEG_INFINITY;
    let mut max_y = f64::NEG_INFINITY;
    for c in &circles {
        min_x = js::min(min_x, (c.x - c.r) * scale);
        min_y = js::min(min_y, (c.y - c.r) * scale);
        max_x = js::max(max_x, (c.x + c.r) * scale);
        max_y = js::max(max_y, (c.y + c.r) * scale);
    }
    for region in regions.values() {
        let mut wide: f64 = 0.0;
        let mut tall = 0.0;
        for line in &region.lines {
            wide = js::max(wide, line.label.width);
            tall += line.label.height;
        }
        min_x = js::min(min_x, region.spot.x * scale - wide / 2.0);
        max_x = js::max(max_x, region.spot.x * scale + wide / 2.0);
        min_y = js::min(min_y, region.spot.y * scale - tall / 2.0);
        max_y = js::max(max_y, region.spot.y * scale + tall / 2.0);
    }
    if circles.is_empty() {
        (min_x, min_y, max_x, max_y) = (0.0, 0.0, 0.0, 0.0);
    }

    let title = layout_label(model.title.as_deref().map(normalize_text).unwrap_or_default(), false, measurer, size, 4000.0, style::BOLD);
    let title_height = if title.height > 0.0 { title.height + 12.0 } else { 0.0 };
    let inner = js::max(max_x - min_x, title.width);
    let ox = pad + (inner - (max_x - min_x)) / 2.0 - min_x;
    let oy = pad + title_height - min_y;
    let width = (inner + 2.0 * pad).ceil();
    let height = (max_y - min_y + title_height + 2.0 * pad).ceil();
    let placed: Vec<Circle> = circles.iter().map(|c| Circle { id: c.id.clone(), x: c.x * scale + ox, y: c.y * scale + oy, r: c.r * scale }).collect();

    let mut sets = String::new();
    for (i, c) in placed.iter().enumerate() {
        let color = series_color(i);
        let shape = regions.get(&c.id).map_or("", |region| region.style.shape.as_str());
        put!(
            sets,
            r#"<circle class="pele-venn-set" data-id="{}" cx="{}" cy="{}" r="{}" fill="{color}" fill-opacity="0.2" stroke="{color}"{shape}/>"#,
            esc_text(&c.id),
            num(c.x),
            num(c.y),
            num(c.r)
        );
    }

    let painted: Vec<&Region> = regions.values().filter(|r| r.sets.len() > 1 && !r.style.shape.is_empty()).collect();
    // The fill under a region's text is the last overlap drawn over all of it, or its own circle when the style sets an opacity.
    let under = |region: &Region| -> String {
        if region.across {
            return String::new();
        }
        let shape = &region.style.shape;
        let mut fill =
            if region.sets.len() == 1 && (shape.contains("\"fill-opacity:") || shape.contains(";fill-opacity:")) { shape.clone() } else { String::new() };
        for other in &painted {
            if other.sets.iter().all(|id| region.sets.contains(id)) {
                fill = other.style.shape.clone();
            }
        }
        fill
    };

    let mut overlaps = String::new();
    let mut labels = String::new();
    for region in regions.values() {
        let id = esc_text(&region.sets.join("|"));
        // An overlap is only drawn when a style gives it a look of its own; otherwise the circles show it.
        if region.sets.len() > 1 && !region.style.shape.is_empty() {
            let inside: Vec<Circle> = region.inside.iter().map(|&i| placed[i].clone()).collect();
            let d = region_path(&inside);
            if !d.is_empty() {
                put!(overlaps, r#"<path class="pele-venn-overlap" data-id="{id}" d="{d}" fill="none"{}/>"#, region.style.shape);
            }
        }
        let total = region.lines.iter().fold(0.0, |total, line| total + line.label.height);
        if total == 0.0 {
            continue;
        }
        let x = region.spot.x * scale + ox;
        let mut y = region.spot.y * scale + oy - total / 2.0;
        let fill = under(region);
        let mut content = String::new();
        for line in &region.lines {
            let own = match &line.id {
                None => region.style.text.clone(),
                Some(id) => style_of(id).text,
            };
            let color = ink(&fill, &own);
            let attrs = match &line.id {
                None => text!(
                    r#" class="pele-label"{}{}{own}"#,
                    if line.size == size { String::new() } else { text!(r#" font-size="{}""#, js::string(line.size)) },
                    color.map_or(String::new(), |color| text!(r#" fill="{color}""#))
                ),
                Some(text_id) => text!(
                    r#" class="pele-venn-text" data-id="{}" font-size="{}" fill="{}"{own}"#,
                    esc_text(text_id),
                    js::string(tiny),
                    color.unwrap_or("var(--_m)")
                ),
            };
            content += &label_svg(&line.label, x, y + line.label.height / 2.0, &attrs, None);
            y += line.label.height;
        }
        put!(labels, r#"<g class="pele-venn-region" data-id="{id}">{content}</g>"#);
    }

    let mut content = label_svg(&title, width / 2.0, pad + title.height / 2.0, TITLE_ATTRS, None);
    put!(content, r#"<g class="pele-venn-sets">{sets}</g>"#);
    if !overlaps.is_empty() {
        put!(content, r#"<g class="pele-venn-overlaps">{overlaps}</g>"#);
    }
    if !labels.is_empty() {
        put!(content, r#"<g class="pele-venn-labels">{labels}</g>"#);
    }
    let svg = svg_document("venn", width, height, size, options, &Accessible::default(), &content);
    Rendered { svg, width, height, links: Vec::new() }
}
