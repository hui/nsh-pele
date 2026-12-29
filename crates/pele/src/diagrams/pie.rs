use super::common::fit_width::{fit_width, title_room};
use super::common::tokens::{
    ACC_DESCR, ACC_TITLE, DIRECTIVE, END, Memo, NEWLINE, Reader, SINGLE_LINE_COMMENT, STRING, TITLE, Titles, TokenType, WHITESPACE,
    YAML, digits, string_value,
};
use crate::core::{Diagram, Model, Source};
use crate::error::{PeleError, Result};
use crate::js;
use crate::svg::builder::{esc_text, label_svg, num};
use crate::svg::palette::series_ink_fill;
use crate::svg::root::{Accessible, svg_document};
use crate::svg::theme::series_color;
use crate::svg::title::TITLE_ATTRS;
use crate::text::label::{Label, layout_label};
use crate::text::measurer::style;
use crate::types::{RenderOptions, Rendered};
use crate::value::{Config, Value};
use std::f64::consts::PI;

pub static DIAGRAM: Diagram = Diagram { section: "pie", keep_comments: false, math: false, parse };

const T_SHOW_DATA: usize = 0;
const T_PIE: usize = 1;
const T_COLON: usize = 2;
const T_NUMBER: usize = 3;
const T_ACC_DESCR: usize = 4;
const T_ACC_TITLE: usize = 5;
const T_TITLE: usize = 6;
const T_STRING: usize = 7;
const T_NEWLINE: usize = 8;

static TOKENS: [TokenType; 13] = [
    TokenType::keyword("showData"),
    TokenType::keyword("pie"),
    TokenType::text(":"),
    TokenType::scan("NUMBER_PIE", number),
    ACC_DESCR,
    ACC_TITLE,
    TITLE,
    STRING,
    NEWLINE,
    WHITESPACE,
    YAML,
    DIRECTIVE,
    SINGLE_LINE_COMMENT,
];

// Matches `(?:-?[0-9]+\.[0-9]+(?!\.))|(?:-?(0|[1-9][0-9]*)(?!\.))`.
fn number(src: &str, at: usize, memo: &mut Memo) -> Option<usize> {
    let b = src.as_bytes();
    let start = at + usize::from(b[at] == b'-');
    // A long run of zeros is a token to a zero, and is not read again for each.
    if start >= memo.stop {
        memo.stop = digits(src, start);
    }
    let end = if b.get(start).is_some_and(u8::is_ascii_digit) { memo.stop } else { return None };
    let dot = b.get(end) == Some(&b'.');
    if dot {
        let stop = digits(src, end + 1);
        let length = stop - end - 1;
        if length > 0 && b.get(stop) != Some(&b'.') {
            return Some(stop);
        }
        if length > 1 {
            return Some(stop - 1);
        }
    }
    if b[start] == b'0' {
        return (b.get(start + 1) != Some(&b'.')).then_some(start + 1);
    }
    let end = end - usize::from(dot);
    (end > start).then_some(end)
}

struct Pie {
    title: Option<String>,
    acc: Accessible,
    show_data: bool,
    sections: Vec<(String, f64)>,
}

fn parse(source: Source) -> Result<Box<dyn Model>> {
    let mut r = Reader::new(source.text, &TOKENS)?;
    let mut titles = Titles::default();
    let mut found = Vec::new();
    r.skip(T_NEWLINE);
    r.expect(T_PIE)?;
    let show_data = r.accept(T_SHOW_DATA);
    while r.kind() != END {
        match r.kind() {
            T_NEWLINE => {
                r.i += 1;
                continue;
            }
            T_ACC_DESCR => titles.set_acc_descr(r.take()),
            T_ACC_TITLE => titles.set_acc_title(r.take()),
            T_TITLE => titles.set_title(r.take()),
            T_STRING => {
                let label = string_value(r.take());
                r.expect(T_COLON)?;
                found.push((label, js::number(r.expect(T_NUMBER)?)));
            }
            _ => return Err(r.fail("a section, a title, or a line break")),
        }
        r.end_of_line(T_NEWLINE)?;
    }

    let mut seen = crate::util::hash::HashSet::default();
    let mut sections = Vec::new();
    for (label, value) in found {
        if value < 0.0 {
            return Err(PeleError::semantic(text!(
                "\"{label}\" has invalid value: {}. Negative values are not allowed in pie charts. All slice values must be >= 0.",
                js::string(value)
            )));
        }
        if seen.insert(label.clone()) {
            sections.push((label, value));
        }
    }
    let (title, acc) = titles.finish(source.title);
    Ok(Box::new(Pie { title, acc, show_data, sections }))
}

