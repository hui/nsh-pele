//! Turns a drawing into paint operations.

use crate::color::Variables;
use crate::svg::{Attributes, Event, Reader, declarations, numbers};
use pele::js;
use pele::svg::builder::num;
use pele::util::hash::HashMap;
use std::borrow::Cow;

/// The width of a text in the CSS `font` shorthand given.
pub type Measure<'a> = &'a dyn Fn(&str, &str) -> f64;

/// Where a link of the diagram is, in the diagram's own coordinates.
#[derive(Debug, Clone, PartialEq)]
pub struct Region {
    pub href: String,
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

/// A drawing as a flat list: each operation's code, then its operands, where a string is its place
/// in `strings`. `replay` in `paint.ts` reads it.
#[derive(Debug, Default)]
pub struct Operations {
    pub numbers: Vec<f64>,
    /// Each ends with a NUL: one long string crosses to JavaScript in one step.
    pub strings: String,
    count: usize,
}

mod op {
    /// Saves the canvas's state and transforms it, and goes back to the state saved last.
    pub const TRANSFORM: f64 = 0.0;
    pub const RESTORE: f64 = 1.0;
    pub const FILL: f64 = 2.0;
    pub const STROKE: f64 = 3.0;
    pub const FILL_TEXT: f64 = 4.0;
    pub const STROKE_TEXT: f64 = 5.0;
    pub const IMAGE: f64 = 6.0;
    pub const DASH: f64 = 7.0;
    /// The first of the codes that set a property of the canvas, in the order of `Property`.
    pub const SET: f64 = 8.0;
}

#[derive(Clone, Copy)]
enum Property {
    Alpha,
    Fill,
    Stroke,
    Width,
    Cap,
    Join,
    DashOffset,
    Font,
    Align,
}

/// What the operations so far leave the canvas's properties at. Each one set is a call into the
/// canvas, and most shapes share theirs with the one before.
#[derive(Clone, Copy)]
struct Pen {
    /// By `Property`; NaN when not set yet.
    values: [f64; 9],
    /// A part of `Styles::dashes`.
    dash: Option<(usize, usize)>,
}

impl Operations {
    fn string(&mut self, text: &str) -> f64 {
        if text.as_bytes().contains(&0) {
            self.strings.extend(text.chars().filter(|&c| c != '\0'));
        } else {
            self.strings.push_str(text);
        }
        self.strings.push('\0');
        self.count += 1;
        (self.count - 1) as f64
    }

    fn push(&mut self, numbers: &[f64]) {
        self.numbers.extend_from_slice(numbers);
    }
}

// ---------------------------------------------------------------------------------------------
// Values and fonts, each written once

type Id = usize;

/// A value with its variables resolved.
struct Value {
    text: String,
    /// Whether it is `currentColor`, and whether it is a paint that draws nothing.
    current: bool,
    blank: bool,
    /// Its place among the operations' strings, once one refers to it.
    place: Option<f64>,
}

struct Font {
    key: (bool, Id, u64, Id),
    text: String,
    place: Option<f64>,
}

struct Styles<'a> {
    vars: Variables<'a>,
    values: Vec<Value>,
    /// By what the source writes.
    known: HashMap<String, Id>,
    fonts: Vec<Font>,
    dashes: Vec<f64>,
}

impl<'a> Styles<'a> {
    fn new(vars: Variables<'a>) -> Self {
        Styles { vars, values: Vec::with_capacity(32), known: HashMap::with_capacity_and_hasher(56, Default::default()), fonts: Vec::new(), dashes: Vec::new() }
    }

    fn value(&mut self, raw: &str) -> Id {
        if let Some(&id) = self.known.get(raw) {
            return id;
        }
        let text = self.vars.resolve(raw).into_owned();
        let id = self.values.len();
        let blank = matches!(text.as_str(), "" | "none" | "transparent");
        self.values.push(Value { current: text.eq_ignore_ascii_case("currentcolor"), blank, text, place: None });
        self.known.insert(raw.into(), id);
        id
    }

    fn text<'s>(&'s mut self, raw: &'s str) -> &'s str {
        if raw.contains('(') {
            let id = self.value(raw);
            &self.values[id].text
        } else {
            raw
        }
    }

