use super::axis::{auto_ticks, interval_ticks, time_format};
use super::dates::{Unit, add, add_days};
use super::db::{Db, Times, clock};
use super::super::common::fit_width::cap_width;
use crate::core::Model;
use crate::error::Result;
use crate::js::{self, SPACE};
use crate::regex;
use crate::svg::builder::{esc, esc_text, label_svg, num};
use crate::svg::root::svg_document;
use crate::svg::theme::{CRITICAL, ROUNDED, resolve_style};
use crate::svg::title::TITLE_ATTRS;
use crate::text::label::{Label, layout_label};
use crate::text::measurer::{TextMeasurer, style};
use crate::types::{RenderOptions, Rendered};
use crate::util::url::linked;
use crate::value::Config;
use super::time::{Date, in_zone};
use crate::util::hash::HashMap;

const WIDTH: f64 = 800.0;
const MIN_PLOT: f64 = 240.0;
const LABEL_GAP: f64 = 8.0;

// A task label sits on one row, so only its first line is kept.
fn one_line(raw: &str, measurer: &dyn TextMeasurer, size: f64) -> Label {
    let text = if raw.contains('<') { regex!(format!("(?i)<br[{SPACE}]*/?>")).replace_all(raw, " ") } else { raw.into() };
    let mut label = layout_label(&text, false, measurer, size, 4000.0, 0);
    if label.lines.len() > 1 {
        label.lines.truncate(1);
        label.widths.truncate(1);
        label.width = label.widths[0];
        label.height = label.line_height;
    }
    label
}

// Mermaid's compact mode: within a section, a task goes on the first row that is free when it starts.
fn pack_rows(group: &[usize], tasks: &Db, times: &[Times], offset: usize, row_of: &mut [Option<usize>]) -> usize {
    let mut sorted: Vec<usize> = group.iter().copied().filter(|&i| times[i].scheduled()).collect();
    let start = |i: usize| times[i].start.map_or(f64::NAN, |d| d.0);
    sorted.sort_by(|&a, &b| {
        let by_start = start(a) - start(b);
        let by = if by_start != 0.0 { by_start } else { tasks.tasks[a].order as f64 - tasks.tasks[b].order as f64 };
        by.partial_cmp(&0.0).unwrap_or(std::cmp::Ordering::Equal)
    });
    let mut free: Vec<f64> = Vec::new();
    for i in sorted {
        let begins = start(i);
        let row = free.iter().take_while(|&&end| begins < end).count();
        let end = times[i].end.map_or(f64::NAN, |d| d.0);
        if row == free.len() {
            free.push(end);
        } else {
            free[row] = end;
        }
        row_of[i] = Some(offset + row);
    }
    let mut rows = free.len();
    for &i in group {
        if row_of[i].is_none() {
            row_of[i] = Some(offset + rows);
            rows += 1;
        }
    }
    rows.max(1)
}

struct Bar {
    task: usize,
    label: Label,
    row: usize,
    x0: f64,
    x1: f64,
    label_x: f64,
    inside: bool,
}

impl Model for Db {
    fn render(&self, config: &Config, options: &RenderOptions) -> Result<Rendered> {
        in_zone(options.zone_offset.clone(), || self.draw(config, options))
    }
}

