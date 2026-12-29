use super::common::fit_width::{fit_width, title_room};
use super::common::tokens::{
    ACC_DESCR, ACC_TITLE, DIRECTIVE, END, Memo, NEWLINE, Reader, SINGLE_LINE_COMMENT, STRING, Titles, TokenType, WHITESPACE, YAML,
    digits, literal, string_value, title_before,
};
use crate::core::{Diagram, Model, Source};
use crate::error::{PeleError, Result};
use crate::js;
use crate::svg::builder::{esc_text, label_svg, num};
use crate::svg::root::{Accessible, svg_document};
use crate::svg::theme::series_color;
use crate::svg::title::TITLE_ATTRS;
use crate::text::label::{Label, layout_label};
use crate::text::measurer::style;
use crate::types::{RenderOptions, Rendered};
use crate::value::Config;
use std::f64::consts::PI;

pub static DIAGRAM: Diagram = Diagram { section: "radar", keep_comments: false, math: false, parse };

const T_RADAR_COLON: usize = 0;
const T_RADAR: usize = 1;
const T_SHOW_LEGEND: usize = 2;
const T_GRATICULE: usize = 3;
const T_CURVE: usize = 4;
const T_TICKS: usize = 5;
const T_AXIS: usize = 6;
const T_MAX: usize = 7;
const T_MIN: usize = 8;
const T_COLON: usize = 9;
const T_COMMA: usize = 10;
const T_OPEN: usize = 11;
const T_CLOSE: usize = 12;
const T_OPEN_BRACE: usize = 13;
const T_CLOSE_BRACE: usize = 14;
const T_GRATICULE_VALUE: usize = 15;
const T_BOOLEAN: usize = 16;
const T_ACC_DESCR: usize = 17;
const T_ACC_TITLE: usize = 18;
const T_TITLE: usize = 19;
const T_NUMBER: usize = 20;
const T_STRING: usize = 21;
const T_ID: usize = 22;
const T_NEWLINE: usize = 23;

const fn word(text: &'static str) -> TokenType {
    TokenType::text(text).or_longer(&[T_ID])
}

static TOKENS: [TokenType; 28] = [
    TokenType::text("radar-beta:"),
    TokenType::keyword("radar-beta").or_longer(&[T_ID]),
    word("showLegend"),
    word("graticule"),
    word("curve"),
    word("ticks"),
    word("axis"),
    word("max"),
    word("min"),
    TokenType::text(":"),
    TokenType::text(","),
    TokenType::text("["),
    TokenType::text("]"),
    TokenType::text("{"),
    TokenType::text("}"),
    TokenType::scan("GRATICULE", |src, at, memo| option_value(src, at, memo, &["circle", "polygon"], T_GRATICULE)),
    TokenType::scan("BOOLEAN", |src, at, memo| option_value(src, at, memo, &["true", "false"], T_SHOW_LEGEND)),
    ACC_DESCR,
    ACC_TITLE,
    TokenType::scan("TITLE", |src, at, _| title_before(src, at, |rest| !name_rest(rest))),
    TokenType::scan("NUMBER", number),
    STRING,
    TokenType::scan("ID", id),
    NEWLINE,
    WHITESPACE,
    YAML,
    DIRECTIVE,
    SINGLE_LINE_COMMENT,
];

// `[-\w]*\w` at the start of `rest`.
fn name_rest(rest: &str) -> bool {
    rest.chars().take_while(|&c| js::is_word(c) || c == '-').any(js::is_word)
}

// `[\w]([-\w]*\w)?`
fn id(src: &str, at: usize, _: &mut Memo) -> Option<usize> {
    let mut end = None;
    for (n, c) in src[at..].char_indices() {
        if js::is_word(c) {
            end = Some(at + n + 1);
        } else if c != '-' || n == 0 {
            break;
        }
    }
    end
}

// Gives way to a longer name, except right after its option, as in `graticule polygonaxis`.
fn option_value(src: &str, at: usize, memo: &mut Memo, words: &[&str], option: usize) -> Option<usize> {
    let end = words.iter().find_map(|word| literal(src, at, word))?;
    (memo.previous == Some(option) || !name_rest(&src[end..])).then_some(end)
}