    // The color a paint draws with, when it draws at all.
    fn paint(&mut self, out: &mut Operations, paint: Id, state: &State) -> Option<f64> {
        let paint = if self.values[paint].current { state.color } else { paint };
        let color = &mut self.values[paint];
        (!color.blank).then(|| *color.place.get_or_insert_with(|| out.string(&color.text)))
    }

    fn font(&mut self, state: &State) -> &mut Font {
        let key = (state.italic, state.font_weight, state.font_size.to_bits(), state.font_family);
        let at = self.fonts.iter().position(|font| font.key == key).unwrap_or_else(|| {
            let text = font(state.italic, &self.values[state.font_weight].text, state.font_size, &self.values[state.font_family].text);
            self.fonts.push(Font { key, text, place: None });
            self.fonts.len() - 1
        });
        &mut self.fonts[at]
    }
}

/// A CSS `font` shorthand.
pub fn font(italic: bool, weight: &str, size: f64, family: &str) -> String {
    let italic = if italic { "italic " } else { "" };
    [italic, weight, " ", &num(size), "px ", family].concat()
}

// ---------------------------------------------------------------------------------------------
// Inherited presentation state

#[derive(Debug, Clone, Copy)]
struct State {
    fill: Id,
    stroke: Id,
    color: Id,
    stroke_width: f64,
    /// A part of `Styles::dashes`.
    dash: (usize, usize),
    dash_offset: f64,
    /// `butt`, `round` or `square`, and `miter`, `round` or `bevel`.
    cap: u8,
    join: u8,
    opacity: f64,
    fill_opacity: f64,
    stroke_opacity: f64,
    font_size: f64,
    font_weight: Id,
    italic: bool,
    font_family: Id,
    anchor: Anchor,
    underline: bool,
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Anchor {
    Start,
    Middle,
    End,
}

impl Anchor {
    fn share(self) -> f64 {
        match self {
            Anchor::Start => 0.0,
            Anchor::Middle => 0.5,
            Anchor::End => 1.0,
        }
    }
}

// The number a value starts with.
fn number(value: &str) -> Option<f64> {
    Some(js::parse_float(value)).filter(|n| !n.is_nan())
}

fn share(value: &str) -> f64 {
    number(value).map_or(1.0, |n| n.clamp(0.0, 1.0))
}

fn font_size(value: &str, inherited: f64) -> f64 {
    match value {
        "smaller" => return inherited / 1.2,
        "larger" => return inherited * 1.2,
        _ => {}
    }
    let Some(n) = number(value).filter(|&n| n > 0.0) else { return inherited };
    if value.ends_with("em") {
        n * inherited
    } else if value.ends_with('%') {
        n / 100.0 * inherited
    } else {
        n
    }
}

impl State {
    fn new(styles: &mut Styles) -> Self {
        let black = styles.value("#000");
        State {
            fill: black,
            stroke: styles.value("none"),
            color: black,
            stroke_width: 1.0,
            dash: (0, 0),
            dash_offset: 0.0,
            cap: 0,
            join: 0,
            opacity: 1.0,
            fill_opacity: 1.0,
            stroke_opacity: 1.0,
            font_size: 16.0,
            font_weight: styles.value("normal"),
            italic: false,
            font_family: styles.value("sans-serif"),
            anchor: Anchor::Start,
            underline: false,
        }
    }

    // The state an element draws with and passes to its children. Style declarations win over attributes.
    fn inherit(&self, attrs: &Attributes, styles: &mut Styles) -> State {
        let mut state = *self;
        for (name, value) in attrs.iter() {
            state.set(self, name, value, styles);
        }
        for (name, value) in attrs.declarations() {
            state.set(self, name, value, styles);
        }
        state
    }