const RADIUS: f64 = 120.0;
const SWATCH: f64 = 12.0;
const ROW: f64 = 26.0;
const GAP: f64 = 32.0;
const OUTSIDE: f64 = 28.0;

fn point(angle: f64, radius: f64) -> String {
    text!("{},{}", num(angle.sin() * radius), num(-angle.cos() * radius))
}

fn slice(start: f64, end: f64, outer: f64, inner: f64) -> String {
    if end - start >= PI * 2.0 - 1e-9 {
        let ring = |r: f64, sweep: u8| {
            let (r, up) = (num(r), num(-r));
            text!("M0,{up}A{r},{r} 0 1 {sweep} 0,{r}A{r},{r} 0 1 {sweep} 0,{up}Z")
        };
        return ring(outer, 1) + &if inner > 0.0 { ring(inner, 0) } else { String::new() };
    }
    let large = u8::from(end - start > PI);
    let (from, to, r) = (point(start, outer), point(end, outer), num(outer));
    if inner <= 0.0 {
        return text!("M0,0L{from}A{r},{r} 0 {large} 1 {to}Z");
    }
    let i = num(inner);
    text!("M{from}A{r},{r} 0 {large} 1 {to}L{}A{i},{i} 0 {large} 0 {}Z", point(end, inner), point(start, inner))
}

impl Model for Pie {
    fn render(&self, config: &Config, options: &RenderOptions) -> Result<Rendered> {
        fit_width(options, RADIUS * 2.0, 140.0, |diameter, tight| Ok(self.draw(config, options, diameter / 2.0, tight)))
    }
}

