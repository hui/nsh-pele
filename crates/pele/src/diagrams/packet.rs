use super::common::fit_text::{Fitted, fit_text};
use super::common::fit_width::{title_room, turn_to_fit};
use super::common::literal_label::literal_label;
use super::common::tokens::{
    ACC_DESCR, ACC_TITLE, DIRECTIVE, END, Memo, NEWLINE, Reader, SINGLE_LINE_COMMENT, STRING, TITLE, Titles, TokenType, WHITESPACE,
    YAML, digits, string_value,
};
use crate::core::{Diagram, Model, Source};
use crate::error::{PeleError, Result};
use crate::js;
use crate::svg::builder::{esc, label_svg, num};
use crate::svg::root::{Accessible, svg_document};
use crate::svg::theme::ROUNDED;
use crate::svg::title::TITLE_ATTRS;
use crate::text::entities::decode_entities;
use crate::text::label::{Label, layout_label};
use crate::text::measurer::style;
use crate::types::{RenderOptions, Rendered};
use crate::value::Config;
use crate::util::hash::HashMap;

pub static DIAGRAM: Diagram = Diagram { section: "packet", keep_comments: false, math: false, parse };

const T_PACKET_BETA: usize = 0;
const T_PACKET: usize = 1;
const T_DASH: usize = 2;
const T_PLUS: usize = 3;
const T_COLON: usize = 4;
const T_ACC_DESCR: usize = 5;
const T_ACC_TITLE: usize = 6;
const T_TITLE: usize = 7;
const T_INT: usize = 8;
const T_STRING: usize = 9;
const T_NEWLINE: usize = 10;
const T_YAML: usize = 12;

static TOKENS: [TokenType; 15] = [
    TokenType::text("packet-beta"),
    TokenType::keyword("packet"),
    // A front matter block also starts with dashes, so Langium lets it win over a dash.
    TokenType::text("-").or_longer(&[T_YAML]),
    TokenType::text("+"),
    TokenType::text(":"),
    ACC_DESCR,
    ACC_TITLE,
    TITLE,
    TokenType::scan("INT", int),
    STRING,
    NEWLINE,
    WHITESPACE,
    YAML,
    DIRECTIVE,
    SINGLE_LINE_COMMENT,
];

// Matches `0|[1-9][0-9]*(?!\.)`.
fn int(src: &str, at: usize, _: &mut Memo) -> Option<usize> {
    if src[at..].starts_with('0') {
        return Some(at + 1);
    }
    let end = digits(src, at);
    let end = if src[end..].starts_with('.') { end.saturating_sub(1) } else { end };
    (end > at).then_some(end)
}

#[derive(Debug, Clone)]
struct Block {
    start: f64,
    end: f64,
    // As Mermaid counts it: one less than the width for the pieces of a field split across rows.
    bits: f64,
    label: String,
}

struct Packet {
    title: Option<String>,
    acc: Accessible,
    bits_per_row: f64,
    rows: Vec<Vec<Block>>,
}

const MAX_ROWS: usize = 10_000;

fn option(config: &Config, key: &str, fallback: f64, min: f64, max: f64) -> f64 {
    let value = config.object("packet").and_then(|c| c.number(key));
    value.filter(|&v| v >= min).map_or(fallback, |v| v.min(max))
}

fn parse(source: Source) -> Result<Box<dyn Model>> {
    let mut r = Reader::new(source.text, &TOKENS)?;
    let mut titles = Titles::default();
    // The start, end and size of each field, as far as they are given, and its label.
    let mut fields: Vec<Field> = Vec::new();
    r.skip(T_NEWLINE);
    if !r.accept(T_PACKET_BETA) {
        r.expect(T_PACKET)?;
    }
    while r.kind() != END {
        match r.kind() {
            T_NEWLINE => {
                r.i += 1;
                continue;
            }
            T_ACC_DESCR => titles.set_acc_descr(r.take()),
            T_ACC_TITLE => titles.set_acc_title(r.take()),
            T_TITLE => titles.set_title(r.take()),
            T_INT | T_PLUS => {
                let (mut start, mut end, mut bits) = (None, None, None);
                if r.accept(T_PLUS) {
                    bits = Some(js::number(r.expect(T_INT)?));
                } else {
                    start = Some(js::number(r.take()));
                    if r.accept(T_DASH) {
                        end = Some(js::number(r.expect(T_INT)?));
                    }
                }
                r.expect(T_COLON)?;
                fields.push((start, end, bits, string_value(r.expect(T_STRING)?)));
            }
            _ => return Err(r.fail("a field, a title, or a line break")),
        }
        r.end_of_line(T_NEWLINE)?;
    }

    let bits_per_row = option(source.config, "bitsPerRow", 32.0, 1.0, 4096.0).floor();
    let rows = split_rows(fields, bits_per_row)?;
    let (title, acc) = titles.finish(source.title);
    Ok(Box::new(Packet { title, acc, bits_per_row, rows }))
}

/// The first bit, the last bit, the number of bits and the label.
type Field = (Option<f64>, Option<f64>, Option<f64>, String);

