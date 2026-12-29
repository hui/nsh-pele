use super::common::fit::{fit_label, plain_label};
use super::common::fit_width::turn_to_fit;
use super::common::scan::{Tokens, accessibility, skip_trivia, word_at};
use crate::core::{Diagram, Model, Source};
use crate::error::{Result, syntax_error};
use crate::js;
use crate::svg::builder::{esc_text, label_svg, num};
use crate::svg::root::{Accessible, svg_document};
use crate::svg::theme::{ROUNDED, series_color};
use crate::svg::title::TITLE_ATTRS;
use crate::text::label::Label;
use crate::text::measurer::style;
use crate::types::{RenderOptions, Rendered};
use crate::value::Config;
use crate::util::hash::HashMap;

pub static DIAGRAM: Diagram = Diagram { section: "journey", keep_comments: false, math: false, parse };

const END: usize = 0;
const EOF: usize = 1;
const INVALID: usize = 2;
const NEWLINE: usize = 3;
const JOURNEY: usize = 4;
const TITLE: usize = 5;
const ACC_TITLE: usize = 6;
const ACC_DESCR: usize = 8;
const ACC_DESCR_MULTILINE_VALUE: usize = 10;
const SECTION: usize = 11;
const TASK_NAME: usize = 12;
const TASK_DATA: usize = 13;
const COLON: usize = 14;

const TOKEN_NAMES: [&str; 15] = [
    "$end",
    "EOF",
    "INVALID",
    "NEWLINE",
    "journey",
    "title",
    "acc_title",
    "acc_title_value",
    "acc_descr",
    "acc_descr_value",
    "acc_descr_multiline_value",
    "section",
    "taskName",
    "taskData",
    ":",
];

const STATEMENT: &str = "'EOF', 'SPACE', 'NEWLINE', 'title', 'acc_title', 'acc_descr', 'acc_descr_multiline_value', 'section', 'taskName'";

// `#`, a line break, and `;` end every kind of text; a colon also ends a task name or a section.
fn text_end(src: &str, from: usize, colon: bool) -> usize {
    src.as_bytes()[from..]
        .iter()
        .position(|&c| c == b'#' || c == b'\n' || c == b';' || (colon && c == b':'))
        .map_or(src.len(), |at| from + at)
}

/// The keyword at `p` of `length` bytes and the whitespace character after it, if there is one.
fn spaced(src: &str, p: usize, length: usize) -> Option<(char, usize)> {
    js::char_at(src, p + length).filter(|&c| js::is_space(c)).map(|c| (c, p + length + c.len_utf8()))
}

fn tokenize<'a>(src: &'a str) -> Tokens<'a> {
    let n = src.len();
    let b = src.as_bytes();
    let mut out = Tokens::default();
    let mut p = 0;
    loop {
        p = skip_trivia(src, p);
        if p >= n {
            break;
        }
        let c = b[p];
        let emit = |out: &mut Tokens<'a>, kind: usize, e: usize| {
            out.push(kind, &src[p..e], p);
            e
        };
        if c == b'\n' {
            let e = p + b[p..].iter().take_while(|&&c| c == b'\n').count();
            p = emit(&mut out, NEWLINE, e);
            continue;
        }
        if word_at(src, p, "journey") && !js::char_at(src, p + 7).is_some_and(js::is_word) {
            p = emit(&mut out, JOURNEY, p + 7);
            continue;
        }
        if word_at(src, p, "title") {
            // Unlike Mermaid, ignore bare titles.
            let rest = &src[p + 5..];
            let e = p + 5 + (rest.len() - rest.trim_start_matches(|c| c != '\n' && js::is_space(c)).len());
            if e == n || b[e] == b'\n' {
                p = e;
                continue;
            }
            if let Some((_, from)) = spaced(src, p, 5).filter(|&(sep, _)| sep != '\r') {
                let e = text_end(src, from, false);
                if e > from {
                    p = emit(&mut out, TITLE, e);
                    continue;
                }
            }
        }
        let e = accessibility(src, p, &mut out, ACC_TITLE);
        if e != p {
            p = e;
            continue;
        }
        // Like Mermaid, a bare section uses the next line as its name.
        if word_at(src, p, "section")
            && let Some((_, from)) = spaced(src, p, 7)
        {
            let e = text_end(src, from, true);
            if e > from {
                p = emit(&mut out, SECTION, e);
                continue;
            }
        }
        p = match c {
            b':' => {
                let e = text_end(src, p + 1, false);
                if e > p + 1 { emit(&mut out, TASK_DATA, e) } else { emit(&mut out, COLON, p + 1) }
            }
            b';' => emit(&mut out, INVALID, p + 1),
            _ => emit(&mut out, TASK_NAME, text_end(src, p + 1, true)),
        };
    }

    // Jison marks its lexer done when a rule runs on empty input, so an accessibility value that
    // matches nothing at the very end of the text is followed by no EOF token.
    if out.starts.last().is_none_or(|&start| start < n) {
        out.push(EOF, "", n);
    }
    out.push(END, "", n);
    out
}

