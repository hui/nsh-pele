use super::entities::decode_entities;
use super::icons::has_icon;
use super::math::{math_active, typeset};
use super::measurer::{TextMeasurer, style};
use crate::js::{self, SPACE};
use crate::regex;
use crate::types::MathMarkup;
use regex_lite::Captures;
use std::borrow::Cow;
use std::rc::Rc;

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Span {
    pub text: String,
    pub style: u32,
    pub icon: Option<String>,
    pub math: Option<Rc<MathMarkup>>,
    pub width: f64,
}

impl Span {
    /// Whether this is text, not an icon or an expression.
    pub fn is_text(&self) -> bool {
        self.icon.is_none() && self.math.is_none()
    }
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Label {
    pub lines: Vec<Vec<Span>>,
    pub widths: Vec<f64>,
    pub width: f64,
    pub height: f64,
    pub size: f64,
    pub line_height: f64,
    /// Present only when math needs extra line height.
    pub heights: Option<Vec<f64>>,
}

pub const LINE_HEIGHT: f64 = 1.5;
// Lines of one wrapped label sit closer, so the label reads as one block.
const WRAPPED_LINE_HEIGHT: f64 = 1.3;

const SHIFT: u32 = style::SUB | style::SUP;

fn tag_style(tag: &str) -> u32 {
    match tag {
        "b" | "strong" => style::BOLD,
        "i" | "em" | "cite" | "dfn" | "var" => style::ITALIC,
        "code" | "kbd" | "samp" | "tt" => style::MONO,
        "sub" => style::SUB,
        "sup" => style::SUP,
        "u" | "ins" => style::UNDERLINE,
        _ => 0,
    }
}

const HTML_TAGS: &str = " a abbr address article aside audio b bdi bdo big blockquote body br button caption center cite code col \
colgroup data dd del details dfn dialog div dl dt em embed fieldset figcaption figure font footer form h1 h2 \
h3 h4 h5 h6 head header hr html i iframe img input ins kbd label legend li link main map mark meta meter nav \
noscript object ol optgroup option output p picture pre progress q rp rt ruby s samp script section select \
small source span strike strong style sub summary sup table tbody td template textarea tfoot th thead time \
title tr track tt u ul var video wbr ";

// Break between any two Chinese or Japanese characters. Hangul is left out: Korean puts spaces between words.
const CJK: &str = r"\u{2e80}-\u{9fff}\u{f900}-\u{faff}\u{ff00}-\u{ff60}";
const CLOSE: &str = r"、。，．：；！？）］｝」』】〕〉》〙〗ー…‥・ゝゞぁぃぅぇぉっゃゅょゎァィゥェォッャュョヮ,.:;!?)\]}";
const OPEN: &str = r"（［｛「『【〔〈《〘〖(\[{";
// Break hints: a zero-width space, and a soft hyphen, which shows as '-' where a line breaks.
const HINT: &str = r"\u{200b}\u{ad}";
const SHY: char = '\u{ad}';

fn breakable(c: char) -> bool {
    matches!(c, ' ' | '\u{200b}' | SHY | '\u{2e80}'..='\u{9fff}' | '\u{f900}'..='\u{faff}' | '\u{ff00}'..='\u{ff60}')
}

// Unique placeholders protect TeX from markup parsing and keep expressions aligned when tags are removed.
const MARK: u32 = 0xe000;
const MAX_MARKS: usize = 0x1900;

fn is_mark(c: char) -> bool {
    ('\u{e000}'..='\u{f8ff}').contains(&c)
}

#[derive(Default)]
struct Marks {
    tex: Vec<String>,
    math: Vec<Option<Rc<MathMarkup>>>,
}

fn dedent(text: &str) -> String {
    let lead = |line: &str| line.chars().take_while(|&c| js::is_space(c)).count();
    let lines = || text.split('\n');
    let min = lines().filter(|line| !js::trim(line).is_empty()).map(lead).min().unwrap_or(0);
    if min == 0 {
        return text.into();
    }
    let cut = |line: &str| line.char_indices().nth(min.min(lead(line))).map_or(String::new(), |(at, _)| line[at..].into());
    lines().map(cut).collect::<Vec<_>>().join("\n")
}

fn push_plain(line: &mut Vec<Span>, text: &str, style: u32) {
    let decoded = decode_entities(text);
    match line.last_mut() {
        Some(last) if last.is_text() && last.style == style => last.text.push_str(&decoded),
        _ => line.push(Span { text: decoded.into_owned(), style, ..Span::default() }),
    }
}

fn push_text(line: &mut Vec<Span>, text: &str, style: u32, marks: Option<&Marks>) {
    let Some(marks) = marks else {
        if !text.is_empty() {
            push_plain(line, text, style);
        }
        return;
    };
    let mut rest = text;
    while let Some(at) = rest.find(is_mark) {
        if at > 0 {
            push_plain(line, &rest[..at], style);
        }
        let mark = js::char_at(rest, at).expect("a mark");
        let index = (mark as u32 - MARK) as usize;
        match &marks.math[index] {
            Some(math) => line.push(Span { style, width: math.width, math: Some(math.clone()), ..Span::default() }),
            None => push_plain(line, &text!("$${}$$", marks.tex[index]), style),
        }
        rest = &rest[at + mark.len_utf8()..];
    }
    if !rest.is_empty() {
        push_plain(line, rest, style);
    }
}

fn push_icons(line: &mut Vec<Span>, text: &str, style: u32, marks: Option<&Marks>) {
    let mut last = 0;
    if text.contains(":fa-") {
        for m in regex!(r"fa[bklrs]?:fa-[\w-]+").find_iter(text) {
            // The space skipped after a missing icon is never part of the next one.
            push_text(line, &text[last..m.start()], style, marks);
            last = m.end();
            if has_icon(m.as_str()) {
                line.push(Span { style, icon: Some(m.as_str().into()), ..Span::default() });
            } else if text[last..].starts_with(' ') {
                // An icon the host does not have leaves no gap, nor the space that set it off from the text.
                last += 1;
            } else if last == text.len()
                && let Some(before) = line.last_mut().filter(|span| span.is_text())
            {
                before.text.truncate(js::trim_end(&before.text).len());
            }
        }
    }
    push_text(line, &text[last..], style, marks);
}

struct Open {
    style: u32,
    // Sub/sup stack; only the innermost tag shifts text.
    shifts: Vec<u32>,
}

// Splits inline HTML and, for markdown labels, emphasis markers into styled spans.
fn inline(line: &mut Vec<Span>, source: &str, markdown: bool, base: u32, open: &mut Open, marks: Option<&Marks>) {
    let mut current = open.style;
    let mut marked = 0;
    // Where the text not yet pushed starts.
    let mut from = 0;
    let mut i = 0;
    let toggle = |style: u32, bit: u32, on: bool| if on { style | bit } else { (style & !bit) | (base & bit) };
    while let Some(found) = source[i..].find(|c| c == '<' || (markdown && (c == '*' || c == '_'))) {
        i += found;
        let ch = source.as_bytes()[i];
        if ch == b'<' {
            let tag = regex!(format!(r"^</?([a-zA-Z][\w-]*)(?:[{SPACE}][^<>]*)?/?>")).captures(&source[i..]);
            if let Some(m) = tag {
                let name = m[1].to_ascii_lowercase();
                let closing = source.as_bytes()[i + 1] == b'/';
                let bit = tag_style(&name);
                // Other HTML tags are dropped and their text kept. Anything else shaped like a tag, such
                // as the type in List<T>, is text.
                if bit != 0 || HTML_TAGS.contains(&text!(" {name} ")) {
                    push_icons(line, &source[from..i], current | open.shifts.last().copied().unwrap_or(0), marks);
                    if bit & SHIFT != 0 {
                        if !closing {
                            open.shifts.push(bit);
                        } else if let Some(at) = open.shifts.iter().rposition(|&shift| shift == bit) {
                            open.shifts.remove(at);
                        }
                    } else if bit != 0 {
                        open.style = toggle(open.style, bit, !closing);
                        current = toggle(current, bit, !closing);
                    }
                    i += m[0].len();
                    from = i;
                    continue;
                }
            }
        } else {
            let double = source.as_bytes().get(i + 1) == Some(&ch);
            let (bit, len) = if double { (style::BOLD, 2) } else { (style::ITALIC, 1) };
            let opens = marked & bit == 0;
            let prev = js::char_before(source, i).unwrap_or(' ');
            let next = js::char_at(source, i + len).unwrap_or(' ');
            let can_open = opens && !js::is_space(next) && source[i + len..].contains(&source[i..i + len]);
            let can_close = !opens && !js::is_space(prev);
            let wordy = ch == b'_' && js::is_word(prev) && js::is_word(next);
            if (can_open || can_close) && !wordy {
                push_icons(line, &source[from..i], current | open.shifts.last().copied().unwrap_or(0), marks);
                marked ^= bit;
                current = toggle(current, bit, can_open);
                i += len;
                from = i;
                continue;
            }
        }
        i += 1;
    }
    push_icons(line, &source[from..], current | open.shifts.last().copied().unwrap_or(0), marks);
}

fn icon_width(size: f64) -> f64 {
    size * 1.25
}

fn measure_spans(line: &mut [Span], measurer: &dyn TextMeasurer, size: f64) -> f64 {
    let mut total = 0.0;
    for span in line {
        span.width = if span.icon.is_some() {
            icon_width(size)
        } else if let Some(math) = &span.math {
            math.width
        } else {
            measurer.width(&span.text, size, span.style)
        };
        total += span.width;
    }
    total
}

struct Wrap<'a> {
    measurer: &'a dyn TextMeasurer,
    size: f64,
    out: &'a mut Vec<Vec<Span>>,
    widths: &'a mut Vec<f64>,
    current: Vec<Span>,
    width: f64,
}