    fn set(&mut self, parent: &State, name: &str, raw: &str, styles: &mut Styles) {
        let place = |names: [&str; 3], now: u8| names.iter().position(|&name| name == raw).map_or(now, |at| at as u8);
        match name {
            "fill" => self.fill = styles.value(raw),
            "stroke" => self.stroke = styles.value(raw),
            "color" => self.color = styles.value(raw),
            "stroke-width" => self.stroke_width = number(styles.text(raw)).unwrap_or(0.0),
            "stroke-dasharray" => {
                let start = styles.dashes.len();
                styles.dashes.extend(numbers(raw));
                let dash = &styles.dashes[start..];
                let drawn = dash.iter().all(|&n| n >= 0.0) && dash.iter().any(|&n| n > 0.0);
                self.dash = if drawn { (start, styles.dashes.len()) } else { (0, 0) };
            }
            "stroke-dashoffset" => self.dash_offset = number(raw).unwrap_or(0.0),
            "stroke-linecap" => self.cap = place(["butt", "round", "square"], self.cap),
            "stroke-linejoin" => self.join = place(["miter", "round", "bevel"], self.join),
            // Not inherited in SVG: a group's opacity applies to the group as a whole. Multiplying it
            // into what the group holds draws the same wherever those shapes do not overlap.
            "opacity" => self.opacity = parent.opacity * share(raw),
            "fill-opacity" => self.fill_opacity = share(raw),
            "stroke-opacity" => self.stroke_opacity = share(raw),
            "font" => {
                let size = raw.split_whitespace().find_map(|part| number(part.strip_suffix("px")?));
                self.font_size = size.unwrap_or(self.font_size);
            }
            "font-size" => self.font_size = font_size(styles.text(raw), parent.font_size),
            "font-weight" => {
                let weight = styles.value(raw);
                self.font_weight = if styles.values[weight].text.is_empty() { styles.value("normal") } else { weight };
            }
            "font-style" => self.italic = matches!(raw, "italic" | "oblique"),
            "font-family" => {
                let family = styles.value(raw);
                self.font_family = if styles.values[family].text.is_empty() { parent.font_family } else { family };
            }
            "text-anchor" => {
                self.anchor = match raw {
                    "middle" => Anchor::Middle,
                    "end" => Anchor::End,
                    _ => Anchor::Start,
                }
            }
            "text-decoration" => self.underline = raw.contains("underline"),
            _ => {}
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Transforms

type Matrix = [f64; 6];

const IDENTITY: Matrix = [1.0, 0.0, 0.0, 1.0, 0.0, 0.0];

// `o` × `i`: applies `i` first.
fn multiply(o: Matrix, i: Matrix) -> Matrix {
    [
        o[0] * i[0] + o[2] * i[1],
        o[1] * i[0] + o[3] * i[1],
        o[0] * i[2] + o[2] * i[3],
        o[1] * i[2] + o[3] * i[3],
        o[0] * i[4] + o[2] * i[5] + o[4],
        o[1] * i[4] + o[3] * i[5] + o[5],
    ]
}

// The first numbers of a list, NaN past its end, and how many it has.
fn operands<const N: usize>(list: &str) -> ([f64; N], usize) {
    let mut out = [f64::NAN; N];
    let mut count = 0;
    for n in numbers(list) {
        if let Some(slot) = out.get_mut(count) {
            *slot = n;
        }
        count += 1;
    }
    (out, count)
}

fn read_transform(transform: &str) -> Matrix {
    let mut matrix = IDENTITY;
    for (name, args) in transform.split(')').filter_map(|part| part.split_once('(')) {
        let (v, count) = operands::<6>(args);
        let at = |i: usize| Some(v[i]).filter(|n: &f64| !n.is_nan());
        let own = match name.trim_start_matches([' ', ',']).trim_end() {
            "translate" => [1.0, 0.0, 0.0, 1.0, at(0).unwrap_or(0.0), at(1).unwrap_or(0.0)],
            "scale" => {
                let x = at(0).unwrap_or(1.0);
                [x, 0.0, 0.0, at(1).unwrap_or(x), 0.0, 0.0]
            }
            "rotate" => {
                let (sin, cos) = at(0).unwrap_or(0.0).to_radians().sin_cos();
                let (x, y) = (at(1).unwrap_or(0.0), at(2).unwrap_or(0.0));
                [cos, sin, -sin, cos, x - cos * x + sin * y, y - sin * x - cos * y]
            }
            "matrix" if count == 6 => v,
            _ => IDENTITY,
        };
        matrix = multiply(matrix, own);
    }
    matrix
}

// The offset and scale that fit a nested <svg>'s viewBox into its box.
fn viewport(attrs: &Attributes) -> Matrix {
    let (x, y) = (attrs.number("x"), attrs.number("y"));
    let ([left, top, across, down], count) = operands::<4>(attrs.get("viewBox").map_or("", |list| list));
    if count != 4 || !(across > 0.0 && down > 0.0) {
        return [1.0, 0.0, 0.0, 1.0, x, y];
    }
    let size = |name: &str, natural: f64| attrs.get(name).and_then(|size| number(size)).unwrap_or(natural);
    let (sx, sy) = (size("width", across) / across, size("height", down) / down);
    [sx, 0.0, 0.0, sy, x - left * sx, y - top * sy]
}

fn matrix_of(tag: &str, attrs: &Attributes) -> Option<Matrix> {
    let matrix = if tag == "svg" { Some(viewport(attrs)) } else { attrs.get("transform").map(|value| read_transform(value)) };
    matrix.filter(|&matrix| matrix != IDENTITY)
}

// ---------------------------------------------------------------------------------------------
// Text

struct Run<'a> {
    text: Cow<'a, str>,
    state: State,
    shift: f64,
    /// Where the line that starts with this run is anchored.
    line: Option<(f64, f64, Anchor)>,
}

fn collapse(text: Cow<str>) -> Cow<str> {
    let mut after_space = false;
    let plain = text.chars().all(|c| {
        let space = js::is_space(c);
        let doubled = std::mem::replace(&mut after_space, space) && space;
        !space || c == ' ' && !doubled
    });
    if plain {
        return text;
    }
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        if !js::is_space(c) {
            out.push(c);
        } else if !out.ends_with(' ') {
            out.push(' ');
        }
    }
    out.into()
}

fn trim_with<'a>(text: &mut Cow<'a, str>, trim: fn(&str) -> &str) {
    match text {
        Cow::Borrowed(text) => *text = trim(text),
        Cow::Owned(text) => *text = trim(text).into(),
    }
}

fn rect_path(x: f64, y: f64, w: f64, h: f64, r: f64) -> String {
    let mut path = String::with_capacity(if r > 0.0 { 128 } else { 48 });
    if r > 0.0 {
        let (rs, back) = (num(r), num(-r));
        let (across, down) = (w - 2.0 * r, h - 2.0 * r);
        for part in [
            "M", &num(x + r), " ", &num(y), "h", &num(across), "a", &rs, " ", &rs, " 0 0 1 ", &rs, " ", &rs, "v", &num(down), "a", &rs, " ", &rs,
            " 0 0 1 ", &back, " ", &rs, "h", &num(-across), "a", &rs, " ", &rs, " 0 0 1 ", &back, " ", &back, "v", &num(-down), "a", &rs, " ",
            &rs, " 0 0 1 ", &rs, " ", &back, "z",
        ] {
            path.push_str(part);
        }
    } else {
        for part in ["M", &num(x), " ", &num(y), "h", &num(w), "v", &num(h), "h", &num(-w), "z"] {
            path.push_str(part);
        }
    }
    path
}

fn ellipse_path(cx: f64, cy: f64, rx: f64, ry: f64) -> String {
    let (rxs, rys) = (num(rx), num(ry));
    let arc = ["a", &rxs, " ", &rys, " 0 0 1 "].concat();
    ["M", &num(cx - rx), " ", &num(cy), &arc, &num(2.0 * rx), " 0", &arc, &num(-2.0 * rx), " 0z"].concat()
}

fn points_path(mut points: impl Iterator<Item = f64>, close: bool) -> Option<String> {
    let mut path = String::with_capacity(64);
    let mut count = 0;
    while let Some(x) = points.next() {
        let Some(y) = points.next() else { break };
        for part in [if count == 0 { "M" } else { "L" }, &num(x), " ", &num(y)] {
            path.push_str(part);
        }
        count += 1;
    }
    if close {
        path.push('z');
    }
    (count >= 2).then_some(path)
}

// The path data of a shape, when there is anything to draw.
fn path_of<'a>(tag: &str, attrs: &Attributes<'a>, styles: &mut Styles) -> Option<Cow<'a, str>> {
    let n = |name: &str| attrs.number(name);
    match tag {
        "path" => return attrs.get("d").filter(|d| !d.is_empty()).cloned(),
        "rect" => {
            let (w, h) = (n("width"), n("height"));
            let mut radius = |name: &str| {
                let declared = attrs.declarations().find(|(prop, _)| *prop == name).map(|(_, value)| value);
                declared.map(|value| number(styles.text(value))).or_else(|| attrs.get(name).map(|value| number(value)))
            };
            let radius = radius("rx").or_else(|| radius("ry")).flatten().unwrap_or(0.0);
            (w > 0.0 && h > 0.0).then(|| rect_path(n("x"), n("y"), w, h, radius.min(w / 2.0).min(h / 2.0)))
        }
        "circle" => (n("r") > 0.0).then(|| ellipse_path(n("cx"), n("cy"), n("r"), n("r"))),
        "ellipse" => (n("rx") > 0.0 && n("ry") > 0.0).then(|| ellipse_path(n("cx"), n("cy"), n("rx"), n("ry"))),
        "line" => points_path([n("x1"), n("y1"), n("x2"), n("y2")].into_iter(), false),
        "polygon" | "polyline" => points_path(numbers(attrs.get("points").map_or("", |list| list)), tag == "polygon"),
        _ => None,
    }
    .map(Cow::Owned)
}