fn split_rows(fields: Vec<Field>, bits_per_row: f64) -> Result<Vec<Vec<Block>>> {
    let s = js::string;
    let mut rows = Vec::new();
    let mut last_bit = -1.0;
    let mut word: Vec<Block> = Vec::new();
    let mut row = 1.0;
    for (start, end, bits, label) in fields {
        if let (Some(start), Some(end)) = (start, end)
            && end < start
        {
            return Err(PeleError::semantic(text!("Packet block {} - {} is invalid. End must be greater than start.", s(start), s(end))));
        }
        let next = last_bit + 1.0;
        let mut start = start.unwrap_or(next);
        if start != next {
            return Err(PeleError::semantic(text!(
                "Packet block {} - {} is not contiguous. It should start from {}.",
                s(start),
                s(end.unwrap_or(start)),
                s(next)
            )));
        }
        if bits == Some(0.0) {
            return Err(PeleError::semantic(text!("Packet block {} is invalid. Cannot have a zero bit field.", s(start))));
        }
        let end = end.unwrap_or(start + bits.unwrap_or(1.0) - 1.0);
        let mut bits = bits.unwrap_or(end - start + 1.0);
        last_bit = end;

        while word.len() as f64 <= bits_per_row + 1.0 && rows.len() < MAX_ROWS {
            let row_end = row * bits_per_row - 1.0;
            let split = end > row_end;
            let label = label.clone();
            word.push(if split { Block { start, end: row_end, bits: row_end - start, label } } else { Block { start, end, bits, label } });
            if end >= row_end {
                rows.push(std::mem::take(&mut word));
                row += 1.0;
            }
            if !split {
                break;
            }
            start = row_end + 1.0;
            bits = end - start;
        }
    }
    if !word.is_empty() {
        rows.push(word);
    }
    Ok(rows)
}

impl Model for Packet {
    fn render(&self, config: &Config, options: &RenderOptions) -> Result<Rendered> {
        turn_to_fit(options, |down| Ok(self.draw(config, options, down)))
    }
}

impl Packet {
    // The rows with only as many bits as fit the width, a power of two.
    fn narrower(&self, bits_per_row: f64) -> Vec<Vec<Block>> {
        // The model has split each field at its own rows. Its pieces are joined again first, so that
        // a field is only split where one of the new rows ends. A piece counts one bit short.
        let piece = |block: &Block| block.bits == block.end - block.start;
        let mut whole: Vec<Block> = Vec::new();
        for block in self.rows.iter().flatten() {
            match whole.last_mut() {
                Some(prev)
                    if piece(prev)
                        && piece(block)
                        && prev.label == block.label
                        && block.start == prev.end + 1.0
                        && block.start % self.bits_per_row == 0.0 =>
                {
                    prev.end = block.end;
                    prev.bits = prev.end - prev.start;
                }
                _ => whole.push(block.clone()),
            }
        }
        let mut rows: Vec<Vec<Block>> = Vec::new();
        for block in whole {
            let mut start = block.start;
            while start <= block.end {
                let index = (start / bits_per_row).floor();
                let end = block.end.min((index + 1.0) * bits_per_row - 1.0);
                if rows.len() <= index as usize {
                    rows.resize_with(index as usize + 1, Vec::new);
                }
                rows[index as usize].push(Block { start, end, ..block.clone() });
                start = end + 1.0;
            }
        }
        rows
    }

