use super::actors::{ActorSize, PAD_X, actor_kind, actor_size, draw_actor, is_figure};
use super::db::{Central, FrameKind, Head, Kind, LineStyle, Message, Placement, SeqDb};
use crate::diagrams::common::fit_width::{tighten, title_room};
use crate::diagrams::common::literal_label::break_label;
use crate::error::Result;
use crate::js;
use crate::svg::builder::{esc, esc_text, label_svg, num};
use crate::svg::edges::{ARROW, marker};
use crate::svg::ink::ink;
use crate::svg::root::{Accessible, svg_document};
use crate::svg::theme::{FONT_MONO, ROUNDED, class_names, resolve_style, rounded};
use crate::svg::title::title_label;
use crate::text::label::{Label, layout_label};
use crate::text::measurer::{TextMeasurer, style};
use crate::types::{IconResolver, MonospacePart, RenderOptions, Rendered};
use crate::value::{Config, Value};
use crate::util::hash::HashMap;
use std::rc::Rc;

const MSG_PAD: f64 = 12.0;
const SELF_W: f64 = 28.0;
const SELF_H: f64 = 22.0;
const ACT_W: f64 = 10.0;
const ACT_STEP: f64 = 4.0;
const ACT_MIN: f64 = 14.0;
const NOTE_GAP: f64 = 10.0;
const NOTE_OVER: f64 = 16.0;
const FRAME_PAD: f64 = 20.0;
const FRAME_NEST: f64 = 10.0;
const TAB_H: f64 = 20.0;
const FRAME_TEXT: f64 = 240.0;
const BADGE_H: f64 = 16.0;
const CENTRAL_R: f64 = 4.0;
const DASH: &str = r#" stroke-dasharray="4 4""#;

struct Mono(Rc<dyn TextMeasurer>);

impl TextMeasurer for Mono {
    fn width(&self, text: &str, size: f64, s: u32) -> f64 {
        self.0.width(text, size, s | style::MONO)
    }
}

struct Numbering {
    // The number each message line carries, whether or not it is shown. NaN for everything else.
    index: Vec<f64>,
    shown: Vec<bool>,
}

fn line_style(kind: Kind) -> Option<LineStyle> {
    if let Kind::Line(st) = kind { Some(st) } else { None }
}

// Counts message lines the way Mermaid's renderer does while it draws.
fn number_messages(messages: &[Message], always: bool) -> Numbering {
    let mut index = vec![f64::NAN; messages.len()];
    let mut shown = vec![false; messages.len()];
    let mut current = 1.0;
    let mut step = 1.0;
    let mut visible = false;
    for (i, m) in messages.iter().enumerate() {
        match m.kind {
            Kind::Autonumber { start, step: by, visible: on } => {
                if start != 0.0 && !start.is_nan() {
                    current = start;
                }
                if by != 0.0 && !by.is_nan() {
                    step = by;
                }
                visible = on;
            }
            Kind::Line(_) => {
                index[i] = current;
                shown[i] = visible || always;
                current = js::round((current + step) * 100.0) / 100.0;
            }
            _ => {}
        }
    }
    Numbering { index, shown }
}

