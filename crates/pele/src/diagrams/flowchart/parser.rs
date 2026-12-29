use super::Dialect;
use super::db::{FlowDb, FlowText, Link};
use super::lexer::{Token, tokenize};
use super::tokens::T;
use crate::error::{Edit, Result, input_offset, lexical_error, locate, syntax_error};
use crate::js;
use std::mem;

fn is_id(t: T) -> bool {
    matches!(
        t,
        T::Num | T::NodeString | T::Down | T::Minus | T::Default | T::Comma | T::Colon | T::Amp | T::Brkt | T::Mult | T::UnicodeText
    )
}

fn is_alphanumeric(t: T) -> bool {
    (is_id(t) && t != T::Default) || t == T::Dir
}

fn is_untagged(t: T) -> bool {
    matches!(
        t,
        T::Num | T::NodeString | T::Space | T::Minus | T::Amp | T::UnicodeText | T::Colon | T::Mult | T::Brkt | T::Style
            | T::LinkStyle | T::ClassDef | T::Class | T::Click | T::Graph | T::Dir | T::Subgraph | T::EndWord | T::Down | T::Up
            | T::StartLink | T::Flow | T::Connector | T::Global
    )
}

fn is_style(t: T) -> bool {
    matches!(t, T::Num | T::NodeString | T::Colon | T::Space | T::Brkt | T::Style)
}

fn is_text(t: T) -> bool {
    matches!(t, T::Text | T::TagStart | T::TagEnd | T::UnicodeText)
}

fn is_separator(t: T) -> bool {
    matches!(t, T::Newline | T::Semi | T::Eof | T::Comment)
}

fn is_edge_text(t: T) -> bool {
    matches!(t, T::EdgeText | T::UnicodeText)
}

const TEXT_TOKENS: &str = "'UNICODE_TEXT', 'TEXT', 'TAGSTART'";
const STATEMENT_START: &str = "'SEMI', 'NEWLINE', 'SPACE', 'EOF', 'subgraph', 'acc_title', 'acc_descr', 'acc_descr_multiline_value', 'STYLE', 'LINKSTYLE', 'CLASSDEF', 'CLASS', 'CLICK', 'NODE_STRING'";
const AGENT_STATEMENT_START: &str = "'COMMENT', 'SEMI', 'NEWLINE', 'SPACE', 'EOF', 'flow', 'global', 'connector', 'acc_title', 'acc_descr', 'acc_descr_multiline_value', 'STYLE', 'LINKSTYLE', 'CLASSDEF', 'CLASS', 'CLICK', 'NODE_STRING'";

/// Metadata in `@{ … }`, and where it starts.
struct Data {
    yaml: String,
    start: usize,
}

/// An open subgraph, and what it lists.
#[derive(Default)]
struct Frame {
    id: Option<FlowText>,
    /// A title of its own, when it has one besides the id.
    title: Option<FlowText>,
    nodes: Vec<String>,
    dir: Option<&'static str>,
    data: Option<Data>,
    /// Whether this is a `global` block, which lists nodes that no flow holds.
    global: bool,
}

struct Parser<'a> {
    source: &'a str,
    // The text the tokens are from.
    src: &'a str,
    // What was left out of the source before it was read.
    edits: Vec<Edit>,
    tokens: Vec<Token<'a>>,
    i: usize,
    db: &'a mut FlowDb,
}

// Mermaid trims whitespace between a closing brace and the end of its line before parsing, and
// in a flowchart empty lines after it as well.
fn trim_after_braces(source: &str, dialect: Dialect) -> (String, Vec<Edit>) {
    let mut out = String::with_capacity(source.len());
    let mut edits = Vec::new();
    let mut done = 0;
    while let Some(brace) = js::index_of(source, "}", done) {
        let after = brace + 1;
        let blanks = &source[after..source.len() - js::trim_start(&source[after..]).len()];
        out += &source[done..after];
        done = after;
        let line_end = if dialect == Dialect::Agentflow { blanks.find('\n') } else { blanks.rfind('\n') };
        if let Some(line_end) = line_end {
            done = after + line_end + 1;
            out.push('\n');
            edits.push(Edit { from: brace, to: done, len: 2 });
        }
    }
    out += &source[done..];
    (out, edits)
}

