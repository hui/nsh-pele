//! Diagrams of every type, with what pele 1.13.0 itself makes of them.

#![cfg(every_diagram)]

use nsh_pele_core::value::parse_json;
use nsh_pele_core::{RenderOptions, render};

#[test]
fn renders_what_the_original_renders() {
    let cases = parse_json(include_str!("original.json")).expect("the cases are JSON");
    let mut wrong = Vec::new();
    for case in cases.as_array().expect("a list") {
        let case = case.as_object().expect("a case");
        let source = case.str("source").expect("a source");
        // Gantt charts mark the current time.
        let options = RenderOptions { now: Some(1_718_452_800_000.0), ..RenderOptions::default() };
        let same = match render(source, &options) {
            Ok(rendered) => case.str("svg") == Some(&rendered.svg),
            Err(error) => {
                case.str("error") == Some(&error.message)
                    && case.number("line") == Some(error.line as f64)
                    && case.number("column") == Some(error.column as f64)
            }
        };
        if !same {
            wrong.push(source);
        }
    }
    assert!(wrong.is_empty(), "{} diagrams differ:\n\n{}", wrong.len(), wrong.join("\n\n"));
}