fn is_container(tag: &str) -> bool {
    matches!(tag, "g" | "a" | "svg")
}

fn is_hidden(tag: &str) -> bool {
    matches!(tag, "title" | "desc" | "defs" | "style" | "metadata" | "foreignObject")
}

fn href_of<'s, 'a>(attrs: &'s Attributes<'a>) -> Option<&'s Cow<'a, str>> {
    attrs.get("href").or_else(|| attrs.get("xlink:href")).filter(|href| !href.is_empty())
}

// ---------------------------------------------------------------------------------------------
// Drawing

struct Painter<'a, 's> {
    reader: Reader<'a>,
    styles: Styles<'s>,
    measure: Measure<'s>,
    runs: Vec<Run<'a>>,
    pen: Pen,
    out: Operations,
}

impl<'a> Painter<'a, '_> {
    fn set(&mut self, property: Property, value: f64) {
        let now = &mut self.pen.values[property as usize];
        if *now != value {
            *now = value;
            self.out.push(&[op::SET + f64::from(property as u8), value]);
        }
    }

    // Sets what a fill with this state draws with, when it draws anything.
    fn fill(&mut self, state: &State) -> bool {
        let Some(color) = self.styles.paint(&mut self.out, state.fill, state) else { return false };
        self.set(Property::Alpha, state.opacity * state.fill_opacity);
        self.set(Property::Fill, color);
        true
    }

    fn stroke(&mut self, state: &State) -> bool {
        if state.stroke_width.is_nan() || state.stroke_width <= 0.0 {
            return false;
        }
        let Some(color) = self.styles.paint(&mut self.out, state.stroke, state) else { return false };
        self.set(Property::Alpha, state.opacity * state.stroke_opacity);
        self.set(Property::Stroke, color);
        self.set(Property::Width, state.stroke_width);
        self.set(Property::Cap, f64::from(state.cap));
        self.set(Property::Join, f64::from(state.join));
        self.set(Property::DashOffset, state.dash_offset);
        let dashes = |(start, end): (usize, usize)| &self.styles.dashes[start..end];
        let dash = dashes(state.dash);
        if self.pen.dash.map(dashes) != Some(dash) {
            self.pen.dash = Some(state.dash);
            self.out.push(&[op::DASH, dash.len() as f64]);
            self.out.push(dash);
        }
        true
    }

    fn shape(&mut self, state: &State, path: &str) {
        let place = self.out.count as f64;
        // A path takes its place before the colors that follow it only when something draws it.
        let before = (self.out.strings.len(), self.out.count);
        self.out.string(path);
        let filled = self.fill(state);
        if filled {
            self.out.push(&[op::FILL, place]);
        }
        let stroked = self.stroke(state);
        if stroked {
            self.out.push(&[op::STROKE, place]);
        }
        if !filled && !stroked {
            self.out.strings.truncate(before.0);
            self.out.count = before.1;
        }
    }

    fn font(&mut self, state: &State) -> f64 {
        let font = self.styles.font(state);
        *font.place.get_or_insert_with(|| self.out.string(&font.text))
    }

    fn width(&mut self, run: usize) -> f64 {
        let Run { text, state, .. } = &self.runs[run];
        (self.measure)(text, &self.styles.font(state).text)
    }

    // Reads the content of the <text> that was opened last into `runs`.
    fn read_text(&mut self, state: &State) {
        self.runs.clear();
        let attrs = &self.reader.attrs;
        let preserve = attrs.get("xml:space").is_some_and(|space| space == "preserve");
        let mut y = attrs.number("y");
        let mut pending = Some((attrs.number("x"), state.anchor));
        let add = |runs: &mut Vec<Run<'a>>, raw: Cow<'a, str>, state: &State, y: f64, pending: &mut Option<(f64, Anchor)>, shift: f64| {
            let text = if preserve { raw } else { collapse(raw) };
            if text.is_empty() || (!preserve && text == " " && pending.is_some()) {
                return;
            }
            runs.push(Run { text, state: *state, shift, line: pending.take().map(|(x, anchor)| (x, y, anchor)) });
        };
        loop {
            match self.reader.next() {
                Event::Text(text) => add(&mut self.runs, text, state, y, &mut pending, 0.0),
                Event::Open { tag: "tspan", closed } => {
                    let attrs = &self.reader.attrs;
                    let own = state.inherit(attrs, &mut self.styles);
                    if attrs.get("y").is_some() {
                        y = attrs.number("y");
                    }
                    if attrs.get("x").is_some() {
                        pending = Some((attrs.number("x"), own.anchor));
                    }
                    let shift = match attrs.get("baseline-shift").map(|shift| &**shift) {
                        Some("sub") => state.font_size * 0.2,
                        Some("super") => -state.font_size * 0.35,
                        _ => 0.0,
                    };
                    while !closed {
                        match self.reader.next() {
                            Event::Text(text) => add(&mut self.runs, text, &own, y, &mut pending, shift),
                            Event::Open { closed: false, .. } => self.reader.skip(),
                            Event::Open { .. } => {}
                            Event::Close | Event::End => break,
                        }
                    }
                }
                Event::Open { closed: false, .. } => self.reader.skip(),
                Event::Open { .. } => {}
                Event::Close | Event::End => break,
            }
        }
        if !preserve {
            for k in 0..self.runs.len() {
                if self.runs[k].line.is_some() {
                    trim_with(&mut self.runs[k].text, js::trim_start);
                }
                if self.runs.get(k + 1).is_none_or(|next| next.line.is_some()) {
                    trim_with(&mut self.runs[k].text, js::trim_end);
                }
            }
        }
    }

    // The runs from `from` that share its anchor.
    fn line(&self, from: usize) -> std::ops::Range<usize> {
        from..self.runs[from + 1..].iter().position(|run| run.line.is_some()).map_or(self.runs.len(), |n| from + 1 + n)
    }

    fn draw_text(&mut self, state: &State) {
        self.read_text(state);
        let mut from = 0;
        while from < self.runs.len() {
            let line = self.line(from);
            let (start, top, anchor) = self.runs[from].line.expect("a line's first run");
            // Several runs share one anchor: the first is placed where the whole line starts.
            let single = line.len() == 1 && !self.runs[from].state.underline;
            let mut x = start;
            if !single {
                x -= line.clone().map(|run| self.width(run)).sum::<f64>() * anchor.share();
            }
            let anchor = if single { anchor } else { Anchor::Start };
            from = line.end;
            for k in line {
                let (state, y) = (self.runs[k].state, top + self.runs[k].shift);
                let font = self.font(&state);
                self.set(Property::Font, font);
                self.set(Property::Align, f64::from(anchor as u8));
                let text = self.out.string(&self.runs[k].text);
                if self.fill(&state) {
                    self.out.push(&[op::FILL_TEXT, text, x, y]);
                }
                if self.stroke(&state) {
                    self.out.push(&[op::STROKE_TEXT, text, x, y]);
                }
                if single {
                    continue;
                }
                let width = self.width(k);
                if state.underline && self.fill(&state) {
                    let line = rect_path(x, y + state.font_size * 0.12, width, (state.font_size / 16.0).max(1.0), 0.0);
                    let line = self.out.string(&line);
                    self.out.push(&[op::FILL, line]);
                }
                x += width;
            }
        }
    }

    // Draws what the element that was opened last holds.
    fn draw_content(&mut self, parent: &State) {
        loop {
            let (tag, closed) = match self.reader.next() {
                Event::Open { tag, closed } => (tag, closed),
                Event::Text(_) => continue,
                Event::Close | Event::End => return,
            };
            if is_hidden(tag) {
                if !closed {
                    self.reader.skip();
                }
                continue;
            }
            let attrs = &self.reader.attrs;
            let state = parent.inherit(attrs, &mut self.styles);
            let matrix = matrix_of(tag, attrs);
            let pen = self.pen;
            if let Some(matrix) = matrix {
                self.out.push(&[op::TRANSFORM]);
                self.out.push(&matrix);
            }
            if tag == "text" {
                if !closed {
                    self.draw_text(&state);
                }
            } else if is_container(tag) {
                if !closed {
                    self.draw_content(&state);
                }
            } else {
                if tag == "image" {
                    let [x, y, w, h] = ["x", "y", "width", "height"].map(|name| attrs.number(name));
                    if let Some(href) = href_of(attrs).filter(|_| w > 0.0 && h > 0.0) {
                        let href = self.out.string(href);
                        self.set(Property::Alpha, state.opacity);
                        self.out.push(&[op::IMAGE, href, x, y, w, h]);
                    }
                } else if let Some(path) = path_of(tag, attrs, &mut self.styles) {
                    self.shape(&state, &path);
                }
                if !closed {
                    self.reader.skip();
                }
            }
            if matrix.is_some() {
                self.out.push(&[op::RESTORE]);
                self.pen = pen;
            }
        }
    }

    // Adds what the element that was opened last holds to `bounds`, and the links in it to `out`.
    fn measure_content(&mut self, parent: &State, outer: Matrix, mut bounds: Option<&mut Bounds>, out: &mut Vec<Region>) {
        loop {
            let (tag, closed) = match self.reader.next() {
                Event::Open { tag, closed } => (tag, closed),
                Event::Text(_) => continue,
                Event::Close | Event::End => return,
            };
            if is_hidden(tag) {
                if !closed {
                    self.reader.skip();
                }
                continue;
            }
            let attrs = &self.reader.attrs;
            let container = is_container(tag);
            if !container && bounds.is_none() {
                if !closed {
                    self.reader.skip();
                }
                continue;
            }
            let state = parent.inherit(attrs, &mut self.styles);
            let matrix = matrix_of(tag, attrs).map_or(outer, |own| multiply(outer, own));
            if container {
                let Some(href) = href_of(attrs).filter(|_| tag == "a").cloned() else {
                    if !closed {
                        self.measure_content(&state, matrix, bounds.as_deref_mut(), out);
                    }
                    continue;
                };
                let mut own = Bounds([f64::INFINITY, f64::INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY]);
                if !closed {
                    self.measure_content(&state, matrix, Some(&mut own), out);
                }
                let [left, top, right, bottom] = own.0;
                if left <= right {
                    out.push(Region { href: href.into_owned(), x: left, y: top, width: right - left, height: bottom - top });
                }
                continue;
            }
            let Some(bounds) = bounds.as_deref_mut() else { continue };
            let n = |name: &str| attrs.number(name);
            match tag {
                "text" => {
                    if !closed {
                        self.measure_text(&state, matrix, bounds);
                    }
                    continue;
                }
                "image" => bounds.grow_box(matrix, n("x"), n("y"), n("width"), n("height")),
                "circle" => bounds.grow_box(matrix, n("cx") - n("r"), n("cy") - n("r"), 2.0 * n("r"), 2.0 * n("r")),
                "ellipse" => bounds.grow_box(matrix, n("cx") - n("rx"), n("cy") - n("ry"), 2.0 * n("rx"), 2.0 * n("ry")),
                _ => {
                    if let Some(path) = path_of(tag, attrs, &mut self.styles) {
                        path_points(&path).into_iter().for_each(|(x, y)| bounds.grow(matrix, x, y));
                    }
                }
            }
            if !closed {
                self.reader.skip();
            }
        }
    }

    fn measure_text(&mut self, state: &State, matrix: Matrix, bounds: &mut Bounds) {
        self.read_text(state);
        let mut from = 0;
        while from < self.runs.len() {
            let line = self.line(from);
            let (x, y, anchor) = self.runs[from].line.expect("a line's first run");
            from = line.end;
            let size = self.runs[line.clone()].iter().map(|run| run.state.font_size).fold(0.0, f64::max);
            let width: f64 = line.map(|run| self.width(run)).sum();
            bounds.grow_box(matrix, x - width * anchor.share(), y - size, width, size * 1.3);
        }
    }
}