impl Wrap<'_> {
    fn commit(&mut self, hyphen: bool) {
        if let Some(last) = self.current.last_mut().filter(|span| span.is_text()) {
            let mut trimmed = js::trim_end(&last.text).to_string();
            if hyphen && last.text.ends_with(SHY) {
                trimmed.pop();
                trimmed.push('-');
            }
            if trimmed != last.text {
                last.text = trimmed;
                let w = self.measurer.width(&last.text, self.size, last.style);
                self.width += w - last.width;
                last.width = w;
            }
        }
        self.out.push(std::mem::take(&mut self.current));
        self.widths.push(std::mem::take(&mut self.width));
    }
}

// The words of a text, each with the spaces after it, and the first with those before it. Chinese
// and Japanese text also breaks between characters, and any text at a hint.
fn pieces(text: &str) -> Vec<&str> {
    if !text.contains(|c| c != ' ' && breakable(c)) {
        let mut pieces = Vec::new();
        let mut rest = text;
        while !rest.is_empty() {
            let word = rest.len() - js::trim_start(rest).len();
            let gap = rest[word..].find(js::is_space).map_or(rest.len(), |at| word + at);
            let (piece, after) = rest.split_at(rest.len() - js::trim_start(&rest[gap..]).len());
            pieces.push(piece);
            rest = after;
        }
        return pieces;
    }
    let re = regex!(format!(
        "[{SPACE}]*(?:[{OPEN}]*[{CJK}][{CLOSE}]*|[^{SPACE}{CJK}{HINT}]+[{HINT}]*[{CLOSE}]*|[{HINT}]+)[{SPACE}]*|[{SPACE}]+"
    ));
    re.find_iter(text).map(|m| m.as_str()).collect()
}

