use super::common::fit::{fit_label, plain_label};
use super::common::fit_width::turn_to_fit;
use super::common::scan::{Tokens, accessibility, line_end, skip_trivia, word_at};
use crate::core::{Diagram, Model, Source};
use crate::error::{PeleError, Result, syntax_error};
use crate::js;
use crate::svg::builder::{esc_text, label_svg, num};
use crate::svg::edges::{ARROW, marker};
use crate::svg::palette::series_ink_fill;
use crate::svg::root::{Accessible, svg_document};
use crate::svg::theme::{rounded, series_color};
use crate::svg::title::TITLE_ATTRS;
use crate::text::label::Label;
use crate::text::measurer::style;
use crate::types::{RenderOptions, Rendered};
use crate::value::Config;

pub static DIAGRAM: Diagram = Diagram { section: "timeline", keep_comments: false, math: false, parse };

const END: usize = 0;
const EOF: usize = 1;
const INVALID: usize = 2;
const NEWLINE: usize = 3;
const TIMELINE: usize = 4;
const TIMELINE_LR: usize = 5;
const TIMELINE_TD: usize = 6;
const TITLE: usize = 7;
const ACC_TITLE: usize = 8;
const ACC_DESCR: usize = 10;
const ACC_DESCR_MULTILINE_VALUE: usize = 12;
const SECTION: usize = 13;
const PERIOD: usize = 14;
const EVENT: usize = 15;

const TOKEN_NAMES: [&str; 16] = [
    "$end",
    "EOF",
    "INVALID",
    "NEWLINE",
    "timeline",
    "timeline_lr",
    "timeline_td",
    "title",
    "acc_title",
    "acc_title_value",
    "acc_descr",
    "acc_descr_value",
    "acc_descr_multiline_value",
    "section",
    "period",
    "event",
];

const STATEMENT: &str = "'EOF', 'SPACE', 'NEWLINE', 'title', 'acc_title', 'acc_descr', 'acc_descr_multiline_value', 'section', 'period', 'event'";

/// The whitespace character at `at`, and where it ends.
fn space_at(src: &str, at: usize) -> Option<(char, usize)> {
    js::char_at(src, at).filter(|&c| js::is_space(c)).map(|c| (c, at + c.len_utf8()))
}

fn word_after(src: &str, at: usize) -> bool {
    js::char_at(src, at).is_some_and(js::is_word)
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
        if word_at(src, p, "timeline") {
            let e = p + 8 + b[p + 8..].iter().take_while(|&&c| c == b' ' || c == b'\t').count();
            let lr = word_at(src, e, "lr");
            if e > p + 8 && (lr || word_at(src, e, "td")) && !word_after(src, e + 2) {
                p = emit(&mut out, if lr { TIMELINE_LR } else { TIMELINE_TD }, e + 2);
                continue;
            }
            if !word_after(src, p + 8) {
                p = emit(&mut out, TIMELINE, p + 8);
                continue;
            }
        }
        if word_at(src, p, "title") {
            // Unlike Mermaid, ignore bare titles.
            let rest = &src[p + 5..];
            let e = p + 5 + (rest.len() - rest.trim_start_matches(|c| c != '\n' && js::is_space(c)).len());
            if e == n || b[e] == b'\n' {
                p = e;
                continue;
            }
            if let Some((_, from)) = space_at(src, p + 5).filter(|&(sep, _)| sep != '\r') {
                p = emit(&mut out, TITLE, line_end(src, from));
                continue;
            }
        }
        let e = accessibility(src, p, &mut out, ACC_TITLE);
        if e != p {
            p = e;
            continue;
        }
        // Like Mermaid, a bare section uses the next line as its name.
        if word_at(src, p, "section")
            && let Some((_, from)) = space_at(src, p + 7)
        {
            let e = b[from..].iter().position(|&c| c == b':' || c == b'\n').map_or(n, |at| from + at);
            if e > from {
                p = emit(&mut out, SECTION, e);
                continue;
            }
        }
        if c != b':' {
            let from = p + js::char_at(src, p).map_or(1, char::len_utf8);
            let e = b[from..].iter().position(|&c| c == b'#' || c == b':' || c == b'\n').map_or(n, |at| from + at);
            p = emit(&mut out, PERIOD, e);
            continue;
        }
        // An event runs to the end of the line or to a colon that is followed by whitespace.
        if let Some((_, from)) = space_at(src, p + 1) {
            let mut e = from;
            while e < n && !(b[e] == b'\n' || (b[e] == b':' && space_at(src, e + 1).is_some())) {
                e += 1;
            }
            if e > from {
                p = emit(&mut out, EVENT, e);
                continue;
            }
        }
        p = emit(&mut out, INVALID, p + 1);
    }

    // Jison marks its lexer done when a rule runs on empty input, so an accessibility value that
    // matches nothing at the very end of the text is followed by no EOF token.
    if out.starts.last().is_none_or(|&start| start < n) {
        out.push(EOF, "", n);
    }
    out.push(END, "", n);
    out
}

