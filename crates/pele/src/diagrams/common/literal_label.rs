use crate::js;
use crate::svg::builder::{esc, label_svg, num, shared_style, span_style, text_style};
use crate::text::label::{Label, Span, with_heights};
use crate::text::measurer::TextMeasurer;

/// Literal labels, including filenames and protocol fields, must retain every character but the
/// spaces a line breaks at. Long words can break between code points; measurement stays bounded
/// by one line of text.
pub fn literal_label(text: &str, measurer: &dyn TextMeasurer, size: f64, room: f64, style: u32) -> Label {
    let mut lines: Vec<&str> = Vec::new();
    for raw in text.split('\n') {
        // The byte each character starts at, and the end.
        let at: Vec<usize> = raw.char_indices().map(|(at, _)| at).chain([raw.len()]).collect();
        let count = at.len() - 1;
        let space = |i: usize| js::char_at(raw, at[i]).is_some_and(js::is_space);
        if count == 0 {
            lines.push("");
        }
        let mut from = 0;
        while from < count {
            let fits = |length: usize| measurer.width(&raw[at[from]..at[from + length]], size, style) <= room;
            let mut hi = 1;
            while hi < count - from && fits(hi) {
                hi = (count - from).min(hi * 2);
            }
            let mut lo = 1;
            while lo < hi {
                let mid = (lo + hi).div_ceil(2);
                if fits(mid) {
                    lo = mid;
                } else {
                    hi = mid - 1;
                }
            }
            let mut take = lo;
            let wraps = from + take < count;
            if wraps && !space(from + take) {
                take = (1..take).rev().find(|&i| space(from + i)).map_or(take, |i| i + 1);
            }
            let line = &raw[at[from]..at[from + take]];
            let trimmed = js::trim_end(line);
            lines.push(if wraps && !trimmed.is_empty() { trimmed } else { line });
            from += take;
            while wraps && from < count && space(from) {
                from += 1;
            }
        }
    }
    if text.is_empty() {
        lines.clear();
    }
    let widths: Vec<f64> = lines.iter().map(|line| measurer.width(line, size, style)).collect();
    let line_height = js::round(size * 1.5);
    let span = |(line, &width): (&&str, &f64)| vec![Span { text: line.to_string(), style, width, ..Span::default() }];
    Label {
        lines: lines.iter().zip(&widths).map(span).collect(),
        width: widths.iter().copied().fold(0.0, js::max),
        widths,
        height: lines.len() as f64 * line_height,
        size,
        line_height,
        heights: None,
    }
}

struct Lines {
    lines: Vec<Vec<Span>>,
    widths: Vec<f64>,
    current: Vec<Span>,
    width: f64,
}

impl Lines {
    fn commit(&mut self) {
        self.lines.push(std::mem::take(&mut self.current));
        self.widths.push(std::mem::take(&mut self.width));
    }
}

/// Breaks the lines of a label that are wider than `room` between any two characters.
pub fn break_label(label: Label, measurer: &dyn TextMeasurer, room: f64) -> Label {
    if label.width <= room {
        return label;
    }
    let mut out = Lines { lines: Vec::new(), widths: Vec::new(), current: Vec::new(), width: 0.0 };
    for (line, &width) in label.lines.iter().zip(&label.widths) {
        if width <= room {
            out.lines.push(line.clone());
            out.widths.push(width);
            continue;
        }
        for span in line {
            if !span.is_text() {
                if !out.current.is_empty() && out.width + span.width > room {
                    out.commit();
                }
                out.width += span.width;
                out.current.push(span.clone());
                continue;
            }
            let alone = |c: char| measurer.width(c.encode_utf8(&mut [0; 4]), label.size, span.style);
            for c in span.text.chars() {
                let joined = out.current.last().filter(|last| last.is_text() && last.style == span.style);
                let mut added = match joined {
                    Some(last) => measurer.width(&text!("{}{c}", last.text), label.size, span.style) - last.width,
                    None => alone(c),
                };
                let mut joins = joined.is_some();
                if !out.current.is_empty() && out.width + added > room {
                    out.commit();
                    joins = false;
                    added = alone(c);
                }
                match out.current.last_mut().filter(|_| joins) {
                    Some(last) => {
                        last.text.push(c);
                        last.width += added;
                    }
                    None => out.current.push(Span { text: c.into(), style: span.style, width: added, ..Span::default() }),
                }
                out.width += added;
            }
        }
        if !out.current.is_empty() || line.is_empty() {
            out.commit();
        }
    }
    let broken = Label {
        width: out.widths.iter().copied().fold(0.0, js::max),
        height: out.lines.len() as f64 * label.line_height,
        lines: out.lines,
        widths: out.widths,
        ..label
    };
    if broken.heights.is_some() { with_heights(broken) } else { broken }
}

/// Writes a label with every line starting at x. A line is anchored at its start and keeps its
/// spaces, so that where it begins does not depend on how its text was measured.
pub fn left_label_svg(label: &Label, x: f64, top: f64, attrs: &str) -> String {
    let shared = shared_style(label);
    let given = text_style(attrs, shared);
    let mut body = String::new();
    for (i, spans) in label.lines.iter().enumerate() {
        let cy = top + (i as f64 + 0.5) * label.line_height;
        if spans.iter().any(|span| span.icon.is_some()) {
            let width = label.widths[i];
            let line = Label { lines: vec![spans.clone()], widths: vec![width], width, height: label.line_height, ..label.clone() };
            body += &label_svg(&line, x + width / 2.0, cy, attrs, None);
            continue;
        }
        let mut text = String::new();
        for span in spans {
            let own = span_style(span.style & !shared);
            if own.is_empty() {
                text += &esc(&span.text);
            } else {
                text += &text!("<tspan{own}>{}</tspan>", esc(&span.text));
            }
        }
        if !text.is_empty() {
            let (x, y) = (num(x), num(cy + label.size * 0.35));
            body += &text!(r#"<text{given} x="{x}" y="{y}" text-anchor="start" xml:space="preserve">{text}</text>"#);
        }
    }
    body
}