// The NUMBER pattern `(?:[0-9]+\.[0-9]+(?!\.))|(?:0|[1-9][0-9]*(?!\.))` without its backtracking.
// As a regular expression it reads to the end of a run of digits from every position in the run,
// which is quadratic for a long run of zeros.
fn number(src: &str, at: usize, memo: &mut Memo) -> Option<usize> {
    let b = src.as_bytes();
    if at >= memo.stop {
        memo.stop = digits(src, at);
    }
    let whole = memo.stop;
    if whole == at {
        return None;
    }
    let dot = b.get(whole) == Some(&b'.');
    if dot {
        let fraction = digits(src, whole + 1);
        let length = fraction - whole - 1;
        if length > 0 && b.get(fraction) != Some(&b'.') {
            return Some(fraction);
        }
        if length > 1 {
            return Some(fraction - 1);
        }
    }
    if b[at] == b'0' {
        return Some(at + 1);
    }
    if !dot {
        return Some(whole);
    }
    (whole - 1 > at).then_some(whole - 1)
}

struct Axis {
    name: String,
    label: String,
}

struct Curve {
    name: String,
    label: String,
    entries: Vec<f64>,
}

#[derive(Clone, Copy, PartialEq)]
enum Graticule {
    Circle,
    Polygon,
}

struct Radar {
    title: Option<String>,
    acc: Accessible,
    axes: Vec<Axis>,
    curves: Vec<Curve>,
    show_legend: bool,
    ticks: f64,
    max: Option<f64>,
    min: f64,
    graticule: Graticule,
}

const MAX_TICKS: f64 = 32.0;

// The entries of a curve, each with the name of its axis when they are given by name.
type Entries<'a> = Vec<(Option<&'a str>, f64)>;

fn label(r: &mut Reader) -> Result<Option<String>> {
    if !r.accept(T_OPEN) {
        return Ok(None);
    }
    let text = string_value(r.expect(T_STRING)?);
    r.expect(T_CLOSE)?;
    Ok(Some(text))
}

fn entry<'a>(r: &mut Reader<'a>, detailed: bool) -> Result<(Option<&'a str>, f64)> {
    if !detailed {
        return Ok((None, js::number(r.expect(T_NUMBER)?)));
    }
    let axis = r.expect(T_ID)?;
    r.accept(T_COLON);
    Ok((Some(axis), js::number(r.expect(T_NUMBER)?)))
}

fn curve<'a>(r: &mut Reader<'a>) -> Result<(&'a str, Option<String>, Entries<'a>)> {
    let name = r.expect(T_ID)?;
    let text = label(r)?;
    r.expect(T_OPEN_BRACE)?;
    r.skip(T_NEWLINE);
    if r.kind() != T_NUMBER && r.kind() != T_ID {
        return Err(r.fail("a number or an axis name"));
    }
    let detailed = r.kind() == T_ID;
    let mut entries = vec![entry(r, detailed)?];
    while r.accept(T_COMMA) {
        r.skip(T_NEWLINE);
        entries.push(entry(r, detailed)?);
    }
    r.skip(T_NEWLINE);
    r.expect(T_CLOSE_BRACE)?;
    Ok((name, text, entries))
}

fn is_option(kind: usize) -> bool {
    matches!(kind, T_SHOW_LEGEND | T_TICKS | T_MAX | T_MIN | T_GRATICULE)
}

fn invalid(message: String) -> PeleError {
    PeleError::semantic(message)
}

