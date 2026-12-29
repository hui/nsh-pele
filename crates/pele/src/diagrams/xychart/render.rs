use super::db::{Kind, XAxis, XyChart};
use super::ticks::{tick_index, tick_step, tick_value, ticks_between};
use crate::core::Model;
use crate::diagrams::common::fit_width::cap_width;
use crate::error::{PeleError, Result};
use crate::js;
use crate::svg::builder::{esc, esc_text, label_svg, num};
use crate::svg::root::{Accessible, svg_document};
use crate::svg::theme::series_color;
use crate::svg::title::TITLE_ATTRS;
use crate::text::label::{Label, layout_label};
use crate::text::measurer::{TextMeasurer, style};
use crate::types::{RenderOptions, Rendered};
use crate::value::{Config, Value};

const TICK: f64 = 4.0;
const SWATCH: f64 = 12.0;
const ROW: f64 = 26.0;
const LEGEND_GAP: f64 = 24.0;
const LIMIT: f64 = 1e300;

struct Mark {
    at: f64,
    label: Label,
}

fn on(config: &Config, key: &str, fallback: bool) -> bool {
    config.bool(key).unwrap_or(fallback)
}

fn dimension(value: Option<&Value>, fallback: f64) -> f64 {
    value.and_then(Value::as_number).filter(|&v| v > 0.0).map_or(fallback, |v| js::round(js::min(js::max(v, 100.0), 4000.0)))
}

fn finite(value: Option<f64>) -> Option<f64> {
    value.filter(|v| v.is_finite()).map(|v| js::min(js::max(v, -LIMIT), LIMIT))
}

