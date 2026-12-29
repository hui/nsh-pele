use crate::error::{PeleError, Result};
use crate::js;
use crate::regex;
use crate::svg::root::Accessible;
use crate::util::hash::HashMap;

#[derive(Debug, Clone, Default)]
pub struct QuadrantText {
    pub text: String,
    pub markdown: bool,
}

#[derive(Debug, Clone, Default)]
pub struct PointStyle {
    pub radius: Option<f64>,
    pub color: Option<String>,
    pub stroke_color: Option<String>,
    pub stroke_width: Option<String>,
}

pub struct QuadrantPoint {
    pub x: f64,
    pub y: f64,
    pub text: QuadrantText,
    pub class_name: String,
    pub style: PointStyle,
}

#[derive(Default)]
pub struct Quadrant {
    pub title: Option<String>,
    pub acc: Accessible,
    // Quadrants 1 to 4: top right, top left, bottom left, bottom right.
    pub quadrants: [Option<QuadrantText>; 4],
    pub x_axis_left: Option<QuadrantText>,
    pub x_axis_right: Option<QuadrantText>,
    pub y_axis_bottom: Option<QuadrantText>,
    pub y_axis_top: Option<QuadrantText>,
    pub points: Vec<QuadrantPoint>,
    pub classes: HashMap<String, PointStyle>,
}

fn invalid(style: &str, value: &str, kind: &str) -> PeleError {
    PeleError::semantic(text!("value for {style} {value} is invalid, please use a valid {kind}"))
}

// The first two parts of Mermaid's `style.trim().split(/\s*:\s*/)`, found in one pass.
fn key_value(style: &str) -> (&str, &str) {
    let s = js::trim(style);
    let Some((key, rest)) = s.split_once(':') else { return (s, "undefined") };
    let rest = js::trim_start(rest);
    (js::trim_end(key), rest.split_once(':').map_or(rest, |(value, _)| js::trim_end(value)))
}

fn is_hex(value: &str) -> bool {
    regex!(r"^#?([0-9A-Fa-f]{6}|[0-9A-Fa-f]{3})$").is_match(value)
}

pub fn parse_styles(styles: &[String]) -> Result<PointStyle> {
    let mut out = PointStyle::default();
    for style in styles {
        let (key, value) = key_value(style);
        match key {
            "radius" => {
                if value.is_empty() || !value.bytes().all(|c| c.is_ascii_digit()) {
                    return Err(invalid(key, value, "number"));
                }
                out.radius = Some(js::parse_int(value, 10));
            }
            "color" | "stroke-color" => {
                if !is_hex(value) {
                    return Err(invalid(key, value, "hex code"));
                }
                *if key == "color" { &mut out.color } else { &mut out.stroke_color } = Some(value.into());
            }
            "stroke-width" => {
                if !regex!(r"^[0-9]+px$").is_match(value) {
                    return Err(invalid(key, value, "number of pixels (eg. 10px)"));
                }
                out.stroke_width = Some(value.into());
            }
            _ => return Err(PeleError::semantic(text!("style named {key} is not supported."))),
        }
    }
    Ok(out)
}

pub fn trimmed(label: QuadrantText) -> QuadrantText {
    QuadrantText { text: js::trim(&label.text).into(), markdown: label.markdown }
}

impl Quadrant {
    pub fn add_point(&mut self, label: QuadrantText, class_name: String, x: &str, y: &str, styles: &[String]) -> Result<()> {
        let style = parse_styles(styles)?;
        self.points.push(QuadrantPoint { x: js::number(x), y: js::number(y), text: trimmed(label), class_name, style });
        Ok(())
    }

    pub fn add_class(&mut self, class_name: String, styles: &[String]) -> Result<()> {
        let style = parse_styles(styles)?;
        self.classes.insert(class_name, style);
        Ok(())
    }

    pub fn set_acc_title(&mut self, text: &str) {
        self.acc.title = Some(js::trim_start(text).into());
    }

    pub fn set_acc_description(&mut self, text: &str) {
        self.acc.descr = Some(regex!(format!("\n[{}]+", js::SPACE)).replace_all(text, "\n").into_owned());
    }
}