fn parse(source: Source) -> Result<Box<dyn Model>> {
    let mut r = Reader::new(source.text, &TOKENS)?;
    let mut titles = Titles::default();
    let mut axes = Vec::new();
    let mut found = Vec::new();
    let mut radar = Radar {
        title: None,
        acc: Accessible::default(),
        axes: Vec::new(),
        curves: Vec::new(),
        show_legend: true,
        ticks: 5.0,
        max: None,
        min: 0.0,
        graticule: Graticule::Circle,
    };

    let mut set_option = |r: &mut Reader| -> Result<()> {
        match r.kind() {
            T_SHOW_LEGEND => {
                r.i += 1;
                radar.show_legend = r.expect(T_BOOLEAN)? == "true";
            }
            T_GRATICULE => {
                r.i += 1;
                radar.graticule = if r.expect(T_GRATICULE_VALUE)? == "circle" { Graticule::Circle } else { Graticule::Polygon };
            }
            kind => {
                r.i += 1;
                let value = js::number(r.expect(T_NUMBER)?);
                match kind {
                    T_TICKS => radar.ticks = value,
                    T_MAX => radar.max = Some(value),
                    _ => radar.min = value,
                }
            }
        }
        Ok(())
    };

    r.skip(T_NEWLINE);
    if !r.accept(T_RADAR_COLON) {
        r.expect(T_RADAR)?;
        r.accept(T_COLON);
    }
    r.skip(T_NEWLINE);
    while r.kind() != END {
        match r.kind() {
            T_NEWLINE => r.i += 1,
            T_ACC_DESCR => {
                titles.set_acc_descr(r.take());
                r.end_of_line(T_NEWLINE)?;
            }
            T_ACC_TITLE => {
                titles.set_acc_title(r.take());
                r.end_of_line(T_NEWLINE)?;
            }
            T_TITLE => {
                titles.set_title(r.take());
                r.end_of_line(T_NEWLINE)?;
            }
            T_AXIS => {
                r.i += 1;
                loop {
                    let name = r.expect(T_ID)?;
                    let text = label(&mut r)?;
                    axes.push(Axis { name: name.into(), label: text.unwrap_or_else(|| name.into()) });
                    if !r.accept(T_COMMA) {
                        break;
                    }
                }
            }
            T_CURVE => {
                r.i += 1;
                loop {
                    found.push(curve(&mut r)?);
                    if !r.accept(T_COMMA) {
                        break;
                    }
                }
            }
            kind => {
                if !is_option(kind) {
                    return Err(r.fail("an axis, a curve, an option, a title, or a line break"));
                }
                set_option(&mut r)?;
                while r.accept(T_COMMA) {
                    if !is_option(r.kind()) {
                        return Err(r.fail("an option"));
                    }
                    set_option(&mut r)?;
                }
            }
        }
    }

    let mut curves = Vec::new();
    for (name, text, entries) in found {
        let entries = if entries[0].0.is_none() {
            entries.iter().map(|&(_, value)| value).collect()
        } else {
            if axes.is_empty() {
                return Err(invalid("Axes must be populated before curves for reference entries".into()));
            }
            let mut by_axis: Vec<(&str, f64)> = Vec::new();
            for &(axis, value) in &entries {
                if let Some(axis) = axis.filter(|axis| by_axis.iter().all(|(seen, _)| seen != axis)) {
                    by_axis.push((axis, value));
                }
            }
            let value_of = |axis: &Axis| by_axis.iter().find(|(name, _)| *name == axis.name).map(|&(_, value)| value);
            axes.iter().map(|axis| value_of(axis).ok_or_else(|| invalid(text!("Missing entry for axis {}", axis.label)))).collect::<Result<_>>()?
        };
        curves.push(Curve { name: name.into(), label: text.unwrap_or_else(|| name.into()), entries });
    }
    if radar.ticks > MAX_TICKS {
        radar.ticks = MAX_TICKS;
    }
    (radar.title, radar.acc) = titles.finish(source.title);
    radar.axes = axes;
    radar.curves = curves;
    Ok(Box::new(radar))
}

const SWATCH: f64 = 12.0;
const ROW: f64 = 26.0;
const GAP: f64 = 24.0;

#[derive(Clone, Copy)]
struct Point {
    x: f64,
    y: f64,
}

fn option(config: &Config, key: &str, fallback: f64, min: f64, max: f64) -> f64 {
    let value = config.object("radar").and_then(|c| c.number(key));
    value.filter(|&v| v >= min).map_or(fallback, |v| js::min(v, max))
}

fn relative_radius(value: f64, min: f64, max: f64, radius: f64) -> f64 {
    let clipped = js::min(js::max(value, min), max);
    let scaled = radius * (clipped - min);
    // Keep the original rounding unless multiplication overflows.
    if scaled.is_finite() { scaled / (max - min) } else { radius * ((clipped - min) / (max - min)) }
}

// A closed Catmull-Rom spline through the points, as cubic Bézier segments.
fn closed_round_curve(points: &[Point], tension: f64) -> String {
    let n = points.len();
    let mut d = text!("M{},{}", num(points[0].x), num(points[0].y));
    for i in 0..n {
        let p0 = points[(i + n - 1) % n];
        let p1 = points[i];
        let p2 = points[(i + 1) % n];
        let p3 = points[(i + 2) % n];
        put!(
            d,
            " C{},{} {},{} {},{}",
            num(p1.x + (p2.x - p0.x) * tension),
            num(p1.y + (p2.y - p0.y) * tension),
            num(p2.x - (p3.x - p1.x) * tension),
            num(p2.y - (p3.y - p1.y) * tension),
            num(p2.x),
            num(p2.y)
        );
    }
    d + " Z"
}

