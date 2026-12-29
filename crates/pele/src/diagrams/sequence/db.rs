use super::colors::is_css_color;
use crate::error::{PeleError, Result};
use crate::js;
use crate::regex;
use crate::util::yaml::parse_yaml;
use crate::value::{Value, parse_json};
use crate::util::hash::HashMap;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Head {
    None,
    Arrow,
    Cross,
    Open,
    HalfSolid,
    HalfStick,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LineStyle {
    pub dotted: bool,
    pub head: Head,
    // Where the heads are: at the receiver, at the sender only (the reverse arrows), or at both.
    pub at_start: bool,
    pub at_end: bool,
    pub bottom: bool,
}

impl LineStyle {
    /// `ends` is 0 for a head at the sender, 1 at the receiver, 2 at both.
    pub const fn new(dotted: bool, head: Head, ends: u8, bottom: bool) -> Self {
        LineStyle { dotted, head, at_start: ends != 1, at_end: ends != 0, bottom }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FrameKind {
    Loop,
    Alt,
    Opt,
    Par,
    Critical,
    Break,
    Rect,
}

impl FrameKind {
    pub fn name(self) -> &'static str {
        match self {
            FrameKind::Loop => "loop",
            FrameKind::Alt => "alt",
            FrameKind::Opt => "opt",
            FrameKind::Par => "par",
            FrameKind::Critical => "critical",
            FrameKind::Break => "break",
            FrameKind::Rect => "rect",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Central {
    No,
    To,
    From,
    Both,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Kind {
    Line(LineStyle),
    Note(Placement),
    // A start or step of 0 keeps the current one, as an absent one does.
    Autonumber { start: f64, step: f64, visible: bool },
    ActiveStart,
    ActiveEnd,
    CentralConnection,
    CentralConnectionReverse,
    FrameStart(FrameKind),
    // An `else`, `and` or `option`.
    Divider,
    FrameEnd,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Placement {
    LeftOf,
    RightOf,
    Over,
}

#[derive(Debug, Clone, PartialEq)]
pub struct SeqText {
    pub text: String,
    pub wrap: Option<bool>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct BoxData {
    pub text: Option<String>,
    pub color: String,
    pub wrap: Option<bool>,
}

pub struct SeqBox {
    pub name: Option<String>,
    pub wrap: bool,
    pub fill: String,
}

pub struct Actor {
    pub id: String,
    pub box_: Option<usize>,
    pub name: String,
    pub description: String,
    pub wrap: bool,
    // The `class` of the participant's properties.
    pub class: Option<Value>,
    pub kind: String,
}

pub struct Message {
    pub from: Option<String>,
    pub to: Option<String>,
    pub message: String,
    pub wrap: bool,
    pub kind: Kind,
    pub central: Central,
}

/// A statement of the source, in the order Mermaid's grammar hands them to its model builder.
pub enum Stmt {
    Autonumber { start: f64, step: f64, visible: bool },
    Participant { actor: String, draw: Option<&'static str>, description: Option<SeqText>, config: Option<String> },
    Create { actor: String, draw: Option<&'static str>, description: Option<SeqText>, config: Option<String> },
    Destroy(String),
    Signal { actor: String, kind: Kind },
    Note { from: String, to: String, placement: Placement, text: SeqText },
    Properties { actor: String, text: SeqText },
    Message { from: String, to: String, style: LineStyle, msg: SeqText, central: Central },
    BoxStart(BoxData),
    BoxEnd,
    Frame { kind: Kind, text: Option<SeqText> },
}

fn fail(message: String) -> PeleError {
    PeleError::semantic(message)
}

fn extract_wrap(raw: &str) -> SeqText {
    let text = js::trim(raw);
    let command = text.strip_prefix(':').unwrap_or(text);
    let (text, wrap) = if let Some(rest) = command.strip_prefix("wrap:") {
        (rest, Some(true))
    } else if let Some(rest) = command.strip_prefix("nowrap:") {
        (rest, Some(false))
    } else {
        (text, None)
    };
    SeqText { text: js::trim(text).to_string(), wrap }
}

pub fn parse_message(raw: &str) -> SeqText {
    extract_wrap(raw)
}

fn has_line_terminator(s: &str) -> bool {
    s.contains(['\r', '\u{2028}', '\u{2029}'])
}

// Splits a box line into a leading color and the rest, as Mermaid's
// /^((?:rgba?|hsla?)\s*\(.*\)|\w*)(.*)$/ does. `.` stops at a line terminator, so a line that
// holds one outside the gap before the parenthesis does not match at all.
fn split_box(s: &str) -> Option<(&str, &str)> {
    if s.starts_with(['r', 'h'])
        && let Some(found) = regex!(format!(r"^(?:rgba?|hsla?)[{}]*\(", js::SPACE)).find(s)
        && let Some(close) = s.rfind(')').filter(|&close| close >= found.end())
    {
        if has_line_terminator(&s[found.end()..]) {
            return None;
        }
        return Some(s.split_at(close + 1));
    }
    if has_line_terminator(s) {
        return None;
    }
    let word = s.find(|c: char| !js::is_word(c)).unwrap_or(s.len());
    Some(s.split_at(word))
}

pub fn parse_box_data(s: &str) -> BoxData {
    let found = split_box(s);
    let mut color = found.map(|m| m.0).filter(|c| !c.is_empty()).map_or("transparent".to_string(), |c| js::trim(c).to_string());
    let mut title = found.map(|m| m.1).filter(|t| !t.is_empty()).map(|t| js::trim(t).to_string());
    if !is_css_color(&color) {
        color = "transparent".into();
        title = Some(js::trim(s).to_string());
    }
    let Some(title) = title else { return BoxData { text: None, color, wrap: None } };
    let SeqText { text, wrap } = extract_wrap(&title);
    BoxData { text: Some(text).filter(|t| !t.is_empty()), color, wrap }
}

#[derive(Default)]
pub struct SeqDb {
    pub actors: Vec<Actor>,
    index: HashMap<String, usize>,
    pub created: HashMap<String, usize>,
    pub destroyed: HashMap<String, usize>,
    pub boxes: Vec<SeqBox>,
    pub messages: Vec<Message>,
    pub title: Option<String>,
    pub acc_title: Option<String>,
    pub acc_descr: Option<String>,
    current_box: Option<usize>,
    last_created: Option<String>,
    last_destroyed: Option<String>,
    wrap_enabled: Option<bool>,
    sequence_wrap: bool,
    active: HashMap<String, usize>,
}

impl SeqDb {
    pub fn new(wrap: Option<bool>, sequence_wrap: bool) -> Self {
        SeqDb { wrap_enabled: wrap, sequence_wrap, ..SeqDb::default() }
    }

    fn auto_wrap(&self) -> bool {
        self.wrap_enabled.unwrap_or(self.sequence_wrap)
    }

    pub fn set_acc_title(&mut self, text: &str) {
        self.acc_title = Some(js::trim_start(text).to_string());
    }

    pub fn set_acc_description(&mut self, text: &str) {
        let mut out = String::with_capacity(text.len());
        let mut rest = text;
        while let Some(at) = rest.find('\n') {
            out += &rest[..=at];
            let after = &rest[at + 1..];
            let skipped = js::trim_start(after);
            rest = if skipped.len() < after.len() { skipped } else { after };
        }
        out += rest;
        self.acc_descr = Some(out);
    }

    fn add_box(&mut self, data: BoxData) {
        let wrap = data.wrap.unwrap_or(self.auto_wrap());
        self.boxes.push(SeqBox { name: data.text, wrap, fill: data.color });
        self.current_box = Some(self.boxes.len() - 1);
    }

    fn box_name(&self, at: usize) -> &str {
        self.boxes[at].name.as_deref().unwrap_or("undefined")
    }

    fn add_actor(&mut self, id: &str, mut description: Option<SeqText>, mut kind: Option<String>, metadata: Option<&str>) -> Result<()> {
        let name = id;
        let mut assigned = self.current_box;
        let mut doc = None;
        if let Some(metadata) = metadata {
            let yaml = if metadata.contains('\n') { text!("{metadata}\n") } else { text!("{{\n{metadata}\n}}") };
            let parsed = parse_yaml(&yaml)
                .map_err(|message| PeleError::syntax(text!("Config of participant \"{id}\" is not valid YAML. {message}")))?;
            if let Value::Object(parsed) = parsed {
                doc = Some(parsed);
            }
        }
        if let Some(doc) = &doc {
            if let Some(t) = doc.get("type").filter(|t| **t != Value::Null) {
                kind = Some(t.string());
            }
            if let Some(alias) = doc.get("alias").filter(|a| a.truthy())
                && description.as_ref().is_none_or(|d| d.text == name)
            {
                description = Some(SeqText { text: alias.string(), wrap: description.and_then(|d| d.wrap) });
            }
        }

        if let Some(&old) = self.index.get(id) {
            let old_box = self.actors[old].box_;
            if let (Some(current), Some(previous)) = (self.current_box, old_box)
                && current != previous
            {
                return Err(fail(text!(
                    "A same participant should only be defined in one Box: {} can't be in '{}' and in '{}' at the same time.",
                    self.actors[old].name,
                    self.box_name(previous),
                    self.box_name(current)
                )));
            }
            assigned = old_box.or(self.current_box);
            self.actors[old].box_ = assigned;
            if name == self.actors[old].name && description.is_none() {
                return Ok(());
            }
        }
        // A participant that is only mentioned in a message has no kind and takes its name as its label.
        let description = match (description, &kind) {
            (Some(d), Some(_)) => d,
            _ => SeqText { text: name.to_string(), wrap: None },
        };
        let actor = Actor {
            id: id.to_string(),
            box_: assigned,
            name: name.to_string(),
            description: description.text,
            wrap: description.wrap.unwrap_or(self.auto_wrap()),
            class: None,
            kind: kind.unwrap_or_else(|| "participant".into()),
        };
        match self.index.get(id) {
            Some(&at) => self.actors[at] = actor,
            None => {
                self.index.insert(id.to_string(), self.actors.len());
                self.actors.push(actor);
            }
        }
        Ok(())
    }

    fn add_signal(&mut self, from: Option<String>, to: Option<String>, message: Option<SeqText>, kind: Kind, central: Central) -> Result<()> {
        // Mermaid recounts every earlier message here. A running count per participant says the same.
        if kind == Kind::ActiveEnd {
            let count = from.as_ref().and_then(|f| self.active.get(f)).copied().unwrap_or(0);
            if count < 1 {
                return Err(fail(text!("Trying to inactivate an inactive participant ({})", from.as_deref().unwrap_or("undefined"))));
            }
            if let Some(f) = &from {
                self.active.insert(f.clone(), count - 1);
            }
        } else if kind == Kind::ActiveStart
            && let Some(f) = from.as_ref().filter(|f| !f.is_empty())
        {
            *self.active.entry(f.clone()).or_insert(0) += 1;
        }
        let wrap = message.as_ref().and_then(|m| m.wrap).unwrap_or(self.auto_wrap());
        self.messages.push(Message { from, to, message: message.map(|m| m.text).unwrap_or_default(), wrap, kind, central });
        Ok(())
    }

    fn add_note(&mut self, from: String, to: String, placement: Placement, message: SeqText) {
        let wrap = message.wrap.unwrap_or(self.auto_wrap());
        self.messages.push(Message {
            from: Some(from),
            to: Some(to),
            message: message.text,
            wrap,
            kind: Kind::Note(placement),
            central: Central::No,
        });
    }

    fn add_properties(&mut self, id: &str, text: &SeqText) {
        let Some(&at) = self.index.get(id) else { return };
        if let Some(Value::Object(parsed)) = parse_json(&text.text)
            && let Some(class) = parsed.get("class")
        {
            self.actors[at].class = Some(class.clone());
        }
    }

    pub fn apply(&mut self, statements: Vec<Stmt>) -> Result<()> {
        for statement in statements {
            self.apply_one(statement)?;
        }
        Ok(())
    }

    fn apply_one(&mut self, statement: Stmt) -> Result<()> {
        match statement {
            Stmt::Autonumber { start, step, visible } => {
                self.messages.push(Message {
                    from: None,
                    to: None,
                    message: String::new(),
                    wrap: false,
                    kind: Kind::Autonumber { start, step, visible },
                    central: Central::No,
                });
            }
            Stmt::Participant { actor, draw, description, config } => {
                self.add_actor(&actor, description, draw.map(String::from), config.as_deref())?;
            }
            Stmt::Create { actor, draw, description, config } => {
                if self.index.contains_key(&actor) {
                    return Err(fail("It is not possible to have actors with the same id, even if one is destroyed before the next is created. Use 'AS' aliases to simulate the behavior".into()));
                }
                self.last_created = Some(actor.clone());
                self.add_actor(&actor, description, draw.map(String::from), config.as_deref())?;
                self.created.insert(actor, self.messages.len());
            }
            Stmt::Destroy(actor) => {
                self.last_destroyed = Some(actor.clone());
                self.destroyed.insert(actor, self.messages.len());
            }
            Stmt::Signal { actor, kind } => self.add_signal(Some(actor), None, None, kind, Central::No)?,
            Stmt::Note { from, to, placement, text } => self.add_note(from, to, placement, text),
            Stmt::Properties { actor, text } => self.add_properties(&actor, &text),
            Stmt::Message { from, to, style, msg, central } => {
                if let Some(created) = self.last_created.take() {
                    if to != created {
                        return Err(fail(text!(
                            "The created participant {created} does not have an associated creating message after its declaration. Please check the sequence diagram."
                        )));
                    }
                } else if let Some(destroyed) = self.last_destroyed.take()
                    && to != destroyed
                    && from != destroyed
                {
                    return Err(fail(text!(
                        "The destroyed participant {destroyed} does not have an associated destroying message after its declaration. Please check the sequence diagram."
                    )));
                }
                self.add_signal(Some(from), Some(to), Some(msg), Kind::Line(style), central)?;
            }
            Stmt::BoxStart(data) => self.add_box(data),
            Stmt::BoxEnd => self.current_box = None,
            Stmt::Frame { kind, text } => self.add_signal(None, None, text, kind, Central::No)?,
        }
        Ok(())
    }
}