fn hyphenated(part: &str) -> String {
    text!("{}-", part.strip_suffix(SHY).unwrap_or(part))
}

fn wrap(line: Vec<Span>, measurer: &dyn TextMeasurer, size: f64, max: f64, out: &mut Vec<Vec<Span>>, widths: &mut Vec<f64>) {
    let mut w = Wrap { measurer, size, out, widths, current: Vec::new(), width: 0.0 };
    let count = line.len();
    for (index, span) in line.into_iter().enumerate() {
        if !span.is_text() {
            let width = span.math.as_ref().map_or(icon_width(size), |math| math.width);
            if w.width > 0.0 && w.width + width > max {
                w.commit(false);
            }
            w.width += width;
            w.current.push(Span { width, ..span });
            continue;
        }
        let pieces = pieces(&span.text);
        // A piece ending in a soft hyphen fits if its '-' does, or if the rest of the word does, which
        // hides the hyphen. The line only grows along a word, so no later hyphen in it fits either,
        // and the remaining width of each word makes this one check.
        let soft = span.text.contains(SHY);
        let n = if soft { pieces.len() } else { 0 };
        let mut own = vec![0.0; n];
        let mut rest = vec![0.0; n + 1];
        for q in (0..n).rev() {
            // A soft hyphen before a space is no break of its own: the space is.
            let shy = pieces[q].ends_with(SHY);
            own[q] = measurer.width(js::trim_end(pieces[q].strip_suffix(SHY).unwrap_or(pieces[q])), size, span.style);
            // Word width beyond this span is unknown.
            rest[q] = if !shy {
                own[q]
            } else if q == n - 1 {
                if index == count - 1 { own[q] } else { f64::INFINITY }
            } else {
                own[q] + rest[q + 1]
            };
        }
        for (p, &piece) in pieces.iter().enumerate() {
            let mut part = piece;
            let part_width = if soft { own[p] } else { measurer.width(js::trim_end(part), size, span.style) };
            let fits = if !soft || !part.ends_with(SHY) {
                w.width + part_width <= max
            } else {
                w.width + measurer.width(&hyphenated(part), size, span.style) <= max || w.width + rest[p] <= max
            };
            if w.width > 0.0 && !fits {
                // Breaking at whitespace leaves a preceding soft hyphen hidden.
                w.commit(!part.starts_with(js::is_space));
                part = js::trim_start(part);
            }
            match w.current.last_mut() {
                Some(last) if last.is_text() && last.style == span.style => {
                    last.text.push_str(part);
                    // Remeasuring for each zero-width piece would take quadratic time.
                    if part_width > 0.0 || part.ends_with(js::is_space) {
                        let before = last.width;
                        last.width = measurer.width(&last.text, size, last.style);
                        w.width += last.width - before;
                    }
                }
                _ => {
                    let width = measurer.width(part, size, span.style);
                    w.current.push(Span { text: part.into(), style: span.style, width, ..Span::default() });
                    w.width += width;
                }
            }
        }
    }
    if !w.current.is_empty() || w.out.is_empty() {
        w.commit(false);
    }
}

