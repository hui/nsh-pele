use super::db::{
    DraftBoundary, DraftClassDef, DraftClasses, DraftElement, DraftEndpoint, DraftJson, DraftLabel, DraftMetadata, DraftNote,
    DraftProperty, DraftRelationship, DraftStyle, Drafts, Kind, Named, Span, Value, resolve_usecase,
};
use super::json::{Json, parse_ordered_json};
use super::lexer::{line_column, location_text, tokenize, usecase_error};
use super::tokens::{ALL, T};
use super::{Arrow, RelationshipType, Shape, Usecase};
use crate::error::{ErrorCode, PeleError, Result};
use crate::js;
use std::sync::OnceLock;

// Mermaid parses use case diagrams with a Chevrotain parser, which decides each choice by looking
// at most three tokens ahead and reports the first token that fits nowhere. This parser makes the
// same decisions from the same lookahead, so it accepts the same text and names the same token in
// its errors. It builds the model directly, where Mermaid builds a syntax tree and then visits it.

const LINE: u8 = 1;
const RELATION: u8 = 2;
const STYLE_PART: u8 = 4;
const FOLLOWS_NAME: u8 = 8;
const BOUNDARY_LINE: u8 = 16;
const CLOSES_LABEL: u8 = 32;
const METADATA_FIRST: u8 = 64;

const ARROWS: &str = "DEPENDENCY_ARROW|GENERALIZATION|FORWARD_SOLID|BACKWARD_SOLID|MARKERLESS_SOLID|FORWARD_CIRCLE|BACKWARD_CIRCLE|FORWARD_CROSS|BACKWARD_CROSS";
const NAMES: &str = "IDENTIFIER|PLAIN_STRING|MARKDOWN_STRING";
const LABELS: &str = "PLAIN_STRING|MARKDOWN_STRING|LABEL_TEXT";
const STATEMENTS: &str =
    "ACC_TITLE_LINE|ACC_DESCR_LINE|ACC_DESCR_BLOCK|DIRECTION|ACTOR|SYSTEM_BOUNDARY|NOTE|JSON_DECLARATION_START|CLASS_DEF|CLASS|STYLE";
const STYLE_PARTS: &str = "WORD|PLAIN_STRING|NUMBER|HASH_COLOR|CSS_IDENTIFIER|CSS_ESCAPED_COMMA|DASH|DOT|PERCENT|CSS_PUNCTUATION|COLON|LPAREN|RPAREN|LBRACKET|RBRACKET|LBRACE|RBRACE|AT|MARKERLESS_SOLID";

const FORBIDDEN: [&str; 5] = ["allowmixing", "newpage", "package", "rectangle", "skinparam"];

fn flags(t: T) -> u8 {
    static FLAGS: OnceLock<Vec<u8>> = OnceLock::new();
    let table = FLAGS.get_or_init(|| {
        let mut table = vec![0u8; ALL.len()];
        let mut flag = |names: &str, bits: u8| {
            for name in names.split('|') {
                for t in T::named(name) {
                    table[t as usize] |= bits;
                }
            }
        };
        flag(&text!("NEWLINE|COMMENT|{STATEMENTS}|{NAMES}"), LINE);
        flag(&text!("IDENTIFIER|{ARROWS}"), RELATION);
        flag(STYLE_PARTS, STYLE_PART);
        flag(&text!("STEREOTYPE_START|CLASS_SEPARATOR|IDENTIFIER|{ARROWS}|NEWLINE|EOF"), FOLLOWS_NAME);
        flag(&text!("NEWLINE|COMMENT|ACTOR|{NAMES}"), BOUNDARY_LINE);
        flag("FORWARD_SOLID|MARKERLESS_SOLID|FORWARD_CIRCLE|FORWARD_CROSS", CLOSES_LABEL);
        flag("NEWLINE|IDENTIFIER|PLAIN_STRING|RBRACE", METADATA_FIRST);
        table
    });
    table[t as usize]
}

struct Item {
    named: Named,
    shape: Option<Shape>,
    metadata: Option<Vec<DraftProperty>>,
    stereotype: Option<String>,
    classes: Vec<String>,
    // Whether this mention says something about the element, and so declares it.
    explicit: bool,
}