fn widest(marks: &[Mark]) -> f64 {
    marks.iter().fold(0.0, |width, mark| js::max(width, mark.label.width))
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Anchor {
    Start,
    Middle,
    End,
}

// Writes a label with its left edge, center or right edge at x. A plain one-line label keeps
// its place when the text is wider or narrower than measured.
fn aligned(label: &Label, x: f64, y: f64, anchor: Anchor) -> String {
    if let [line] = label.lines.as_slice()
        && let [only] = line.as_slice()
        && only.icon.is_none()
        && only.style == 0
    {
        let name = match anchor {
            Anchor::Start => "start",
            Anchor::Middle => "middle",
            Anchor::End => "end",
        };
        return text!(r#"<text x="{}" y="{}" text-anchor="{name}">{}</text>"#, num(x), num(y + label.size * 0.35), esc(&only.text));
    }
    let shift = match anchor {
        Anchor::Start => label.width / 2.0,
        Anchor::End => -label.width / 2.0,
        Anchor::Middle => 0.0,
    };
    label_svg(label, x + shift, y, "", None)
}

struct Values {
    lo: f64,
    hi: f64,
    exact: bool,
}

impl Values {
    fn marks(&mut self, length: f64, spacing: f64, text: &dyn Fn(&str, f64) -> Label) -> Vec<Mark> {
        let step = tick_step((self.hi - self.lo).abs(), js::max(2.0, js::min(10.0, (length / spacing).floor())));
        if !self.exact {
            self.lo = tick_value(step, (tick_index(step, self.lo) + 1e-9).floor());
            self.hi = tick_value(step, (tick_index(step, self.hi) - 1e-9).ceil());
        }
        let (lo, hi) = (self.lo, self.hi);
        ticks_between(js::min(lo, hi), js::max(lo, hi), step)
            .into_iter()
            .map(|value| Mark { at: (value - lo) / (hi - lo), label: text(&js::string(value), 4000.0) })
            .collect()
    }
}

impl Model for XyChart {
    fn render(&self, config: &Config, options: &RenderOptions) -> Result<Rendered> {
        if self.plots.is_empty() {
            return Err(PeleError::semantic("No Plot to render, please provide a plot with some data"));
        }
        let empty = Config::new();
        let record = |config: &'_ Config, key: &str| -> Config { config.object(key).cloned().unwrap_or_default() };
        let chart = config.object("xyChart").unwrap_or(&empty);
        let size = options.font_size.unwrap_or(16.0);
        let small = js::round(size * 0.875);
        let tiny = js::round(size * 0.75);
        let measurer = options.measurer();
        let measurer: &dyn TextMeasurer = &*measurer;
        let pad = options.padding.unwrap_or(8.0);
        let natural = dimension(chart.get("width"), 700.0);
        let width = cap_width(options, natural, 240.0, 0.0);
        // A narrower chart is not as much shorter, so that the plot keeps room for its marks.
        let height = js::round(dimension(chart.get("height"), 500.0) * js::max(0.6, width / natural));
        let horizontal = self.horizontal.unwrap_or_else(|| chart.get("chartOrientation") == Some(&Value::String("horizontal".into())));
        // The value of a bar is always written past its end, which is what showDataLabelOutsideBar asks
        // for in Mermaid. Inside, whether it fits changes from bar to bar and with the width of the chart.
        let show_values = on(chart, "showDataLabel", false);
        let x = &self.x_axis;
        let plots = &self.plots;
        let text = |raw: Option<&str>, font_size: f64, max: f64| layout_label(raw.unwrap_or_default(), false, measurer, font_size, max, 0);
        let line_height = text(Some("0"), small, 4000.0).height;
        let tiny_height = text(Some("0"), tiny, 4000.0).height;

        let shown_title = if on(chart, "showTitle", true) { self.title.as_deref() } else { None };
        let title = layout_label(shown_title.unwrap_or_default(), false, measurer, size, width - 2.0 * pad, style::BOLD);
        let title_space = if title.height > 0.0 { title.height + 12.0 } else { 0.0 };

        let mut legend = Vec::new();
        let mut legend_width = 0.0;
        if on(chart, "showLegend", true) {
            for (index, plot) in plots.iter().enumerate() {
                if plot.title.is_empty() {
                    continue;
                }
                let label = text(Some(&plot.title), small, width * 0.3);
                legend_width = js::max(legend_width, label.width + SWATCH + 8.0);
                legend.push((index, label));
            }
        }
        let legend_space = if legend.is_empty() { 0.0 } else { legend_width + LEGEND_GAP };

        // The value range: as written, or taken from the data, where bars stand on zero and the
        // range grows to whole steps.
        let bars = plots.iter().filter(|plot| plot.kind == Kind::Bar).count();
        let mut lo = finite(Some(self.y_min)).unwrap_or(f64::INFINITY);
        let mut hi = finite(Some(self.y_max)).unwrap_or(f64::NEG_INFINITY);
        let exact = self.has_set_y_axis && lo.is_finite() && hi.is_finite() && lo != hi;
        if !exact {
            lo = f64::INFINITY;
            hi = f64::NEG_INFINITY;
            for value in plots.iter().flat_map(|plot| plot.data.iter()).filter_map(|&raw| finite(raw)) {
                if value < lo {
                    lo = value;
                }
                if value > hi {
                    hi = value;
                }
            }
            if lo > hi {
                (lo, hi) = (0.0, 0.0);
            }
            if bars > 0 {
                lo = js::min(lo, 0.0);
                hi = js::max(hi, 0.0);
            }
            if lo == hi {
                if lo == 0.0 {
                    hi = 1.0;
                } else {
                    lo -= lo.abs() / 2.0;
                    hi += hi.abs() / 2.0;
                }
            }
        }
        let mut values = Values { lo, hi, exact };
        let small_text = |raw: &str, max: f64| text(Some(raw), small, max);

        // Places along the category axis are fractions of its length. Categories and bars sit in the
        // middle of equal slots; the points of a line on a numeric axis run from end to end.
        let (band, count) = match x {
            XAxis::Band { categories } => (Some(categories), categories.len().max(1)),
            XAxis::Linear { .. } => (None, plots.iter().fold(1, |count, plot| count.max(plot.data.len()))),
        };
        let count = count as f64;
        let slot = 1.0 / count;
        let inset = if band.is_some() || bars > 0 { slot / 2.0 } else { 0.0 };
        let (x0, x1) = match *x {
            XAxis::Linear { min, max } => (finite(Some(min)), finite(Some(max))),
            XAxis::Band { .. } => (None, None),
        };
        let range = x0.zip(x1).filter(|(x0, x1)| x0 != x1);
        let place = |i: usize, n: usize| -> f64 {
            if band.is_some() {
                return (i as f64 + 0.5) * slot;
            }
            let at = if n > 1 {
                i as f64 / (n - 1) as f64
            } else if range.is_some() {
                0.0
            } else {
                0.5
            };
            inset + at * (1.0 - 2.0 * inset)
        };

        let category_conf = record(chart, "xAxis");
        let value_conf = record(chart, "yAxis");
        let (left_conf, bottom_conf) = if horizontal { (&category_conf, &value_conf) } else { (&value_conf, &category_conf) };
        let (left_name, bottom_name) = if horizontal { (&self.x_title, &self.y_title) } else { (&self.y_title, &self.x_title) };
        let left_title = text(on(left_conf, "showTitle", true).then_some(left_name.as_str()), small, height * 0.8);
        let bottom_title = text(on(bottom_conf, "showTitle", true).then_some(bottom_name.as_str()), small, width * 0.8);
        let left_tick = if on(left_conf, "showTick", true) { TICK } else { 0.0 };
        let bottom_tick = if on(bottom_conf, "showTick", true) { TICK } else { 0.0 };
        let left_labels = on(left_conf, "showLabel", true);
        let bottom_labels = on(bottom_conf, "showLabel", true);

        let wrap_at = if horizontal { width * 0.3 } else { js::max(48.0, (width - 2.0 * pad - 64.0 - legend_space) * slot - 8.0) };
        let categories: Vec<Label> = match band {
            Some(names) if on(&category_conf, "showLabel", true) => names.iter().map(|name| small_text(name, wrap_at)).collect(),
            _ => Vec::new(),
        };
        let category_width = categories.iter().fold(0.0, |w, label| js::max(w, label.width));
        let category_height = categories.iter().fold(0.0, |h, label| js::max(h, label.height));

        // The labelled places of the category axis. Labels that would run into each other are thinned out.
        let category_marks = |length: f64| -> Vec<Mark> {
            let mut marks = Vec::new();
            if let Some(names) = band {
                let need = if categories.is_empty() {
                    8.0
                } else if horizontal {
                    category_height
                } else {
                    category_width + 12.0
                };
                let every = js::max(1.0, (need / (length * slot)).ceil());
                let mut i = 0.0;
                while i < names.len() as f64 {
                    let label = categories.get(i as usize).cloned().unwrap_or_default();
                    marks.push(Mark { at: (i + 0.5) * slot, label });
                    i += every;
                }
            } else if let Some((x0, x1)) = range {
                let step = tick_step((x1 - x0).abs(), js::max(2.0, js::min(10.0, (length / if horizontal { 32.0 } else { 80.0 }).floor())));
                for value in ticks_between(js::min(x0, x1), js::max(x0, x1), step) {
                    marks.push(Mark {
                        at: inset + ((value - x0) / (x1 - x0)) * (1.0 - 2.0 * inset),
                        label: small_text(&js::string(value), 4000.0),
                    });
                }
            } else if let Some(x0) = x0 {
                marks.push(Mark { at: 0.5, label: small_text(&js::string(x0), 4000.0) });
            }
            marks
        };

        // Room past the end of the value axis for what is written beside a point or a bar.
        let mut point_label_width = 0.0;
        let mut value_width = 0.0;
        for plot in plots {
            for label in plot.point_labels.iter().flatten() {
                point_label_width = js::max(point_label_width, measurer.width(label, tiny, 0));
            }
            if show_values && horizontal && plot.kind == Kind::Bar {
                for &value in &plot.data {
                    let written = finite(value).map(js::string).unwrap_or_default();
                    value_width = js::max(value_width, measurer.width(&written, tiny, 0));
                }
            }
        }

        let bottom_label_height = if !bottom_labels {
            0.0
        } else if horizontal || band.is_none() {
            line_height
        } else {
            category_height
        };
        let bottom_space = bottom_tick
            + if bottom_label_height > 0.0 { bottom_label_height + 4.0 } else { 0.0 }
            + if bottom_title.height > 0.0 { bottom_title.height + 4.0 } else { 0.0 };
        let headroom = if horizontal {
            0.0
        } else if point_label_width > 0.0 || show_values {
            tiny_height + 4.0
        } else if left_labels {
            line_height / 2.0
        } else {
            0.0
        };
        let top = pad + title_space + headroom;
        let plot_height = js::max(1.0, height - pad - bottom_space - top);
        let bottom = top + plot_height;

        let value_text = |raw: &str, max: f64| small_text(raw, max);
        let left_marks = if horizontal { category_marks(plot_height) } else { values.marks(plot_height, 56.0, &value_text) };
        let left_label_width = if left_labels { widest(&left_marks) } else { 0.0 };
        let left = pad
            + if left_title.height > 0.0 { left_title.height + 6.0 } else { 0.0 }
            + if left_label_width > 0.0 { left_label_width + 6.0 } else { 0.0 }
            + left_tick;
        let beside = js::max(
            if point_label_width > 0.0 { point_label_width + 12.0 } else { 0.0 },
            if value_width > 0.0 { value_width + 8.0 } else { 0.0 },
        );
        let reach = if horizontal { js::min(width * 0.25, beside) } else { 0.0 };
        let mut plot_width = js::max(1.0, width - pad - left - legend_space - reach);
        let bottom_marks = if horizontal { values.marks(plot_width, 80.0, &value_text) } else { category_marks(plot_width) };
        if bottom_labels && legend_space + reach == 0.0 {
            let over =
                bottom_marks.iter().fold(0.0, |over, mark| js::max(over, mark.at * plot_width + mark.label.width / 2.0 - plot_width));
            plot_width = js::max(1.0, plot_width - over);
        }
        let right = left + plot_width;
        let Values { lo, hi, .. } = values;

        let px = |c: f64, v: f64| if horizontal { left + v * plot_width } else { left + c * plot_width };
        let py = |c: f64, v: f64| if horizontal { top + c * plot_height } else { bottom - v * plot_height };
        let scale = |value: f64| (value - lo) / (hi - lo);
        let clamp = |v: f64| js::min(js::max(v, 0.0), 1.0);

        // A line across the plot at a place on the value axis.
        let rule = |v: f64| {
            if horizontal {
                text!("M{},{}V{}", num(px(0.0, v)), num(top), num(bottom))
            } else {
                text!("M{},{}H{}", num(left), num(py(0.0, v)), num(right))
            }
        };

        let grid: String = (if horizontal { &bottom_marks } else { &left_marks }).iter().map(|mark| rule(mark.at)).collect();

        let mut axis = String::new();
        let mut labels = String::new();
        if on(left_conf, "showAxisLine", true) {
            put!(axis, "M{},{}V{}", num(left), num(top), num(bottom));
        }
        if on(bottom_conf, "showAxisLine", true) {
            put!(axis, "M{},{}H{}", num(left), num(bottom), num(right));
        }
        for mark in &left_marks {
            let y = if horizontal { top + mark.at * plot_height } else { bottom - mark.at * plot_height };
            if left_tick != 0.0 {
                put!(axis, "M{},{}h{}", num(left), num(y), js::string(-left_tick));
            }
            if left_labels {
                labels += &aligned(&mark.label, left - left_tick - 6.0, y, Anchor::End);
            }
        }
        for mark in &bottom_marks {
            let at = left + mark.at * plot_width;
            if bottom_tick != 0.0 {
                put!(axis, "M{},{}v{}", num(at), num(bottom), js::string(bottom_tick));
            }
            if bottom_labels {
                labels += &aligned(&mark.label, at, bottom + bottom_tick + 4.0 + mark.label.height / 2.0, Anchor::Middle);
            }
        }

        let span = (if horizontal { plot_height } else { plot_width }) * slot;
        let group = span * 0.7;
        let bars_f = bars as f64;
        let thickness = group / js::max(bars_f, 1.0);
        let gap = if bars > 1 { js::min(2.0, thickness * 0.2) } else { 0.0 };
        let base = clamp(scale(0.0));
        // Bars that go both ways get a line to stand on.
        if bars > 0 && base > 0.0 && base < 1.0 {
            axis += &rule(base);
        }
        // Lines are drawn over the bars wherever they were declared, as a bar would hide part of one
        // under it. A series keeps the color of its place in the source.
        let mut series = String::new();
        let mut lines = String::new();
        let mut outside = String::new();
        let mut point_labels = String::new();
        let mut bar = 0.0;
        let tiny_text = js::string(tiny);
        for (index, plot) in plots.iter().enumerate() {
            let color = series_color(index);
            let id = if plot.title.is_empty() { String::new() } else { text!(r#" data-id="{}""#, esc_text(&plot.title)) };
            // A series declared before the categories can hold more values than there are categories.
            let n = if band.is_some() { plot.data.len().min(count as usize) } else { plot.data.len() };
            if plot.kind == Kind::Bar {
                let offset = (bar - (bars_f - 1.0) / 2.0) * thickness - (thickness - gap) / 2.0;
                bar += 1.0;
                let mut rects = String::new();
                for (i, &raw) in plot.data.iter().take(n).enumerate() {
                    let Some(value) = finite(raw) else { continue };
                    let c = place(i, n);
                    let v = clamp(scale(value));
                    let from = js::min(base, v);
                    let to = js::max(base, v);
                    let bx = if horizontal { px(c, from) } else { px(c, 0.0) + offset };
                    let by = if horizontal { py(c, 0.0) + offset } else { py(c, to) };
                    let bw = if horizontal { (to - from) * plot_width } else { thickness - gap };
                    let bh = if horizontal { thickness - gap } else { (to - from) * plot_height };
                    put!(rects, r#"<rect x="{}" y="{}" width="{}" height="{}"/>"#, num(bx), num(by), num(bw), num(bh));
                    if !show_values {
                        continue;
                    }
                    let label = js::string(value);
                    let w = measurer.width(&label, tiny, 0);
                    // Towards the end of the bar: 1 when it runs up or right from the baseline, -1 the other way.
                    let out = if v >= base { 1.0 } else { -1.0 };
                    let mut tx = bx + bw / 2.0;
                    let mut ty = by + bh / 2.0;
                    let mut anchor = "middle";
                    if horizontal {
                        if bh < tiny {
                            continue;
                        }
                        tx = (if out > 0.0 { bx + bw } else { bx }) + out * 6.0;
                        anchor = if out > 0.0 { "start" } else { "end" };
                    } else {
                        if w + 2.0 > span / bars_f {
                            continue;
                        }
                        ty = (if out > 0.0 { by } else { by + bh }) - out * (tiny_height / 2.0 + 2.0);
                    }
                    put!(outside, r#"<text x="{}" y="{}" text-anchor="{anchor}">{label}</text>"#, num(tx), num(ty + tiny * 0.35));
                }
                put!(series, r#"<g class="pele-series pele-bars"{id} fill="{color}">{rects}</g>"#);
                continue;
            }

            // A line is cut where it leaves the value range, so it stays inside the plot.
            let mut d = String::new();
            let mut dots = String::new();
            let mut pen = false;
            let mut pc = 0.0;
            let mut pv = f64::NAN;
            for (i, &raw) in plot.data.iter().take(n).enumerate() {
                let Some(value) = finite(raw) else {
                    pv = f64::NAN;
                    continue;
                };
                let c = place(i, n);
                let v = scale(value);
                let visible = (0.0..=1.0).contains(&v);
                if pv.is_nan() {
                    if visible {
                        put!(d, "M{},{}", num(px(c, v)), num(py(c, v)));
                    }
                    pen = visible;
                } else {
                    let dv = v - pv;
                    let mut t0 = 0.0;
                    let mut t1 = 1.0;
                    if dv != 0.0 {
                        let a = -pv / dv;
                        let b = (1.0 - pv) / dv;
                        t0 = js::max(t0, js::min(a, b));
                        t1 = js::min(t1, js::max(a, b));
                    } else if !visible {
                        t0 = 2.0;
                    }
                    if t0 <= t1 {
                        let c0 = pc + (c - pc) * t0;
                        let v0 = pv + dv * t0;
                        let c1 = pc + (c - pc) * t1;
                        let v1 = pv + dv * t1;
                        if !pen || t0 > 0.0 {
                            put!(d, "M{},{}", num(px(c0, v0)), num(py(c0, v0)));
                        }
                        put!(d, "L{},{}", num(px(c1, v1)), num(py(c1, v1)));
                    }
                    pen = visible;
                }
                pc = c;
                pv = v;
                if !visible {
                    continue;
                }
                let cx = px(c, v);
                let cy = py(c, v);
                if span >= 12.0 {
                    put!(dots, r#"<circle cx="{}" cy="{}" r="3"/>"#, num(cx), num(cy));
                }
                let label = text(plot.point_labels.as_ref().and_then(|labels| labels.get(i)).map(String::as_str), tiny, 4000.0);
                if label.height > 0.0 {
                    let half = label.width / 2.0;
                    point_labels += &if horizontal {
                        aligned(&label, cx + 10.0, cy, Anchor::Start)
                    } else {
                        aligned(&label, js::max(js::min(cx, right - half), left + half), cy - 6.0 - label.height / 2.0, Anchor::Middle)
                    };
                }
            }
            put!(lines, r#"<g class="pele-series pele-line"{id} fill="{color}">"#);
            if !d.is_empty() {
                put!(
                    lines,
                    r#"<path d="{d}" fill="none" stroke="{color}" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"/>"#
                );
            }
            lines += &dots;
            lines += "</g>";
        }

        let mut titles = String::new();
        if left_title.height > 0.0 {
            put!(
                titles,
                r#"<g transform="translate({},{}) rotate(-90)">{}</g>"#,
                num(pad + left_title.height / 2.0),
                num(top + plot_height / 2.0),
                label_svg(&left_title, 0.0, 0.0, "", None)
            );
        }
        titles += &label_svg(&bottom_title, left + plot_width / 2.0, height - pad - bottom_title.height / 2.0, "", None);

        let mut legend_out = String::new();
        let legend_height: f64 = legend.iter().map(|(_, label)| js::max(ROW, label.height + 6.0)).fold(0.0, |sum, row| sum + row);
        let mut ly = top + js::max(0.0, (plot_height - legend_height) / 2.0);
        let lx = right + reach + LEGEND_GAP;
        for (index, label) in &legend {
            let row = js::max(ROW, label.height + 6.0);
            if ly + row > height {
                break;
            }
            let y = ly + row / 2.0;
            let color = series_color(*index);
            let plot = &plots[*index];
            put!(legend_out, r#"<g class="pele-legend-item" data-id="{}">"#, esc_text(&plot.title));
            if plot.kind == Kind::Bar {
                put!(
                    legend_out,
                    r#"<rect x="{}" y="{}" width="{SWATCH}" height="{SWATCH}" rx="2" fill="{color}"/>"#,
                    num(lx),
                    num(y - SWATCH / 2.0)
                );
            } else {
                put!(
                    legend_out,
                    r#"<path d="M{},{}h{SWATCH}" stroke="{color}" stroke-width="2" stroke-linecap="round"/>"#,
                    num(lx),
                    num(y)
                );
            }
            legend_out += &label_svg(label, lx + SWATCH + 8.0 + label.width / 2.0, y, "", None);
            legend_out += "</g>";
            ly += row;
        }

        let small_text = js::string(small);
        let mut content = label_svg(&title, width / 2.0, pad + title.height / 2.0, TITLE_ATTRS, None);
        if !grid.is_empty() {
            put!(content, r#"<path class="pele-grid" d="{grid}" stroke="var(--_a)"/>"#);
        }
        put!(content, r#"<g class="pele-plot">{series}{lines}</g>"#);
        if !axis.is_empty() {
            put!(content, r#"<path class="pele-axis" d="{axis}" fill="none" stroke="var(--_b)"/>"#);
        }
        if !labels.is_empty() {
            put!(content, r#"<g class="pele-axis-labels" font-size="{small_text}" fill="var(--_m)">{labels}</g>"#);
        }
        if !titles.is_empty() {
            put!(content, r#"<g class="pele-axis-titles" font-size="{small_text}">{titles}</g>"#);
        }
        if !outside.is_empty() {
            put!(content, r#"<g class="pele-data-labels" font-size="{tiny_text}">{outside}</g>"#);
        }
        if !point_labels.is_empty() {
            put!(content, r#"<g class="pele-point-labels" font-size="{tiny_text}">{point_labels}</g>"#);
        }
        if !legend_out.is_empty() {
            put!(content, r#"<g class="pele-legend" font-size="{small_text}">{legend_out}</g>"#);
        }

        let acc = Accessible { title: self.acc_title.clone(), descr: self.acc_descr.clone() };
        let svg = svg_document("xychart", width, height, size, options, &acc, &content);
        Ok(Rendered { svg, width, height, links: Vec::new() })
    }
}
