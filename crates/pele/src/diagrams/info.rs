use super::common::tokens::{
    ACC_DESCR, ACC_TITLE, DIRECTIVE, END, NEWLINE, Reader, SINGLE_LINE_COMMENT, TITLE, Titles, TokenType, WHITESPACE, YAML,
};
use crate::core::{Diagram, Model, Source};
use crate::error::Result;
use crate::svg::builder::label_svg;
use crate::svg::root::{Accessible, svg_document};
use crate::svg::title::TITLE_ATTRS;
use crate::text::label::layout_label;
use crate::text::measurer::style;
use crate::types::{RenderOptions, Rendered};
use crate::value::Config;

pub static DIAGRAM: Diagram = Diagram { section: "info", keep_comments: false, math: false, parse };

const T_SHOW_INFO: usize = 0;
const T_INFO: usize = 1;
const T_ACC_DESCR: usize = 2;
const T_ACC_TITLE: usize = 3;
const T_TITLE: usize = 4;
const T_NEWLINE: usize = 5;

static TOKENS: [TokenType; 10] = [
    TokenType::keyword("showInfo"),
    TokenType::keyword("info"),
    ACC_DESCR,
    ACC_TITLE,
    TITLE,
    NEWLINE,
    WHITESPACE,
    YAML,
    DIRECTIVE,
    SINGLE_LINE_COMMENT,
];

struct Info {
    title: Option<String>,
    acc: Accessible,
}

fn parse(source: Source) -> Result<Box<dyn Model>> {
    let mut r = Reader::new(source.text, &TOKENS)?;
    let mut titles = Titles::default();
    r.skip(T_NEWLINE);
    r.expect(T_INFO)?;
    r.skip(T_NEWLINE);
    if r.accept(T_SHOW_INFO) {
        r.skip(T_NEWLINE);
    }
    while r.kind() != END {
        match r.kind() {
            T_ACC_DESCR => titles.set_acc_descr(r.take()),
            T_ACC_TITLE => titles.set_acc_title(r.take()),
            T_TITLE => titles.set_title(r.take()),
            _ => return Err(r.fail("a title or the end of input")),
        }
        r.end_of_line(T_NEWLINE)?;
    }
    let (title, acc) = titles.finish(source.title);
    Ok(Box::new(Info { title, acc }))
}

impl Model for Info {
    fn render(&self, _: &Config, options: &RenderOptions) -> Result<Rendered> {
        let size = options.font_size.unwrap_or(16.0);
        let measurer = options.measurer();
        let pad = options.padding.unwrap_or(8.0);

        let title = layout_label(self.title.as_deref().unwrap_or_default(), false, &*measurer, size, 4000.0, style::BOLD);
        let title_height = if title.height > 0.0 { title.height + 8.0 } else { 0.0 };
        let text = layout_label(concat!("Pele v", env!("CARGO_PKG_VERSION")), false, &*measurer, size, 4000.0, 0);

        let width = (title.width.max(text.width) + 2.0 * pad).ceil();
        let height = (title_height + text.height + 2.0 * pad).ceil();
        let version = r#" class="pele-version" fill="var(--_m)""#;
        let content = label_svg(&title, width / 2.0, pad + title.height / 2.0, TITLE_ATTRS, None)
            + &label_svg(&text, width / 2.0, pad + title_height + text.height / 2.0, version, None);
        let svg = svg_document("info", width, height, size, options, &self.acc, &content);
        Ok(Rendered { svg, width, height, links: Vec::new() })
    }
}