struct Task {
    task: String,
    // As written: any number, or NaN when the score is not one.
    score: f64,
    people: Vec<String>,
    // Name of the section in force when the task was declared, '' before the first one.
    section: String,
}

struct Journey {
    title: Option<String>,
    acc: Accessible,
    tasks: Vec<Task>,
}

fn parse(source: Source) -> Result<Box<dyn Model>> {
    let src = source.text;
    let Tokens { types, texts, starts } = tokenize(src);
    let fail = |i: usize, expected: &str| {
        let got = if types[i] == END { "1" } else { TOKEN_NAMES[types[i]] };
        syntax_error(src, starts[i], &text!("Expecting {expected}, got '{got}'"))
    };
    if types[0] != JOURNEY {
        return Err(fail(0, "'journey'"));
    }

    let mut model = Journey { title: source.title, acc: Accessible::default(), tasks: Vec::new() };
    let mut section = String::new();
    let acc_descr = |text: &str| {
        let mut out = String::with_capacity(text.len());
        let mut chars = text.chars().peekable();
        while let Some(c) = chars.next() {
            out.push(c);
            if c == '\n' {
                while chars.next_if(|&c| js::is_space(c)).is_some() {}
            }
        }
        out
    };
    let mut i = 1;
    loop {
        let text = texts[i];
        match types[i] {
            NEWLINE => {}
            TITLE => model.title = Some(spaced(text, 0, 5).map_or("", |(_, from)| &text[from..]).to_string()),
            ACC_TITLE => {
                i += 1;
                model.acc.title = Some(js::trim(texts[i]).to_string());
            }
            ACC_DESCR => {
                i += 1;
                model.acc.descr = Some(acc_descr(js::trim(texts[i])));
            }
            ACC_DESCR_MULTILINE_VALUE => model.acc.descr = Some(acc_descr(js::trim(text))),
            SECTION => section = spaced(text, 0, 7).map_or("", |(_, from)| &text[from..]).to_string(),
            TASK_NAME => {
                i += 1;
                if types[i] != TASK_DATA {
                    return Err(fail(i, "'taskData'"));
                }
                // The data is the rest of the line from its first colon: `:score` or `:score:actor, actor`.
                let mut pieces = texts[i][1..].split(':');
                let score = js::number(pieces.next().unwrap_or_default());
                let people = pieces.next().map_or_else(Vec::new, |names| names.split(',').map(|name| js::trim(name).to_string()).collect());
                model.tasks.push(Task { task: text.to_string(), score, people, section: section.clone() });
            }
            EOF => return Ok(Box::new(model)),
            _ => return Err(fail(i, STATEMENT)),
        }
        i += 1;
    }
}

// Everyone named on a task, once each, in code unit order, except the empty name.
fn actors(tasks: &[Task]) -> Vec<&str> {
    let mut names: Vec<&str> = Vec::new();
    for name in tasks.iter().flat_map(|task| &task.people) {
        if !names.contains(&name.as_str()) {
            names.push(name);
        }
    }
    names.sort_by(|a, b| a.encode_utf16().cmp(b.encode_utf16()));
    names.retain(|name| !name.is_empty());
    names
}

