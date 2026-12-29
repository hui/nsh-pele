use super::lexer::{T, Token, tokenize};
use super::{Link, Sankey};
use crate::error::{Edit, PeleError, Result, input_offset, syntax_error};
use crate::js;
use crate::text::entities::decode_entities;
use crate::util::hash::HashMap;

fn is_blank(c: Option<char>) -> bool {
    matches!(
        c,
        Some(' ' | '\t' | '\x0b' | '\x0c' | '\u{a0}' | '\u{1680}' | '\u{2000}'..='\u{200a}' | '\u{2028}' | '\u{2029}' | '\u{202f}' | '\u{205f}' | '\u{3000}' | '\u{feff}')
    )
}

fn trim_rows(text: &str, edits: &mut Vec<Edit>) -> String {
    let b = text.as_bytes();
    let end = text.trim_end_matches(|c| is_blank(Some(c))).len();
    let mut out = String::new();
    let mut kept = 0;
    let mut quoted = false;
    let mut i = 0;
    while i < end {
        let c = b[i];
        if quoted {
            if c == b'"' {
                if b.get(i + 1) == Some(&b'"') {
                    i += 1;
                } else {
                    quoted = false;
                }
            }
            i += 1;
        } else if c == b'"' {
            quoted = true;
            i += 1;
        } else if is_blank(js::char_at(text, i)) {
            let j = text.len() - text[i..].trim_start_matches(|c| is_blank(Some(c))).len();
            let p = js::char_before(text, i);
            let q = js::char_at(text, j);
            // Preserve blank first fields, which Mermaid accepts as empty names.
            let line_end = |c: Option<char>| matches!(c, Some('\n' | '\r'));
            if i == 0 || line_end(q) || (line_end(p) && q != Some(',')) {
                out += &text[kept..i];
                edits.push(Edit { from: i, to: j, len: 0 });
                kept = j;
            }
            i = j;
        } else {
            i += 1;
        }
    }
    if end < text.len() {
        edits.push(Edit { from: end, to: text.len(), len: 0 });
    }
    out + text.get(kept..end).unwrap_or_default()
}

// Unlike Mermaid's sankeyUtils, also trim row edges outside quoted fields.
pub fn prepare_text_for_parsing(text: &str, steps: Option<&mut Vec<Vec<Edit>>>) -> String {
    let mut edits = Vec::new();
    let rows = trim_rows(text, &mut edits);
    let breaks = crate::regex!(r"[\n\r]+");
    let collapsed = breaks.replace_all(&rows, "\n");
    let trimmed = js::trim(&collapsed);
    if let Some(steps) = steps {
        let lead = collapsed.len() - js::trim_start(&collapsed).len();
        steps.push(edits);
        steps.push(breaks.find_iter(&rows).map(|m| Edit { from: m.start(), to: m.end(), len: 1 }).collect());
        steps.push(vec![Edit { from: 0, to: lead, len: 0 }, Edit { from: lead + trimmed.len(), to: collapsed.len(), len: 0 }]);
    }
    trimmed.to_string()
}

fn is_invalid_xml(c: char) -> bool {
    matches!(c, '\0'..='\x08' | '\x0b' | '\x0c' | '\x0e'..='\x1f' | '\u{fffe}' | '\u{ffff}')
}

struct Parser<'a> {
    src: &'a str,
    source: &'a str,
    tokens: Vec<Token>,
    i: usize,
}

impl<'a> Parser<'a> {
    fn kind(&self) -> T {
        self.tokens[self.i].kind
    }

    fn text(&self) -> &'a str {
        let token = &self.tokens[self.i];
        &self.src[token.start..token.end]
    }

    // Reports errors in `source`, the text before prepare_text_for_parsing.
    fn error(&self, at: usize, detail: &str) -> PeleError {
        let mut steps = Vec::new();
        prepare_text_for_parsing(self.source, Some(&mut steps));
        // Map EOF before the trimmed trailing blanks.
        let offset = match js::char_before(self.src, self.src.len()) {
            Some(last) if at > 0 && at >= self.src.len() => {
                input_offset(&steps, self.src.len() - last.len_utf8()) + last.len_utf8()
            }
            _ => input_offset(&steps, at),
        };
        syntax_error(self.source, offset, detail)
    }

    fn fail(&self, expected: &str) -> PeleError {
        let t = self.kind();
        let got = if t == T::Stuck {
            self.i.checked_sub(1).map_or("undefined", |previous| self.tokens[previous].kind.name())
        } else {
            t.name()
        };
        self.error(self.tokens[self.i].start, &text!("Expecting {expected}, got '{got}'"))
    }

    fn expect(&mut self, kind: T, also: &str) -> Result<()> {
        if self.kind() != kind {
            return Err(self.fail(&text!("'{}'{also}", kind.name())));
        }
        self.i += 1;
        Ok(())
    }

    fn field(&mut self) -> Result<&'a str> {
        if self.kind() == T::NonEscapedText {
            self.i += 1;
            return Ok(self.text_before());
        }
        if self.kind() != T::Dquote {
            return Err(self.fail("'DQUOTE', 'NON_ESCAPED_TEXT'"));
        }
        self.i += 1;
        if self.kind() != T::EscapedText {
            return Err(self.fail("'ESCAPED_TEXT'"));
        }
        let text = self.text();
        self.i += 1;
        self.expect(T::Dquote, "")?;
        Ok(text)
    }

    fn text_before(&self) -> &'a str {
        let token = &self.tokens[self.i - 1];
        &self.src[token.start..token.end]
    }

    fn name(&mut self) -> Result<String> {
        let start = self.tokens[self.i].start;
        let text = js::trim(self.field()?).replace("\"\"", "\"");
        // Entity codes can encode characters excluded by the lexer.
        if decode_entities(&text).contains(is_invalid_xml) {
            return Err(self.error(start, "Invalid XML character in node name"));
        }
        Ok(text)
    }
}

pub fn parse_sankey(source: &str) -> Result<Sankey> {
    let src = prepare_text_for_parsing(source, None);
    let mut p = Parser { src: &src, source, tokens: tokenize(&src), i: 0 };
    let mut db = Sankey::default();
    let mut lookup: HashMap<String, usize> = HashMap::default();
    let mut node = |db: &mut Sankey, id: String| {
        *lookup.entry(id).or_insert_with_key(|id| {
            db.nodes.push(id.clone());
            db.nodes.len() - 1
        })
    };

    p.expect(T::Sankey, "")?;
    p.expect(T::Newline, "")?;
    loop {
        let from = p.name()?;
        p.expect(T::Comma, ", 'NEWLINE', 'EOF'")?;
        let to = p.name()?;
        p.expect(T::Comma, ", 'NEWLINE', 'EOF'")?;
        let start = p.tokens[p.i].start;
        // Keep Mermaid's numeric prefixes, but reject non-finite values.
        let value = js::parse_float(p.field()?);
        if !value.is_finite() {
            return Err(p.error(start, "Expecting a number"));
        }
        let source = node(&mut db, from);
        let target = node(&mut db, to);
        db.links.push(Link { source, target, value });
        if p.kind() != T::Newline {
            break;
        }
        p.i += 1;
    }
    if p.kind() == T::Eof {
        p.i += 1;
    }
    if p.kind() != T::End {
        return Err(p.fail("'NEWLINE', 'EOF'"));
    }
    Ok(db)
}
