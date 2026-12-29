//! JavaScript semantics the original relies on, where Rust's differ.

/// Whitespace as `\s` and `trim()` see it.
pub fn is_space(c: char) -> bool {
    matches!(c, ' ' | '\t'..='\r' | '\u{a0}' | '\u{1680}' | '\u{2000}'..='\u{200a}' | '\u{2028}' | '\u{2029}' | '\u{202f}' | '\u{205f}' | '\u{3000}' | '\u{feff}')
}

/// The members of `\s`, to put inside a `regex_lite` character class, whose own `\s` is ASCII.
pub const SPACE: &str = r"\t-\r \u{a0}\u{1680}\u{2000}-\u{200a}\u{2028}\u{2029}\u{202f}\u{205f}\u{3000}\u{feff}";

/// A character of `\w`.
pub fn is_word(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

/// A line terminator: what `.` does not match.
pub fn is_line_end(c: char) -> bool {
    matches!(c, '\n' | '\r' | '\u{2028}' | '\u{2029}')
}

pub fn trim(s: &str) -> &str {
    s.trim_matches(is_space)
}

pub fn trim_start(s: &str) -> &str {
    s.trim_start_matches(is_space)
}

pub fn trim_end(s: &str) -> &str {
    s.trim_end_matches(is_space)
}

/// `s.length`: UTF-16 code units.
pub fn len16(s: &str) -> usize {
    if s.is_ascii() { s.len() } else { s.chars().map(char::len_utf16).sum() }
}

/// `Math.round`: halves go up.
pub fn round(x: f64) -> f64 {
    let floor = x.floor();
    if x - floor >= 0.5 { floor + 1.0 } else { floor }
}

/// `Math.max` and `Math.min`, which return NaN when either argument is.
pub fn max(a: f64, b: f64) -> f64 {
    if a.is_nan() || b.is_nan() { f64::NAN } else { a.max(b) }
}

pub fn min(a: f64, b: f64) -> f64 {
    if a.is_nan() || b.is_nan() { f64::NAN } else { a.min(b) }
}

/// `String(n)`.
pub fn string(n: f64) -> String {
    if n.is_nan() {
        return "NaN".into();
    }
    if n.is_infinite() {
        return if n > 0.0 { "Infinity".into() } else { "-Infinity".into() };
    }
    if n == 0.0 {
        return "0".into();
    }
    let abs = n.abs();
    if (1e-6..1e21).contains(&abs) {
        return text!("{n}");
    }
    let text = text!("{n:e}");
    match text.split_once('e') {
        Some((mantissa, exponent)) if !exponent.starts_with('-') => text!("{mantissa}e+{exponent}"),
        _ => text,
    }
}

/// `Math.hypot(x, y)` as V8 computes it: scaled by the larger value, with a compensated sum. It
/// differs from `f64::hypot` in the last digit.
pub fn hypot(x: f64, y: f64) -> f64 {
    if x.is_infinite() || y.is_infinite() {
        return f64::INFINITY;
    }
    let largest = max(x.abs(), y.abs());
    if largest == 0.0 || largest.is_nan() {
        return largest;
    }
    let mut sum = 0.0;
    let mut compensation = 0.0;
    for value in [x, y] {
        let n = value.abs() / largest;
        let summand = n * n - compensation;
        let preliminary = sum + summand;
        compensation = (preliminary - sum) - summand;
        sum = preliminary;
    }
    sum.sqrt() * largest
}

/// `n.toFixed(digits)`, for up to 20 digits.
pub fn to_fixed(n: f64, digits: i32) -> String {
    if !n.is_finite() || n.abs() >= 1e21 {
        return string(n);
    }
    // Only a binary fraction this short can lie halfway, where Rust rounds to even and JavaScript up.
    let halves = n.abs() * 2f64.powi(digits + 1);
    let scaled = n.abs() * 10f64.powi(digits);
    let n = if halves.fract() == 0.0 && scaled.fract() == 0.5 { ((scaled + 0.5) / 10f64.powi(digits)).copysign(n) } else { n };
    format!("{:.*}", digits as usize, if n == 0.0 { 0.0 } else { n })
}

/// The length of the longest decimal literal at the start of `s`, sign included.
pub fn decimal_prefix(s: &str) -> usize {
    let b = s.as_bytes();
    let digits = |mut i: usize| {
        while i < b.len() && b[i].is_ascii_digit() {
            i += 1;
        }
        i
    };
    let start = usize::from(matches!(b.first(), Some(b'+' | b'-')));
    let int = digits(start);
    let mut end = int;
    let mut any = int > start;
    if b.get(int) == Some(&b'.') {
        let fraction = digits(int + 1);
        if fraction > int + 1 {
            any = true;
        }
        if any {
            end = fraction;
        }
    }
    if !any {
        return 0;
    }
    if matches!(b.get(end), Some(b'e' | b'E')) {
        let sign = end + 1 + usize::from(matches!(b.get(end + 1), Some(b'+' | b'-')));
        let exponent = digits(sign);
        if exponent > sign {
            end = exponent;
        }
    }
    end
}

/// `parseFloat(s)`.
pub fn parse_float(s: &str) -> f64 {
    short_decimal(s).unwrap_or_else(|| any_float(s))
}

// The number `s` starts with when that is up to 15 digits and nothing makes it longer, as nearly
// all are. Such digits and such a power of ten are exact, so one division rounds correctly.
fn short_decimal(s: &str) -> Option<f64> {
    const TENS: [f64; 16] = [1e0, 1e1, 1e2, 1e3, 1e4, 1e5, 1e6, 1e7, 1e8, 1e9, 1e10, 1e11, 1e12, 1e13, 1e14, 1e15];
    let negative = s.starts_with('-');
    let digits = &s.as_bytes()[usize::from(negative)..];
    let (mut n, mut count, mut point) = (0u64, 0, None);
    for &b in digits {
        match b {
            b'0'..=b'9' => {
                n = n * 10 + u64::from(b - b'0');
                count += 1;
                if count > 15 {
                    return None;
                }
            }
            b'.' if point.is_none() => point = Some(count),
            b'e' | b'E' => return None,
            _ => break,
        }
    }
    let value = n as f64 / TENS[count - point.unwrap_or(count)];
    (count > 0).then_some(if negative { -value } else { value })
}

fn any_float(s: &str) -> f64 {
    let s = trim_start(s);
    let unsigned = s.strip_prefix(['+', '-']).unwrap_or(s);
    if unsigned.starts_with("Infinity") {
        return if s.starts_with('-') { f64::NEG_INFINITY } else { f64::INFINITY };
    }
    match decimal_prefix(s) {
        0 => f64::NAN,
        n => s[..n].parse().unwrap_or(f64::NAN),
    }
}

/// `parseInt(s, radix)`, for a radix that is given.
pub fn parse_int(s: &str, radix: u32) -> f64 {
    let s = trim_start(s);
    let (negative, mut s) = match s.as_bytes().first() {
        Some(b'-') => (true, &s[1..]),
        Some(b'+') => (false, &s[1..]),
        _ => (false, s),
    };
    if radix == 16 {
        s = s.strip_prefix("0x").or_else(|| s.strip_prefix("0X")).unwrap_or(s);
    }
    let end = s.find(|c: char| !c.is_digit(radix)).unwrap_or(s.len());
    if end == 0 {
        return f64::NAN;
    }
    let value = if radix == 10 {
        s[..end].parse().unwrap_or(f64::NAN)
    } else {
        s[..end].chars().fold(0.0, |n, c| n * f64::from(radix) + f64::from(c.to_digit(radix).unwrap_or(0)))
    };
    if negative { -value } else { value }
}

/// `Number(s)`.
pub fn number(s: &str) -> f64 {
    let s = trim(s);
    if s.is_empty() {
        return 0.0;
    }
    if let Some((prefix, rest)) = s.split_at_checked(2) {
        let radix = match prefix {
            "0x" | "0X" => 16,
            "0o" | "0O" => 8,
            "0b" | "0B" => 2,
            _ => 0,
        };
        if radix != 0 {
            return if !rest.is_empty() && rest.chars().all(|c| c.is_digit(radix)) {
                rest.chars().fold(0.0, |n, c| n * f64::from(radix) + f64::from(c.to_digit(radix).unwrap_or(0)))
            } else {
                f64::NAN
            };
        }
    }
    match s {
        "Infinity" | "+Infinity" => f64::INFINITY,
        "-Infinity" => f64::NEG_INFINITY,
        _ if decimal_prefix(s) == s.len() => s.parse().unwrap_or(f64::NAN),
        _ => f64::NAN,
    }
}

/// The character at byte `at`, if any.
pub fn char_at(s: &str, at: usize) -> Option<char> {
    s.get(at..).and_then(|rest| rest.chars().next())
}

/// The character that ends at byte `at`, if any.
pub fn char_before(s: &str, at: usize) -> Option<char> {
    s.get(..at).and_then(|head| head.chars().next_back())
}

/// `s.indexOf(needle, from)` in bytes.
pub fn index_of(s: &str, needle: &str, from: usize) -> Option<usize> {
    s.get(from..).and_then(|rest| rest.find(needle)).map(|at| at + from)
}

/// The length of the `<br>` tag (`<br\s*/?>`, in any case) that `s` starts with.
pub fn br_tag(s: &str) -> Option<usize> {
    s.get(..3).filter(|tag| tag.eq_ignore_ascii_case("<br"))?;
    let rest = trim_start(&s[3..]);
    let rest = rest.strip_prefix('/').unwrap_or(rest).strip_prefix('>')?;
    Some(s.len() - rest.len())
}

/// A regular expression compiled once: `regex!(r"^\d+$")`.
#[macro_export]
macro_rules! regex {
    ($pattern:expr) => {{
        static RE: std::sync::OnceLock<regex_lite::Regex> = std::sync::OnceLock::new();
        RE.get_or_init(|| regex_lite::Regex::new(&$pattern).expect("valid pattern"))
    }};
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_read_and_print_as_in_javascript() {
        for (n, s) in [(0.1 + 0.2, "0.30000000000000004"), (1e21, "1e+21"), (1e-7, "1e-7"), (-0.0, "0"), (1.5e300, "1.5e+300"), (100.0, "100")] {
            assert_eq!(string(n), s);
        }
        assert_eq!(parse_float("12.5px"), 12.5);
        assert_eq!(parse_float("5."), 5.0);
        for (s, n) in [("-0.35 1", -0.35), (".5", 0.5), ("1.2.3", 1.2), ("123456789012345678", 123456789012345678.0), ("2e3", 2000.0)] {
            assert_eq!(parse_float(s), n);
        }
        assert!(parse_float("-").is_nan() && parse_float(".").is_nan());
        assert_eq!(parse_float("1e+x"), 1.0);
        assert!(parse_float(".e1").is_nan());
        assert_eq!(number(""), 0.0);
        assert!(number("12px").is_nan());
        assert_eq!(number("0x1F"), 31.0);
        assert_eq!(parse_int("12abc", 10), 12.0);
        assert_eq!((round(-0.5), round(2.5), round(0.49999999999999994)), (0.0, 3.0, 0.0));
        assert_eq!(len16("a😀é"), 4);
        for (n, digits, s) in [(2.5, 0, "3"), (0.5, 0, "1"), (1.005, 2, "1.00"), (0.125, 2, "0.13"), (-2.5, 0, "-3"), (1.45, 1, "1.4")] {
            assert_eq!(to_fixed(n, digits), s);
        }
    }
}