impl Pie {
    // `tight` is set when the chart does not fit the width it has with its legend beside it.
    fn draw(&self, config: &Config, options: &RenderOptions, radius: f64, tight: bool) -> Rendered {
        let size = options.font_size.unwrap_or(16.0);
        let small = js::round(size * 0.875);
        let measurer = options.measurer();
        let measurer = &*measurer;
        let pad = options.padding.unwrap_or(8.0);

        let config = config.object("pie");
        let number = |key: &str| config.and_then(|c| c.number(key));
        let text_position = number("textPosition").filter(|p| (0.0..=1.0).contains(p)).unwrap_or(0.75);
        let inner = number("donutHole").filter(|&hole| hole > 0.0 && hole <= 0.9).map_or(0.0, |hole| hole * radius);
        let placed = config.and_then(|c| c.get("legendPosition")).filter(|v| **v != Value::Null).map_or("right".into(), Value::string);
        let legend_position = if tight && (placed == "left" || placed == "right") { "bottom" } else { &placed };

        let entries = &self.sections;
        let sum: f64 = entries.iter().map(|(_, value)| value).sum();

        let row = |(label, value): &(String, f64)| {
            let text = if self.show_data { text!("{label} [{}]", js::string(*value)) } else { label.clone() };
            layout_label(&text, false, measurer, small, 4000.0, 0)
        };
        let legend: Vec<Label> = entries.iter().map(row).collect();
        let mut legend_width = legend.iter().fold(0.0, |w, label| js::max(w, label.width));
        legend_width += if legend.is_empty() { 0.0 } else { SWATCH + 8.0 };
        let legend_height = legend.len() as f64 * ROW;

        let title = layout_label(self.title.as_deref().unwrap_or_default(), false, measurer, size, title_room(options), style::BOLD);
        let title_height = if title.height > 0.0 { title.height + 16.0 } else { 0.0 };

        // A slice too thin for its percentage gets the label outside the rim, which needs a margin.
        let shares: Vec<f64> = entries
            .iter()
            .map(|(_, value)| if sum > 0.0 { value / sum } else { 0.0 })
            .map(|share| if share * 100.0 >= 1.0 { share } else { 0.0 })
            .collect();
        let percent = |share: f64| js::to_fixed(share * 100.0, 0) + "%";
        let narrow: Vec<bool> = shares
            .iter()
            .map(|&share| {
                let chord = 2.0 * radius * text_position * (share * PI).sin();
                share != 0.0 && share < 0.5 && chord < measurer.width(&percent(share), small, 0) + 6.0
            })
            .collect();
        let margin = if narrow.contains(&true) { OUTSIDE } else { 0.0 };

        let beside = legend_position == "left" || legend_position == "right";
        let stacked = legend_position == "top" || legend_position == "bottom";
        let diameter = (radius + margin) * 2.0;
        let mut width = diameter;
        let mut height = diameter;
        if beside {
            width += if legend_width > 0.0 { GAP + legend_width } else { 0.0 };
            height = js::max(height, legend_height);
        } else if stacked {
            width = js::max(width, legend_width);
            height += if legend_height > 0.0 { 20.0 + legend_height } else { 0.0 };
        }
        width = js::max(width, title.width);

        let cx = pad
            + match legend_position {
                "left" => legend_width + GAP + diameter / 2.0,
                "right" => diameter / 2.0,
                _ => width / 2.0,
            };
        let body_top = pad + title_height;
        let cy = body_top
            + match legend_position {
                "top" => legend_height + 20.0 + diameter / 2.0,
                "bottom" => diameter / 2.0,
                _ => height / 2.0,
            };

        let mut slices = String::new();
        let mut labels = String::new();
        let mut outside = String::new();
        let mut angle = 0.0;
        let rim = radius + OUTSIDE / 2.0;
        let mut placed_outside: Vec<(f64, f64, f64)> = Vec::new();
        for (index, (label, _)) in entries.iter().enumerate() {
            let share = shares[index];
            if share == 0.0 {
                continue;
            }
            let end = angle + share * PI * 2.0;
            put!(
                slices,
                r#"<path class="pele-slice" data-id="{}" d="{}" fill="{}"/>"#,
                esc_text(label),
                slice(angle, end, radius, inner),
                series_color(index)
            );
            let mid = (angle + end) / 2.0;
            let text = percent(share);
            if narrow[index] {
                let width = measurer.width(&text, small, 0);
                let clear = |at: f64| {
                    let (x, y) = (at.sin() * rim, -at.cos() * rim);
                    placed_outside.iter().all(|&(ox, oy, w)| (x - ox).abs() >= (width + w) / 2.0 + 2.0 || (y - oy).abs() >= small + 2.0)
                };
                let mut at = mid;
                for _ in 0..360 {
                    if clear(at) {
                        break;
                    }
                    at += 2.0 / rim;
                }
                let (x, y) = (at.sin() * rim, -at.cos() * rim);
                placed_outside.push((x, y, width));
                put!(outside, r#"<text x="{}" y="{}">{text}</text>"#, num(x), num(y + small * 0.35));
            } else {
                let r = radius * text_position;
                let (x, y) = (num(mid.sin() * r), num(-mid.cos() * r + small * 0.35));
                put!(labels, r#"<text x="{x}" y="{y}"{}>{text}</text>"#, series_ink_fill(index));
            }
            angle = end;
        }
        if slices.is_empty() {
            slices = text!(r#"<circle class="pele-slice" r="{}" fill="none" stroke="var(--_b)"/>"#, js::string(radius));
        }

        let (lx, ly) = match legend_position {
            "right" => (cx + diameter / 2.0 + GAP, body_top + (height - legend_height) / 2.0),
            "left" => (pad, body_top + (height - legend_height) / 2.0),
            "center" => (cx - legend_width / 2.0, cy - legend_height / 2.0),
            other => (pad + (width - legend_width) / 2.0, if other == "top" { body_top } else { body_top + diameter + 20.0 }),
        };
        let mut legend_out = String::new();
        for (index, label) in legend.iter().enumerate() {
            let y = ly + index as f64 * ROW + ROW / 2.0;
            put!(
                legend_out,
                r#"<g class="pele-legend-item" data-id="{}"><rect x="{}" y="{}" width="{SWATCH}" height="{SWATCH}" rx="2" fill="{}"/>{}</g>"#,
                esc_text(&entries[index].0),
                num(lx),
                num(y - SWATCH / 2.0),
                series_color(index),
                label_svg(label, lx + SWATCH + 8.0 + label.width / 2.0, y, "", None)
            );
        }

        let total_width = (width + 2.0 * pad).ceil();
        let total_height = (height + title_height + 2.0 * pad).ceil();
        let (cx, cy, small) = (num(cx), num(cy), js::string(small));
        let mut content = label_svg(&title, total_width / 2.0, pad + title.height / 2.0, TITLE_ATTRS, None);
        put!(
            content,
            r#"<g class="pele-slices" transform="translate({cx},{cy})" stroke="var(--_bg)" stroke-width="1" stroke-linejoin="round">{slices}</g>"#
        );
        for (labels, fill) in [(labels, r#" fill="var(--_bg)""#), (outside, "")] {
            if !labels.is_empty() {
                put!(
                    content,
                    r#"<g class="pele-slice-labels" transform="translate({cx},{cy})" font-size="{small}" text-anchor="middle"{fill}>{labels}</g>"#
                );
            }
        }
        if !legend_out.is_empty() {
            put!(content, r#"<g class="pele-legend" font-size="{small}">{legend_out}</g>"#);
        }
        let svg = svg_document("pie", total_width, total_height, size, options, &self.acc, &content);
        Rendered { svg, width: total_width, height: total_height, links: Vec::new() }
    }
}