fn polygon(points: &[Point]) -> String {
    points.iter().map(|p| text!("{},{}", num(p.x), num(p.y))).collect::<Vec<_>>().join(" ")
}

impl Model for Radar {
    fn render(&self, config: &Config, options: &RenderOptions) -> Result<Rendered> {
        let natural = option(config, "width", 320.0, 1.0, 4000.0);
        fit_width(options, natural, 160.0, |width, tight| {
            Ok(self.draw(config, options, width, (option(config, "height", 320.0, 1.0, 4000.0) * width) / natural, tight))
        })
    }
}

impl Radar {
    // `tight` is set when the chart does not fit the width it has with its legend beside it.
    fn draw(&self, config: &Config, options: &RenderOptions, width: f64, height: f64, tight: bool) -> Rendered {
        let size = options.font_size.unwrap_or(16.0);
        let small = js::round(size * 0.875);
        let measurer = options.measurer();
        let measurer = &*measurer;
        let pad = options.padding.unwrap_or(8.0);

        let axis_scale = option(config, "axisScaleFactor", 1.0, 0.0, 10.0);
        let label_factor = option(config, "axisLabelFactor", 1.05, 0.0, 10.0);
        let tension = option(config, "curveTension", 0.17, 0.0, 1.0);
        let radius = js::min(width, height) / 2.0;

        let count = self.axes.len();
        let unit: Vec<Point> = (0..count)
            .map(|i| {
                let angle = (2.0 * PI * i as f64) / count as f64 - PI / 2.0;
                Point { x: angle.cos(), y: angle.sin() }
            })
            .collect();

        let max = self.max.unwrap_or_else(|| {
            let values = self.curves.iter().flat_map(|curve| &curve.entries);
            values.fold(f64::NEG_INFINITY, |max, &value| if value > max { value } else { max })
        });

        // The chart is drawn around the origin. Margins reserve space; labels and the legend widen it.
        let mut x0 = -width / 2.0 - option(config, "marginLeft", 16.0, 0.0, 2000.0);
        let mut x1 = width / 2.0 + option(config, "marginRight", 16.0, 0.0, 2000.0);
        let mut y0 = -height / 2.0 - option(config, "marginTop", 16.0, 0.0, 2000.0);
        let mut y1 = height / 2.0 + option(config, "marginBottom", 16.0, 0.0, 2000.0);

        let mut grid = String::new();
        let mut i = 0.0;
        while i < self.ticks {
            let r = js::min(radius, (radius * (i + 1.0)) / self.ticks);
            if self.graticule == Graticule::Circle {
                put!(grid, r#"<circle r="{}"/>"#, num(r));
            } else {
                let points: Vec<Point> = unit.iter().map(|u| Point { x: u.x * r, y: u.y * r }).collect();
                put!(grid, r#"<polygon points="{}"/>"#, polygon(&points));
            }
            i += 1.0;
        }

        let mut spokes = String::new();
        let mut labels = String::new();
        for (u, axis) in unit.iter().zip(&self.axes) {
            let reach = radius * axis_scale;
            put!(spokes, "M0,0L{},{}", num(u.x * reach), num(u.y * reach));
            let label = layout_label(&axis.label, false, measurer, small, 4000.0, 0);
            let at = radius * label_factor + 6.0;
            let side = |along: f64, extent: f64| {
                if along > 0.01 {
                    extent / 2.0
                } else if along < -0.01 {
                    -extent / 2.0
                } else {
                    0.0
                }
            };
            // Each label hangs off its axis on the side away from the center.
            let cx = u.x * at + side(u.x, label.width);
            let cy = u.y * at + side(u.y, label.height);
            put!(
                labels,
                r#"<g class="pele-axis-label" data-id="{}">{}</g>"#,
                esc_text(&axis.name),
                label_svg(&label, cx, cy, "", None)
            );
            x0 = js::min(x0, cx - label.width / 2.0);
            x1 = js::max(x1, cx + label.width / 2.0);
            y0 = js::min(y0, cy - label.height / 2.0);
            y1 = js::max(y1, cy + label.height / 2.0);
        }

        let mut shapes = String::new();
        for (index, curve) in self.curves.iter().enumerate() {
            // Mermaid leaves out a curve that does not have a value for every axis.
            if curve.entries.len() != count {
                continue;
            }
            let points: Vec<Point> = curve
                .entries
                .iter()
                .zip(&unit)
                .map(|(&value, u)| {
                    let r = relative_radius(value, self.min, max, radius);
                    let safe = if r.is_finite() { r } else { 0.0 };
                    Point { x: u.x * safe, y: u.y * safe }
                })
                .collect();
            let color = series_color(index);
            let attrs = text!(r#" class="pele-curve" data-id="{}" fill="{color}" stroke="{color}""#, esc_text(&curve.name));
            if self.graticule == Graticule::Circle {
                put!(shapes, r#"<path{attrs} d="{}"/>"#, closed_round_curve(&points, tension));
            } else {
                put!(shapes, r#"<polygon{attrs} points="{}"/>"#, polygon(&points));
            }
        }

        let legend: Vec<Label> = if self.show_legend {
            self.curves.iter().map(|curve| layout_label(&curve.label, false, measurer, small, 4000.0, 0)).collect()
        } else {
            Vec::new()
        };
        let legend_width = legend.iter().fold(0.0, |w, label| js::max(w, label.width));
        let legend_height = legend.len() as f64 * ROW;
        let legend_x = if tight { -(SWATCH + 8.0 + legend_width) / 2.0 } else { x1 + GAP };
        let legend_top = if tight { y1 + GAP / 2.0 } else { -legend_height / 2.0 };
        if !legend.is_empty() && tight {
            x0 = js::min(x0, legend_x);
            x1 = js::max(x1, -legend_x);
            y1 = legend_top + legend_height;
        } else if !legend.is_empty() {
            x1 = legend_x + SWATCH + 8.0 + legend_width;
            y0 = js::min(y0, -legend_height / 2.0);
            y1 = js::max(y1, legend_height / 2.0);
        }
        let mut legend_out = String::new();
        for (index, label) in legend.iter().enumerate() {
            let y = legend_top + index as f64 * ROW + ROW / 2.0;
            let color = series_color(index);
            put!(
                legend_out,
                r#"<g class="pele-legend-item" data-id="{}"><rect x="{}" y="{}" width="{SWATCH}" height="{SWATCH}" rx="2" fill="{color}" fill-opacity="0.4" stroke="{color}"/>{}</g>"#,
                esc_text(&self.curves[index].name),
                num(legend_x),
                num(y - SWATCH / 2.0),
                label_svg(label, legend_x + SWATCH + 8.0 + label.width / 2.0, y, "", None)
            );
        }

        let title = layout_label(self.title.as_deref().unwrap_or_default(), false, measurer, size, title_room(options), style::BOLD);
        let title_height = if title.height > 0.0 { title.height + 8.0 } else { 0.0 };
        let body_width = js::max(x1 - x0, title.width);
        let total_width = (body_width + 2.0 * pad).ceil();
        let total_height = (y1 - y0 + title_height + 2.0 * pad).ceil();
        let origin = text!("translate({},{})", num(pad + (body_width - (x1 - x0)) / 2.0 - x0), num(pad + title_height - y0));

        let mut content = label_svg(&title, total_width / 2.0, pad + title.height / 2.0, TITLE_ATTRS, None);
        put!(content, r#"<g transform="{origin}">"#);
        if !grid.is_empty() {
            put!(content, r#"<g class="pele-graticule" fill="none" stroke="var(--_a)">{grid}</g>"#);
        }
        if !spokes.is_empty() {
            put!(content, r#"<path class="pele-axes" d="{spokes}" fill="none" stroke="var(--_b)"/>"#);
        }
        if !shapes.is_empty() {
            put!(content, r#"<g class="pele-curves" fill-opacity="0.2" stroke-width="1.5" stroke-linejoin="round">{shapes}</g>"#);
        }
        let small = js::string(small);
        if !labels.is_empty() {
            put!(content, r#"<g class="pele-axis-labels" font-size="{small}">{labels}</g>"#);
        }
        if !legend_out.is_empty() {
            put!(content, r#"<g class="pele-legend" font-size="{small}">{legend_out}</g>"#);
        }
        content += "</g>";
        let svg = svg_document("radar", total_width, total_height, size, options, &self.acc, &content);
        Rendered { svg, width: total_width, height: total_height, links: Vec::new() }
    }
}