    fn draw(&self, config: &Config, options: &RenderOptions, down: bool) -> Rendered {
        let size = options.font_size.unwrap_or(16.0);
        let label_size = js::round(size * 0.875);
        let bit_size = js::round(size * 0.625);
        let measurer = options.measurer();
        let measurer = &*measurer;
        let pad = options.padding.unwrap_or(8.0);

        let row_height = option(config, "rowHeight", 32.0, 1.0, 400.0);
        let mut bit_width = option(config, "bitWidth", 32.0, 1.0, 400.0);
        let padding_x = option(config, "paddingX", 5.0, 0.0, 400.0);
        let padding_y = option(config, "paddingY", 5.0, 0.0, 400.0);
        let packet = config.object("packet");
        let show_bits = packet.and_then(|c| c.bool("showBits")) != Some(false);
        let descending = packet.and_then(|c| c.str("bitOrder")) == Some("descending");
        let mut bits_per_row = self.bits_per_row;
        let narrower;
        let mut rows = &self.rows;
        if down {
            let room = options.max_width.unwrap_or(320.0) - 2.0 * pad;
            let count = js::max(1.0, (room / bit_width.min(18.0)).floor());
            // A byte is the shortest row. Below that every label is one character to a line, and a long
            // packet is a row to a bit.
            bits_per_row = bits_per_row.min(2f64.powf(count.log2().floor()).max(8.0));
            let last = self.rows.last().and_then(|row| row.last()).map_or(0.0, |block| block.end);
            if ((last + 1.0) / bits_per_row).ceil() > 10000.0 {
                bits_per_row = self.bits_per_row;
            }
            bit_width = bit_width.min((room / bits_per_row).max(18.0));
            narrower = self.narrower(bits_per_row);
            rows = &narrower;
        }
        let gap = padding_x.min(bit_width - 1.0);
        let label_of = |block: &Block| {
            let room = js::max(1.0, (block.end - block.start + 1.0) * bit_width - gap - 6.0);
            literal_label(js::trim(&decode_entities(&block.label)), measurer, label_size, room, 0)
        };
        let labels: Vec<Vec<Label>> =
            if down { rows.iter().map(|row| row.iter().map(label_of).collect()).collect() } else { Vec::new() };
        // Bit numbers sit above each row and need room of their own.
        let numbers = if show_bits { bit_size + 4.0 } else { 0.0 };
        let height_of = |index: usize| {
            let labels = labels.get(index).into_iter().flatten();
            labels.fold(row_height, |height, label| js::max(height, label.height + 10.0))
        };
        let row_heights: Vec<f64> = (0..rows.len()).map(height_of).collect();
        let mut tops = Vec::new();
        let mut rows_height = 0.0;
        for height in &row_heights {
            tops.push(rows_height);
            rows_height += numbers + height + padding_y;
        }
        if !rows.is_empty() {
            rows_height -= padding_y;
        }

        let width = if rows.is_empty() { 0.0 } else { bits_per_row * bit_width - gap };
        let title_width = if down { title_room(options) } else { 4000.0 };
        let title = layout_label(self.title.as_deref().unwrap_or_default(), false, measurer, size, title_width, style::BOLD);
        let title_height = if title.height > 0.0 { title.height + if rows_height > 0.0 { 12.0 } else { 0.0 } } else { 0.0 };

        // The pieces of a field split across rows share its label, so each width is fitted once.
        let mut fits: HashMap<(&str, u64), Option<Fitted>> = HashMap::default();

        let left = pad + js::max(0.0, (title.width - width) / 2.0);
        let mut fields = String::new();
        let mut bits = String::new();
        for (index, row) in rows.iter().enumerate() {
            let y = pad + tops[index] + numbers;
            let row_height = row_heights[index];
            for (k, block) in row.iter().enumerate() {
                let count = block.end - block.start + 1.0;
                let first = block.start % bits_per_row;
                let x = left + if descending { bits_per_row - first - count } else { first } * bit_width;
                let w = count * bit_width - gap;
                let (start, end) = (js::string(block.start), js::string(block.end));
                put!(
                    fields,
                    r#"<g class="pele-node" data-id="{start}-{end}"><rect x="{}" y="{}" width="{}" height="{}" fill="var(--_s)" stroke="var(--_b)"{ROUNDED}/>"#,
                    num(x),
                    num(y),
                    num(w),
                    num(row_height)
                );
                if down {
                    fields += &label_svg(&labels[index][k], x + w / 2.0, y + row_height / 2.0, "", None);
                } else {
                    let max = w - 6.0;
                    let fitted = fits.entry((&block.label, max.to_bits())).or_insert_with(|| {
                        let text = decode_entities(&block.label);
                        fit_text(js::trim(&text), max, label_size, js::round(size * 0.5), measurer, 0)
                    });
                    if let Some(text) = fitted.as_ref().filter(|text| text.size <= row_height) {
                        let own = if text.size == label_size { String::new() } else { text!(r#" font-size="{}""#, num(text.size)) };
                        let (x, y) = (num(x + w / 2.0), num(y + row_height / 2.0 + text.size * 0.35));
                        put!(fields, r#"<text x="{x}" y="{y}"{own}>{}</text>"#, esc(&text.text));
                    }
                }
                fields += "</g>";
                if !show_bits {
                    continue;
                }
                let (leading, trailing) = if descending { (end, start) } else { (start, end) };
                let above = num(y - 4.0);
                if count == 1.0 {
                    put!(bits, r#"<text x="{}" y="{above}" text-anchor="middle">{leading}</text>"#, num(x + w / 2.0));
                } else {
                    let (x, right) = (num(x), num(x + w));
                    put!(bits, r#"<text x="{x}" y="{above}">{leading}</text><text x="{right}" y="{above}" text-anchor="end">{trailing}</text>"#);
                }
            }
        }

        let total_width = (js::max(width, title.width) + 2.0 * pad).ceil();
        let total_height = (rows_height + title_height + 2.0 * pad).ceil();
        let mut content = String::new();
        if !fields.is_empty() {
            let size = js::string(label_size);
            put!(content, r#"<g class="pele-packet-fields" font-size="{size}" text-anchor="middle">{fields}</g>"#);
        }
        if !bits.is_empty() {
            put!(content, r#"<g class="pele-packet-bits" font-size="{}" fill="var(--_m)">{bits}</g>"#, js::string(bit_size));
        }
        // Mermaid puts a packet's title under it.
        content += &label_svg(&title, total_width / 2.0, total_height - pad - title.height / 2.0, TITLE_ATTRS, None);
        let svg = svg_document("packet", total_width, total_height, size, options, &self.acc, &content);
        Rendered { svg, width: total_width, height: total_height, links: Vec::new() }
    }
}
