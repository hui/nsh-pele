use crate::diagrams::common::generics::parse_generic_types;
use crate::js;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Method,
    Attribute,
}

#[derive(Debug, Clone)]
pub struct ClassMember {
    pub id: String,
    pub kind: Kind,
    /// One of `#+~-`, or none.
    pub visibility: Option<char>,
    /// `$` or `*`, or none.
    pub classifier: Option<char>,
    pub parameters: String,
    pub return_type: String,
}

fn visibility(c: Option<char>) -> Option<char> {
    c.filter(|c| matches!(c, '#' | '+' | '~' | '-'))
}

fn classifier(c: Option<char>) -> Option<char> {
    c.filter(|c| matches!(c, '$' | '*'))
}

impl ClassMember {
    pub fn new(input: &str, kind: Kind) -> Self {
        let mut member = ClassMember {
            id: String::new(),
            kind,
            visibility: None,
            classifier: None,
            parameters: String::new(),
            return_type: String::new(),
        };
        // Mermaid throws a TypeError for a method with no opening parenthesis, such as `run)`.
        // It is kept here as an attribute, so it is shown as written.
        if kind != Kind::Method || !member.parse_method(input) {
            member.parse_attribute(input);
        }
        member.id = if member.id.starts_with(' ') { text!(" {}", js::trim(&member.id)) } else { js::trim(&member.id).into() };
        member
    }

    // The same split as Mermaid's /([#+~-])?(.+)\((.*)\)([\s$*])?(.*)([$*])?/, found in one pass:
    // the first line with an opening parenthesis after its first character and a closing one later.
    fn parse_method(&mut self, input: &str) -> bool {
        let b = input.as_bytes();
        let n = input.len();
        let line_end = |from: usize| input[from..].find(js::is_line_end).map_or(n, |at| from + at);
        let mut start = 0;
        while start < n {
            let end = line_end(start);
            let last = |c: u8, to: usize| {
                b.get(start + 1..to).and_then(|line| line.iter().rposition(|&x| x == c)).map_or(start, |at| start + 1 + at)
            };
            let close = last(b')', end);
            let open = last(b'(', close);
            if open > start {
                let first = js::char_at(input, start);
                let visible = visibility(first).is_some() && open > start + 1;
                if visible {
                    self.visibility = first;
                }
                self.id = input[if visible { start + 1 } else { start }..open].into();
                self.parameters = js::trim(&input[open + 1..close]).into();
                let mut rest = close + 1;
                let mut found = None;
                if let Some(next) = js::char_at(input, rest).filter(|&c| c == '$' || c == '*' || js::is_space(c)) {
                    found = classifier(Some(next));
                    rest += next.len_utf8();
                }
                let stop = line_end(rest);
                self.return_type = js::trim(&input[rest..stop]).into();
                if found.is_none()
                    && let Some(last) = classifier(self.return_type.chars().next_back())
                {
                    found = Some(last);
                    self.return_type.pop();
                }
                self.classifier = found;
                return true;
            }
            start = end + js::char_at(input, end).map_or(1, char::len_utf8);
        }
        self.kind = Kind::Attribute;
        false
    }

    fn parse_attribute(&mut self, input: &str) {
        self.visibility = visibility(input.chars().next());
        self.classifier = classifier(input.chars().next_back());
        let from = usize::from(self.visibility.is_some());
        let to = input.len() - usize::from(self.classifier.is_some());
        self.id = input.get(from.min(to)..from.max(to)).unwrap_or_default().into();
    }

    pub fn display_text(&self) -> String {
        let mut text = String::new();
        text.extend(self.visibility);
        text += &parse_generic_types(&self.id);
        if self.kind == Kind::Method {
            text += &text!("({})", parse_generic_types(js::trim(&self.parameters)));
            if !self.return_type.is_empty() {
                text += " : ";
                text += &parse_generic_types(&self.return_type);
            }
        }
        js::trim(&text).into()
    }
}