struct Tail {
    explicit_id: Option<(String, Span)>,
    kind: RelationshipType,
    arrow: Arrow,
    label: Option<DraftLabel>,
    minlen: i32,
    target: Item,
    span: Span,
}

fn generated_id(label: &str) -> String {
    let mut out = String::with_capacity(label.len());
    for c in label.chars() {
        if js::is_word(c) {
            out.push(c);
        } else {
            out.extend(std::iter::repeat_n('_', c.len_utf16()));
        }
    }
    out
}

fn statement_sequences() -> String {
    let names: Vec<&str> = NAMES.split('|').collect();
    let metadata: Vec<String> = names
        .iter()
        .flat_map(|name| ["NEWLINE", "IDENTIFIER", "PLAIN_STRING", "RBRACE"].map(|next| text!("{name}, METADATA_START, {next}")))
        .collect();
    let follows_list = text!("STEREOTYPE_START|CLASS_SEPARATOR|IDENTIFIER|{ARROWS}|NEWLINE|EOF");
    let follows: Vec<&str> = follows_list.split('|').collect();
    let mut entities = Vec::new();
    for (i, name) in names.iter().enumerate() {
        let nexts: Vec<&str> =
            if i == 0 { ["LPAREN", "LBRACKET"].into_iter().chain(follows.iter().copied()).collect() } else { follows.clone() };
        entities.extend(nexts.iter().map(|next| text!("{name}, {next}")));
    }
    let mut all = vec![STATEMENTS.to_string()];
    all.extend(metadata.iter().cloned());
    all.extend(entities);
    all.extend(metadata);
    all.join("|")
}

struct Parser<'a> {
    src: &'a str,
    types: Vec<T>,
    starts: Vec<usize>,
    ends: Vec<usize>,
    p: usize,
    drafts: Drafts,
    parent: Option<usize>,
    pending_json: Vec<(usize, usize)>,
}

impl<'a> Parser<'a> {
    fn t(&self, k: usize) -> T {
        self.types.get(k).copied().unwrap_or(T::Eof)
    }

    fn cur(&self) -> T {
        self.t(self.p)
    }

    fn start(&self, k: usize) -> usize {
        self.starts.get(k).copied().unwrap_or(self.src.len())
    }

    fn end(&self, k: usize) -> usize {
        self.ends.get(k).copied().unwrap_or(self.src.len())
    }