fn stacked(lines: Vec<Vec<Span>>, widths: Vec<f64>, size: f64, line_height: f64) -> Label {
    let width = widths.iter().fold(0.0, |widest, &w| if w > widest { w } else { widest });
    let line_height = if lines.len() > 1 { js::round(size * WRAPPED_LINE_HEIGHT) } else { line_height };
    Label { height: lines.len() as f64 * line_height, lines, widths, width, size, line_height, heights: None }
}

// Splits at line breaks: `<br>`, a `\n` written out, and a real one.
fn split_breaks(text: &str) -> impl Iterator<Item = &str> {
    let mut rest = Some(text);
    std::iter::from_fn(move || {
        let text = rest?;
        for (at, _) in text.match_indices(['<', '\\', '\n']) {
            let found = &text[at..];
            let length = if found.starts_with('\n') {
                Some(1)
            } else if found.starts_with("\\n") {
                Some(2)
            } else {
                js::br_tag(found)
            };
            if let Some(length) = length {
                rest = Some(&found[length..]);
                return Some(&text[..at]);
            }
        }
        rest = None;
        Some(text)
    })
}

/// Lays out a label, wrapped at `max_width`. `base` is the style of all its text.
pub fn layout_label(raw: &str, markdown: bool, measurer: &dyn TextMeasurer, size: f64, max_width: f64, base: u32) -> Label {
    if raw.is_empty() {
        return Label::default();
    }
    let line_height = js::round(size * LINE_HEIGHT);

    if math_active() && raw.contains("$$") && !raw.contains(is_mark) {
        let mut found = Marks::default();
        let marked = regex!(r"\$\$([^\n\r\u{2028}\u{2029}]+?)\$\$").replace_all(raw, |m: &Captures| {
            if found.tex.len() == MAX_MARKS {
                return m[0].to_string();
            }
            let mark = char::from_u32(MARK + found.tex.len() as u32).expect("a private use character");
            found.tex.push(m[1].into());
            mark.into()
        });
        let marked = marked.into_owned();
        if !found.tex.is_empty() {
            found.math = found.tex.iter().map(|tex| typeset(&decode_entities(tex), size)).collect();
            return with_heights(layout_lines(&marked, markdown, measurer, size, max_width, base, line_height, Some(&found)));
        }
    }

    let markup = raw.contains(['<', '\\', '\n', '*', '_', '&', 'ﬂ']) || (raw.contains(":fa-") && regex!(r"fa[bklrs]?:fa-").is_match(raw));
    if markup {
        return layout_lines(raw, markdown, measurer, size, max_width, base, line_height, None);
    }
    let text = js::trim(raw);
    let width = measurer.width(text, size, base);
    let span = Span { text: text.into(), style: base, width, ..Span::default() };
    let mut lines = Vec::new();
    let mut widths = Vec::new();
    if width <= max_width || !text.contains(breakable) {
        lines.push(vec![span]);
        widths.push(width);
        return Label { lines, widths, width, height: line_height, size, line_height, heights: None };
    }
    wrap(vec![span], measurer, size, max_width, &mut lines, &mut widths);
    stacked(lines, widths, size, line_height)
}