struct Column {
    id: String,
    actor: usize,
    kind: &'static str,
    label: Label,
    size: ActorSize,
    x: f64,
    create_at: Option<usize>,
    destroy_at: Option<usize>,
    top: f64,
    life_start: f64,
    life_end: f64,
    activations: Vec<f64>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum V {
    Line,
    Self_,
    Note,
}

struct View {
    kind: V,
    a: usize,
    b: usize,
    label: Label,
    x: f64,
    w: f64,
}

struct Frame {
    kind: FrameKind,
    x0: f64,
    x1: f64,
    top: f64,
    title: Label,
    tab_w: f64,
    fill: String,
    dividers: Vec<usize>,
    divider_y: Vec<f64>,
    divider_labels: Vec<Label>,
}

struct BoxRun {
    box_: usize,
    first: usize,
    last: usize,
    title: Label,
    grow: f64,
}

fn option(conf: Option<&Config>, key: &str, fallback: f64) -> f64 {
    conf.and_then(|c| c.number(key)).filter(|v| (0.0..=2000.0).contains(v)).unwrap_or(fallback)
}

fn half(x: f64, y: f64, dir: f64, up: f64, stick: bool, color: &str) -> String {
    let bx = num(x - dir * ARROW);
    if stick {
        return text!(r#"<path class="pele-marker" d="M{},{}L{bx},{}"/>"#, num(x), num(y), num(y + up * 5.0));
    }
    text!(
        r#"<path class="pele-marker" d="M{},{}L{bx},{}V{}Z" fill="{color}" stroke="none"/>"#,
        num(x),
        num(y),
        num(y + up * 4.5),
        num(y)
    )
}

// Draws the head whose tip is at (x, y) and points along dir. `up` is the side a half head sits on.
fn head(kind: Head, x: f64, y: f64, dir: f64, up: f64, color: &str) -> String {
    match kind {
        Head::Arrow => marker("arrow_point", (x, y), (dir, 0.0), color, "none"),
        Head::Cross => marker("arrow_cross", (x, y), (dir, 0.0), color, "none"),
        Head::Open => text!(
            r#"<path class="pele-marker" d="M{},{}L{},{}L{},{}" stroke-linejoin="round"/>"#,
            num(x - dir * ARROW),
            num(y - 4.5),
            num(x),
            num(y),
            num(x - dir * ARROW),
            num(y + 4.5)
        ),
        Head::HalfSolid => half(x, y, dir, up, false, color),
        Head::HalfStick => half(x, y, dir, up, true, color),
        Head::None => String::new(),
    }
}

fn trim(kind: Head) -> f64 {
    match kind {
        Head::Arrow => ARROW - 1.0,
        Head::Cross => 4.0,
        _ => 0.0,
    }
}

fn ink_of(fill: Option<&str>) -> Option<&'static str> {
    let fill = fill.filter(|f| !f.is_empty())?;
    ink(&resolve_style(&[text!("fill:{fill}")]).shape, "")
}

fn ink_on(fill: Option<&str>) -> String {
    ink_of(fill).map_or(String::new(), |color| text!(r#" fill="{color}""#))
}

pub fn render_sequence(db: &SeqDb, config: &Config, options: &RenderOptions) -> Result<Rendered> {
    tighten(options, |tight| draw(db, config, options, tight, 0.0, true))
}

/// What the horizontal layout needs, and what it finds.
struct Across<'a> {
    db: &'a SeqDb,
    messages: &'a [Message],
    measurer: Rc<dyn TextMeasurer>,
    message_measurer: Rc<dyn TextMeasurer>,
    tight: bool,
    wrap_w: f64,
    small: f64,
    tiny: f64,
    msg_pad: f64,
    note_over: f64,
    note_pad: f64,
    box_pad: f64,
    frame_pad: f64,
    frame_nest: f64,
    numbering: Numbering,
    cols: Vec<Column>,
    runs: Vec<BoxRun>,
    gaps: Vec<f64>,
    views: Vec<Option<View>>,
    sized: Vec<Vec<(f64, Label)>>,
    frames: Vec<Frame>,
    frame_at: Vec<Option<usize>>,
    min_x: f64,
    max_x: f64,
}

impl Across<'_> {
    fn text(&self, raw: &str, font_size: f64, wrap: bool, width: f64, by: &dyn TextMeasurer) -> Label {
        let label = layout_label(raw, false, by, font_size, if self.tight || wrap { width } else { f64::INFINITY }, 0);
        if self.tight { break_label(label, by, js::max(120.0, width)) } else { label }
    }

    fn plain_text(&self, raw: &str, font_size: f64, wrap: bool, width: f64) -> Label {
        self.text(raw, font_size, wrap, width, &*self.measurer)
    }

    fn message_text(&self, raw: &str, wrap: bool, width: f64) -> Label {
        self.text(raw, self.small, wrap, width, &*self.message_measurer)
    }

    fn badge_width(&self, i: usize) -> f64 {
        if self.numbering.shown[i] {
            js::max(BADGE_H, self.measurer.width(&js::string(self.numbering.index[i]), self.tiny, 0) + 8.0)
        } else {
            0.0
        }
    }

    fn sized_text(&mut self, i: usize, room: f64) -> Label {
        let Some(view) = &self.views[i] else { return Label::default() };
        if self.sized[i].is_empty() {
            if room == self.wrap_w {
                return view.label.clone();
            }
            let label = view.label.clone();
            self.sized[i].push((self.wrap_w, label));
        }
        if let Some((_, label)) = self.sized[i].iter().find(|(r, _)| *r == room) {
            return label.clone();
        }
        let label = self.message_text(&self.messages[i].message, true, room);
        self.sized[i].push((room, label.clone()));
        label
    }

    fn extend(&mut self, x0: f64, x1: f64) {
        if x0 < self.min_x {
            self.min_x = x0;
        }
        if x1 > self.max_x {
            self.max_x = x1;
        }
    }

    fn box_edges(&self, run: &BoxRun) -> (f64, f64) {
        let first = &self.cols[run.first];
        let last = &self.cols[run.last];
        (first.x - first.size.w / 2.0 - self.box_pad - run.grow, last.x + last.size.w / 2.0 + self.box_pad + run.grow)
    }

    fn place(&mut self) {
        for i in 1..self.cols.len() {
            self.cols[i].x = self.cols[i - 1].x + self.gaps[i - 1];
        }
    }

    fn layout(&mut self) {
        self.place();
        self.min_x = f64::INFINITY;
        self.max_x = f64::NEG_INFINITY;
        for i in 0..self.cols.len() {
            let (x, w) = (self.cols[i].x, self.cols[i].size.w);
            self.extend(x - w / 2.0, x + w / 2.0);
        }
        for k in 0..self.runs.len() {
            let (x0, x1) = self.box_edges(&self.runs[k]);
            self.extend(x0, x1);
        }

        // Horizontal extents of every block, from what it holds.
        self.frames.clear();
        self.frame_at = vec![None; self.messages.len()];
        let mut open: Vec<usize> = Vec::new();
        let span_all = |cols: &[Column], pad: f64| match (cols.first(), cols.last()) {
            (Some(first), Some(last)) => (first.x - pad, last.x + pad),
            _ => (0.0, 120.0),
        };
        let messages = self.messages;
        for (i, m) in messages.iter().enumerate() {
            match m.kind {
                Kind::FrameStart(kind) => {
                    self.frames.push(Frame {
                        kind,
                        x0: f64::INFINITY,
                        x1: f64::NEG_INFINITY,
                        top: 0.0,
                        title: Label::default(),
                        tab_w: 0.0,
                        fill: if kind == FrameKind::Rect { m.message.clone() } else { String::new() },
                        dividers: vec![i],
                        divider_y: Vec::new(),
                        divider_labels: Vec::new(),
                    });
                    self.frame_at[i] = Some(self.frames.len() - 1);
                    open.push(self.frames.len() - 1);
                }
                Kind::Divider => {
                    if let Some(&top) = open.last() {
                        self.frames[top].dividers.push(i);
                    }
                }
                Kind::FrameEnd => {
                    let Some(f) = open.pop() else { continue };
                    self.frame_at[i] = Some(f);
                    if self.frames[f].x0 > self.frames[f].x1 {
                        let (x0, x1) = span_all(&self.cols, self.frame_pad);
                        self.frames[f].x0 = x0;
                        self.frames[f].x1 = x1;
                    }
                    if self.frames[f].kind != FrameKind::Rect {
                        let tab_w = self.measurer.width(self.frames[f].kind.name(), self.tiny, style::BOLD) + 14.0;
                        self.frames[f].tab_w = tab_w;
                        // A block grows to the right to give its texts up to FRAME_TEXT of width before they wrap.
                        for k in 0..self.frames[f].dividers.len() {
                            let raw = &self.messages[self.frames[f].dividers[k]].message;
                            let tab = if k == 0 { tab_w + 8.0 } else { 0.0 };
                            let room = self.frames[f].x1 - self.frames[f].x0 - 16.0 - tab;
                            let label = if raw.is_empty() {
                                Label::default()
                            } else {
                                let least = if self.tight { js::min(FRAME_TEXT, self.wrap_w) } else { FRAME_TEXT };
                                self.plain_text(&text!("[{raw}]"), self.small, true, js::max(room, least))
                            };
                            if label.width > room {
                                self.frames[f].x1 += label.width - room;
                            }
                            if k == 0 {
                                self.frames[f].title = label;
                            } else {
                                self.frames[f].divider_labels.push(label);
                            }
                        }
                    }
                    let (x0, x1) = (self.frames[f].x0, self.frames[f].x1);
                    self.extend(x0, x1);
                    if let Some(&parent) = open.last() {
                        let parent = &mut self.frames[parent];
                        parent.x0 = js::min(parent.x0, x0 - self.frame_nest);
                        parent.x1 = js::max(parent.x1, x1 + self.frame_nest);
                    }
                }
                _ => {
                    let Some(view) = &self.views[i] else { continue };
                    let (kind, va, vb, view_w, label_w) = (view.kind, view.a, view.b, view.w, view.label.width);
                    let (ax, bx) = (self.cols[va].x, self.cols[vb].x);
                    let (x0, x1);
                    match kind {
                        V::Note => {
                            let placement = if let Kind::Note(p) = m.kind { p } else { Placement::Over };
                            let mut w = view_w;
                            let x = match placement {
                                Placement::LeftOf => ax - NOTE_GAP - w,
                                Placement::RightOf => ax + NOTE_GAP,
                                Placement::Over if va == vb => ax - w / 2.0,
                                Placement::Over => {
                                    let lo = js::min(ax, bx) - self.note_over;
                                    let hi = js::max(ax, bx) + self.note_over;
                                    let mut label_w = label_w;
                                    if self.tight || m.wrap {
                                        let label = self.plain_text(&m.message, self.small, true, js::max(self.wrap_w, hi - lo - 2.0 * self.note_pad));
                                        label_w = label.width;
                                        if let Some(v) = self.views[i].as_mut() {
                                            v.label = label;
                                        }
                                    }
                                    w = js::max(hi - lo, label_w + 2.0 * self.note_pad);
                                    (lo + hi - w) / 2.0
                                }
                            };
                            if let Some(v) = self.views[i].as_mut() {
                                v.x = x;
                                v.w = w;
                            }
                            x0 = x;
                            x1 = x + w;
                        }
                        V::Self_ => {
                            x0 = ax;
                            x1 = ax + ACT_W + SELF_W + 8.0 + label_w + self.badge_width(i);
                        }
                        V::Line => {
                            let mut l = js::min(ax, bx);
                            let mut r = js::max(ax, bx);
                            if self.tight || m.wrap {
                                let label = self.sized_text(i, js::max(self.wrap_w, r - l - 2.0 * self.msg_pad - ACT_W));
                                if let Some(v) = self.views[i].as_mut() {
                                    v.label = label;
                                }
                            }
                            let b = &self.cols[vb];
                            if b.create_at == Some(i) {
                                if bx > ax {
                                    r += b.size.w / 2.0;
                                } else {
                                    l -= b.size.w / 2.0;
                                }
                            }
                            x0 = l;
                            x1 = r;
                        }
                    }
                    self.extend(x0, x1);
                    if let Some(&top) = open.last() {
                        let frame = &mut self.frames[top];
                        frame.x0 = js::min(frame.x0, x0 - self.frame_pad);
                        frame.x1 = js::max(frame.x1, x1 + self.frame_pad);
                    }
                }
            }
        }
    }
}

fn draw(db: &SeqDb, config: &Config, options: &RenderOptions, tight: bool, hold: f64, by_need: bool) -> Result<Rendered> {
    let conf = config.object("sequence");
    let size = options.font_size.unwrap_or(16.0);
    let small = js::round(size * 0.875);
    let tiny = js::round(size * 0.75);
    let measurer = options.measurer();
    let monospaced = options.monospace.contains(&MonospacePart::Messages);
    let message_measurer: Rc<dyn TextMeasurer> = if monospaced { Rc::new(Mono(measurer.clone())) } else { measurer.clone() };
    let icons = options.icons.as_ref();
    let pad = options.padding.unwrap_or(8.0);
    let get = |key: &str| conf.and_then(|c| c.get(key));
    let mirror = get("mirrorActors") != Some(&Value::Bool(false));
    let right_angles = get("rightAngles") == Some(&Value::Bool(true));
    let unbounded = |tight_value: f64| if tight { tight_value } else { f64::INFINITY };
    let actor_margin = js::min(option(conf, "actorMargin", 40.0), unbounded(8.0));
    let min_w = js::min(option(conf, "width", 64.0), unbounded(48.0));
    let min_h = option(conf, "height", js::round(size * 1.5) + 20.0);
    let share = (options.max_width.unwrap_or(320.0) - 2.0 * pad) / js::max(1.0, db.actors.len() as f64) - actor_margin - 24.0;
    let wrap_w = js::min(option(conf, "width", 160.0), unbounded(js::max(32.0, share)));
    // Mermaid's default of 35 corresponds to Pele's default gap. Other values move it by the difference.
    let msg_gap = js::max(4.0, 14.0 + option(conf, "messageMargin", 35.0) - 35.0);
    let note_pad = js::min(option(conf, "noteMargin", 10.0), unbounded(6.0));
    let box_pad = js::min(option(conf, "boxMargin", 10.0), unbounded(6.0));
    let align = match get("messageAlign").and_then(Value::as_str) {
        Some("left") => -1,
        Some("right") => 1,
        _ => 0,
    };

    let msg_pad = if tight { 6.0 } else { MSG_PAD };
    let note_over = if tight { 8.0 } else { NOTE_OVER };
    let frame_pad = if tight { 12.0 } else { FRAME_PAD };
    let frame_nest = if tight { 6.0 } else { FRAME_NEST };
    let messages = db.messages.as_slice();
    let count = messages.len();
    let numbering = number_messages(messages, get("showSequenceNumbers") == Some(&Value::Bool(true)));

    let mut s = Across {
        db,
        messages,
        measurer: measurer.clone(),
        message_measurer,
        tight,
        wrap_w,
        small,
        tiny,
        msg_pad,
        note_over,
        note_pad,
        box_pad,
        frame_pad,
        frame_nest,
        numbering,
        cols: Vec::new(),
        runs: Vec::new(),
        gaps: Vec::new(),
        views: Vec::new(),
        sized: vec![Vec::new(); count],
        frames: Vec::new(),
        frame_at: Vec::new(),
        min_x: f64::INFINITY,
        max_x: f64::NEG_INFINITY,
    };

    let used: Option<Vec<Option<&str>>> = (get("hideUnusedParticipants") == Some(&Value::Bool(true)))
        .then(|| messages.iter().flat_map(|m| [m.from.as_deref(), m.to.as_deref()]).collect());
    let used: Option<crate::util::hash::HashSet<Option<&str>>> = used.map(|u| u.into_iter().collect());

    let mut next_line: Vec<Option<usize>> = vec![None; count + 1];
    for i in (0..count).rev() {
        next_line[i] = if line_style(messages[i].kind).is_some() { Some(i) } else { next_line[i + 1] };
    }

    let mut col_of: HashMap<&str, usize> = HashMap::default();
    for (at, actor) in db.actors.iter().enumerate() {
        let id = actor.id.as_str();
        if used.as_ref().is_some_and(|used| !used.contains(&Some(id))) {
            continue;
        }
        let kind = actor_kind(&actor.kind);
        let label = s.plain_text(&actor.description, size, actor.wrap, wrap_w);
        let create_at = db
            .created
            .get(id)
            .and_then(|&created| next_line[created.min(count)])
            .filter(|&k| messages[k].to.as_deref() == Some(id));
        let destroy_at = db
            .destroyed
            .get(id)
            .and_then(|&destroyed| next_line[destroyed.min(count)])
            .filter(|&k| messages[k].to.as_deref() == Some(id) || messages[k].from.as_deref() == Some(id));
        col_of.insert(id, s.cols.len());
        let size = actor_size(kind, &label, min_w, min_h, if tight { 8.0 } else { PAD_X });
        s.cols.push(Column {
            id: id.to_string(),
            actor: at,
            kind,
            label,
            size,
            x: 0.0,
            create_at,
            destroy_at,
            top: 0.0,
            life_start: 0.0,
            life_end: -1.0,
            activations: Vec::new(),
        });
    }
    let n = s.cols.len();
    let last = n as isize - 1;

    // Widths between lifelines. Every message and note says how far apart the lifelines it touches must be.
    let mut needs: Vec<((usize, usize), f64)> = Vec::new();
    let mut need_at: HashMap<(usize, usize), usize> = HashMap::default();
    let mut need = |lo: isize, hi: isize, width: f64| {
        if lo < 0 || hi > last {
            return;
        }
        let key = (lo as usize, hi as usize);
        match need_at.get(&key) {
            Some(&at) => {
                if needs[at].1 < width {
                    needs[at].1 = width;
                }
            }
            None => {
                if 0.0 < width {
                    need_at.insert(key, needs.len());
                    needs.push((key, width));
                }
            }
        }
    };

    let mut views: Vec<Option<View>> = Vec::with_capacity(count);
    for (i, m) in messages.iter().enumerate() {
        let a = m.from.as_deref().and_then(|f| col_of.get(f)).copied();
        let b = m.to.as_deref().and_then(|t| col_of.get(t)).copied();
        let (Some(a), Some(b)) = (a, b) else {
            views.push(None);
            continue;
        };
        if matches!(m.kind, Kind::Autonumber { .. }) {
            views.push(None);
            continue;
        }
        let (ai, bi) = (a as isize, b as isize);
        if let Kind::Note(placement) = m.kind {
            let label = s.plain_text(&m.message, small, m.wrap, wrap_w);
            let w = label.width + 2.0 * note_pad;
            match placement {
                Placement::LeftOf => need(ai - 1, ai, w + 2.0 * NOTE_GAP + ACT_W),
                Placement::RightOf => need(ai, ai + 1, w + 2.0 * NOTE_GAP + ACT_W),
                Placement::Over if a == b => {
                    need(ai - 1, ai, w / 2.0 + NOTE_GAP);
                    need(ai, ai + 1, w / 2.0 + NOTE_GAP);
                }
                Placement::Over => need(ai.min(bi), ai.max(bi), w - 2.0 * note_over),
            }
            views.push(Some(View { kind: V::Note, a, b, label, x: 0.0, w }));
        } else if line_style(m.kind).is_some() {
            let label = s.message_text(&m.message, m.wrap, wrap_w);
            let badge = s.badge_width(i);
            if a == b {
                need(ai, ai + 1, SELF_W + 8.0 + label.width + 16.0 + ACT_W + badge);
                views.push(Some(View { kind: V::Self_, a, b, label, x: 0.0, w: 0.0 }));
            } else {
                let created = if s.cols[b].create_at == Some(i) { s.cols[b].size.w / 2.0 } else { 0.0 };
                let central = if m.central != Central::No { 4.0 * CENTRAL_R } else { 0.0 };
                let shown = if tight { js::min(label.width, js::max(16.0, wrap_w - 16.0)) } else { label.width };
                need(ai.min(bi), ai.max(bi), shown + 2.0 * msg_pad + ACT_W + badge + created + central);
                views.push(Some(View { kind: V::Line, a, b, label, x: 0.0, w: 0.0 }));
            }
        } else {
            views.push(None);
        }
    }
    s.views = views;

    for i in 0..n {
        let Some(box_) = db.actors[s.cols[i].actor].box_ else { continue };
        if let Some(run) = s.runs.last_mut().filter(|run| run.box_ == box_ && run.last + 1 == i) {
            run.last = i;
        } else {
            let b = &db.boxes[box_];
            let title = s.plain_text(b.name.as_deref().unwrap_or_default(), small, b.wrap, wrap_w);
            s.runs.push(BoxRun { box_, first: i, last: i, title, grow: 0.0 });
        }
    }

    let mut gaps = vec![0.0; n.saturating_sub(1)];
    for (i, gap) in gaps.iter_mut().enumerate() {
        let left = &s.cols[i];
        let right = &s.cols[i + 1];
        let (lb, rb) = (db.actors[left.actor].box_, db.actors[right.actor].box_);
        let boxed = if lb != rb {
            (if lb.is_some() { box_pad } else { 0.0 }) + (if rb.is_some() { box_pad } else { 0.0 })
        } else {
            0.0
        };
        let wanted = need_at.get(&(i, i + 1)).map_or(0.0, |&at| needs[at].1);
        *gap = js::max(left.size.w / 2.0 + right.size.w / 2.0 + actor_margin + boxed, wanted);
    }
    // A message across several lifelines widens each gap it crosses by an equal share of what is missing.
    let mut spans: Vec<(usize, usize, f64)> = needs.iter().filter(|((lo, hi), _)| hi - lo > 1).map(|&((lo, hi), w)| (lo, hi, w)).collect();
    spans.sort_by(|p, q| ((p.1 - p.0).cmp(&(q.1 - q.0))).then(p.0.cmp(&q.0)));
    for (lo, hi, width) in spans {
        let mut total = 0.0;
        for gap in &gaps[lo..hi] {
            total += gap;
        }
        if total >= width {
            continue;
        }
        let share = (width - total) / (hi - lo) as f64;
        for gap in &mut gaps[lo..hi] {
            *gap += share;
        }
    }
    s.gaps = gaps;
    s.place();
    for k in 0..s.runs.len() {
        let run = &s.runs[k];
        let (first, last_col) = (&s.cols[run.first], &s.cols[run.last]);
        let inner = last_col.x + last_col.size.w / 2.0 - (first.x - first.size.w / 2.0);
        let grow = js::max(0.0, (run.title.width - inner) / 2.0);
        let (first, last_i) = (run.first, run.last);
        s.runs[k].grow = grow;
        if grow == 0.0 {
            continue;
        }
        if first > 0 {
            s.gaps[first - 1] += grow;
        }
        if (last_i as isize) < last {
            s.gaps[last_i] += grow;
        }
    }

    s.layout();

    // Widen gaps only if it reduces message wrapping.
    let mut grown = false;
    let mut uneven = false;
    if let (true, Some(max_width)) = (tight, options.max_width) {
        let spare = max_width.floor() - (s.max_x - s.min_x + 2.0 * pad).ceil() - hold;
        let mut stretch = vec![0i32; n];
        let mut want = vec![0.0; s.gaps.len()];
        let mut wrapped: Vec<usize> = Vec::new();
        let mut lines = 0usize;
        let mut i = 0;
        while spare > 0.0 && i < s.views.len() {
            let Some(view) = s.views[i].as_ref().filter(|v| v.kind == V::Line) else {
                i += 1;
                continue;
            };
            let natural = s.message_text(&messages[i].message, false, f64::INFINITY);
            if view.label.lines.len() <= natural.lines.len() {
                i += 1;
                continue;
            }
            wrapped.push(i);
            lines += view.label.lines.len();
            let lo = view.a.min(view.b);
            let hi = view.a.max(view.b);
            stretch[lo] += 1;
            stretch[hi] -= 1;
            let short = (natural.width - (s.cols[hi].x - s.cols[lo].x - 2.0 * msg_pad - ACT_W)) / (hi - lo) as f64;
            for w in &mut want[lo..hi] {
                *w = js::max(*w, short);
            }
            i += 1;
        }
        let mut active = 0;
        let mut crossed = 0;
        for st in stretch.iter_mut().take(s.gaps.len()) {
            active += *st;
            *st = i32::from(active > 0);
            crossed += *st;
        }
        if crossed > 0 {
            let before = s.gaps.clone();
            let spread = |s: &mut Across, share: &dyn Fn(usize) -> f64| -> Vec<usize> {
                for g in 0..s.gaps.len() {
                    s.gaps[g] = before[g] + share(g);
                }
                s.layout();
                wrapped.iter().map(|&i| s.views[i].as_ref().map_or(0, |v| v.label.lines.len())).collect()
            };
            let sum = |counts: &[usize]| counts.iter().sum::<usize>();
            let even = |g: usize| f64::from(stretch[g]) * spare / f64::from(crossed);
            let mut counts = spread(&mut s, &even);
            let mut missing = 0.0;
            for w in &want {
                missing += w;
            }
            // Allow for rounding error.
            let by_needs = |g: usize| want[g] * (spare - 0.01) / missing;
            if by_need && crossed > 1 && missing > 0.0 && (0..s.gaps.len()).any(|g| by_needs(g) > even(g)) {
                let first = counts;
                counts = spread(&mut s, &by_needs);
                uneven = sum(&counts) < sum(&first) && counts.iter().zip(&first).all(|(n, f)| n <= f);
                if !uneven {
                    counts = spread(&mut s, &even);
                }
            }
            grown = sum(&counts) < lines;
            if !grown {
                s.gaps = before.clone();
                s.layout();
            }
        }
    }

    // Vertical placement, top to bottom, drawing as it goes.
    let mut box_title_h: f64 = 0.0;
    for run in &s.runs {
        box_title_h = js::max(box_title_h, run.title.height);
    }
    let box_top = if s.runs.is_empty() { 0.0 } else { box_pad + if box_title_h > 0.0 { box_title_h + 4.0 } else { 0.0 } };
    let mut row_h: f64 = 0.0;
    for col in &s.cols {
        if col.create_at.is_none() {
            row_h = js::max(row_h, col.size.h);
        }
    }
    let head_bottom = box_top + row_h;
    for col in &mut s.cols {
        col.top = head_bottom - col.size.h;
        col.life_start = head_bottom;
    }

    let xs: Vec<f64> = s.cols.iter().map(|col| col.x).collect();
    // Whether a lifeline runs between two x positions, where text would be struck through.
    let crosses = |x0: f64, x1: f64| {
        let (mut lo, mut hi) = (0, xs.len());
        while lo < hi {
            let mid = (lo + hi) >> 1;
            if xs[mid] <= x0 {
                lo = mid + 1;
            } else {
                hi = mid;
            }
        }
        lo < xs.len() && xs[lo] < x1
    };

    let mut d = Down {
        s,
        icons,
        tiny,
        stack: Vec::new(),
        rects_out: Vec::new(),
        activations_out: Vec::new(),
        crosses_out: String::new(),
    };
    let mut frames_out = String::new();
    let mut edges_out = String::new();
    let mut labels_out = String::new();
    let mut notes_out = String::new();
    let mut actors_out = String::new();

    let mut y = head_bottom + 6.0;
    for i in 0..count {
        let m = &messages[i];
        let frame = d.s.frame_at.get(i).copied().flatten();
        let col_from = m.from.as_deref().and_then(|f| col_of.get(f)).copied();
        match m.kind {
            Kind::ActiveStart => {
                if let Some(c) = col_from {
                    d.s.cols[c].activations.push(y);
                }
                continue;
            }
            Kind::ActiveEnd => {
                if let Some(c) = col_from.filter(|&c| !d.s.cols[c].activations.is_empty()) {
                    y = js::max(y, d.end_activation(c, y));
                }
                continue;
            }
            _ => {}
        }
        if let Some(f) = frame {
            if d.s.frames[f].dividers[0] == i {
                d.stack.push(f);
                let frame = &mut d.s.frames[f];
                if frame.kind == FrameKind::Rect {
                    frame.top = y + 8.0;
                    y = frame.top;
                } else {
                    frame.top = y + 12.0;
                    y = frame.top + js::max(TAB_H, frame.title.height + 2.0);
                }
            } else {
                d.stack.pop();
                let bottom = y + 12.0;
                let frame = &d.s.frames[f];
                let x = num(frame.x0);
                let w = num(frame.x1 - frame.x0);
                if frame.kind == FrameKind::Rect {
                    let fill = if frame.fill.is_empty() { String::new() } else { resolve_style(&[text!("fill:{}", frame.fill)]).shape };
                    let opacity = if fill.is_empty() { r#" fill-opacity="0.5""# } else { "" };
                    d.rects_out.push(text!(
                        r#"<rect class="pele-rect" x="{x}" y="{}" width="{w}" height="{}"{}/>"#,
                        num(frame.top),
                        num(bottom - frame.top),
                        rounded(&text!("{opacity}{fill}"))
                    ));
                } else {
                    let mut inner = text!(r#"<rect x="{x}" y="{}" width="{w}" height="{}" fill="none"{ROUNDED}/>"#, num(frame.top), num(bottom - frame.top));
                    for (k, &dy) in frame.divider_y.iter().enumerate() {
                        let label = frame.divider_labels.get(k).cloned().unwrap_or_default();
                        inner += &text!(r#"<path d="M{x},{}H{}"{DASH}/>"#, num(dy), num(frame.x1));
                        inner += &d.backed(&label, frame.x0 + 8.0 + label.width / 2.0, dy + 2.0 + label.height / 2.0, true, &crosses);
                    }
                    let frame = &d.s.frames[f];
                    inner += &text!(
                        r#"<rect x="{x}" y="{}" width="{}" height="{TAB_H}" fill="var(--_s)"{ROUNDED}/><text class="pele-frame-kind" x="{}" y="{}" text-anchor="middle" font-size="{}" font-weight="var(--_hw)" fill="var(--_m)" stroke="none">{}</text>"#,
                        num(frame.top),
                        num(frame.tab_w),
                        num(frame.x0 + frame.tab_w / 2.0),
                        num(frame.top + TAB_H / 2.0 + tiny * 0.35),
                        js::string(tiny),
                        frame.kind.name()
                    );
                    let title = frame.title.clone();
                    let (cx, cy) = (frame.x0 + frame.tab_w + 8.0 + title.width / 2.0, frame.top + js::max(TAB_H, title.height) / 2.0);
                    inner += &d.backed(&title, cx, cy, true, &crosses);
                    frames_out += &text!(r#"<g class="pele-frame pele-frame-{}">{inner}</g>"#, d.s.frames[f].kind.name());
                }
                y = bottom;
            }
            continue;
        }
        if m.kind == Kind::Divider {
            if let Some(&current) = d.stack.last() {
                let frame = &mut d.s.frames[current];
                let height = frame.divider_labels.get(frame.divider_y.len()).map_or(0.0, |l| l.height);
                frame.divider_y.push(y + 12.0);
                y += 12.0 + if height > 0.0 { height } else { 0.0 };
            }
            continue;
        }
        let Some(view) = d.s.views[i].take() else { continue };
        let (va, vb) = (view.a, view.b);
        if view.kind == V::Note {
            let a = &d.s.cols[va];
            let h = view.label.height + 2.0 * js::max(4.0, note_pad - 4.0);
            let top = y + 10.0;
            let mut x = view.x;
            match m.kind {
                Kind::Note(Placement::RightOf) => x += right_edge(a, 0) - a.x,
                Kind::Note(Placement::LeftOf) => x += left_edge(a, 0) - a.x,
                _ => {}
            }
            let (w, label) = (view.w, view.label);
            d.s.extend(x, x + w);
            notes_out += &text!(
                r#"<g class="pele-note" data-id="i{i}"><rect x="{}" y="{}" width="{}" height="{}"{ROUNDED}/>{}</g>"#,
                num(x),
                num(top),
                num(w),
                num(h),
                label_svg(&label, x + w / 2.0, top + h / 2.0, r#" class="pele-label" stroke="none" fill="var(--_fg)""#, icons)
            );
            y = top + h;
            continue;
        }
        let Some(st) = line_style(m.kind) else { continue };
        let label = view.label;
        let self_ = view.kind == V::Self_;
        let bw = d.s.badge_width(i);
        // The activation a `+` starts belongs to this message, so the arrow stops at its edge.
        let mut starting = 0;
        for later in &messages[i + 1..] {
            match later.kind {
                Kind::ActiveStart => {
                    if later.from == m.to {
                        starting += 1;
                    }
                }
                Kind::ActiveEnd | Kind::CentralConnection | Kind::CentralConnectionReverse => {}
                _ => break,
            }
        }
        let up = if st.bottom { 1.0 } else { -1.0 };
        let attrs = if st.dotted { DASH } else { "" };
        let circle_to = matches!(m.central, Central::To | Central::Both);
        let circle_from = matches!(m.central, Central::From | Central::Both);
        let mut color = "var(--_l)";
        let circle = |color: &str, cx: f64, cy: f64| {
            text!(r#"<circle class="pele-central" cx="{}" cy="{}" r="{CENTRAL_R}" fill="{color}" stroke="none"/>"#, num(cx), num(cy))
        };
        let tail_at_end = st.at_start && !st.at_end;
        let head_trim = trim(st.head);
        let mut inner = String::new();
        let line_y;
        let line;

        if self_ {
            let a = &d.s.cols[va];
            let ax = a.x;
            let top = y + msg_gap + js::max(0.0, (label.height - SELF_H) / 2.0);
            let bottom = top + SELF_H;
            let mut x0 = if circle_from { ax + CENTRAL_R } else { right_edge(a, 0) };
            let mut x1 = if circle_to { ax + CENTRAL_R } else { right_edge(a, starting) };
            let out = js::max(x0, x1) + SELF_W + bw / 2.0;
            line = ink_of(d.fill_under(ax, out));
            color = line.unwrap_or(color);
            if circle_from {
                inner += &circle(color, ax, top);
            }
            if circle_to {
                inner += &circle(color, ax, bottom);
            }
            if bw > 0.0 {
                inner += &d.badge(i, if tail_at_end { x1 } else { x0 }, if tail_at_end { bottom } else { top }, bw);
                if tail_at_end {
                    x1 += bw / 2.0;
                } else {
                    x0 += bw / 2.0;
                }
            }
            // The loop leaves to the right and comes back heading left, which turns a half head over.
            let heads = (if st.at_start { head(st.head, x0, top, -1.0, up, color) } else { String::new() })
                + &(if st.at_end { head(st.head, x1, bottom, -1.0, -up, color) } else { String::new() });
            let from = num(x0 + if st.at_start { head_trim } else { 0.0 });
            let to = num(x1 + if st.at_end { head_trim } else { 0.0 });
            let path = if right_angles {
                text!("M{from},{}H{}V{}H{to}", num(top), num(out), num(bottom))
            } else {
                text!(
                    "M{from},{}H{}A6,6 0 0 1 {},{}V{}A6,6 0 0 1 {},{}H{to}",
                    num(top),
                    num(out - 6.0),
                    num(out),
                    num(top + 6.0),
                    num(bottom - 6.0),
                    num(out - 6.0),
                    num(bottom)
                )
            };
            inner = text!(r#"<path d="{path}"{attrs}/>"#) + &heads + &inner;
            d.s.extend(ax, out + 8.0 + label.width);
            if label.width > 0.0 {
                let fill = ink_on(d.fill_under(out + 8.0, out + 8.0 + label.width));
                labels_out += &text!(
                    r#"<g class="pele-edge-label" data-id="i{i}">{}</g>"#,
                    label_svg(&label, out + 8.0 + label.width / 2.0, (top + bottom) / 2.0, &fill, icons)
                );
            }
            // A label taller than the loop reaches below it, so the next row starts under the label.
            line_y = js::max(bottom, (top + bottom) / 2.0 + label.height / 2.0);
        } else {
            let (ax, bx) = (d.s.cols[va].x, d.s.cols[vb].x);
            let dir = if bx > ax { 1.0 } else { -1.0 };
            let creating = d.s.cols[vb].create_at == Some(i);
            line = ink_of(d.fill_under(js::min(ax, bx), js::max(ax, bx)));
            color = line.unwrap_or(color);
            let b_size = d.s.cols[vb].size;
            line_y = y
                + msg_gap
                + js::max(
                    if label.height > 0.0 { label.height + 2.0 } else { 6.0 },
                    if creating { b_size.h / 2.0 - msg_gap + 6.0 } else { 0.0 },
                );
            let (a, b) = (&d.s.cols[va], &d.s.cols[vb]);
            let mut x0 = if dir > 0.0 { right_edge(a, 0) } else { left_edge(a, 0) };
            let mut x1 = if dir > 0.0 { left_edge(b, starting) } else { right_edge(b, starting) };
            if creating {
                let figure = is_figure(b.kind);
                let b = &mut d.s.cols[vb];
                b.top = line_y - b.size.h / 2.0;
                b.life_start = b.top + b.size.h;
                x1 = bx - dir * if figure { 18.0 } else { b.size.w / 2.0 + 1.0 };
            }
            if circle_from {
                inner += &circle(color, ax, line_y);
                x0 = ax + dir * CENTRAL_R;
            }
            if circle_to {
                inner += &circle(color, bx, line_y);
                x1 = bx - dir * CENTRAL_R;
            }
            if bw > 0.0 {
                // The number sits on the lifeline at the tail of the arrow, past a connection circle if there is one.
                if tail_at_end {
                    let cx = if circle_to { x1 - dir * (bw / 2.0 + 2.0) } else { x1 };
                    inner += &d.badge(i, cx, line_y, bw);
                    x1 = cx - (dir * bw) / 2.0;
                } else {
                    let cx = if circle_from { x0 + dir * (bw / 2.0 + 2.0) } else { x0 };
                    inner += &d.badge(i, cx, line_y, bw);
                    x0 = cx + (dir * bw) / 2.0;
                }
            }
            let heads = (if st.at_start { head(st.head, x0, line_y, -dir, up * dir, color) } else { String::new() })
                + &(if st.at_end { head(st.head, x1, line_y, dir, up * dir, color) } else { String::new() });
            let from = x0 + if st.at_start { dir * head_trim } else { 0.0 };
            let to = x1 - if st.at_end { dir * head_trim } else { 0.0 };
            inner = text!(r#"<path d="M{},{}H{}"{attrs}/>"#, num(from), num(line_y), num(to)) + &heads + &inner;
            if label.width > 0.0 {
                let l = js::min(x0, x1);
                let r = js::max(x0, x1);
                let cx = match align {
                    -1 => l + msg_pad + label.width / 2.0,
                    1 => r - msg_pad - label.width / 2.0,
                    _ => (l + r) / 2.0,
                };
                d.s.extend(cx - label.width / 2.0, cx + label.width / 2.0);
                labels_out += &text!(
                    r#"<g class="pele-edge-label" data-id="i{i}">{}</g>"#,
                    d.backed(&label, cx, line_y - 4.0 - label.height / 2.0, false, &crosses)
                );
            }
            if creating {
                y = line_y + b_size.h / 2.0 - 6.0;
            }
        }
        let stroke = line.map_or(String::new(), |line| text!(r#" stroke="{line}""#));
        edges_out += &text!(r#"<g class="pele-edge pele-message" data-id="i{i}"{stroke}>{inner}</g>"#);
        y = js::max(y, line_y);
        if d.s.cols[va].destroy_at == Some(i) {
            y = js::max(y, d.destroy(va, line_y));
        }
        if d.s.cols[vb].destroy_at == Some(i) && vb != va {
            y = js::max(y, d.destroy(vb, line_y));
        }
    }

    y += 20.0;
    for c in 0..n {
        while !d.s.cols[c].activations.is_empty() {
            d.end_activation(c, y);
        }
    }
    let mut bottom = y;
    if mirror {
        let mut foot_h: f64 = 0.0;
        for c in 0..n {
            if d.s.cols[c].life_end >= 0.0 {
                continue;
            }
            foot_h = js::max(foot_h, d.s.cols[c].size.h);
            actors_out += &d.actor_svg(c, y, true);
        }
        bottom = y + foot_h;
    }
    let mut lifelines = String::new();
    for c in 0..n {
        actors_out += &d.actor_svg(c, d.s.cols[c].top, false);
        let col = &d.s.cols[c];
        let end = if col.life_end >= 0.0 { col.life_end } else { y };
        if end > col.life_start {
            lifelines += &text!(
                r#"<path class="pele-lifeline" data-id="{}" d="M{},{}V{}"/>"#,
                esc_text(&col.id),
                num(col.x),
                num(col.life_start),
                num(end)
            );
        }
    }

    let mut boxes_out = String::new();
    for run in &d.s.runs {
        let (x0, x1) = d.s.box_edges(run);
        let b = &db.boxes[run.box_];
        let fill = if b.fill == "transparent" { String::new() } else { resolve_style(&[text!("fill:{}", b.fill)]).shape };
        let id = b.name.as_deref().filter(|n| !n.is_empty()).map_or(String::new(), |name| text!(r#" data-id="{}""#, esc_text(name)));
        let opacity = if fill.is_empty() { r#" fill-opacity="0.5""# } else { "" };
        let ink = ink_on(Some(&b.fill));
        let ink = if ink.is_empty() { r#" fill="var(--_m)""#.to_string() } else { ink };
        boxes_out += &text!(
            r#"<g class="pele-cluster pele-box"{id}><rect x="{}" y="0" width="{}" height="{}" fill="var(--_a)" stroke="var(--_b)"{}/>{}</g>"#,
            num(x0),
            num(x1 - x0),
            num(bottom + box_pad),
            rounded(&text!("{opacity}{fill}")),
            label_svg(&run.title, (x0 + x1) / 2.0, box_pad / 2.0 + 2.0 + run.title.height / 2.0, &text!(r#" class="pele-cluster-label"{ink}"#), icons)
        );
    }
    if !d.s.runs.is_empty() {
        bottom += box_pad;
    }

    let mut min_y = 0.0;
    let mut title_out = String::new();
    let room = title_room(options);
    let plain_title = title_label(db.title.as_deref(), &*measurer, size, if tight { room } else { f64::INFINITY });
    let title = if tight { break_label(plain_title, &*measurer, js::max(120.0, room)) } else { plain_title };
    if d.s.min_x > d.s.max_x {
        d.s.extend(0.0, js::max(title.width, 40.0));
    }
    if title.width > 0.0 {
        let cx = (d.s.min_x + d.s.max_x) / 2.0;
        d.s.extend(cx - title.width / 2.0, cx + title.width / 2.0);
        min_y = -title.height - 12.0;
        title_out = label_svg(&title, cx, min_y + title.height / 2.0, r#" class="pele-title" font-weight="var(--_tw)""#, icons);
    }

    let width = (d.s.max_x - d.s.min_x + 2.0 * pad).ceil();
    // Retry with equal shares or room for activation notes and rounding.
    if let Some(max_width) = options.max_width.filter(|&max_width| grown && width > max_width) {
        let hold = if uneven {
            hold
        } else if hold > 0.0 {
            f64::INFINITY
        } else {
            width - max_width.floor()
        };
        return draw(db, config, options, tight, hold, false);
    }
    let height = (bottom - min_y + 2.0 * pad).ceil();
    let group = |class: &str, attrs: &str, content: &str| {
        if content.is_empty() { String::new() } else { text!(r#"<g class="{class}"{attrs}>{content}</g>"#) }
    };
    let rects: String = d.rects_out.iter().rev().map(String::as_str).collect();
    let activations: String = d.activations_out.iter().rev().map(String::as_str).collect();
    let small_font = text!(r#" font-size="{}""#, js::string(small));
    let label_font = if monospaced { text!(r#"{small_font} font-family="{FONT_MONO}""#) } else { small_font.clone() };
    let content = text!(
        r#"<g transform="translate({},{})">{title_out}{}{}{}{}{}{}{}{}{}{}</g>"#,
        num(pad - d.s.min_x),
        num(pad - min_y),
        group("pele-boxes", &small_font, &boxes_out),
        group("pele-rects", r#" fill="var(--_a)""#, &rects),
        group("pele-lifelines", r#" fill="none" stroke="var(--_b)""#, &lifelines),
        group("pele-activations", r#" fill="var(--_s)" stroke="var(--_b)""#, &activations),
        group("pele-frames", &text!(r#"{small_font} stroke="var(--_b)""#), &frames_out),
        group("pele-edges", r#" fill="none" stroke="var(--_l)" stroke-linecap="round""#, &edges_out),
        group("pele-destroys", r#" fill="none" stroke="var(--_l)" stroke-width="1.5" stroke-linecap="round""#, &d.crosses_out),
        group("pele-edge-labels", &label_font, &labels_out),
        group("pele-notes", &text!(r#"{small_font} fill="var(--_a)" stroke="var(--_b)""#), &notes_out),
        group("pele-nodes", "", &actors_out),
    );
    let acc = Accessible { title: db.acc_title.clone(), descr: db.acc_descr.clone() };
    let svg = svg_document("sequence", width, height, size, options, &acc, &content);
    Ok(Rendered { svg, width, height, links: Vec::new() })
}

fn left_edge(col: &Column, extra: usize) -> f64 {
    if col.activations.len() + extra > 0 { col.x - ACT_W / 2.0 } else { col.x }
}

fn right_edge(col: &Column, extra: usize) -> f64 {
    let depth = col.activations.len() + extra;
    if depth > 0 { col.x + ACT_W / 2.0 + (depth - 1) as f64 * ACT_STEP } else { col.x }
}

/// The vertical pass, which draws as it goes.
struct Down<'a> {
    s: Across<'a>,
    icons: Option<&'a IconResolver>,
    tiny: f64,
    stack: Vec<usize>,
    // Shaded blocks and activations close from the inside out. They are written in reverse, so that
    // the inner ones end up on top.
    rects_out: Vec<String>,
    activations_out: Vec<String>,
    crosses_out: String,
}

impl Down<'_> {
    // Prefer the innermost rect's fill, then a containing box's.
    fn fill_under(&self, l: f64, r: f64) -> Option<&str> {
        if let Some(&k) = self.stack.iter().rev().find(|&&k| self.s.frames[k].kind == FrameKind::Rect) {
            return Some(&self.s.frames[k].fill);
        }
        for run in &self.s.runs {
            let (x0, x1) = self.s.box_edges(run);
            if l >= x0 && r <= x1 {
                return Some(&self.s.db.boxes[run.box_].fill);
            }
        }
        None
    }

    fn backed(&self, label: &Label, cx: f64, cy: f64, frame: bool, crosses: &dyn Fn(f64, f64) -> bool) -> String {
        if label.width == 0.0 {
            return String::new();
        }
        let l = cx - label.width / 2.0;
        let plate = crosses(l, l + label.width);
        let back = if plate {
            text!(
                r#"<rect x="{}" y="{}" width="{}" height="{}" rx="3" fill="var(--_bg)" stroke="none"/>"#,
                num(l - 3.0),
                num(cy - label.height / 2.0 + 2.0),
                num(label.width + 6.0),
                num(label.height - 4.0)
            )
        } else {
            String::new()
        };
        let fill = if plate { String::new() } else { ink_on(self.fill_under(l, l + label.width)) };
        let attrs = if frame {
            text!(r#" class="pele-frame-label"{} stroke="none""#, if fill.is_empty() { r#" fill="var(--_m)""# } else { &fill })
        } else {
            fill
        };
        back + &label_svg(label, cx, cy, &attrs, self.icons)
    }

    fn end_activation(&mut self, c: usize, end: f64) -> f64 {
        let col = &mut self.s.cols[c];
        let Some(start) = col.activations.pop() else { return end };
        let bottom = js::max(end, start + ACT_MIN);
        let x = col.x - ACT_W / 2.0 + col.activations.len() as f64 * ACT_STEP;
        let rect = text!(
            r#"<rect class="pele-activation" data-id="{}" x="{}" y="{}" width="{ACT_W}" height="{}" rx="2"/>"#,
            esc_text(&col.id),
            num(x),
            num(start),
            num(bottom - start)
        );
        self.s.extend(x, x + ACT_W);
        self.activations_out.push(rect);
        bottom
    }

    // The lifeline of a destroyed participant ends in a cross a little below the message that ends it.
    fn destroy(&mut self, c: usize, line_y: f64) -> f64 {
        let col = &mut self.s.cols[c];
        let cx = col.x;
        let cy = line_y + 16.0;
        col.life_end = cy;
        self.crosses_out += &text!(
            r#"<path class="pele-destroy" data-id="{}" d="M{},{}L{},{}M{},{}L{},{}"/>"#,
            esc_text(&col.id),
            num(cx - 6.0),
            num(cy - 6.0),
            num(cx + 6.0),
            num(cy + 6.0),
            num(cx + 6.0),
            num(cy - 6.0),
            num(cx - 6.0),
            num(cy + 6.0)
        );
        cy + 6.0
    }

    fn actor_svg(&self, c: usize, top: f64, footer: bool) -> String {
        let col = &self.s.cols[c];
        let actor = &self.s.db.actors[col.actor];
        let class = match &actor.class {
            Some(Value::String(class)) => class_names(class),
            _ => String::new(),
        };
        let ink = if is_figure(col.kind) { ink_on(actor.box_.map(|b| self.s.db.boxes[b].fill.as_str())) } else { String::new() };
        text!(
            r#"<g class="pele-node pele-actor pele-actor-{}{}{class}" data-id="{}">{}</g>"#,
            col.kind,
            if footer { " pele-actor-footer" } else { "" },
            esc_text(&col.id),
            draw_actor(col.kind, col.x, top, col.size, &col.label, self.icons, &ink)
        )
    }

    fn badge(&self, i: usize, cx: f64, cy: f64, w: f64) -> String {
        let tiny = self.tiny;
        text!(
            r#"<g class="pele-sequence-number"><rect x="{}" y="{}" width="{}" height="{BADGE_H}" rx="{}" fill="var(--_l)" stroke="none"/><text x="{}" y="{}" text-anchor="middle" font-size="{}" fill="var(--_bg)" stroke="none">{}</text></g>"#,
            num(cx - w / 2.0),
            num(cy - BADGE_H / 2.0),
            num(w),
            BADGE_H / 2.0,
            num(cx),
            num(cy + tiny * 0.35),
            js::string(tiny),
            esc(&js::string(self.s.numbering.index[i]))
        )
    }
}