// Opens the drawing and gives the painter in its <svg> element, with the state it starts from.
fn with_root<T: Default>(svg: &str, theme: &str, measure: Measure, run: impl FnOnce(&mut Painter, &State) -> T) -> T {
    let mut reader = Reader::new(svg);
    loop {
        match reader.next() {
            Event::Open { closed: false, .. } => break,
            Event::Text(_) => {}
            _ => return T::default(),
        }
    }
    // The theme's properties, then those the diagram itself sets.
    let style = reader.attrs.style().clone();
    let vars = Variables::new(theme, declarations(&style));
    let mut styles = Styles::new(vars);
    let state = State::new(&mut styles).inherit(&reader.attrs, &mut styles);
    // Room for what most drawings take, by the length of their source.
    let out = Operations { numbers: Vec::with_capacity(svg.len() / 12), strings: String::with_capacity(svg.len() / 2), count: 0 };
    let pen = Pen { values: [f64::NAN; 9], dash: None };
    run(&mut Painter { reader, styles, measure, runs: Vec::new(), pen, out }, &state)
}

/// The operations that draw a diagram with its top left corner at the origin. `theme` has the CSS
/// custom properties to draw with: names and values in turn, each with a NUL after it.
pub fn paint(svg: &str, theme: &str, measure: Measure) -> Operations {
    with_root(svg, theme, measure, |painter, state| {
        painter.draw_content(state);
        std::mem::take(&mut painter.out)
    })
}

