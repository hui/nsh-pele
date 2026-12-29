use super::Sankey;
use super::layout::{Alignment, LayoutOptions, SankeyLayout, layout_sankey};
use crate::diagrams::common::fit_width::{fit_width, title_room};
use crate::error::Result;
use crate::js;
use crate::svg::builder::{esc, esc_text, label_svg, num};
use crate::svg::root::{Accessible, svg_document};
use crate::svg::theme::{resolve_style, series_color};
use crate::svg::title::TITLE_ATTRS;
use crate::text::entities::decode_entities;
use crate::text::label::layout_label;
use crate::text::measurer::style;
use crate::types::{RenderOptions, Rendered};
use crate::value::{Config, Value};
use crate::util::hash::HashMap;

const LABEL_GAP: f64 = 6.0;
const VALUE_GAP: f64 = 15.0;
const LABEL_ROOM: f64 = 1.8;
const CAREFUL: usize = 300;

fn base36(mut n: u32) -> String {
    let mut digits = Vec::new();
    loop {
        digits.push(char::from_digit(n % 36, 36).unwrap_or('0'));
        n /= 36;
        if n == 0 {
            break;
        }
    }
    digits.iter().rev().collect()
}

// Two 32-bit hashes, so different gradients practically never share an id.
fn content_id(text: &str) -> String {
    let mut a: u32 = 0x811c_9dc5;
    let mut b: i32 = 5381;
    for c in text.encode_utf16() {
        a = (a ^ u32::from(c)).wrapping_mul(0x0100_0193);
        b = b.wrapping_mul(33).wrapping_add(i32::from(c));
    }
    base36(a) + &base36(b as u32)
}

fn number_option(conf: &Config, key: &str, fallback: f64, min: f64, max: f64) -> f64 {
    conf.number(key).filter(|&value| value >= min).map_or(fallback, |value| js::min(value, max))
}

fn text_option(conf: &Config, key: &str) -> String {
    match conf.get(key) {
        Some(Value::String(text)) => text.clone(),
        Some(Value::Number(n)) if n.is_finite() => js::string(*n),
        _ => String::new(),
    }
}

// Two decimals, as Mermaid shows values; numbers too large for that are left as they are.
fn rounded(value: f64) -> String {
    js::string(if value.abs() < 1e15 { js::round(value * 100.0) / 100.0 } else { value })
}

// A colour from the configuration, as an inline style that overrides the series colour.
fn fill_style(color: &Value) -> String {
    color.as_str().map_or_else(String::new, |color| resolve_style(&[text!("fill:{color}")]).shape)
}

pub fn render_sankey(model: &Sankey, config: &Config, options: &RenderOptions) -> Result<Rendered> {
    let empty = Config::new();
    let conf = config.object("sankey").unwrap_or(&empty);
    let natural = number_option(conf, "width", 600.0, 1.0, 10000.0);
    fit_width(options, natural, 160.0, |chart_width, _| draw(model, conf, options, chart_width, natural))
}

struct Placed {
    value: String,
    width: f64,
    after: bool,
    left: f64,
    y: f64,
}

// A `Map` key for a number, which treats -0 as 0 and every NaN alike.
fn key(n: f64) -> u64 {
    if n.is_nan() { f64::NAN.to_bits() } else { (n + 0.0).to_bits() }
}

