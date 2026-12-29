use std::sync::LazyLock;

/// The bits of a span's style.
pub mod style {
    pub const BOLD: u32 = 1;
    pub const ITALIC: u32 = 2;
    pub const MONO: u32 = 4;
    pub const SUB: u32 = 8;
    pub const SUP: u32 = 16;
    pub const UNDERLINE: u32 = 32;
}

// Approximate divisor for CSS font-size="smaller".
const SMALLER: f64 = 1.2;

/// The size that text of a style is drawn at: subscripts and superscripts are smaller.
pub fn drawn_size(size: f64, style: u32) -> f64 {
    if style & (style::SUB | style::SUP) != 0 { size / SMALLER } else { size }
}

pub trait TextMeasurer {
    /// The advance width of one line of text, in pixels.
    fn width(&self, text: &str, size: f64, style: u32) -> f64;
}

// Advance widths of printable ASCII in thousandths of an em: the regular weight, then bold.
static ADVANCES: LazyLock<[Vec<u32>; 2]> = LazyLock::new(|| {
    let mut tables = include_str!("metrics.txt").lines().map(|packed| {
        (0..95).map(|i| u32::from_str_radix(&packed[i * 2..i * 2 + 2], 36).expect("base 36")).collect()
    });
    [tables.next().expect("regular"), tables.next().expect("bold")]
});

fn is_wide(c: char) -> bool {
    matches!(c as u32,
        0x1100..=0x115f | 0x2e80..=0xa4cf | 0xac00..=0xd7a3 | 0xf900..=0xfaff | 0xfe30..=0xfe4f
        | 0xff00..=0xff60 | 0xffe0..=0xffe6 | 0x10000..)
}

fn is_zero_width(c: char) -> bool {
    matches!(c as u32, 0xad | 0x300..=0x36f | 0x200b..=0x200f | 0xfe00..=0xfe0f | 0xfeff)
}

/// Estimates widths from a table of Arial advances, for a host that cannot measure text.
pub struct MetricsMeasurer;

impl TextMeasurer for MetricsMeasurer {
    fn width(&self, text: &str, size: f64, style: u32) -> f64 {
        let mono = style & style::MONO != 0;
        let table = &ADVANCES[usize::from(style & style::BOLD != 0)];
        let units: u32 = text
            .chars()
            .map(|c| match c {
                '\0'..='\x1f' => 0,
                ' '..='~' => if mono { 600 } else { table[c as usize - 32] },
                _ if is_zero_width(c) => 0,
                _ if is_wide(c) => if mono { 1200 } else { 1000 },
                _ => if mono { 600 } else { 580 },
            })
            .sum();
        f64::from(units) * drawn_size(size, style) / 1000.0
    }
}