// ---------------------------------------------------------------------------------------------
// Links

// Left, top, right, bottom.
struct Bounds([f64; 4]);

impl Bounds {
    fn grow(&mut self, m: Matrix, x: f64, y: f64) {
        let (px, py) = (m[0] * x + m[2] * y + m[4], m[1] * x + m[3] * y + m[5]);
        let [left, top, right, bottom] = self.0;
        self.0 = [left.min(px), top.min(py), right.max(px), bottom.max(py)];
    }

    fn grow_box(&mut self, m: Matrix, x: f64, y: f64, w: f64, h: f64) {
        for (x, y) in [(x, y), (x + w, y), (x, y + h), (x + w, y + h)] {
            self.grow(m, x, y);
        }
    }
}

// The points a path passes through or is pulled toward: its bounds, generously.
fn path_points(d: &str) -> Vec<(f64, f64)> {
    let mut points = Vec::new();
    let mut command = 'M';
    let mut args: Vec<f64> = Vec::new();
    let mut at = (0.0, 0.0);
    let mut start = (0.0, 0.0);
    let mut rest = d;
    while let Some(c) = rest.chars().next() {
        let length = js::decimal_prefix(rest);
        if length > 0 {
            args.push(js::parse_float(&rest[..length]));
            rest = &rest[length..];
        } else {
            rest = &rest[c.len_utf8()..];
            if !c.is_ascii_alphabetic() {
                continue;
            }
            command = c;
            args.clear();
        }
        let arity = match command.to_ascii_lowercase() {
            'm' | 'l' | 't' => 2,
            'h' | 'v' => 1,
            'c' => 6,
            's' | 'q' => 4,
            'a' => 7,
            'z' => 0,
            _ => break,
        };
        if args.len() < arity {
            continue;
        }
        let from = if command.is_ascii_lowercase() { at } else { (0.0, 0.0) };
        match command.to_ascii_lowercase() {
            'z' => at = start,
            'h' => at.0 = from.0 + args[0],
            'v' => at.1 = from.1 + args[0],
            kind => {
                let pairs = if kind == 'a' { &args[5..] } else { &args[..] };
                points.extend(pairs.as_chunks::<2>().0.iter().map(|[x, y]| (from.0 + x, from.1 + y)));
                at = points.last().copied().unwrap_or(at);
                if kind == 'm' {
                    start = at;
                    command = if command == 'm' { 'l' } else { 'L' };
                }
            }
        }
        points.push(at);
        args.clear();
    }
    points
}

/// Where the diagram's links are. A link inside another is listed before it.
pub fn link_regions(svg: &str, measure: Measure) -> Vec<Region> {
    with_root(svg, "", measure, |painter, state| {
        let mut out = Vec::new();
        painter.measure_content(state, IDENTITY, None, &mut out);
        out
    })
}

/// The diagram's accessible title, when its source gives one.
pub fn title_of(svg: &str) -> Option<String> {
    // Pele writes it first.
    let mut reader = Reader::new(svg);
    let (Event::Open { .. }, Event::Open { tag: "title", .. }) = (reader.next(), reader.next()) else { return None };
    Some(if let Event::Text(text) = reader.next() { text.into_owned() } else { String::new() })
}