pub fn parse_flowchart(source: &str, db: &mut FlowDb) -> Result<()> {
    let (src, edits) = trim_after_braces(source, db.dialect);
    let mut p = Parser { source, src: &src, edits, tokens: tokenize(&src, db.dialect), i: 0, db };
    while matches!(p.kind(), T::Space | T::Newline | T::Comment) {
        p.i += 1;
    }
    p.expect(T::Graph, p.pick("'SPACE', 'NEWLINE'", "'SPACE', 'NEWLINE', 'COMMENT'"))?;
    if p.eat(T::NoDir) {
        p.db.set_direction("TB");
    } else {
        let dir = p.expect(T::Dir, "'NODIR'")?;
        if p.kind() == T::Space {
            p.skip_spaces();
            if p.kind() != T::Newline {
                return p.fail("'NEWLINE', 'SPACE'");
            }
        } else if !matches!(p.kind(), T::Semi | T::Newline | T::Comment) {
            return p.fail(p.pick("'SEMI', 'NEWLINE', 'SPACE'", "'COMMENT', 'SEMI', 'NEWLINE', 'SPACE'"));
        }
        p.i += 1;
        p.db.set_direction(&dir);
    }
    p.document()?;
    if p.kind() == T::End { Ok(()) } else { p.fail(p.statement_start()) }
}