fn draw(model: &Sankey, conf: &Config, options: &RenderOptions, chart_width: f64, natural: f64) -> Result<Rendered> {
    let size = options.font_size.unwrap_or(16.0);
    let least = js::round(size * 0.625);
    // Labels shrink with a chart narrowed to fit, as they would if the whole picture were scaled down.
    let mut small = js::max(least, js::round(size * 0.875 * js::min(1.0, chart_width / natural)));
    let measurer = options.measurer();
    let measurer = &*measurer;
    let pad = options.padding.unwrap_or(8.0);

    let chart_height = number_option(conf, "height", 400.0, 1.0, 10000.0);
    let node_width = js::min(number_option(conf, "nodeWidth", 10.0, 1.0, 200.0), chart_width);
    let show_values = conf.get("showValues") != Some(&Value::Bool(false));
    let prefix = decode_entities(&text_option(conf, "prefix")).into_owned();
    let suffix = decode_entities(&text_option(conf, "suffix")).into_owned();
    let outlined = conf.str("labelStyle") == Some("outlined");
    let alignment = match conf.str("nodeAlignment") {
        Some("left") => Alignment::Left,
        Some("right") => Alignment::Right,
        Some("center") => Alignment::Center,
        _ => Alignment::Justify,
    };
    let link_color = conf.str("linkColor").unwrap_or("gradient");

    let lay = |label_size: f64| -> Result<SankeyLayout> {
        layout_sankey(
            model,
            &LayoutOptions {
                width: chart_width,
                height: chart_height,
                node_width,
                node_padding: number_option(conf, "nodePadding", 12.0, 0.0, 200.0) + if show_values { VALUE_GAP } else { 0.0 },
                label_height: label_size * 1.15,
                alignment,
            },
        )
    };
    let mut layout = lay(small)?;
    // Labels also shrink with the most crowded column, so each keeps about LABEL_ROOM lines.
    let mut rows: HashMap<usize, usize> = HashMap::default();
    let mut fullest = 1;
    for node in &layout.nodes {
        let count = rows.entry(node.layer).or_default();
        *count += 1;
        fullest = fullest.max(*count);
    }
    let crowded = js::max(least, js::round(chart_height / fullest as f64 / LABEL_ROOM));
    if crowded < small {
        small = crowded;
        layout = lay(small)?;
    }
    let SankeyLayout { nodes, links } = layout;
    let line_height = small * 1.5;

    let mut custom: HashMap<&str, String> = HashMap::default();
    if let Some(colors) = conf.object("nodeColors") {
        for (id, color) in colors.iter() {
            let style = fill_style(color);
            if !style.is_empty() {
                custom.insert(id, style);
            }
        }
    }
    let node_style = |i: usize| custom.get(model.nodes[i].as_str()).map_or("", String::as_str);
    // Match the whole fill to preserve semicolons in escaped entities.
    let node_color = |i: usize| {
        let fill = node_style(i).strip_prefix(r#" style="fill:"#).and_then(|rest| rest.strip_suffix(r#";""#));
        fill.filter(|fill| !fill.contains(js::is_line_end)).map_or_else(|| series_color(i), str::to_string)
    };

    // Labels sit beside the bars, on the side that faces the middle of the chart unless that
    // side is crowded.
    let mut central = 0;
    let mut most = 0.0;
    for node in &nodes {
        if node.value > most {
            most = node.value;
            central = node.layer;
        }
    }
    let mut min_x: f64 = 0.0;
    let mut max_x = chart_width;
    let mut min_y: f64 = 0.0;
    let mut max_y = chart_height;
    let mut labels: Vec<Placed> = Vec::with_capacity(nodes.len());
    for (i, node) in nodes.iter().enumerate() {
        let name = decode_entities(&model.nodes[i]);
        let value = if show_values { text!("{prefix}{}{suffix}", rounded(node.value)) } else { String::new() };
        let width = measurer.width(&if value.is_empty() { name.to_string() } else { text!("{name} {value}") }, small, 0);
        let after = if outlined { node.layer >= central } else { node.x < chart_width / 2.0 };
        let x = if after { node.x + node_width + LABEL_GAP } else { node.x - LABEL_GAP };
        let y = node.y + node.height / 2.0;
        min_x = js::min(min_x, if after { x } else { x - width });
        max_x = js::max(max_x, if after { x + width } else { x });
        min_y = js::min(min_y, y - small * 0.75);
        max_y = js::max(max_y, y + small * 0.75);
        labels.push(Placed { value, width, after, left: if after { x } else { x - width }, y });
    }
    let careful = nodes.len() <= CAREFUL;
    // A label moves at most one line; retain two bands on each side.
    let mut bands: HashMap<u64, Vec<usize>> = HashMap::default();
    if careful {
        for (k, label) in labels.iter().enumerate() {
            let band = (label.y / line_height).floor();
            for at in [band - 2.0, band - 1.0, band, band + 1.0, band + 2.0] {
                bands.entry(key(at)).or_default().push(k);
            }
        }
    }
    let mut labels_out = String::new();
    let mut nodes_out = String::new();
    for (i, node) in nodes.iter().enumerate() {
        let id = &model.nodes[i];
        let name = decode_entities(id);
        let height = js::max(node.height, 1.0);
        put!(
            nodes_out,
            r#"<rect class="pele-sankey-node" data-id="{}" x="{}" y="{}" width="{}" height="{}" rx="{}" fill="{}"{}/>"#,
            esc_text(id),
            num(node.x),
            num(node.y),
            num(node_width),
            num(height),
            num(js::min(2.0, height / 2.0)),
            series_color(i),
            node_style(i)
        );

        let overlaps_label = |labels: &[Placed], left: f64, y: f64| {
            let width = labels[i].width;
            bands.get(&key((y / line_height).floor())).is_some_and(|nearby| {
                nearby.iter().any(|&k| {
                    let other = &labels[k];
                    k != i
                        && (other.y - y).abs() < line_height
                        && left < other.left + other.width + LABEL_GAP
                        && left + width > other.left - LABEL_GAP
                })
            })
        };
        // Try the other side, then an adjacent line when both sides are crowded.
        if careful && overlaps_label(&labels, labels[i].left, labels[i].y) {
            let label = &labels[i];
            let mut placed = None;
            'place: for dy in [0.0, -line_height, line_height] {
                for after in [label.after, !label.after] {
                    let left = if after { node.x + node_width + LABEL_GAP } else { node.x - LABEL_GAP - label.width };
                    let y = label.y + dy;
                    let (top, bottom) = (y - small * 0.75, y + small * 0.75);
                    if overlaps_label(&labels, left, y) || left < min_x || left + label.width > max_x || top < min_y || bottom > max_y {
                        continue;
                    }
                    let covers = |j: usize, bar: &super::layout::PlacedNode| {
                        j != i
                            && left < bar.x + node_width + LABEL_GAP
                            && left + label.width > bar.x - LABEL_GAP
                            && top < bar.y + bar.height
                            && bottom > bar.y
                    };
                    if nodes.iter().enumerate().any(|(j, bar)| covers(j, bar)) {
                        continue;
                    }
                    // A label stays nearer its own bar than any other in the column, so it can't name that one.
                    let distance = |bar: &super::layout::PlacedNode| js::max(js::max(0.0, bar.y - y), y - bar.y - bar.height);
                    let own = distance(node);
                    if nodes.iter().enumerate().any(|(j, bar)| j != i && bar.x == node.x && distance(bar) <= own) {
                        continue;
                    }
                    placed = Some((left, y, after));
                    break 'place;
                }
            }
            if let Some((left, y, after)) = placed {
                let label = &mut labels[i];
                label.left = left;
                label.y = y;
                label.after = after;
            }
        }
        let Placed { value, after, y, .. } = &labels[i];
        let x = if *after { node.x + node_width + LABEL_GAP } else { node.x - LABEL_GAP };
        let position = text!(r#" x="{}" y="{}" text-anchor="{}""#, num(x), num(y + small * 0.35), if *after { "start" } else { "end" });
        let name = esc(&name);
        let value = esc(value);
        put!(labels_out, r#"<g class="pele-label" data-id="{}">"#, esc_text(id));
        if outlined {
            let tail = if value.is_empty() { String::new() } else { text!(" {value}") };
            put!(
                labels_out,
                r#"<text{position} fill="none" stroke="var(--_bg)" stroke-width="3" stroke-linejoin="round">{name}{tail}</text>"#
            );
        }
        let tail = if value.is_empty() { String::new() } else { text!(r#" <tspan class="pele-sankey-value" fill="var(--_m)">{value}</tspan>"#) };
        put!(labels_out, "<text{position}>{name}{tail}</text></g>");
    }

    let fixed = if matches!(link_color, "gradient" | "source" | "target") { String::new() } else { fill_style(&Value::String(link_color.into())) };
    // Without an idPrefix diagrams share gradient ids, and Chrome then uses a hidden or differently
    // themed copy's gradient. Other characters would end the url() and void the whole fill.
    let id_prefix = options.id_prefix.as_deref().unwrap_or_default();
    let gradient = link_color == "gradient" && !id_prefix.is_empty() && id_prefix.chars().all(|c| js::is_word(c) || c == '-');
    let mut gradients: Vec<(String, String)> = Vec::new();
    let mut links_out = String::new();
    for link in &links {
        let end = if link_color == "target" { link.target } else { link.source };
        let half = js::max(link.thickness, 1.0) / 2.0;
        let x0 = nodes[link.source].x + node_width;
        let x1 = nodes[link.target].x;
        let mut paint = text!(r#"fill="{}"{}"#, series_color(end), if fixed.is_empty() { node_style(end) } else { &fixed });
        if gradient {
            // Ids come from the gradient itself, so diagrams sharing a prefix agree on them. The colour
            // after the url() is the fallback.
            let stops = text!(
                r#"x1="{}" x2="{}"><stop offset="0" stop-color="{}"/><stop offset="1" stop-color="{}"/>"#,
                num(x0),
                num(x1),
                node_color(link.source),
                node_color(link.target)
            );
            let id = text!("{id_prefix}-sankey-{}", content_id(&stops));
            let element = text!(r#"<linearGradient id="{id}" gradientUnits="userSpaceOnUse" {stops}</linearGradient>"#);
            match gradients.iter_mut().find(|(known, _)| *known == id) {
                Some(slot) => slot.1 = element,
                None => gradients.push((id.clone(), element)),
            }
            paint = text!(r#"fill="url(#{id}) {}""#, node_color(link.source));
        }
        let mid = num((x0 + x1) / 2.0);
        let from = esc_text(&model.nodes[link.source]);
        let to = esc_text(&model.nodes[link.target]);
        let (sx, tx) = (num(x0), num(x1));
        let (s0, s1) = (num(link.source_y - half), num(link.source_y + half));
        let (t0, t1) = (num(link.target_y - half), num(link.target_y + half));
        put!(
            links_out,
            r#"<path class="pele-sankey-link" data-id="{from}-&gt;{to}" d="M{sx},{s0}C{mid},{s0} {mid},{t0} {tx},{t0}L{tx},{t1}C{mid},{t1} {mid},{s1} {sx},{s1}Z" {paint}><title>{from} → {to}: {}{}{}</title></path>"#,
            esc(&prefix),
            rounded(link.value),
            esc(&suffix)
        );
    }

    let title = layout_label(model.title.as_deref().unwrap_or_default(), false, measurer, size, title_room(options), style::BOLD);
    let title_height = if title.height > 0.0 { title.height + 12.0 } else { 0.0 };
    let inner = js::max(max_x - min_x, title.width);
    let ox = pad - min_x + (inner - (max_x - min_x)) / 2.0;
    let oy = pad + title_height - min_y;
    let width = (inner + 2.0 * pad).ceil();
    let height = (max_y - min_y + title_height + 2.0 * pad).ceil();

    let mut content = label_svg(&title, width / 2.0, pad + title.height / 2.0, TITLE_ATTRS, None);
    put!(content, r#"<g transform="translate({},{})">"#, num(ox), num(oy));
    if !gradients.is_empty() {
        content += "<defs>";
        for (_, element) in &gradients {
            content += element;
        }
        content += "</defs>";
    }
    put!(
        content,
        r#"<g class="pele-sankey-links" fill-opacity="0.4">{links_out}</g><g class="pele-sankey-nodes">{nodes_out}</g><g class="pele-labels" font-size="{}">{labels_out}</g></g>"#,
        js::string(small)
    );
    let svg = svg_document("sankey", width, height, size, options, &Accessible::default(), &content);
    Ok(Rendered { svg, width, height, links: Vec::new() })
}