const PAD_X: f64 = 10.0;
const PAD_Y: f64 = 8.0;
const MIN_TEXT: f64 = 124.0;
const MAX_TEXT: f64 = 200.0;
const GAP: f64 = 12.0;
const BAND_PAD: f64 = 6.0;
const GUTTER: f64 = 24.0;
const LEVEL: f64 = 26.0;
const FACE: f64 = 11.0;
const DOT: f64 = 5.0;
const DOT_STEP: f64 = 13.0;
const LEGEND_GAP: f64 = 20.0;

const EYES: &str = r#"<circle cx="-3.6" cy="-2.8" r="1.3"/><circle cx="3.6" cy="-2.8" r="1.3"/>"#;

fn face(x: f64, y: f64, score: f64) -> String {
    let (mood, mouth) = if score > 3.0 {
        ("happy", "M-5,2A6,6 0 0 0 5,2")
    } else if score < 3.0 {
        ("sad", "M-5,6.5A6,6 0 0 1 5,6.5")
    } else {
        ("neutral", "M-4.5,4.5H4.5")
    };
    text!(
        r#"<g class="pele-face pele-face-{mood}" transform="translate({},{})"><circle r="{FACE}" fill="var(--_bg)" stroke="var(--_l)"/><g fill="var(--_l)">{EYES}</g><path d="{mouth}" fill="none" stroke="var(--_l)" stroke-linecap="round"/></g>"#,
        num(x),
        num(y)
    )
}

struct LegendItem<'a> {
    name: &'a str,
    label: Label,
    x: f64,
    y: f64,
    h: f64,
}

struct Run {
    start: usize,
    count: usize,
    label: Option<Label>,
}

impl Model for Journey {
    fn render(&self, _: &Config, options: &RenderOptions) -> Result<Rendered> {
        turn_to_fit(options, |down| Ok(if down { self.vertical(options) } else { self.draw(options) }))
    }
}