impl Parser<'_> {
    fn pick(&self, flowchart: &'static str, agentflow: &'static str) -> &'static str {
        if self.db.dialect == Dialect::Agentflow { agentflow } else { flowchart }
    }

    fn separators(&self) -> &'static str {
        self.pick("'SEMI', 'NEWLINE', 'EOF'", "'COMMENT', 'SEMI', 'NEWLINE', 'EOF'")
    }

    fn statement_start(&self) -> &'static str {
        self.pick(STATEMENT_START, AGENT_STATEMENT_START)
    }

    fn kind(&self) -> T {
        self.tokens[self.i].kind
    }

    // The text of the token here, which is read once.
    fn take(&mut self) -> String {
        self.i += 1;
        mem::take(&mut self.tokens[self.i - 1].text).into_owned()
    }

    fn eat(&mut self, kind: T) -> bool {
        let found = self.kind() == kind;
        self.i += usize::from(found);
        found
    }

    fn fail<R>(&self, expected: &str) -> Result<R> {
        let token = &self.tokens[self.i];
        let mut start = token.start;
        if self.db.dialect == Dialect::Agentflow && matches!(token.kind, T::Eof | T::End) {
            // Comments are tokens here, so trailing ones are skipped.
            let before = &self.tokens[..self.i];
            let last = before.iter().rposition(|token| !matches!(token.kind, T::Comment | T::Newline | T::Space | T::Eof));
            start = js::trim_end(&self.src[..self.tokens[last.map_or(0, |last| last + 1)].start]).len();
        }
        let at = input_offset(std::slice::from_ref(&self.edits), start);
        Err(if token.kind == T::Error {
            lexical_error(self.source, at)
        } else {
            syntax_error(self.source, at, &text!("Expecting {expected}, got '{}'", token.kind.name()))
        })
    }

    // `also` names what else could stand here.
    fn expect(&mut self, kind: T, also: &str) -> Result<String> {
        if self.kind() == kind {
            return Ok(self.take());
        }
        self.fail(&text!("'{}'{}{also}", kind.name(), if also.is_empty() { "" } else { ", " }))
    }

    fn space(&mut self) -> Result<()> {
        self.expect(T::Space, "").map(drop)
    }

    fn skip_spaces(&mut self) {
        while self.eat(T::Space) {}
    }

    fn separator(&mut self) -> Result<()> {
        if !is_separator(self.kind()) {
            return self.fail(self.separators());
        }
        self.i += 1;
        Ok(())
    }

    // The token here and all after it that `joins`.
    fn joined(&mut self, joins: fn(T) -> bool) -> String {
        let mut text = self.take();
        while joins(self.kind()) {
            text += &self.take();
        }
        text
    }

    fn id(&mut self) -> Result<String> {
        if is_id(self.kind()) { Ok(self.joined(is_id)) } else { self.fail("'NODE_STRING'") }
    }

    fn alphanumeric(&mut self) -> Result<String> {
        if is_alphanumeric(self.kind()) { Ok(self.joined(is_alphanumeric)) } else { self.fail("'NODE_STRING'") }
    }

    fn label(&mut self, joins: fn(T) -> bool, expected: &str) -> Result<FlowText> {
        let kind = self.kind();
        if !joins(kind) && !matches!(kind, T::Str | T::MdStr) {
            return self.fail(expected);
        }
        Ok(FlowText { text: self.joined(joins), markdown: kind == T::MdStr })
    }

    fn text(&mut self) -> Result<FlowText> {
        self.label(is_text, "'UNICODE_TEXT', 'TEXT', 'TAGSTART', 'TAGEND', 'STR', 'MD_STR'")
    }

    // A label and what closes it.
    fn closed_text(&mut self, close: T) -> Result<FlowText> {
        let text = self.text()?;
        self.expect(close, TEXT_TOKENS)?;
        Ok(text)
    }

    fn vertex(&mut self) -> Result<String> {
        let id = self.id()?;
        let opener = self.kind();
        let closed = match opener {
            T::Sqs => Some(("square", T::Sqe)),
            T::DoubleCircleStart => Some(("doublecircle", T::DoubleCircleEnd)),
            T::EllipseStart => Some(("ellipse", T::EllipseEnd)),
            T::StadiumStart => Some(("stadium", T::StadiumEnd)),
            T::SubroutineStart => Some(("subroutine", T::SubroutineEnd)),
            T::CylinderStart => Some(("cylinder", T::CylinderEnd)),
            T::TagEnd => Some(("odd", T::Sqe)),
            _ => None,
        };
        let (label, shape) = if let Some((shape, close)) = closed {
            self.i += 1;
            (self.closed_text(close)?, shape)
        } else {
            match opener {
                T::Ps | T::DiamondStart => {
                    let (close, one, two) =
                        if opener == T::Ps { (T::Pe, "round", "circle") } else { (T::DiamondStop, "diamond", "hexagon") };
                    self.i += 1;
                    let double = self.eat(opener);
                    let label = self.closed_text(close)?;
                    if double {
                        self.expect(close, "")?;
                    }
                    (label, if double { two } else { one })
                }
                T::VertexWithPropsStart => {
                    self.i += 1;
                    self.expect(T::NodeString, "")?;
                    self.expect(T::Colon, "")?;
                    self.expect(T::NodeString, "")?;
                    self.expect(T::Pipe, "")?;
                    (self.closed_text(T::Sqe)?, "rect")
                }
                T::TrapStart | T::InvTrapStart => {
                    let (same, leaning, trapezoid, lean) = if opener == T::TrapStart {
                        (T::TrapEnd, T::InvTrapEnd, "trapezoid", "lean_right")
                    } else {
                        (T::InvTrapEnd, T::TrapEnd, "inv_trapezoid", "lean_left")
                    };
                    self.i += 1;
                    let label = self.text()?;
                    let leans = self.eat(leaning);
                    if !leans {
                        self.expect(same, TEXT_TOKENS)?;
                    }
                    (label, if leans { lean } else { trapezoid })
                }
                _ => {
                    self.db.add_vertex(&id, None, Vec::new());
                    return Ok(id);
                }
            }
        };
        self.db.add_vertex(&id, Some((label, shape)), Vec::new());
        Ok(id)
    }

    fn styled_vertex(&mut self) -> Result<String> {
        let id = self.vertex()?;
        if self.eat(T::StyleSeparator) {
            let class = self.id()?;
            self.db.set_class(&id, &class);
        }
        Ok(id)
    }

    fn data(&mut self) -> Option<Data> {
        let start = self.tokens[self.i].start;
        (self.kind() == T::ShapeData).then(|| Data { yaml: self.joined(|t| t == T::ShapeData), start })
    }

    fn attach(&mut self, id: &str, data: Option<Data>) -> Result<()> {
        let Some(Data { yaml, start }) = data else { return Ok(()) };
        if self.db.dialect == Dialect::Flowchart {
            return self.db.add_data(id, &yaml);
        }
        self.db.add_agent_data(id, &yaml, || locate(self.source, input_offset(std::slice::from_ref(&self.edits), start)))
    }

    fn node(&mut self) -> Result<Vec<String>> {
        let mut ids = vec![self.styled_vertex()?];
        loop {
            let data = self.data();
            let last = ids[ids.len() - 1].clone();
            if self.kind() != T::Space {
                self.attach(&last, data)?;
                return Ok(ids);
            }
            self.skip_spaces();
            if self.kind() != T::Amp {
                return if data.is_some() { self.fail("'AMP'") } else { Ok(ids) };
            }
            self.i += 1;
            if self.kind() != T::Space {
                return self.fail("'SPACE'");
            }
            self.skip_spaces();
            let next = self.styled_vertex()?;
            self.attach(&last, data)?;
            ids.push(next);
        }
    }

    fn link(&mut self) -> Result<Link> {
        let id = (self.kind() == T::LinkId).then(|| self.take().replacen('@', "", 1));
        match self.kind() {
            T::Link => {
                let mut link = Link { id, ..Link::read(&self.take(), None) };
                if self.eat(T::Pipe) {
                    link.text = Some(self.closed_text(T::Pipe)?);
                    self.eat(T::Space);
                }
                Ok(link)
            }
            T::StartLink => {
                let start = self.take();
                let text = self.label(is_edge_text, "'EDGE_TEXT', 'STR', 'MD_STR'")?;
                let end = self.expect(T::Link, "'EDGE_TEXT'")?;
                Ok(Link { id, text: Some(text), ..Link::read(&end, Some(&start)) })
            }
            _ => self.fail("'LINK', 'START_LINK'"),
        }
    }

    // Returns the nodes of the statement, the last ones first.
    fn vertex_statement(&mut self) -> Result<Vec<String>> {
        let mut from = self.node()?;
        let mut groups = Vec::new();
        while matches!(self.kind(), T::Link | T::StartLink | T::LinkId) {
            let link = self.link()?;
            let to = self.node()?;
            self.db.add_link(&from, &to, &link)?;
            groups.push(mem::replace(&mut from, to));
        }
        groups.push(from);
        Ok(groups.into_iter().rev().flatten().collect())
    }

    fn styles(&mut self) -> Result<Vec<String>> {
        let mut out = Vec::new();
        loop {
            if !is_style(self.kind()) {
                return self.fail("'NODE_STRING', 'NUM', 'COLON', 'BRKT'");
            }
            out.push(self.joined(is_style));
            if !self.eat(T::Comma) {
                return Ok(out);
            }
        }
    }

    fn link_style(&mut self) -> Result<()> {
        self.i += 1;
        self.space()?;
        // No positions stand for the links that have no style of their own.
        let mut positions = Vec::new();
        if !self.eat(T::Default) {
            positions.push(self.expect(T::Num, "'DEFAULT'")?);
            while self.eat(T::Comma) {
                positions.push(self.expect(T::Num, "")?);
            }
        }
        self.space()?;
        if self.kind() != T::Interpolate {
            let styles = self.styles()?;
            return self.db.style_links(&positions, styles);
        }
        self.i += 1;
        self.space()?;
        let curve = self.alphanumeric()?;
        let styles = if self.eat(T::Space) { Some(self.styles()?) } else { None };
        self.db.curve_links(&positions, &curve)?;
        styles.map_or(Ok(()), |styles| self.db.style_links(&positions, styles))
    }

    fn link_tail(&mut self, id: &str, url: &str) -> Result<()> {
        let mut target = None;
        let mut tooltip = None;
        if self.eat(T::Space) {
            if self.kind() != T::LinkTarget {
                tooltip = Some(self.expect(T::Str, "'LINK_TARGET'")?);
            }
            if tooltip.is_none() || self.eat(T::Space) {
                target = Some(self.expect(T::LinkTarget, "")?);
            }
        }
        self.db.set_link(id, url, target);
        if let Some(tooltip) = tooltip {
            self.db.set_tooltip(id, &tooltip);
        }
        Ok(())
    }

    // Callbacks are never executed; the node is only marked clickable, as in Mermaid's strict mode.
    fn click(&mut self) -> Result<()> {
        let id = self.take();
        match self.kind() {
            T::Href => {
                self.i += 1;
                let url = self.expect(T::Str, "")?;
                return self.link_tail(&id, &url);
            }
            T::Str => {
                let url = self.take();
                return self.link_tail(&id, &url);
            }
            T::CallbackName => {
                self.i += 1;
                self.eat(T::CallbackArgs);
            }
            _ => _ = self.alphanumeric()?,
        }
        let tooltip = if self.eat(T::Space) { Some(self.expect(T::Str, "")?) } else { None };
        self.db.set_class(&id, "clickable");
        if let Some(tooltip) = tooltip {
            self.db.set_tooltip(&id, &tooltip);
        }
        Ok(())
    }

    fn subgraph(&mut self) -> Result<Frame> {
        self.i += 1;
        if is_separator(self.kind()) {
            self.i += 1;
            return Ok(Frame::default());
        }
        self.header()
    }

    // An id, a title in brackets, and in an agentflow metadata, through the end of the line.
    fn header(&mut self) -> Result<Frame> {
        self.expect(T::Space, self.separators())?;
        let id = self.label(is_untagged, "'NODE_STRING', 'STR', 'MD_STR'")?;
        let title = if self.eat(T::Sqs) { Some(self.closed_text(T::Sqe)?) } else { None };
        let data = if self.db.dialect == Dialect::Agentflow { self.data() } else { None };
        if !is_separator(self.kind()) {
            return self.fail(&text!("{}, {}", self.separators(), self.pick("'SQS'", "'SHAPE_DATA'")));
        }
        self.i += 1;
        Ok(Frame { id: Some(id), title, data, ..Frame::default() })
    }

    // Reads one statement, and adds what it names to the subgraph it is in.
    fn statement(&mut self, frame: Option<&mut Frame>) -> Result<()> {
        let kind = self.kind();
        let named = match kind {
            T::Style => {
                self.i += 1;
                self.space()?;
                let id = self.id()?;
                self.space()?;
                let styles = self.styles()?;
                self.db.add_vertex(&id, None, styles);
                return self.separator();
            }
            T::LinkStyle => {
                self.link_style()?;
                return self.separator();
            }
            T::ClassDef => {
                self.i += 1;
                self.space()?;
                let ids = self.id()?;
                self.space()?;
                let styles = self.styles()?;
                self.db.add_class(&ids, &styles);
                return self.separator();
            }
            T::Class => {
                self.i += 1;
                self.space()?;
                let ids = self.id()?;
                self.space()?;
                let class = self.id()?;
                self.db.set_class(&ids, &class);
                return self.separator();
            }
            T::Click => {
                self.click()?;
                return self.separator();
            }
            T::DirectionTb | T::DirectionBt | T::DirectionRl | T::DirectionLr | T::DirectionTd => {
                self.i += 1;
                if let Some(frame) = frame {
                    frame.dir = Some(match kind {
                        T::DirectionBt => "BT",
                        T::DirectionRl => "RL",
                        T::DirectionLr => "LR",
                        _ => "TB",
                    });
                }
                return Ok(());
            }
            T::Connector => {
                self.i += 1;
                let Frame { id, title, data, .. } = self.header()?;
                let id = self.db.add_connector(&id.unwrap_or_default(), title.as_ref());
                self.attach(&id, data)?;
                vec![id]
            }
            // Mermaid takes the text of these for the name of a node in the subgraph.
            T::AccTitle => {
                self.i += 1;
                let value = js::trim(&self.expect(T::AccTitleValue, "")?).to_string();
                self.db.accessible.title = Some(value.clone());
                vec![value]
            }
            T::AccDescr => {
                self.i += 1;
                let value = self.expect(T::AccDescrValue, "")?;
                vec![self.db.describe(&value)]
            }
            T::AccDescrMultilineValue => {
                let value = self.take();
                vec![self.db.describe(&value)]
            }
            _ if is_id(kind) => {
                let nodes = self.vertex_statement()?;
                self.separator()?;
                nodes
            }
            _ => return self.fail(self.statement_start()),
        };
        if let Some(frame) = frame {
            frame.nodes.extend(named);
        }
        Ok(())
    }

    // Subgraphs nest without recursion.
    fn document(&mut self) -> Result<()> {
        let mut open: Vec<Frame> = Vec::new();
        loop {
            match self.kind() {
                T::End => break,
                T::EndWord => {
                    let Some(frame) = open.pop() else { break };
                    self.i += 1;
                    if frame.global {
                        self.db.add_globals(&frame.nodes);
                        continue;
                    }
                    let id = if self.db.dialect == Dialect::Agentflow {
                        let id = self.db.add_flow(frame.id, frame.title, frame.nodes, frame.dir);
                        self.attach(&id, frame.data)?;
                        id
                    } else {
                        self.db.add_subgraph(frame.id, frame.title, frame.nodes, frame.dir)
                    };
                    if let Some(parent) = open.last_mut() {
                        parent.nodes.push(id);
                    }
                }
                T::Semi | T::Newline | T::Space | T::Eof => {
                    // A line break with nothing but blanks around it names no node, but `;` does.
                    let text = self.take();
                    if let Some(frame) = open.last_mut() {
                        frame.nodes.push(text);
                    }
                }
                T::Comment => self.i += 1,
                T::Global => {
                    self.i += 1;
                    self.separator()?;
                    open.push(Frame { global: true, ..Frame::default() });
                }
                T::Subgraph | T::Flow => {
                    let frame = self.subgraph()?;
                    open.push(frame);
                }
                _ => self.statement(open.last_mut())?,
            }
        }
        if open.is_empty() { Ok(()) } else { self.fail("'end'") }
    }
}