struct Period {
    text: String,
    events: Vec<String>,
    // Index into `sections` of the section in force when the period was declared.
    section: Option<usize>,
}

struct Timeline {
    title: Option<String>,
    acc: Accessible,
    down: bool,
    sections: Vec<String>,
    periods: Vec<Period>,
}

/// The text after the keyword of `length` bytes and the whitespace character that follows it.
fn after(text: &str, length: usize) -> &str {
    space_at(text, length).map_or("", |(_, from)| &text[from..])
}

fn acc_descr(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        out.push(c);
        if c == '\n' {
            while chars.next_if(|&c| js::is_space(c)).is_some() {}
        }
    }
    out
}

fn parse(source: Source) -> Result<Box<dyn Model>> {
    let src = source.text;
    let Tokens { types, texts, starts } = tokenize(src);
    let fail = |i: usize, expected: &str| {
        let got = if types[i] == END { "1" } else { TOKEN_NAMES[types[i]] };
        syntax_error(src, starts[i], &text!("Expecting {expected}, got '{got}'"))
    };
    let head = types[0];
    if !matches!(head, TIMELINE | TIMELINE_LR | TIMELINE_TD) {
        return Err(fail(0, "'timeline', 'timeline_lr', 'timeline_td'"));
    }

    let mut model =
        Timeline { title: source.title, acc: Accessible::default(), down: head == TIMELINE_TD, sections: Vec::new(), periods: Vec::new() };
    let mut i = 1;
    loop {
        let text = texts[i];
        match types[i] {
            NEWLINE => {}
            TITLE => model.title = Some(after(text, 5).to_string()),
            ACC_TITLE => {
                i += 1;
                model.acc.title = Some(js::trim(texts[i]).to_string());
            }
            ACC_DESCR => {
                i += 1;
                model.acc.descr = Some(acc_descr(js::trim(texts[i])));
            }
            ACC_DESCR_MULTILINE_VALUE => model.acc.descr = Some(acc_descr(js::trim(text))),
            SECTION => model.sections.push(after(text, 7).to_string()),
            PERIOD => {
                let section = model.sections.len().checked_sub(1);
                model.periods.push(Period { text: text.to_string(), events: Vec::new(), section });
            }
            EVENT => {
                // Mermaid fails here too, with a TypeError.
                let Some(period) = model.periods.last_mut() else {
                    return Err(PeleError::semantic("An event needs a time period before it."));
                };
                period.events.push(js::char_at(text, 1).map_or("", |c| &text[1 + c.len_utf8()..]).to_string());
            }
            EOF => return Ok(Box::new(model)),
            _ => return Err(fail(i, STATEMENT)),
        }
        i += 1;
    }
}

const PAD_X: f64 = 12.0;
const PAD_Y: f64 = 8.0;
const MIN_TEXT: f64 = 152.0;
const MAX_TEXT: f64 = 216.0;
const EVENT_TEXT_TD: f64 = 264.0;
const GAP: f64 = 20.0;
const AXIS: f64 = 20.0;
const SPINE: f64 = 14.0;
const EVENT_GAP: f64 = 8.0;
const SECTION_GAP: f64 = 8.0;
const TAIL: f64 = 12.0;
const ON_COLOR: &str = r#" fill="var(--_bg)""#;
const LINE: &str = r#" fill="none" stroke="var(--_b)""#;

struct Group {
    section: Option<usize>,
    periods: Vec<usize>,
}