impl Journey {
    fn draw(&self, options: &RenderOptions) -> Rendered {
        let size = options.font_size.unwrap_or(16.0);
        let small = js::round(size * 0.875);
        let tiny = js::round(size * 0.75);
        let measurer = options.measurer();
        let measurer = &*measurer;
        let pad = options.padding.unwrap_or(8.0);
        let tasks = &self.tasks;
        let n = tasks.len();

        // `Task: 5:` names an actor with no name; Mermaid gives it a dot and an empty legend row.
        let names = actors(tasks);
        let actor: HashMap<&str, usize> = names.iter().enumerate().map(|(i, &name)| (name, i)).collect();
        let color = |name: &str| series_color(actor.get(name).copied().unwrap_or(0));

        // Cards widen, up to a point, for a word that would not fit; past that the word is cut.
        let mut text_w = MIN_TEXT;
        let mut labels: Vec<Label> = tasks.iter().map(|task| plain_label(&task.task, measurer, small, text_w, 0)).collect();
        let widest = labels.iter().fold(0.0, |w, label| js::max(w, label.width));
        if widest > text_w {
            text_w = js::min(widest.ceil(), MAX_TEXT);
            labels = tasks.iter().map(|task| fit_label(&task.task, measurer, small, text_w, 0)).collect();
        }

        let card_w = text_w + 2.0 * PAD_X;
        let pitch = card_w + GAP;
        let plot_w = if n > 0 { n as f64 * pitch - GAP } else { 0.0 };

        let line_h = js::round(small * 1.5);
        let limit = js::max(plot_w, 240.0);
        let mut legend: Vec<LegendItem> = Vec::new();
        let mut legend_w: f64 = 0.0;
        let mut legend_h: f64 = 0.0;
        let mut lx = 0.0;
        for &name in &names {
            let label = fit_label(name, measurer, small, limit - 2.0 * DOT - 6.0, 0);
            let w = 2.0 * DOT + 6.0 + label.width;
            if lx > 0.0 && lx + w > limit {
                lx = 0.0;
                legend_h += 4.0;
            }
            let y = match legend.last() {
                Some(last) if lx > 0.0 => last.y,
                _ => legend_h,
            };
            let h = js::max(label.height, line_h);
            legend.push(LegendItem { name, label, x: lx, y, h });
            lx += w;
            legend_w = js::max(legend_w, lx);
            legend_h = js::max(legend_h, y + h);
            lx += LEGEND_GAP;
        }

        let body_w = if n > 0 { GUTTER + plot_w } else { 0.0 };
        let title = fit_label(self.title.as_deref().unwrap_or_default(), measurer, size, js::max(body_w, 320.0), style::BOLD);
        let title_h = if title.height > 0.0 { title.height + 16.0 } else { 0.0 };
        let width = js::max(js::max(body_w, title.width), if n > 0 { GUTTER + legend_w } else { 0.0 });
        let left = pad + (width - body_w) / 2.0 + GUTTER;
        let top = pad + title_h;

        // A band covers a run of tasks that share a section, as in Mermaid; a section with no tasks draws nothing.
        let mut runs: Vec<Run> = Vec::new();
        let mut band_h: f64 = 0.0;
        let mut i = 0;
        while i < n {
            let mut end = i + 1;
            while end < n && tasks[end].section == tasks[i].section {
                end += 1;
            }
            let mut label = None;
            if !tasks[i].section.is_empty() {
                let found = fit_label(&tasks[i].section, measurer, small, (end - i) as f64 * pitch - GAP - 2.0 * PAD_X, style::BOLD);
                band_h = js::max(band_h, js::max(found.height, line_h) + 2.0 * BAND_PAD);
                label = Some(found);
            }
            runs.push(Run { start: i, count: end - i, label });
            i = end;
        }

        let text_h = labels.iter().fold(line_h, |h, label| js::max(h, label.height));
        let dots_h = if names.is_empty() { 0.0 } else { 2.0 * DOT + 6.0 };
        let card_h = text_h + dots_h + 2.0 * PAD_Y;
        let cards_y = top + if band_h > 0.0 { band_h + BAND_PAD } else { 0.0 };
        let chart_top = cards_y + card_h + FACE + 16.0;
        let chart_bottom = chart_top + 4.0 * LEVEL;
        let right = left + plot_w;

        let mut body = String::new();
        let mut bottom = top;
        if n > 0 {
            let mut grid = String::new();
            let mut scale = String::new();
            for score in (1..=5).rev() {
                let y = chart_top + f64::from(5 - score) * LEVEL;
                put!(grid, "M{},{}H{}", num(left - 6.0), num(y), num(right));
                put!(scale, r#"<text x="{}" y="{}">{score}</text>"#, num(left - 12.0), num(y + tiny * 0.35));
            }
            put!(
                body,
                r#"<path class="pele-grid" d="{grid}" fill="none" stroke="var(--_a)"/><g class="pele-scale" font-size="{}" text-anchor="end" fill="var(--_m)">{scale}</g>"#,
                js::string(tiny)
            );

            let mut line = String::new();
            let mut stems = String::new();
            let mut faces = String::new();
            let mut cards: Vec<String> = Vec::new();
            for (i, task) in tasks.iter().enumerate() {
                let x = left + i as f64 * pitch;
                let cx = x + card_w / 2.0;
                let score = task.score;
                let level = if score.is_nan() { 3.0 } else { js::min(5.0, js::max(1.0, score)) };
                let y = chart_top + (5.0 - level) * LEVEL;
                put!(line, "{}{},{}", if i == 0 { 'M' } else { 'L' }, num(cx), num(y));
                put!(stems, "M{},{}V{}", num(cx), num(cards_y + card_h), num(y - FACE));
                faces += &face(cx, y, score);

                let people: Vec<&String> = task.people.iter().filter(|name| !name.is_empty()).collect();
                let count = people.len() as f64;
                let step = js::min(DOT_STEP, (card_w - 2.0 * PAD_X - 2.0 * DOT) / js::max(count - 1.0, 1.0));
                let mut card = text!(
                    r#"<g class="pele-node pele-task" data-id="{}"><rect x="{}" y="{}" width="{}" height="{}" fill="var(--_s)" stroke="var(--_b)"{ROUNDED}/>{}"#,
                    esc_text(js::trim(&task.task)),
                    num(x),
                    num(cards_y),
                    num(card_w),
                    num(card_h),
                    label_svg(&labels[i], cx, cards_y + PAD_Y + text_h / 2.0, &text!(r#" font-size="{}""#, js::string(small)), None)
                );
                for (k, name) in people.iter().enumerate() {
                    put!(
                        card,
                        r#"<circle class="pele-actor" cx="{}" cy="{}" r="{DOT}" fill="{}" stroke="var(--_s)"><title>{}</title></circle>"#,
                        num(cx + (k as f64 - (count - 1.0) / 2.0) * step),
                        num(cards_y + card_h - PAD_Y - DOT),
                        color(name),
                        esc_text(name)
                    );
                }
                card += "</g>";
                cards.push(card);
            }
            put!(body, r#"<path class="pele-stems" d="{stems}" fill="none" stroke="var(--_b)" stroke-dasharray="2 3"/>"#);
            if n > 1 {
                put!(body, r#"<path class="pele-edge" d="{line}" fill="none" stroke="var(--_l)" stroke-linejoin="round"/>"#);
            }
            body += &faces;

            for run in &runs {
                let members = cards[run.start..run.start + run.count].concat();
                let Some(label) = &run.label else {
                    body += &members;
                    continue;
                };
                let x = left + run.start as f64 * pitch;
                let w = run.count as f64 * pitch - GAP;
                put!(
                    body,
                    r#"<g class="pele-cluster pele-section" data-id="{}"><rect x="{}" y="{}" width="{}" height="{}" fill="var(--_a)"{ROUNDED}/>{}{members}</g>"#,
                    esc_text(js::trim(&tasks[run.start].section)),
                    num(x),
                    num(top),
                    num(w),
                    num(band_h),
                    label_svg(label, x + w / 2.0, top + band_h / 2.0, &text!(r#" font-size="{}" font-weight="var(--_hw)""#, js::string(small)), None)
                );
            }
            bottom = chart_bottom + FACE;

            if !legend.is_empty() {
                let x0 = left + (plot_w - legend_w) / 2.0;
                let y0 = bottom + 16.0;
                let mut items = String::new();
                for item in &legend {
                    let cy = y0 + item.y + item.h / 2.0;
                    put!(
                        items,
                        r#"<g class="pele-legend-item" data-id="{}"><circle cx="{}" cy="{}" r="{DOT}" fill="{}"/>{}</g>"#,
                        esc_text(item.name),
                        num(x0 + item.x + DOT),
                        num(cy),
                        color(item.name),
                        label_svg(&item.label, x0 + item.x + 2.0 * DOT + 6.0 + item.label.width / 2.0, cy, "", None)
                    );
                }
                put!(body, r#"<g class="pele-legend" font-size="{}">{items}</g>"#, js::string(small));
                bottom = y0 + legend_h;
            }
        }

        let total_width = (width + 2.0 * pad).ceil();
        let total_height = (js::max(bottom, pad) + pad).ceil();
        let content = label_svg(&title, pad + width / 2.0, pad + title.height / 2.0, TITLE_ATTRS, None) + &body;
        let svg = svg_document("journey", total_width, total_height, size, options, &self.acc, &content);
        Rendered { svg, width: total_width, height: total_height, links: Vec::new() }
    }

    fn vertical(&self, options: &RenderOptions) -> Rendered {
        let size = options.font_size.unwrap_or(16.0);
        let small = js::round(size * 0.875);
        let measurer = options.measurer();
        let measurer = &*measurer;
        let pad = options.padding.unwrap_or(8.0);
        let room = js::max(140.0, options.max_width.unwrap_or(320.0) - 2.0 * pad);
        let title = fit_label(self.title.as_deref().unwrap_or_default(), measurer, size, room, style::BOLD);
        let names = actors(&self.tasks);
        let mut y = pad + if title.height != 0.0 { title.height + 16.0 } else { 0.0 };
        let mut section: Option<&str> = None;
        let mut body = String::new();
        let mut width = title.width;
        let small_attr = js::string(small);
        for (index, task) in self.tasks.iter().enumerate() {
            if section != Some(&task.section) {
                section = Some(&task.section);
                let head = fit_label(&task.section, measurer, size, room - 16.0, style::BOLD);
                if head.height != 0.0 {
                    body += &label_svg(&head, pad + 8.0 + head.width / 2.0, y + head.height / 2.0, r#" class="pele-cluster-label" font-weight="var(--_hw)""#, None);
                    width = js::max(width, head.width + 16.0);
                    y += head.height + 8.0;
                }
            }
            let label = fit_label(&task.task, measurer, small, room - 72.0, 0);
            let people: Vec<(&str, Label)> =
                task.people.iter().filter(|name| !name.is_empty()).map(|name| (name.as_str(), fit_label(name, measurer, small, room - 44.0, 0))).collect();
            let text_h = js::max(label.height, 42.0);
            let mut h = 2.0 * PAD_Y + text_h;
            for (_, person) in &people {
                h += js::max(16.0, person.height) + 4.0;
            }
            let w = js::max(room, label.width + 72.0);
            put!(
                body,
                r#"<g class="pele-node pele-journey-step" data-id="{index}"><rect x="{}" y="{}" width="{}" height="{}" fill="var(--_s)" stroke="var(--_b)"{ROUNDED}/>"#,
                num(pad),
                num(y),
                num(w),
                num(h)
            );
            body += &label_svg(&label, pad + PAD_X + label.width / 2.0, y + PAD_Y + label.height / 2.0, r#" class="pele-label""#, None);
            let cx = pad + w - 28.0;
            body += &face(cx, y + PAD_Y + FACE, task.score);
            if !task.score.is_nan() {
                put!(
                    body,
                    r#"<text class="pele-journey-score" x="{}" y="{}" font-size="{small_attr}" text-anchor="middle">{}</text>"#,
                    num(cx),
                    num(y + PAD_Y + 2.0 * FACE + small),
                    num(js::min(5.0, js::max(1.0, task.score)))
                );
            }
            let mut py = y + PAD_Y + text_h + 4.0;
            for (name, person) in &people {
                let ph = js::max(16.0, person.height);
                let index = names.iter().position(|n| n == name).unwrap_or(0);
                put!(
                    body,
                    r#"<circle class="pele-actor" cx="{}" cy="{}" r="{DOT}" fill="{}"/>{}"#,
                    num(pad + 16.0),
                    num(py + ph / 2.0),
                    series_color(index),
                    label_svg(person, pad + 28.0 + person.width / 2.0, py + ph / 2.0, &text!(r#" class="pele-journey-actor" font-size="{small_attr}""#), None)
                );
                py += ph + 4.0;
            }
            body += "</g>";
            y += h;
            if index + 1 < self.tasks.len() {
                put!(body, r#"<path class="pele-edge" d="M{},{}v16" fill="none" stroke="var(--_l)"/>"#, num(pad + w / 2.0), num(y));
            }
            y += 16.0;
            width = js::max(width, w);
        }
        let total_width = (width + 2.0 * pad).ceil();
        let height = (js::max(pad + title.height, y - if self.tasks.is_empty() { 0.0 } else { 16.0 }) + pad).ceil();
        let content = label_svg(&title, total_width / 2.0, pad + title.height / 2.0, TITLE_ATTRS, None) + &body;
        let svg = svg_document("journey", total_width, height, size, options, &self.acc, &content);
        Rendered { svg, width: total_width, height, links: Vec::new() }
    }
}
