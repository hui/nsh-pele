//! The parts of dayjs 1.11 that Mermaid's gantt code relies on, with the plugins it loads (custom parse format,
//! advanced format, ISO week) and the English locale: strict parsing against a format, formatting, and calendar
//! arithmetic, all in local time. Quirks are kept, because a date is accepted only when formatting the parsed
//! result gives back the input.

use super::time::{DAY, Date, HOUR, MINUTE, SECOND};
use crate::js::{self, SPACE};
use crate::regex;
use regex_lite::Regex;

pub const MONTHS: [&str; 12] =
    ["January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December"];
pub const WEEKDAYS: [&str; 7] = ["Sunday", "Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday"];

const WEEK: f64 = 7.0 * DAY;

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Unit {
    Millisecond,
    Second,
    Minute,
    Hour,
    Day,
    Week,
    Month,
    Year,
}

/// A name from a list, by a field of a valid date.
pub fn name(names: &[&'static str], index: f64) -> &'static str {
    if index >= 0.0 { names.get(index as usize).copied().unwrap_or_default() } else { "" }
}

fn pad(value: f64, length: usize) -> String {
    let s = js::string(value);
    let n = js::len16(&s);
    if n >= length { s } else { "0".repeat(length - n) + &s }
}

fn ordinal(n: f64) -> String {
    const S: [&str; 4] = ["th", "st", "nd", "rd"];
    let v = n % 100.0;
    let at = |i: f64| if (0.0..4.0).contains(&i) && i.fract() == 0.0 { Some(S[i as usize]) } else { None };
    js::string(n) + at((v - 20.0) % 10.0).or(at(v)).unwrap_or(S[0])
}

fn utc_offset(date: Date) -> f64 {
    -js::round(date.timezone_offset() / 15.0) * 15.0 + 0.0
}

fn zone(date: Date) -> String {
    let offset = utc_offset(date);
    let minutes = offset.abs();
    text!("{}{}:{}", if offset >= 0.0 { '+' } else { '-' }, pad((minutes / 60.0).floor(), 2), pad(minutes % 60.0, 2))
}

pub fn iso_weekday(date: Date) -> f64 {
    let day = date.weekday();
    if day == 0.0 || day.is_nan() { 7.0 } else { day }
}

pub fn add_days(date: Date, days: f64) -> Date {
    let mut next = date;
    next.set_date(date.date() + days);
    next
}

fn days_in_month(date: Date) -> f64 {
    let mut last = Date::local(date.year(), date.month() + 1.0, 0.0, 0.0, 0.0, 0.0, 0.0);
    last.set_hours(23.0, 59.0, 59.0, 999.0);
    last.date()
}

// Sets the month or the year, keeping the day of the month unless the new month is shorter.
fn set_calendar(date: Date, apply: impl FnOnce(&mut Date)) -> Date {
    let mut next = date;
    next.set_date(1.0);
    apply(&mut next);
    next.set_date(js::min(date.date(), days_in_month(next)));
    next
}

pub fn add(date: Date, amount: f64, unit: Unit) -> Date {
    match unit {
        Unit::Month => set_calendar(date, |d| d.set_month(date.month() + amount, None)),
        Unit::Year => set_calendar(date, |d| d.set_full_year(date.year() + amount)),
        Unit::Day => add_days(date, js::round(amount)),
        Unit::Week => add_days(date, js::round(7.0 * amount)),
        Unit::Hour => Date::at(date.0 + amount * HOUR),
        Unit::Minute => Date::at(date.0 + amount * MINUTE),
        Unit::Second => Date::at(date.0 + amount * SECOND),
        Unit::Millisecond => Date::at(date.0 + amount),
    }
}

fn week_thursday(date: Date) -> Date {
    add_days(date, 4.0 - iso_weekday(date))
}

fn iso_week(date: Date) -> f64 {
    let thursday = week_thursday(date);
    let jan1 = Date::local(thursday.year(), 0.0, 1.0, 0.0, 0.0, 0.0, 0.0);
    let weekday = iso_weekday(jan1);
    let first = add_days(jan1, 4.0 - weekday + if weekday > 4.0 { 7.0 } else { 0.0 });
    let zone_delta = (utc_offset(first) - utc_offset(thursday)) * MINUTE;
    let weeks = (thursday.0 - first.0 - zone_delta) / WEEK;
    (if weeks < 0.0 { weeks.ceil() + 0.0 } else { weeks.floor() }) + 1.0
}

/// The text of a `[literal]` at the start of `s`: up to the first `]`, which must not come first.
fn literal(s: &str) -> Option<&str> {
    let end = s.strip_prefix('[')?.find(']')?;
    (end > 0).then(|| &s[..end + 2])
}

/// Replaces each match of `tokens`, tried in order at each place, or of a `[literal]`.
fn replace(s: &str, tokens: &[&str], mut with: impl FnMut(&str) -> String) -> String {
    let mut out = String::with_capacity(s.len());
    let mut at = 0;
    while let Some(c) = s[at..].chars().next() {
        let rest = &s[at..];
        let found = literal(rest).or_else(|| tokens.iter().copied().find(|t| rest.starts_with(t)));
        match found {
            Some(token) => {
                out += &with(token);
                at += token.len();
            }
            None => {
                out.push(c);
                at += c.len_utf8();
            }
        }
    }
    out
}

const ADVANCED: [&str; 16] = ["Q", "wo", "ww", "w", "WW", "W", "zzz", "z", "gggg", "GGGG", "Do", "X", "x", "kk", "k", "S"];
const FORMAT: [&str; 25] = [
    "YYYY", "YY", "MMMM", "MMM", "MM", "M", "DD", "D", "dddd", "ddd", "dd", "d", "HH", "H", "hh", "h", "a", "A", "mm", "m", "ss", "s", "ZZ",
    "Z", "SSS",
];
const DEFAULT_FORMAT: &str = "YYYY-MM-DDTHH:mm:ssZ";

// Returns None for the week-of-year and time zone name tokens, which need dayjs plugins Mermaid
// does not load and so fail there.
pub fn format(date: Date, template: &str) -> Option<String> {
    if !date.valid() {
        return Some("Invalid Date".into());
    }
    let s = if template.is_empty() { DEFAULT_FORMAT } else { template };
    if s == "YYYY-MM-DD" {
        return Some(iso_date(date));
    }
    let mut unsupported = false;
    let advanced = replace(s, &ADVANCED, |token| match token {
        "Q" => js::string(((date.month() + 1.0) / 3.0).ceil()),
        "Do" => text!("[{}]", ordinal(date.date())),
        "GGGG" => js::string(week_thursday(date).year()),
        "W" => js::string(iso_week(date)),
        "WW" => pad(iso_week(date), 2),
        "k" => js::string(if date.hours() == 0.0 { 24.0 } else { date.hours() }),
        "kk" => pad(if date.hours() == 0.0 { 24.0 } else { date.hours() }, 2),
        "X" => js::string((date.0 / 1000.0).floor()),
        "x" => js::string(date.0),
        "gggg" | "wo" | "w" | "ww" | "z" | "zzz" => {
            unsupported = true;
            token.into()
        }
        _ => token.into(),
    });
    if unsupported {
        return None;
    }
    let short = |name: &str, n: usize| name.get(..n).unwrap_or_default().to_string();
    let hours = date.hours();
    let twelve = if hours % 12.0 == 0.0 { 12.0 } else { hours % 12.0 };
    Some(replace(&advanced, &FORMAT, |token| match token {
        "YY" => {
            let year: Vec<u16> = js::string(date.year()).encode_utf16().collect();
            String::from_utf16_lossy(&year[year.len().saturating_sub(2)..])
        }
        "YYYY" => pad(date.year(), 4),
        "M" => js::string(date.month() + 1.0),
        "MM" => pad(date.month() + 1.0, 2),
        "MMM" => short(name(&MONTHS, date.month()), 3),
        "MMMM" => name(&MONTHS, date.month()).into(),
        "D" => js::string(date.date()),
        "DD" => pad(date.date(), 2),
        "d" => js::string(date.weekday()),
        "dd" => short(name(&WEEKDAYS, date.weekday()), 2),
        "ddd" => short(name(&WEEKDAYS, date.weekday()), 3),
        "dddd" => name(&WEEKDAYS, date.weekday()).into(),
        "H" => js::string(hours),
        "HH" => pad(hours, 2),
        "h" => js::string(twelve),
        "hh" => pad(twelve, 2),
        "a" => (if hours < 12.0 { "am" } else { "pm" }).into(),
        "A" => (if hours < 12.0 { "AM" } else { "PM" }).into(),
        "m" => js::string(date.minutes()),
        "mm" => pad(date.minutes(), 2),
        "s" => js::string(date.seconds()),
        "ss" => pad(date.seconds(), 2),
        "SSS" => pad(date.milliseconds(), 3),
        "Z" => zone(date),
        "ZZ" => zone(date).replacen(':', "", 1),
        literal => literal[1..literal.len() - 1].into(),
    }))
}

pub fn iso_date(date: Date) -> String {
    let year = date.year();
    let month = date.month() + 1.0;
    let day = date.date();
    let year = if (1000.0..=9999.0).contains(&year) { js::string(year) } else { pad(year, 4) };
    let part = |n: f64| text!("{}{}", if n < 10.0 { "-0" } else { "-" }, js::string(n));
    year + &part(month) + &part(day)
}

#[derive(Default)]
struct Fields {
    year: Option<f64>,
    month: Option<f64>,
    day: Option<f64>,
    day_given: bool,
    hours: Option<f64>,
    minutes: Option<f64>,
    seconds: Option<f64>,
    milliseconds: Option<f64>,
    week: Option<f64>,
    offset: Option<f64>,
    afternoon: Option<bool>,
}

#[derive(Clone, Copy)]
enum Read {
    Afternoon(&'static str),
    Quarter,
    Fraction(f64),
    Seconds,
    Minutes,
    Hours,
    Day,
    Ordinal,
    Week,
    Month,
    MonthName(bool),
    Year,
    ShortYear,
    Offset,
}

enum Step {
    Text(String),
    Read(Pattern, Read),
}

// What a token of a format reads.
enum Pattern {
    /// As many digits as there are, within these bounds.
    Digits(usize, usize),
    Other(&'static Regex),
}

impl Pattern {
    fn find<'a>(&self, input: &'a str) -> Option<&'a str> {
        let &Pattern::Digits(least, most) = self else {
            let Pattern::Other(re) = self else { return None };
            return re.find(input).map(|m| m.as_str());
        };
        let mut start = 0;
        loop {
            start += input[start..].find(|c: char| c.is_ascii_digit())?;
            let count = input[start..].bytes().take(most).take_while(u8::is_ascii_digit).count();
            if count >= least {
                return Some(&input[start..start + count]);
            }
            start += count;
        }
    }
}

fn reader(token: &str) -> Option<(Pattern, Read)> {
    let one = || Pattern::Digits(1, 1);
    let two = || Pattern::Digits(2, 2);
    let one_to_two = || Pattern::Digits(1, 2);
    let word = || Pattern::Other(regex!(format!(r"[0-9]*[^\-_:/,(){SPACE}0-9]+")));
    Some(match token {
        "A" => (word(), Read::Afternoon("PM")),
        "a" => (word(), Read::Afternoon("pm")),
        "Q" => (one(), Read::Quarter),
        "S" => (one(), Read::Fraction(100.0)),
        "SS" => (two(), Read::Fraction(10.0)),
        "SSS" => (Pattern::Digits(3, 3), Read::Fraction(1.0)),
        "s" | "ss" => (one_to_two(), Read::Seconds),
        "m" | "mm" => (one_to_two(), Read::Minutes),
        "H" | "h" | "HH" | "hh" => (one_to_two(), Read::Hours),
        "D" => (one_to_two(), Read::Day),
        "DD" => (two(), Read::Day),
        "Do" => (word(), Read::Ordinal),
        "w" => (one_to_two(), Read::Week),
        "ww" => (two(), Read::Week),
        "M" => (one_to_two(), Read::Month),
        "MM" => (two(), Read::Month),
        "MMM" => (word(), Read::MonthName(true)),
        "MMMM" => (word(), Read::MonthName(false)),
        "Y" => (Pattern::Other(regex!(r"[+-]?[0-9]+")), Read::Year),
        "YY" => (two(), Read::ShortYear),
        "YYYY" => (Pattern::Digits(4, 4), Read::Year),
        "Z" | "ZZ" => (Pattern::Other(regex!(r"[+-][0-9][0-9]:?([0-9][0-9])?|Z")), Read::Offset),
        _ => return None,
    })
}

fn read(f: &mut Fields, how: Read, input: &str) -> bool {
    let value = js::number(input);
    match how {
        Read::Afternoon(pm) => f.afternoon = Some(input == pm),
        Read::Quarter => f.month = Some((value - 1.0) * 3.0 + 1.0),
        Read::Fraction(scale) => f.milliseconds = Some(value * scale),
        Read::Seconds => f.seconds = Some(value),
        Read::Minutes => f.minutes = Some(value),
        Read::Hours => f.hours = Some(value),
        Read::Day => f.day = Some(value),
        Read::Week => f.week = Some(value),
        Read::Month => f.month = Some(value),
        Read::Year => f.year = Some(value),
        Read::ShortYear => f.year = Some(value + if value > 68.0 { 1900.0 } else { 2000.0 }),
        Read::Ordinal => {
            let Some(digits) = regex!(r"[0-9]+").find(input) else { return false };
            // dayjs keeps the digits as a string here, so even "0" counts as a day having been given.
            f.day = Some(js::number(digits.as_str()));
            f.day_given = true;
            for i in 1..=31 {
                if ordinal(f64::from(i)) == input {
                    f.day = Some(f64::from(i));
                }
            }
        }
        Read::MonthName(short) => {
            let Some(index) = MONTHS.iter().position(|m| (if short { &m[..3] } else { m }) == input) else { return false };
            f.month = Some(index as f64 + 1.0);
        }
        Read::Offset => {
            if input == "Z" {
                f.offset = Some(0.0);
                return true;
            }
            let parts: Vec<&str> = regex!(r"[+-]|[0-9][0-9]").find_iter(input).map(|m| m.as_str()).collect();
            let part = |i: usize| parts.get(i).map_or(f64::NAN, |p| js::number(p));
            let second = part(2);
            let minutes = part(1) * 60.0 + if second.is_nan() || second == 0.0 { 0.0 } else { second };
            f.offset = Some(if minutes == 0.0 {
                0.0
            } else if parts.first() == Some(&"+") {
                -minutes
            } else {
                minutes
            });
        }
    }
    true
}

/// The tokens of a parse format, in order; characters that are none are left out.
fn format_tokens(template: &str) -> Vec<&str> {
    const NAMED: [&str; 29] = [
        "A", "a", "Q", "YYYY", "YY", "Y", "ww", "w", "MMMM", "MMM", "MM", "M", "Do", "DD", "D", "hh", "h", "HH", "H", "mm", "m", "ss", "s",
        "SSS", "SS", "S", "z", "ZZ", "Z",
    ];
    let separator = |c: char| matches!(c, '-' | '_' | ':' | '/' | '.' | ',' | '(' | ')') || js::is_space(c);
    let mut out = Vec::new();
    let mut at = 0;
    while let Some(c) = template[at..].chars().next() {
        let rest = &template[at..];
        let bracket = rest.strip_prefix('[').and_then(|inner| {
            let inner = &inner[..inner.find('[').unwrap_or(inner.len())];
            inner.rfind(']').map(|end| &rest[..end + 2])
        });
        let found = bracket
            .or_else(|| {
                let end = rest.find(|c: char| !separator(c)).unwrap_or(rest.len());
                (end > 0).then(|| &rest[..end])
            })
            .or_else(|| NAMED.iter().copied().find(|t| rest.starts_with(t)));
        match found {
            Some(token) => {
                out.push(token);
                at += token.len();
            }
            None => at += c.len_utf8(),
        }
    }
    out
}

fn compile(template: &str) -> Option<Vec<Step>> {
    // dayjs expands localized tokens through a locale table the English locale does not have, and fails.
    if replace(template, &[], |_| String::new()).contains(['L', 'l']) {
        return None;
    }
    let tokens = format_tokens(template);
    if tokens.is_empty() {
        return None;
    }
    Some(
        tokens
            .into_iter()
            .map(|token| match reader(token) {
                Some((re, how)) => Step::Read(re, how),
                None => {
                    let token = token.strip_prefix('[').unwrap_or(token);
                    Step::Text(token.strip_suffix(']').unwrap_or(token).into())
                }
            })
            .collect(),
    )
}

/// The byte at which `s` has `units` UTF-16 code units before it, or its end.
fn at16(s: &str, units: usize) -> usize {
    let mut count = 0;
    for (at, c) in s.char_indices() {
        if count >= units {
            return at;
        }
        count += c.len_utf16();
    }
    s.len()
}

fn truthy(value: Option<f64>) -> Option<f64> {
    value.filter(|&v| v != 0.0 && !v.is_nan())
}

fn loose(input: &str, template: &str, now: Date) -> Option<Date> {
    if template == "x" || template == "X" {
        return Some(Date::at(if template == "X" { 1000.0 } else { 1.0 } * js::number(input)));
    }
    let steps = compile(template)?;
    let mut f = Fields::default();
    let mut rest = input.to_string();
    let mut start = 0;
    for step in &steps {
        let (re, how) = match step {
            Step::Text(text) => {
                start += js::len16(text);
                continue;
            }
            Step::Read(re, how) => (re, *how),
        };
        let found = re.find(&rest[at16(&rest, start)..])?.to_string();
        if !read(&mut f, how, &found) {
            return None;
        }
        // dayjs drops the first occurrence of the matched text, wherever it is, and does not move `start`.
        rest = rest.replacen(&found, "", 1);
    }
    if let (Some(afternoon), Some(hours)) = (f.afternoon, f.hours.as_mut()) {
        if afternoon {
            if *hours < 12.0 {
                *hours += 12.0;
            }
        } else if *hours == 12.0 {
            *hours = 0.0;
        }
    }
    let day = if f.day_given || truthy(f.day).is_some() {
        f.day.unwrap_or(f64::NAN)
    } else if truthy(f.year).is_none() && truthy(f.month).is_none() {
        now.date()
    } else {
        1.0
    };
    let year = truthy(f.year).unwrap_or_else(|| now.year());
    let mut month = 0.0;
    if !(truthy(f.year).is_some() && truthy(f.month).is_none()) {
        month = f.month.filter(|&m| m > 0.0).map_or_else(|| now.month(), |m| m - 1.0);
    }
    let or_zero = |v: Option<f64>| truthy(v).unwrap_or(0.0);
    let (hours, minutes, seconds, ms) = (or_zero(f.hours), or_zero(f.minutes), or_zero(f.seconds), or_zero(f.milliseconds));
    if let Some(offset) = f.offset {
        return Some(Date::utc(year, month, day, hours, minutes, seconds, ms + offset * 60000.0));
    }
    // Applying a week number needs a dayjs plugin Mermaid does not load.
    if truthy(f.week).is_some() {
        return None;
    }
    Some(Date::local(year, month, day, hours, minutes, seconds, ms))
}

/// Parses the way `dayjs(input, format, true)` does. `now` supplies the fields the format leaves out.
pub fn parse_strict(input: &str, template: &str, now: Date) -> Option<Date> {
    loose(input, template, now).filter(|&date| date.valid() && format(date, template).as_deref() == Some(input))
}