fn rect(x: f64, y: f64, w: f64, h: f64, attrs: &str) -> String {
    text!(r#"<rect x="{}" y="{}" width="{}" height="{}"{}/>"#, num(x), num(y), num(w), num(h), rounded(attrs))
}

fn on_color(series: Option<usize>) -> String {
    let ink = series.map_or(String::new(), series_ink_fill);
    if ink.is_empty() { ON_COLOR.to_string() } else { ink }
}

impl Model for Timeline {
    fn render(&self, config: &Config, options: &RenderOptions) -> Result<Rendered> {
        if self.down {
            return Ok(self.draw(config, options, true));
        }
        turn_to_fit(options, |down| Ok(self.draw(config, options, down)))
    }
}

impl Timeline {
    fn draw(&self, config: &Config, options: &RenderOptions, vertical: bool) -> Rendered {
        let size = options.font_size.unwrap_or(16.0);
        let small = js::round(size * 0.875);
        let measurer = options.measurer();
        let measurer = &*measurer;
        let pad = options.padding.unwrap_or(8.0);
        let multicolor = config.object("timeline").and_then(|c| c.bool("disableMulticolor")) != Some(true);
        let periods = &self.periods;
        let has_sections = !self.sections.is_empty();

        // Mermaid draws nothing for periods that come before the first section; here they lead, in a neutral color.
        let mut groups: Vec<Group> = (0..self.sections.len()).map(|section| Group { section: Some(section), periods: Vec::new() }).collect();
        let mut leading = Group { section: None, periods: Vec::new() };
        for (i, period) in periods.iter().enumerate() {
            match period.section {
                Some(section) => groups[section].periods.push(i),
                None => leading.periods.push(i),
            }
        }
        if !leading.periods.is_empty() {
            groups.insert(0, leading);
        }

        // Columns widen, up to a point, for a word that would not fit; past that the word is cut.
        // Running down, the two columns share the width the host has.
        let room = match options.max_width {
            Some(width) if vertical && width > 0.0 => width - 2.0 * pad,
            _ => f64::INFINITY,
        };
        let taken = AXIS + SPINE * 2.0 + 4.0 * PAD_X;
        let period_text = js::min(MIN_TEXT, js::max(80.0, js::round((room - taken) * 0.38)));
        let event_text = js::min(EVENT_TEXT_TD, js::max(110.0, room - taken - period_text));
        let mut text_w = period_text;
        let event_text_w = |text_w: f64| if vertical { event_text } else { text_w };
        let mut period_labels: Vec<Label> = periods.iter().map(|p| plain_label(&p.text, measurer, size, text_w, 0)).collect();
        let mut event_labels: Vec<Vec<Label>> = periods
            .iter()
            .map(|p| p.events.iter().map(|e| plain_label(e, measurer, small, event_text_w(text_w), 0)).collect())
            .collect();
        let mut widest = period_labels.iter().fold(0.0, |w, label| js::max(w, label.width));
        if !vertical {
            widest = event_labels.iter().flatten().fold(widest, |w, label| js::max(w, label.width));
        }
        let mut overflow = widest > text_w;
        if vertical {
            overflow = overflow || event_labels.iter().flatten().any(|label| label.width > event_text);
        }
        if overflow {
            text_w = js::min(js::max(widest.ceil(), period_text), if room == f64::INFINITY { MAX_TEXT } else { period_text });
            period_labels = periods.iter().map(|p| fit_label(&p.text, measurer, size, text_w, 0)).collect();
            event_labels = periods
                .iter()
                .map(|p| p.events.iter().map(|e| fit_label(e, measurer, small, event_text_w(text_w), 0)).collect())
                .collect();
        }

        let line_height = js::round(size * 1.5);
        let col_w = text_w + 2.0 * PAD_X;
        let event_w = event_text_w(text_w) + 2.0 * PAD_X;
        let chip_height = |label: &Label| js::max(label.height, line_height) + 2.0 * PAD_Y;
        let event_height = |label: &Label| js::max(label.height, js::round(small * 1.5)) + 2.0 * PAD_Y;
        let series_of = |group: &Group, period: usize| match group.section {
            Some(section) => Some(section),
            None if has_sections => None,
            None => Some(if multicolor { period } else { 0 }),
        };
        let color_of = |group: &Group, period: usize| series_of(group, period).map_or("var(--_m)".to_string(), series_color);

        let has_events = event_labels.iter().any(|labels| !labels.is_empty());
        let slots: usize = groups.iter().map(|group| group.periods.len().max(1)).sum();

        let pitch = col_w + GAP;
        let drawn = !periods.is_empty();
        let body_w = if vertical {
            col_w
                + if has_events {
                    AXIS + SPINE * 2.0 + event_w
                } else if drawn {
                    AXIS + TAIL
                } else {
                    0.0
                }
        } else if slots > 0 {
            slots as f64 * pitch - GAP + if drawn { TAIL + ARROW } else { 0.0 }
        } else {
            0.0
        };
        let title = fit_label(self.title.as_deref().unwrap_or_default(), measurer, size, js::max(body_w, 320.0), style::BOLD);
        let title_h = if title.height > 0.0 { title.height + 16.0 } else { 0.0 };
        let width = js::max(body_w, title.width);
        let left = pad + (width - body_w) / 2.0;
        let top = pad + title_h;

        let section_label = |section: usize, w: f64| fit_label(&self.sections[section], measurer, size, w - 2.0 * PAD_X, style::BOLD);
        let header = |section: usize, label: &Label, x: f64, y: f64, w: f64, h: f64| {
            rect(x, y, w, h, &text!(r#" fill="{}""#, series_color(section)))
                + &label_svg(label, x + w / 2.0, y + h / 2.0, &(r#" font-weight="var(--_hw)""#.to_string() + &on_color(Some(section))), None)
        };
        let period = |i: usize, group: &Group, color: &str, x: f64, y: f64, h: f64| {
            rect(x, y, col_w, h, &text!(r#" fill="{color}""#))
                + &label_svg(&period_labels[i], x + col_w / 2.0, y + h / 2.0, &on_color(series_of(group, i)), None)
        };
        let event = |label: &Label, color: &str, x: f64, y: f64, h: f64| {
            text!(
                r#"<g class="pele-node pele-event">{}{}</g>"#,
                rect(x, y, event_w, h, &text!(r#" fill="{color}" fill-opacity="0.16""#)),
                label_svg(label, x + event_w / 2.0, y + h / 2.0, &text!(r#" font-size="{}""#, js::string(small)), None)
            )
        };
        let dot = |x: f64, y: f64, color: &str| {
            text!(r#"<circle class="pele-dot" cx="{}" cy="{}" r="4" fill="{color}" stroke="var(--_bg)" stroke-width="2"/>"#, num(x), num(y))
        };
        let open = |group: &Group| {
            group.section.map_or(String::new(), |section| {
                text!(r#"<g class="pele-cluster pele-section" data-id="{}">"#, esc_text(js::trim(&self.sections[section])))
            })
        };
        let open_period = |i: usize| text!(r#"<g class="pele-node pele-period" data-id="{}">"#, esc_text(js::trim(&periods[i].text)));

        let mut body = String::new();
        let height = if vertical {
            let axis_x = left + col_w + AXIS;
            let spine_x = axis_x + SPINE;
            let events_x = spine_x + SPINE;
            let mut y = top;
            for group in &groups {
                body += &open(group);
                if let Some(section) = group.section {
                    let label = section_label(section, body_w);
                    let h = chip_height(&label);
                    body += &header(section, &label, left, y, body_w, h);
                    y += h + SECTION_GAP + 4.0;
                }
                for &i in &group.periods {
                    let color = color_of(group, i);
                    let h = chip_height(&period_labels[i]);
                    // A period and its first event share one center line, so the line between them runs straight.
                    let first = event_labels[i].first().map_or(h, event_height);
                    let cy = y + js::max(h, first) / 2.0;
                    let mut d = text!("M{},{}H{}", num(left + col_w), num(cy), num(axis_x));
                    let mut cards = String::new();
                    let mut ey = cy - first / 2.0;
                    let mut last = cy;
                    for label in &event_labels[i] {
                        let eh = event_height(label);
                        last = ey + eh / 2.0;
                        put!(d, "M{},{}H{}", num(spine_x), num(last), num(events_x));
                        cards += &event(label, &color, events_x, ey, eh);
                        ey += eh + EVENT_GAP;
                    }
                    if !cards.is_empty() {
                        put!(d, "M{},{}H{}V{}", num(axis_x), num(cy), num(spine_x), num(last));
                    }
                    body += &open_period(i);
                    body += &period(i, group, &color, left, cy - h / 2.0, h);
                    put!(body, r#"<path class="pele-edge" d="{d}"{LINE}/>"#);
                    body += &dot(axis_x, cy, &color);
                    body += &cards;
                    body += "</g>";
                    y = js::max(cy + h / 2.0, ey - EVENT_GAP) + GAP;
                }
                if group.periods.is_empty() {
                    y += GAP - SECTION_GAP - 4.0;
                }
                if group.section.is_some() {
                    body += "</g>";
                }
            }
            if !groups.is_empty() {
                y -= GAP;
            }
            if drawn {
                let tip = y + TAIL + ARROW;
                body = text!(
                    r#"<path class="pele-axis" d="M{},{}V{}" fill="none" stroke="var(--_l)"/>{}{body}"#,
                    num(axis_x),
                    num(top),
                    num(tip - ARROW + 1.0),
                    marker("arrow_point", (axis_x, tip), (0.0, 1.0), "var(--_l)", "none")
                );
                y = tip;
            }
            y + pad
        } else {
            let mut header_h: f64 = 0.0;
            let section_labels: Vec<Option<Label>> = groups
                .iter()
                .map(|group| {
                    let section = group.section?;
                    let label = section_label(section, group.periods.len().max(1) as f64 * pitch - GAP);
                    header_h = js::max(header_h, chip_height(&label));
                    Some(label)
                })
                .collect();
            let chip_h = period_labels.iter().fold(0.0, |h, label| js::max(h, chip_height(label)));
            let periods_y = top + if has_sections { header_h + SECTION_GAP } else { 0.0 };
            let axis_y = periods_y + chip_h + if chip_h > 0.0 { AXIS } else { 0.0 };
            let events_y = axis_y + AXIS;
            let mut bottom = if drawn { axis_y + TAIL } else { top + header_h };
            let mut slot = 0;
            for (group, label) in groups.iter().zip(&section_labels) {
                let span = group.periods.len().max(1);
                let gx = left + slot as f64 * pitch;
                body += &open(group);
                if let (Some(section), Some(label)) = (group.section, label) {
                    body += &header(section, label, gx, top, span as f64 * pitch - GAP, header_h);
                }
                for (k, &i) in group.periods.iter().enumerate() {
                    let color = color_of(group, i);
                    let x = gx + k as f64 * pitch;
                    let cx = x + col_w / 2.0;
                    let to = if event_labels[i].is_empty() { axis_y } else { events_y };
                    let mut d = text!("M{},{}V{}", num(cx), num(periods_y + chip_h), num(to));
                    let mut cards = String::new();
                    let mut ey = events_y;
                    for event_label in &event_labels[i] {
                        let eh = event_height(event_label);
                        if ey > events_y {
                            put!(d, "M{},{}V{}", num(cx), num(ey - EVENT_GAP), num(ey));
                        }
                        cards += &event(event_label, &color, x, ey, eh);
                        ey += eh + EVENT_GAP;
                    }
                    bottom = js::max(bottom, ey - EVENT_GAP);
                    body += &open_period(i);
                    body += &period(i, group, &color, x, periods_y, chip_h);
                    put!(body, r#"<path class="pele-edge" d="{d}"{LINE}/>"#);
                    body += &dot(cx, axis_y, &color);
                    body += &cards;
                    body += "</g>";
                }
                if group.section.is_some() {
                    body += "</g>";
                }
                slot += span;
            }
            if drawn {
                let tip = left + body_w;
                body = text!(
                    r#"<path class="pele-axis" d="M{},{}H{}" fill="none" stroke="var(--_l)"/>{}{body}"#,
                    num(left),
                    num(axis_y),
                    num(tip - ARROW + 1.0),
                    marker("arrow_point", (tip, axis_y), (1.0, 0.0), "var(--_l)", "none")
                );
            }
            bottom + pad
        };

        let total_width = (width + 2.0 * pad).ceil();
        let total_height = js::max(height, pad * 2.0).ceil();
        let content = label_svg(&title, total_width / 2.0, pad + title.height / 2.0, TITLE_ATTRS, None) + &body;
        let svg = svg_document("timeline", total_width, total_height, size, options, &self.acc, &content);
        Rendered { svg, width: total_width, height: total_height, links: Vec::new() }
    }
}