impl Db {
    fn draw(&self, config: &Config, options: &RenderOptions) -> Result<Rendered> {
        let gantt = config.object("gantt");
        let setting = |key: &str, min: f64, max: f64| {
            gantt.and_then(|g| g.number(key)).filter(|v| v.is_finite()).map(|v| js::min(max, js::max(min, v)))
        };
        let text = |key: &str| gantt.and_then(|g| g.str(key));
        let flag = |key: &str| gantt.and_then(|g| g.bool(key)) == Some(true);

        let size = options.font_size.unwrap_or(16.0);
        let measurer = options.measurer();
        let measurer = &*measurer;
        let pad = options.padding.unwrap_or(8.0);
        let now = clock(options.now);

        let label_size = setting("fontSize", 4.0, 72.0).unwrap_or_else(|| js::round(size * 0.8125));
        let section_size = setting("sectionFontSize", 4.0, 72.0).unwrap_or(label_size);
        let tick_size = js::round(size * 0.75);
        let bar_height = setting("barHeight", 4.0, 400.0).unwrap_or_else(|| js::round(label_size * 1.85));
        let bar_gap = setting("barGap", 0.0, 400.0).unwrap_or_else(|| js::round(bar_height / 4.0));
        let row_height = bar_height + bar_gap;
        let section_styles = js::round(setting("numberSectionStyles", 1.0, 1000.0).unwrap_or(4.0)) as usize;
        let compact = self.display_mode == "compact";
        let top_axis = self.top_axis || flag("topAxis");

        let mut schedule = self.schedule(now)?;
        let times = schedule.times.clone();
        let tasks = &self.tasks;
        let row_tasks: Vec<usize> = (0..tasks.len()).filter(|&i| !tasks[i].vert).collect();
        let mut verts: Vec<usize> = (0..tasks.len()).filter(|&i| tasks[i].vert && times[i].scheduled()).collect();

        let mut categories: HashMap<&str, usize> = HashMap::default();
        let mut category_order: Vec<&str> = Vec::new();
        for &i in &row_tasks {
            let section = tasks[i].section.as_str();
            if !categories.contains_key(section) {
                categories.insert(section, category_order.len());
                category_order.push(section);
            }
        }

        let mut row_of: Vec<Option<usize>> = vec![None; tasks.len()];
        let mut row_section: Vec<&str> = Vec::new();
        if compact {
            let mut groups: Vec<Vec<usize>> = vec![Vec::new(); category_order.len()];
            for &i in &row_tasks {
                groups[categories[tasks[i].section.as_str()]].push(i);
            }
            for (section, group) in category_order.iter().zip(&groups) {
                let rows = pack_rows(group, self, &times, row_section.len(), &mut row_of);
                row_section.extend(std::iter::repeat_n(*section, rows));
            }
        } else {
            for &i in &row_tasks {
                row_of[i] = Some(row_section.len());
                row_section.push(&tasks[i].section);
            }
        }
        let row_count = row_section.len();

        let mut start = f64::INFINITY;
        let mut stop = f64::NEG_INFINITY;
        for t in times.iter().filter(|t| t.scheduled()) {
            start = js::min(start, t.start.map_or(f64::NAN, |d| d.0));
            stop = js::max(stop, t.end.map_or(f64::NAN, |d| d.0));
        }
        let has_plot = start <= stop;

        let title = layout_label(self.title.as_deref().unwrap_or_default(), false, measurer, size, 4000.0, style::BOLD);
        let title_height = if title.height > 0.0 { title.height + 16.0 } else { 0.0 };

        if !has_plot {
            let width = (js::max(title.width, 1.0) + 2.0 * pad).ceil();
            let height = (js::max(title.height, 1.0) + 2.0 * pad).ceil();
            let content = label_svg(&title, width / 2.0, pad + title.height / 2.0, TITLE_ATTRS, None);
            let svg = svg_document("gantt", width, height, size, options, &self.acc, &content);
            return Ok(Rendered { svg, width, height, links: Vec::new() });
        }

        let mut section_labels: Vec<Label> = Vec::new();
        let mut section_width: f64 = 0.0;
        for section in &category_order {
            let label = layout_label(section, false, measurer, section_size, 180.0, 0);
            section_width = js::max(section_width, label.width);
            section_labels.push(label);
        }

        let axis_format = if !self.axis_format.is_empty() {
            self.axis_format.as_str()
        } else if self.date_format == "D" {
            "%d"
        } else {
            text("axisFormat").unwrap_or("%Y-%m-%d")
        };
        let tick_label = |t: f64| time_format(axis_format, Date::at(t));
        let sample_width = js::max(measurer.width(&tick_label(start), tick_size, 0), measurer.width(&tick_label(stop), tick_size, 0));

        let left = pad
            + setting("leftPadding", 0.0, 2000.0)
                .unwrap_or_else(|| js::max(if section_width > 0.0 { section_width + 24.0 } else { 0.0 }, sample_width / 2.0));
        let right_padding = setting("rightPadding", 0.0, 2000.0).unwrap_or_else(|| js::max(16.0, sample_width / 2.0));
        let target = cap_width(options, setting("useWidth", 100.0, 20000.0).unwrap_or(WIDTH), 280.0, 0.0);
        let plot_width = js::max(MIN_PLOT, target - left - right_padding - pad);
        let right = left + plot_width;
        let scale = if stop > start { plot_width / (stop - start) } else { 0.0 };
        let x = |t: f64| if scale == 0.0 { left + plot_width / 2.0 } else { left + (t - start) * scale };

        let tick_height = js::round(tick_size * 1.75);
        let top_padding = setting("topPadding", 0.0, 2000.0);
        let grid_start = setting("gridLineStartPadding", 0.0, 2000.0);
        let head_height = pad + title_height + if top_axis { tick_height } else { 0.0 };
        let plot_top = js::max(head_height, top_padding.unwrap_or(0.0));
        // Mermaid starts its grid lines above the first row by the difference between these two settings.
        // Here that only uses room a larger `topPadding` leaves free.
        let grid_lead = match (top_padding, grid_start) {
            (Some(top), Some(grid)) => js::max(0.0, js::min(top - grid, plot_top - head_height)),
            _ => 0.0,
        };
        let plot_height = row_count.max(1) as f64 * row_height;
        let plot_bottom = plot_top + plot_height;
        let time = |d: Option<Date>| d.map_or(f64::NAN, |d| d.0);

        // Bars and where their labels go: inside when they fit, otherwise beside the bar on the side with room.
        let mut bars: Vec<Bar> = Vec::new();
        let mut extent = right + right_padding;
        for &i in &row_tasks {
            let task = &tasks[i];
            let label = one_line(&task.task, measurer, label_size);
            let row = row_of[i].unwrap_or(0);
            if !times[i].scheduled() {
                let label_x = left + LABEL_GAP + label.width / 2.0;
                extent = js::max(extent, label_x + label.width / 2.0);
                bars.push(Bar { task: i, label, row, x0: f64::NAN, x1: f64::NAN, label_x, inside: false });
                continue;
            }
            let mut x0 = x(time(times[i].start));
            let mut x1 = js::max(x(time(times[i].render_end.or(times[i].end))), x0 + if task.milestone { 0.0 } else { 2.0 });
            if task.milestone {
                let mid = x0 + (x(time(times[i].end)) - x0) / 2.0;
                x0 = mid - bar_height / 2.0;
                x1 = mid + bar_height / 2.0;
            }
            let inside = !task.milestone && label.width + 2.0 * LABEL_GAP <= x1 - x0;
            let mut label_x = (x0 + x1) / 2.0;
            if !inside {
                let fits_right = x1 + LABEL_GAP + label.width <= right + right_padding;
                let fits_left = x0 - LABEL_GAP - label.width >= left;
                label_x = if fits_right || !fits_left { x1 + LABEL_GAP + label.width / 2.0 } else { x0 - LABEL_GAP - label.width / 2.0 };
                extent = js::max(extent, label_x + label.width / 2.0);
            }
            bars.push(Bar { task: i, label, row, x0, x1, label_x, inside });
        }

        let interval = self.tick_interval.as_deref().filter(|s| !s.is_empty()).or(text("tickInterval")).unwrap_or_default();
        let weekday = self.weekday.as_deref().or(text("weekday")).unwrap_or("sunday");
        let count = js::max(2.0, js::min(10.0, (plot_width / (sample_width + 24.0)).floor()));
        let ticks = interval_ticks(interval, weekday, start, stop, (plot_width / 3.0).ceil()).unwrap_or_else(|| auto_ticks(start, stop, count));

        let mut grid = String::new();
        let mut axis_bottom = String::new();
        let mut axis_top = String::new();
        let mut last_right = f64::NEG_INFINITY;
        let mut last_label = String::new();
        let bottom_y = plot_bottom + tick_height / 2.0 + 2.0;
        let top_y = plot_top - grid_lead - tick_height / 2.0 - 2.0;
        for &t in &ticks {
            let tx = x(t);
            put!(grid, "M{},{}V{}", num(tx), num(plot_top - grid_lead), num(plot_bottom));
            let label = tick_label(t);
            let width = measurer.width(&label, tick_size, 0);
            // A label is skipped when it would run into the one before it or only repeat it; its grid line stays.
            if tx - width / 2.0 < last_right + 8.0 || label == last_label {
                continue;
            }
            last_right = tx + width / 2.0;
            extent = js::max(extent, last_right);
            let body = text!(r#"text-anchor="middle">{}</text>"#, esc(&label));
            put!(axis_bottom, r#"<text x="{}" y="{}" {body}"#, num(tx), num(bottom_y + tick_size * 0.35));
            if top_axis {
                put!(axis_top, r#"<text x="{}" y="{}" {body}"#, num(tx), num(top_y + tick_size * 0.35));
            }
            last_label = label;
        }

        // Vertical markers take no row. Their labels go under the axis, on as many lines as it takes to keep them apart.
        let mut vert_lines = String::new();
        let mut vert_labels = String::new();
        let mut vert_ends: Vec<f64> = Vec::new();
        let vert_top = plot_bottom + tick_height + 4.0;
        let vert_line = js::round(label_size * 1.5);
        verts.sort_by(|&a, &b| time(times[a].start).partial_cmp(&time(times[b].start)).unwrap_or(std::cmp::Ordering::Equal));
        for &i in &verts {
            let task = &tasks[i];
            let vx = x(time(times[i].start));
            let label = one_line(&task.task, measurer, label_size);
            let cx = js::max(pad + label.width / 2.0, vx);
            let line = vert_ends.iter().take_while(|&&end| cx - label.width / 2.0 < end + 8.0).count();
            if line == vert_ends.len() {
                vert_ends.push(0.0);
            }
            vert_ends[line] = cx + label.width / 2.0;
            extent = js::max(extent, vert_ends[line]);
            let id = esc_text(&task.id);
            put!(
                vert_lines,
                r#"<path class="pele-vert" data-id="{id}" d="M{},{}V{}"/>"#,
                num(vx),
                num(plot_top - grid_lead),
                num(plot_bottom)
            );
            vert_labels += &label_svg(
                &label,
                cx,
                vert_top + line as f64 * vert_line + vert_line / 2.0,
                &text!(r#" class="pele-vert-label" data-id="{id}""#),
                None,
            );
        }

        let width = (js::max(extent, pad + title.width) + pad).ceil();
        let height = (plot_bottom + tick_height + if vert_ends.is_empty() { 0.0 } else { 4.0 + vert_ends.len() as f64 * vert_line } + pad).ceil();

        // Section bands, one per run of rows that share a section, shaded on alternate sections.
        let mut bands = String::new();
        let mut section_out = String::new();
        let mut row = 0;
        while row < row_count {
            let section = row_section[row];
            let mut end = row + 1;
            while end < row_count && row_section[end] == section {
                end += 1;
            }
            let category = categories[section];
            let index = category % section_styles.max(1);
            let y = plot_top + row as f64 * row_height;
            let h = (end - row) as f64 * row_height;
            if categories.len() > 1 || !section.is_empty() {
                put!(
                    bands,
                    r#"<rect class="pele-section pele-section-{index}" x="0" y="{}" width="{}" height="{}" fill="{}"/>"#,
                    num(y),
                    js::string(width),
                    num(h),
                    if index % 2 == 0 { "var(--_s)" } else { "none" }
                );
            }
            let label = &section_labels[category];
            section_out += &label_svg(
                label,
                pad + 8.0 + label.width / 2.0,
                y + h / 2.0,
                &text!(r#" class="pele-section-label" data-id="{}""#, esc_text(section)),
                options.icons.as_ref(),
            );
            row = end;
        }

        // Excluded days, as Mermaid marks them: a day at a time from the first task's start, and not at all
        // when the chart spans more than five years.
        let mut excluded = String::new();
        if (!self.excludes.is_empty() || !self.includes.is_empty()) && add(Date::at(start), 6.0, Unit::Year).0 > stop {
            let mut run: Option<(Date, Date)> = None;
            let mut flush = |run: &mut Option<(Date, Date)>| {
                let Some((from, to)) = run.take() else { return };
                let mut day_start = from;
                day_start.set_hours(0.0, 0.0, 0.0, 0.0);
                let mut day_end = to;
                day_end.set_hours(23.0, 59.0, 59.0, 999.0);
                let ex0 = js::max(left, x(day_start.0));
                let ex1 = js::min(right, x(day_end.0));
                if ex1 > ex0 {
                    put!(
                        excluded,
                        r#"<rect x="{}" y="{}" width="{}" height="{}"/>"#,
                        num(ex0),
                        num(plot_top),
                        num(ex1 - ex0),
                        num(plot_height)
                    );
                }
            };
            let mut day = Date::at(start);
            while day.0 <= stop {
                if schedule.is_invalid_date(day)? {
                    run = Some((run.map_or(day, |(from, _)| from), day));
                } else {
                    flush(&mut run);
                }
                day = add_days(day, 1.0);
            }
            flush(&mut run);
        }

        let mut links = Vec::new();
        let mut tasks_out = String::new();
        for bar in &bars {
            let task = &tasks[bar.task];
            let cy = plot_top + bar.row as f64 * row_height + row_height / 2.0;
            let state = if task.active {
                "active"
            } else if task.done {
                "done"
            } else {
                ""
            };
            let mut classes = String::from("pele-task");
            if !state.is_empty() {
                classes += " pele-";
                classes += state;
            }
            if task.crit {
                classes += " pele-crit";
            }
            if task.milestone {
                classes += " pele-milestone";
            }
            if task.clickable {
                classes += " pele-clickable";
            }

            let mut shape = String::new();
            let mut text_fill = "";
            if bar.x0.is_nan() {
                classes += " pele-unscheduled";
                text_fill = r#" fill="var(--_m)""#;
            } else {
                // A critical task takes the critical color in place of the accent. Done, it keeps the fill
                // of finished work and only its border is in that color.
                let color = if task.crit { CRITICAL } else { "var(--_c)" };
                let paint = match state {
                    "done" => r#"fill="var(--_a)""#.to_string(),
                    "active" => text!(r#"fill="{color}" fill-opacity="0.25""#),
                    _ => text!(r#"fill="{color}""#),
                };
                let stroke = text!(r#"stroke="{}""#, if state == "done" && !task.crit { "var(--_b)" } else { color });
                if task.milestone {
                    let cx = (bar.x0 + bar.x1) / 2.0;
                    let r = bar_height / 2.0;
                    shape = text!(
                        r#"<path d="M{},{}L{},{}L{},{}L{},{}Z" {paint} {stroke} stroke-linejoin="round"/>"#,
                        num(cx),
                        num(cy - r),
                        num(cx + r),
                        num(cy),
                        num(cx),
                        num(cy + r),
                        num(cx - r),
                        num(cy)
                    );
                } else {
                    shape = text!(
                        r#"<rect x="{}" y="{}" width="{}" height="{}" {paint} {stroke}{ROUNDED}/>"#,
                        num(bar.x0),
                        num(cy - bar_height / 2.0),
                        num(bar.x1 - bar.x0),
                        num(bar_height)
                    );
                }
                if bar.inside {
                    text_fill = if state.is_empty() { r#" fill="var(--_bg)""# } else { "" };
                } else if state == "done" {
                    text_fill = r#" fill="var(--_m)""#;
                }
            }

            let mut body = shape + &label_svg(&bar.label, bar.label_x, cy, &text!(r#" class="pele-label"{text_fill}"#), None);
            if let Some(url) = self.links.get(&task.id) {
                body = linked(body, url, &task.id, &mut links, options, "");
            }
            put!(tasks_out, r#"<g class="{classes}" data-id="{}">{body}</g>"#, esc_text(&task.id));
        }

        let mut today = String::new();
        if self.today_marker != "off" && now >= start && now <= stop && stop > start {
            let tx = x(now);
            let top = plot_top - grid_lead;
            let style = if self.today_marker.is_empty() {
                String::new()
            } else {
                resolve_style(&self.today_marker.split(',').collect::<Vec<_>>()).line
            };
            put!(
                today,
                r#"<g class="pele-today"><path d="M{},{}V{}" fill="none" stroke="var(--_c)" stroke-width="2"{style}/>"#,
                num(tx),
                num(top),
                num(plot_bottom)
            );
            if style.is_empty() {
                put!(today, r#"<path d="M{},{}H{}L{},{}Z" fill="var(--_c)"/>"#, num(tx - 4.0), num(top - 5.0), num(tx + 4.0), num(tx), num(top + 1.0));
            }
            today += "</g>";
        }

        let mut axis_line = text!("M{},{}H{}", num(left), num(plot_bottom), num(right));
        if top_axis {
            put!(axis_line, "M{},{}H{}", num(left), num(plot_top - grid_lead), num(right));
        }
        let mut content = label_svg(&title, width / 2.0, pad + title.height / 2.0, TITLE_ATTRS, None);
        if !bands.is_empty() {
            put!(content, r#"<g class="pele-sections">{bands}</g>"#);
        }
        if !excluded.is_empty() {
            put!(content, r#"<g class="pele-excluded" fill="var(--_a)">{excluded}</g>"#);
        }
        put!(
            content,
            r#"<g class="pele-grid" fill="none"><path d="{grid}" stroke="var(--_b)" stroke-dasharray="1 3"/><path d="{axis_line}" stroke="var(--_b)"/></g>"#
        );
        if !vert_lines.is_empty() {
            put!(content, r#"<g class="pele-verts" fill="none" stroke="var(--_l)" stroke-width="1.5" stroke-dasharray="4 3">{vert_lines}</g>"#);
        }
        content += &today;
        let (label_font, section_font) = (num(label_size), num(section_size));
        put!(content, r#"<g class="pele-tasks" font-size="{label_font}">{tasks_out}</g>"#);
        put!(content, r#"<g class="pele-section-labels" font-size="{section_font}">{section_out}</g>"#);
        put!(content, r#"<g class="pele-axis" font-size="{}" fill="var(--_m)">{axis_bottom}{axis_top}</g>"#, js::string(tick_size));
        if !vert_labels.is_empty() {
            put!(content, r#"<g class="pele-vert-labels" font-size="{label_font}">{vert_labels}</g>"#);
        }

        let svg = svg_document("gantt", width, height, size, options, &self.acc, &content);
        Ok(Rendered { svg, width, height, links })
    }
}
