use crate::js;
use crate::text::measurer::TextMeasurer;

#[derive(Debug, Clone, PartialEq)]
pub struct Fitted {
    pub text: String,
    pub size: f64,
    pub width: f64,
}

/// Fits one line of text into a width: first by shrinking the font down to `min`, then by cutting
/// the text and adding an ellipsis. Returns `None` when not even one character fits.
pub fn fit_text(text: &str, max: f64, size: f64, min: f64, measurer: &dyn TextMeasurer, style: u32) -> Option<Fitted> {
    if text.is_empty() || max <= 0.0 {
        return None;
    }
    let width = measurer.width(text, size, style);
    if width <= max {
        return Some(Fitted { text: text.into(), size, width });
    }

    // Width grows with font size, so one division lands on the right size or just above it.
    let mut fitted = js::max(min, (size * max / width).floor());
    while fitted >= min {
        let width = measurer.width(text, fitted, style);
        if width <= max {
            return Some(Fitted { text: text.into(), size: fitted, width });
        }
        fitted -= 1.0;
    }

    let ends: Vec<usize> = text.char_indices().map(|(at, _)| at).collect();
    let cut = |count: usize| text!("{}…", js::trim_end(&text[..ends[count]]));
    let mut low = 0;
    let mut high = ends.len() - 1;
    while low < high {
        let mid = (low + high).div_ceil(2);
        if measurer.width(&cut(mid), min, style) <= max {
            low = mid;
        } else {
            high = mid - 1;
        }
    }
    if low == 0 {
        return None;
    }
    let text = cut(low);
    let width = measurer.width(&text, min, style);
    (width <= max).then_some(Fitted { text, size: min, width })
}