    fn image(&self, k: usize) -> &'a str {
        &self.src[self.start(k)..self.end(k)]
    }

    fn span(&self, k: usize) -> Span {
        (self.start(k), self.end(k))
    }

    fn fail(&self, detail: &str) -> PeleError {
        let (start, end) = self.span(self.p);
        let message = text!("Error parsing usecase diagram: {detail} at {}", location_text(self.src, start, end));
        usecase_error(message, ErrorCode::Syntax, line_column(self.src, start))
    }

    fn mismatch(&self, name: &str) -> PeleError {
        self.fail(&text!("Expecting token of type --> {name} <-- but found --> '{}' <--", self.image(self.p)))
    }

    fn expect(&mut self, kind: T) -> Result<usize> {
        if self.cur() != kind {
            return Err(self.mismatch(kind.name()));
        }
        self.p += 1;
        Ok(self.p - 1)
    }

    // Chevrotain lists every token sequence that would have been accepted.
    fn no_alternative(&self, expected: &str) -> PeleError {
        let list: Vec<String> = expected.split('|').enumerate().map(|(i, sequence)| text!("  {}. [{sequence}]", i + 1)).collect();
        self.fail(&text!("Expecting: one of these possible Token sequences:\n{}\nbut found: '{}'", list.join("\n"), self.image(self.p)))
    }

    fn line_end(&mut self) -> Result<()> {
        match self.cur() {
            T::Newline => {
                self.p += 1;
                Ok(())
            }
            T::Eof => Ok(()),
            _ => Err(self.no_alternative("NEWLINE|EOF")),
        }
    }

    // The text of a name or string token, without its quotes.
    fn content(&self, k: usize) -> Span {
        let trim = match self.t(k) {
            T::MarkdownString => 2,
            T::PlainString => 1,
            _ => 0,
        };
        (self.start(k) + trim, self.end(k) - trim)
    }

    fn token_label(&self, k: usize) -> DraftLabel {
        let at = self.content(k);
        DraftLabel { text: self.src[at.0..at.1].into(), markdown: self.t(k) == T::MarkdownString }
    }

    // An unquoted label runs to the next delimiter and is taken from the source as written.
    fn label(&mut self) -> Result<DraftLabel> {
        let kind = self.cur();
        if kind == T::PlainString || kind == T::MarkdownString {
            self.p += 1;
            return Ok(self.token_label(self.p - 1));
        }
        if !kind.is_label_text() {
            return Err(self.no_alternative(LABELS));
        }
        let first = self.p;
        while self.cur().is_label_text() {
            self.p += 1;
        }
        let at = (self.start(first), self.end(self.p - 1));
        Ok(DraftLabel { text: self.src[at.0..at.1].into(), markdown: false })
    }

    fn is_key(t: T) -> bool {
        t == T::Identifier || t == T::PlainString
    }

    fn property(&mut self) -> Result<DraftProperty> {
        let key = self.p;
        if !Self::is_key(self.cur()) {
            return Err(self.no_alternative("IDENTIFIER|PLAIN_STRING"));
        }
        self.p += 1;
        self.expect(T::Colon)?;
        let value = self.p;
        let kind = self.cur();
        if !Self::is_key(kind) && kind != T::True && kind != T::False {
            return Err(self.no_alternative("IDENTIFIER|PLAIN_STRING|TRUE|FALSE"));
        }
        self.p += 1;
        let key_span = self.content(key);
        let value_span = self.content(value);
        Ok(DraftProperty {
            key: self.src[key_span.0..key_span.1].into(),
            value: match kind {
                T::True => Value::Bool(true),
                T::False => Value::Bool(false),
                _ => Value::Str(self.src[value_span.0..value_span.1].into()),
            },
            key_span,
        })
    }

    // Whether another property follows. A comma or line breaks before the closing brace do not count,
    // but Chevrotain looks only three tokens ahead, so a comma and two line breaks, or three line
    // breaks, are taken for a separator and the brace after them is then an error.
    fn separator_ahead(&self) -> bool {
        let (a, b, c) = (self.t(self.p), self.t(self.p + 1), self.t(self.p + 2));
        if a == T::Comma {
            return Self::is_key(b) || (b == T::Newline && (c == T::Newline || Self::is_key(c)));
        }
        if a != T::Newline {
            return false;
        }
        b == T::Comma || Self::is_key(b) || (b == T::Newline && (c == T::Newline || c == T::Comma || Self::is_key(c)))
    }

    fn skip_newlines(&mut self) {
        while self.cur() == T::Newline {
            self.p += 1;
        }
    }

    fn metadata(&mut self) -> Result<Vec<DraftProperty>> {
        self.expect(T::MetadataStart)?;
        let mut properties = Vec::new();
        self.skip_newlines();
        if Self::is_key(self.cur()) {
            properties.push(self.property()?);
            while self.separator_ahead() {
                if self.cur() == T::Comma {
                    self.p += 1;
                } else {
                    self.skip_newlines();
                    if self.cur() == T::Comma {
                        self.p += 1;
                    }
                }
                self.skip_newlines();
                properties.push(self.property()?);
            }
            if self.cur() == T::Comma {
                self.p += 1;
            }
            self.skip_newlines();
        }
        self.expect(T::Rbrace)?;
        Ok(properties)
    }

    fn class_suffix(&mut self, classes: &mut Vec<String>) -> Result<()> {
        loop {
            self.p += 1;
            let id = self.expect(T::Identifier)?;
            classes.push(self.image(id).into());
            if self.cur() != T::Comma {
                return Ok(());
            }
        }
    }

    // An id with an optional label in parentheses or brackets, or a string that stands for both.
    fn name(&mut self, brackets: bool) -> Result<(Named, Option<Shape>)> {
        let k = self.p;
        let kind = self.cur();
        let span = self.content(k);
        match kind {
            T::Identifier => {
                self.p += 1;
                let id = self.image(k).to_string();
                let open = self.cur();
                if open == T::Lparen || (brackets && open == T::Lbracket) {
                    self.p += 1;
                    let label = self.label()?;
                    self.expect(if open == T::Lparen { T::Rparen } else { T::Rbracket })?;
                    let shape = if open == T::Lparen { Shape::Ellipse } else { Shape::Rect };
                    return Ok((Named { id, label, span, generated: false }, Some(shape)));
                }
                Ok((Named { id, label: self.token_label(k), span, generated: false }, None))
            }
            T::PlainString | T::MarkdownString => {
                self.p += 1;
                let label = self.token_label(k);
                Ok((Named { id: generated_id(&label.text), label, span, generated: true }, None))
            }
            _ => Err(self.no_alternative(NAMES)),
        }
    }

    fn element(&mut self, actor: bool) -> Result<Item> {
        let (named, shape) = self.name(!actor)?;
        let shape = if actor { None } else { shape };
        let metadata = if self.cur() == T::MetadataStart { Some(self.metadata()?) } else { None };
        let mut stereotype = None;
        if self.cur() == T::StereotypeStart {
            self.p += 1;
            let text = self.expect(T::StereotypeText)?;
            self.expect(T::StereotypeEnd)?;
            stereotype = Some(js::trim(self.image(text)).to_string());
        }
        let mut classes = Vec::new();
        if self.cur() == T::ClassSeparator {
            self.class_suffix(&mut classes)?;
        }
        let explicit = shape.is_some() || metadata.is_some() || stereotype.as_deref().is_some_and(|s| !s.is_empty());
        Ok(Item { named, shape, metadata, stereotype, classes, explicit })
    }

    fn draft(&self, item: Item, kind: Kind) -> DraftElement {
        DraftElement {
            named: item.named,
            kind,
            parent: self.parent,
            shape: item.shape,
            metadata: item.metadata,
            stereotype: item.stereotype,
            classes: item.classes,
        }
    }

    fn endpoint(item: &Item, declares: bool) -> DraftEndpoint {
        DraftEndpoint { named: item.named.clone(), declares, classed: !item.classes.is_empty() }
    }

    // Whether a label and then one of the operators that can close it come next.
    fn labeled_right(&self, closers: u8) -> bool {
        let in_label = |t: T| (T::Usecase..=T::MarkdownString).contains(&t);
        if !in_label(self.cur()) {
            return false;
        }
        let mut k = self.p + 1;
        loop {
            let t = self.t(k);
            if t == T::MarkerlessSolid || flags(t) & closers != 0 {
                return true;
            }
            if !in_label(t) {
                return false;
            }
            k += 1;
        }
    }

    // Each dash beyond the second asks for one more rank between the two ends.
    fn minimum_length(&self, k: usize) -> i32 {
        let dashes = (self.end(k) - self.start(k)) as i32 - if self.t(k) == T::MarkerlessSolid { 0 } else { 1 };
        (dashes - 1).max(1)
    }

    fn relation_tail(&mut self) -> Result<Tail> {
        let first = self.p;
        let mut explicit_id = None;
        if self.cur() == T::Identifier && self.t(self.p + 1) == T::At {
            explicit_id = Some((self.image(self.p).to_string(), self.span(self.p)));
            self.p += 2;
        }
        let mut kind = RelationshipType::Association;
        let mut arrow = Arrow::Solid;
        let mut minlen = 1;
        let mut label = None;
        let k = self.p;
        let token = self.cur();
        self.p += 1;
        let short = |len: usize| self.end(k) - self.start(k) == len;
        match token {
            T::DependencyArrow => {
                self.expect(T::Colon)?;
                if self.cur() != T::Include && self.cur() != T::Extend {
                    return Err(self.no_alternative("INCLUDE|EXTEND"));
                }
                kind = if self.cur() == T::Include { RelationshipType::Include } else { RelationshipType::Extend };
                label = Some(DraftLabel { text: kind.name().into(), markdown: false });
                self.p += 1;
            }
            T::Generalization => kind = RelationshipType::Generalization,
            T::ForwardSolid => minlen = self.minimum_length(k),
            T::BackwardSolid => {
                arrow = Arrow::Back;
                // Only the shortest operator can open a label: `A <-- label -- B`.
                if short(3) && self.labeled_right(0) {
                    label = Some(self.label()?);
                    let close = self.expect(T::MarkerlessSolid)?;
                    minlen = self.minimum_length(close);
                } else {
                    minlen = self.minimum_length(k);
                }
            }
            T::MarkerlessSolid => {
                arrow = Arrow::Line;
                if short(2) && self.labeled_right(CLOSES_LABEL) {
                    label = Some(self.label()?);
                    match self.cur() {
                        T::ForwardSolid => arrow = Arrow::Solid,
                        T::ForwardCircle => arrow = Arrow::Circle,
                        T::ForwardCross => arrow = Arrow::Cross,
                        T::MarkerlessSolid => {}
                        _ => return Err(self.no_alternative("FORWARD_SOLID|MARKERLESS_SOLID|FORWARD_CIRCLE|FORWARD_CROSS")),
                    }
                    if arrow == Arrow::Solid || arrow == Arrow::Line {
                        minlen = self.minimum_length(self.p);
                    }
                    self.p += 1;
                } else {
                    minlen = self.minimum_length(k);
                }
            }
            T::ForwardCircle => arrow = Arrow::Circle,
            T::ForwardCross => arrow = Arrow::Cross,
            T::BackwardCircle | T::BackwardCross => {
                arrow = if token == T::BackwardCircle { Arrow::CircleReversed } else { Arrow::CrossReversed };
                if self.labeled_right(0) {
                    label = Some(self.label()?);
                    self.expect(T::MarkerlessSolid)?;
                }
            }
            _ => {
                self.p -= 1;
                return Err(self.no_alternative(ARROWS));
            }
        }
        let target = self.element(false)?;
        let span = (self.start(first), self.end(self.p - 1));
        Ok(Tail { explicit_id, kind, arrow, label, minlen, target, span })
    }

    fn relationship(&mut self, source: &Item, declaration: bool, tail: Tail) {
        let target = tail.target;
        let target_end = Self::endpoint(&target, target.explicit);
        if target.explicit {
            let draft = self.draft(target, Kind::Usecase);
            self.drafts.elements.push(draft);
        }
        self.drafts.relationships.push(DraftRelationship {
            source: Self::endpoint(source, declaration),
            target: target_end,
            span: tail.span,
            id: tail.explicit_id,
            kind: tail.kind,
            arrow: tail.arrow,
            label: tail.label,
            minlen: tail.minlen,
        });
    }

    // `actor A, B` declares several actors; at the top level `actor A --> B` declares one and relates it.
    fn actors(&mut self, top: bool) -> Result<()> {
        self.p += 1;
        let mut items = vec![self.element(true)?];
        let mut tail = None;
        if self.cur() == T::Comma {
            while self.cur() == T::Comma {
                self.p += 1;
                items.push(self.element(true)?);
            }
        } else if top && flags(self.cur()) & RELATION != 0 {
            tail = Some(self.relation_tail()?);
        }
        self.line_end()?;
        let source = Item {
            named: items[0].named.clone(),
            shape: None,
            metadata: None,
            stereotype: None,
            classes: items[0].classes.clone(),
            explicit: false,
        };
        for item in items {
            let draft = self.draft(item, Kind::Actor);
            self.drafts.elements.push(draft);
        }
        if let Some(tail) = tail {
            self.relationship(&source, true, tail);
        }
        Ok(())
    }

    fn entity(&mut self, top: bool) -> Result<()> {
        let mut source = self.element(false)?;
        let tail = if top && flags(self.cur()) & RELATION != 0 { Some(self.relation_tail()?) } else { None };
        self.line_end()?;
        if tail.is_none() {
            source.explicit = true;
            source.shape.get_or_insert(Shape::Ellipse);
        }
        let declares = source.explicit;
        let end = Item {
            named: source.named.clone(),
            shape: None,
            metadata: None,
            stereotype: None,
            classes: source.classes.clone(),
            explicit: declares,
        };
        if source.explicit {
            let draft = self.draft(source, Kind::Usecase);
            self.drafts.elements.push(draft);
        }
        if let Some(tail) = tail {
            self.relationship(&end, declares, tail);
        }
        Ok(())
    }

    fn boundary(&mut self) -> Result<()> {
        self.p += 1;
        let (named, _) = self.name(true)?;
        let inline = if self.cur() == T::MetadataStart { Some(self.metadata()?) } else { None };
        let mut classes = Vec::new();
        if self.cur() == T::ClassSeparator {
            self.class_suffix(&mut classes)?;
        }
        self.line_end()?;
        let (id, span) = (named.id.clone(), named.span);
        self.drafts.boundaries.push(DraftBoundary { named, classes });
        self.parent = Some(self.drafts.boundaries.len() - 1);
        while flags(self.cur()) & BOUNDARY_LINE != 0 {
            self.line(false)?;
        }
        self.parent = None;
        self.expect(T::End)?;
        self.line_end()?;
        if let Some(properties) = inline {
            self.drafts.metadata.push(DraftMetadata { target: id, span, properties });
        }
        Ok(())
    }

    fn style(&mut self) -> Result<String> {
        let first = self.p;
        let kind = self.cur();
        if kind.is_word() || kind == T::CssIdentifier {
            self.p += 1;
        } else if kind == T::MarkerlessSolid {
            self.p += 1;
            if !self.cur().is_word() {
                return Err(self.mismatch("WORD"));
            }
            self.p += 1;
        } else {
            return Err(self.no_alternative("WORD|CSS_IDENTIFIER|MARKERLESS_SOLID"));
        }
        self.expect(T::Colon)?;
        if flags(self.cur()) & STYLE_PART == 0 {
            return Err(self.fail(&text!(
                "Expecting: expecting at least one iteration which starts with one of these possible Token sequences::\n  <[{}]>\nbut found: '{}'",
                STYLE_PARTS.replace('|', "] ,["),
                self.image(self.p)
            )));
        }
        while flags(self.cur()) & STYLE_PART != 0 {
            self.p += 1;
        }
        // The value is taken from the source, so the spaces inside `1px solid red` survive.
        Ok(self.src[self.start(first)..self.end(self.p - 1)].replace("\\,", ","))
    }

    fn styles(&mut self) -> Result<Vec<String>> {
        let mut out = vec![self.style()?];
        while self.cur() == T::Comma {
            self.p += 1;
            out.push(self.style()?);
        }
        Ok(out)
    }

    fn identifiers(&mut self) -> Result<Vec<usize>> {
        let mut out = vec![self.expect(T::Identifier)?];
        while self.cur() == T::Comma {
            self.p += 1;
            out.push(self.expect(T::Identifier)?);
        }
        Ok(out)
    }

    fn top_statement(&mut self) -> Result<()> {
        let k = self.p;
        let kind = self.cur();
        match kind {
            T::AccTitleLine | T::AccDescrLine | T::AccDescrBlock => {
                self.p += 1;
                let text = self.image(k);
                if kind == T::AccDescrBlock {
                    let from = text.find('{').map_or(0, |at| at + 1);
                    let to = text.rfind('}').unwrap_or(text.len()).max(from);
                    self.drafts.acc_description = js::trim(&text[from..to]).into();
                } else {
                    let value = js::trim(&text[text.find(':').map_or(0, |at| at + 1)..]).to_string();
                    if kind == T::AccDescrLine {
                        self.drafts.acc_description = value;
                    } else {
                        self.drafts.acc_title = value;
                    }
                }
            }
            T::Direction => {
                self.p += 1;
                let value = self.cur();
                if !(T::Td..=T::Rl).contains(&value) {
                    return Err(self.no_alternative("TD|TB|BT|LR|RL"));
                }
                self.drafts.direction = Some(if value == T::Td { "TB".into() } else { self.image(self.p).into() });
                self.p += 1;
            }
            T::Actor => return self.actors(true),
            T::SystemBoundary => return self.boundary(),
            T::Note => {
                self.p += 1;
                self.expect(T::For)?;
                let target = self.expect(T::Identifier)?;
                let label = self.label()?;
                self.drafts.notes.push(DraftNote { target: self.image(target).into(), span: self.span(target), label });
            }
            T::JsonDeclarationStart => {
                self.p += 1;
                let literal = self.expect(T::JsonObjectLiteral)?;
                let mut classes = Vec::new();
                if self.cur() == T::ClassSeparator {
                    self.class_suffix(&mut classes)?;
                }
                let b = self.src.as_bytes();
                let mut from = self.start(k) + 4;
                while matches!(b.get(from), Some(b' ' | b'\t')) {
                    from += 1;
                }
                let mut to = from;
                while b.get(to).is_some_and(|&c| js::is_word(c as char)) {
                    to += 1;
                }
                self.pending_json.push((self.drafts.jsons.len(), literal));
                self.drafts.jsons.push(DraftJson { id: self.src[from..to].into(), value: Json::Null, span: (from, to), classes });
            }
            T::ClassDef => {
                self.p += 1;
                let ids = self.identifiers()?;
                let styles = self.styles()?;
                self.drafts.class_defs.push(DraftClassDef { ids: ids.iter().map(|&id| self.image(id).into()).collect(), styles });
            }
            T::Class => {
                self.p += 1;
                let targets = self.identifiers()?;
                let classes = self.identifiers()?;
                self.drafts.classes.push(DraftClasses {
                    targets: targets.iter().map(|&id| (self.image(id).into(), self.span(id))).collect(),
                    classes: classes.iter().map(|&id| self.image(id).into()).collect(),
                });
            }
            T::Style => {
                self.p += 1;
                let target = self.expect(T::Identifier)?;
                let styles = self.styles()?;
                self.drafts.styles.push(DraftStyle { target: self.image(target).into(), span: self.span(target), styles });
            }
            _ => {
                let next = self.t(self.p + 1);
                if next == T::MetadataStart {
                    if flags(self.t(self.p + 2)) & METADATA_FIRST == 0 {
                        return Err(self.no_alternative(&statement_sequences()));
                    }
                    self.p += 1;
                    let span = self.content(k);
                    let target = if kind == T::Identifier { self.image(k).to_string() } else { generated_id(&self.src[span.0..span.1]) };
                    let properties = self.metadata()?;
                    self.drafts.metadata.push(DraftMetadata { target, span, properties });
                } else {
                    let follows = flags(next) & FOLLOWS_NAME != 0 || (kind == T::Identifier && (next == T::Lparen || next == T::Lbracket));
                    // Mermaid turns away the PlantUML statements people are most likely to try.
                    if !follows || (kind == T::Identifier && FORBIDDEN.contains(&self.image(k).to_lowercase().as_str())) {
                        return Err(self.no_alternative(&statement_sequences()));
                    }
                    return self.entity(true);
                }
            }
        }
        self.line_end()
    }

    fn line(&mut self, top: bool) -> Result<()> {
        match self.cur() {
            T::Newline => {
                self.p += 1;
                Ok(())
            }
            T::Comment => {
                self.p += 1;
                self.line_end()
            }
            _ if top => self.top_statement(),
            T::Actor => self.actors(false),
            _ => self.entity(false),
        }
    }
}

pub fn parse_usecase(source: &str, title: Option<String>) -> Result<Usecase> {
    let tokens = tokenize(source)?;
    let mut p = Parser {
        src: source,
        types: tokens.types,
        starts: tokens.starts,
        ends: tokens.ends,
        p: 0,
        drafts: Drafts::default(),
        parent: None,
        pending_json: Vec::new(),
    };
    p.expect(T::Usecase)?;
    p.line_end()?;
    while flags(p.cur()) & LINE != 0 {
        p.line(true)?;
    }
    if p.cur() != T::Eof {
        return Err(p.fail(&text!("Redundant input, expecting EOF but found: {}", p.image(p.p))));
    }
    // The whole text has to be well formed before the JSON in it is looked at, as in Mermaid.
    for &(json, literal) in &p.pending_json {
        let start = p.start(literal);
        p.drafts.jsons[json].value = parse_ordered_json(p.image(literal), || line_column(source, start))?;
    }
    resolve_usecase(source, p.drafts, title)
}