#[allow(clippy::too_many_arguments)]
fn layout_lines(
    raw: &str,
    markdown: bool,
    measurer: &dyn TextMeasurer,
    size: f64,
    max_width: f64,
    base: u32,
    line_height: f64,
    marks: Option<&Marks>,
) -> Label {
    let source = if markdown { Cow::Owned(dedent(&raw.replace("\r\n", "\n").replace('\r', "\n"))) } else { Cow::Borrowed(raw) };
    let mut lines = Vec::new();
    let mut widths = Vec::new();
    // HTML tags can span explicit breaks; Markdown emphasis stays local to each line.
    let mut open = Open { style: base, shifts: Vec::new() };
    for part in split_breaks(js::trim(&source)) {
        let mut line = Vec::new();
        inline(&mut line, js::trim(part), markdown, base, &mut open, marks);
        let width = measure_spans(&mut line, measurer, size);
        if width > max_width {
            wrap(line, measurer, size, max_width, &mut lines, &mut widths);
        } else {
            lines.push(line);
            widths.push(width);
        }
    }
    stacked(lines, widths, size, line_height)
}

/// Gives the lines that hold tall expressions the height those need.
pub fn with_heights(mut label: Label) -> Label {
    let height = |line: &Vec<Span>| {
        let math = line.iter().filter_map(|span| span.math.as_ref());
        math.fold(label.line_height, |h, math| js::max(h, (math.height + label.size / 4.0).ceil()))
    };
    let heights: Vec<f64> = label.lines.iter().map(height).collect();
    if heights.iter().any(|&h| h != label.line_height) {
        label.height = heights.iter().sum();
        label.heights = Some(heights);
    } else if label.heights.take().is_some() {
        label.height = label.lines.len() as f64 * label.line_height;
    }
    label
}

pub fn has_math(line: &[Span]) -> bool {
    line.iter().any(|span| span.math.is_some())
}

/// The middle of line `i`, from the top of the label.
pub fn line_middle(label: &Label, i: usize) -> f64 {
    match &label.heights {
        None => (i as f64 + 0.5) * label.line_height,
        Some(heights) => heights[..i].iter().sum::<f64>() + heights[i] / 2.0,
    }
}

/// Line `i` as a label of its own.
pub fn label_line(label: &Label, i: usize) -> Label {
    let width = label.widths[i];
    let height = label.heights.as_ref().map_or(label.line_height, |heights| heights[i]);
    Label {
        lines: vec![label.lines[i].clone()],
        widths: vec![width],
        width,
        height,
        size: label.size,
        line_height: label.line_height,
        heights: (height != label.line_height).then(|| vec![height]),
    }
}
