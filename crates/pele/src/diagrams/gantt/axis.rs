//! Time axis support, following d3-time and d3-time-format (English locale, local time), which Mermaid uses:
//! the `axisFormat` specifiers, tick intervals with d3's `every` rule, and its choice of automatic ticks.

use super::dates::{MONTHS, WEEKDAYS, name};
use super::time::{DAY, Date, HOUR, MINUTE, SECOND};
use crate::js;

const WEEK: f64 = 7.0 * DAY;
const MONTH: f64 = 30.0 * DAY;
const YEAR: f64 = 365.0 * DAY;

#[derive(Debug, Clone, Copy, PartialEq)]
enum TickUnit {
    Millisecond,
    Second,
    Minute,
    Hour,
    Day,
    Week(f64),
    Month,
    Year,
}

impl TickUnit {
    fn floor(self, d: &mut Date) {
        match self {
            TickUnit::Millisecond => {}
            TickUnit::Second => d.set_time(d.0 - d.milliseconds()),
            TickUnit::Minute => d.set_time(d.0 - d.milliseconds() - d.seconds() * SECOND),
            TickUnit::Hour => d.set_time(d.0 - d.milliseconds() - d.seconds() * SECOND - d.minutes() * MINUTE),
            TickUnit::Day => start_of_day(d),
            TickUnit::Week(start) => {
                d.set_date(d.date() - (d.weekday() + 7.0 - start) % 7.0);
                start_of_day(d);
            }
            TickUnit::Month => {
                d.set_date(1.0);
                start_of_day(d);
            }
            TickUnit::Year => {
                d.set_month(0.0, Some(1.0));
                start_of_day(d);
            }
        }
    }

    fn offset(self, d: &mut Date, step: f64) {
        match self {
            TickUnit::Millisecond => d.set_time(d.0 + step),
            TickUnit::Second => d.set_time(d.0 + step * SECOND),
            TickUnit::Minute => d.set_time(d.0 + step * MINUTE),
            TickUnit::Hour => d.set_time(d.0 + step * HOUR),
            TickUnit::Day => d.set_date(d.date() + step),
            TickUnit::Week(_) => d.set_date(d.date() + step * 7.0),
            TickUnit::Month => d.set_month(d.month() + step, None),
            TickUnit::Year => d.set_full_year(d.year() + step),
        }
    }

    // The value d3 tests against a step: a tick falls where it is a multiple of the step.
    fn field(self, d: Date) -> f64 {
        match self {
            TickUnit::Second => d.utc_seconds(),
            TickUnit::Minute => d.minutes(),
            TickUnit::Hour => d.hours(),
            TickUnit::Day => d.date() - 1.0,
            TickUnit::Month => d.month(),
            _ => f64::NAN,
        }
    }

    // How many values `field` cycles through, which bounds how far apart filtered ticks can be.
    fn cycle(self) -> f64 {
        match self {
            TickUnit::Second | TickUnit::Minute => 60.0,
            TickUnit::Hour => 24.0,
            TickUnit::Day => 31.0,
            TickUnit::Month => 12.0,
            _ => f64::INFINITY,
        }
    }

    fn ms(self) -> f64 {
        match self {
            TickUnit::Millisecond => 1.0,
            TickUnit::Second => SECOND,
            TickUnit::Minute => MINUTE,
            TickUnit::Hour => HOUR,
            TickUnit::Day => DAY,
            TickUnit::Week(_) => WEEK,
            TickUnit::Month => MONTH,
            TickUnit::Year => YEAR,
        }
    }
}

fn start_of_day(d: &mut Date) {
    d.set_hours(0.0, 0.0, 0.0, 0.0);
}

// Whole units between two floored dates, discounting a change of UTC offset between them.
fn span(start: Date, end: Date, unit: f64) -> f64 {
    ((end.0 - start.0 - (end.timezone_offset() - start.timezone_offset()) * MINUTE) / unit).floor()
}

/// The interval d3's `unit.every(step)` gives.
struct Calendar {
    unit: TickUnit,
    step: f64,
    // Where a week interval counts its steps from.
    epoch: Date,
}

impl Calendar {
    fn every(unit: TickUnit, step: f64) -> Calendar {
        let mut epoch = Date(0.0);
        unit.floor(&mut epoch);
        Calendar { unit, step, epoch }
    }

    fn test(&self, d: Date) -> bool {
        self.unit.field(d) % self.step == 0.0
    }

    fn floor(&self, d: &mut Date) {
        let (unit, step) = (self.unit, self.step);
        if step <= 1.0 {
            return unit.floor(d);
        }
        match unit {
            TickUnit::Millisecond => d.set_time((d.0 / step).floor() * step),
            TickUnit::Year => {
                d.set_full_year((d.year() / step).floor() * step);
                unit.floor(d);
            }
            TickUnit::Week(_) => {
                unit.floor(d);
                unit.offset(d, -span(self.epoch, *d, WEEK).rem_euclid(step));
            }
            _ => {
                // Date overflow makes the field NaN, which can never match the interval.
                unit.floor(d);
                while d.0.is_finite() && !self.test(*d) {
                    d.set_time(d.0 - 1.0);
                    unit.floor(d);
                }
            }
        }
    }

    fn offset(&self, d: &mut Date, n: f64) {
        let (unit, step) = (self.unit, self.step);
        if step <= 1.0 {
            return unit.offset(d, n);
        }
        match unit {
            TickUnit::Millisecond | TickUnit::Year | TickUnit::Week(_) => unit.offset(d, n * step),
            _ => {
                let mut i = 0.0;
                while i < n && d.0.is_finite() {
                    unit.offset(d, 1.0);
                    while d.0.is_finite() && !self.test(*d) {
                        unit.offset(d, 1.0);
                    }
                    i += 1.0;
                }
            }
        }
    }
}

// Ticks from start to stop inclusive, or None when there would be more than `limit`.
fn range(calendar: &Calendar, start: f64, stop: f64, limit: f64) -> Option<Vec<f64>> {
    let mut d = Date::at(start - 1.0);
    calendar.floor(&mut d);
    calendar.offset(&mut d, 1.0);
    calendar.floor(&mut d);
    let mut out = Vec::new();
    let mut previous = f64::NEG_INFINITY;
    while d.0 <= stop && d.0 > previous {
        if out.len() as f64 >= limit {
            return None;
        }
        previous = d.0;
        out.push(previous);
        calendar.offset(&mut d, 1.0);
        calendar.floor(&mut d);
    }
    Some(out)
}

fn tick_step(start: f64, stop: f64, count: f64) -> f64 {
    let step = (stop - start) / count.max(0.0);
    let power = step.log10().floor();
    let error = step / 10f64.powf(power);
    let factor = if error >= 50f64.sqrt() {
        10.0
    } else if error >= 10f64.sqrt() {
        5.0
    } else if error >= std::f64::consts::SQRT_2 {
        2.0
    } else {
        1.0
    };
    10f64.powf(power) * factor
}

const AUTO: [(TickUnit, f64, f64); 18] = [
    (TickUnit::Second, 1.0, SECOND),
    (TickUnit::Second, 5.0, 5.0 * SECOND),
    (TickUnit::Second, 15.0, 15.0 * SECOND),
    (TickUnit::Second, 30.0, 30.0 * SECOND),
    (TickUnit::Minute, 1.0, MINUTE),
    (TickUnit::Minute, 5.0, 5.0 * MINUTE),
    (TickUnit::Minute, 15.0, 15.0 * MINUTE),
    (TickUnit::Minute, 30.0, 30.0 * MINUTE),
    (TickUnit::Hour, 1.0, HOUR),
    (TickUnit::Hour, 3.0, 3.0 * HOUR),
    (TickUnit::Hour, 6.0, 6.0 * HOUR),
    (TickUnit::Hour, 12.0, 12.0 * HOUR),
    (TickUnit::Day, 1.0, DAY),
    (TickUnit::Day, 2.0, 2.0 * DAY),
    (TickUnit::Week(0.0), 1.0, WEEK),
    (TickUnit::Month, 1.0, MONTH),
    (TickUnit::Month, 3.0, 3.0 * MONTH),
    (TickUnit::Year, 1.0, YEAR),
];

/// About `count` ticks at round times, chosen the way d3's time scale chooses them.
pub fn auto_ticks(start: f64, stop: f64, count: f64) -> Vec<f64> {
    let target = (stop - start) / count;
    let i = AUTO.iter().position(|&(_, _, ms)| ms > target || target.is_nan()).unwrap_or(AUTO.len());
    let calendar = if i == AUTO.len() {
        Calendar::every(TickUnit::Year, js::max(1.0, tick_step(start / YEAR, stop / YEAR, count)))
    } else if i == 0 {
        Calendar::every(TickUnit::Millisecond, js::max(tick_step(start, stop, count), 1.0))
    } else {
        let (unit, step, _) = AUTO[if target / AUTO[i - 1].2 < AUTO[i].2 / target { i - 1 } else { i }];
        Calendar::every(unit, step)
    };
    range(&calendar, start, stop, 4.0 * count + 8.0).unwrap_or_default()
}

const WEEK_STARTS: [&str; 7] = ["sunday", "monday", "tuesday", "wednesday", "thursday", "friday", "saturday"];

/// Ticks for a `tickInterval` such as `1week`, or None when it is not one or asks for more than `limit`.
pub fn interval_ticks(interval: &str, weekday: &str, start: f64, stop: f64, limit: f64) -> Option<Vec<f64>> {
    let digits = interval.bytes().take_while(u8::is_ascii_digit).count();
    if digits == 0 || interval.starts_with('0') {
        return None;
    }
    let week_start = WEEK_STARTS.iter().position(|&day| day == weekday).unwrap_or(0) as f64;
    let unit = match &interval[digits..] {
        "millisecond" => TickUnit::Millisecond,
        "second" => TickUnit::Second,
        "minute" => TickUnit::Minute,
        "hour" => TickUnit::Hour,
        "day" => TickUnit::Day,
        "week" => TickUnit::Week(week_start),
        "month" => TickUnit::Month,
        _ => return None,
    };
    let step = js::parse_int(&interval[..digits], 10);
    let calendar = Calendar::every(unit, step);
    if (stop - start) / (step.min(unit.cycle()) * unit.ms()) > limit {
        return None;
    }
    range(&calendar, start, stop, limit)
}

fn pad(value: f64, fill: &str, width: usize) -> String {
    let negative = value < 0.0;
    let digits = js::string(if negative { -value } else { value });
    let n = js::len16(&digits);
    let digits = if n < width { fill.repeat(width - n) + &digits } else { digits };
    if negative { text!("-{digits}") } else { digits }
}

fn floored(date: Date, unit: TickUnit) -> Date {
    let mut d = date;
    unit.floor(&mut d);
    d
}

// Weeks since the last `weekStart` day before the year began, which is d3's %U and %W.
fn week_of_year(date: Date, week_start: f64) -> f64 {
    let week = TickUnit::Week(week_start);
    let year_start = floored(date, TickUnit::Year);
    span(floored(Date::at(year_start.0 - 1.0), week), floored(date, week), WEEK)
}

// The Thursday that decides which ISO week and ISO year a date belongs to.
fn iso_thursday(date: Date) -> Date {
    let thursday = TickUnit::Week(4.0);
    let day = date.weekday();
    let on = day >= 4.0 || day == 0.0;
    let mut d = floored(if on { date } else { Date::at(date.0 - 1.0) }, thursday);
    if !on {
        thursday.offset(&mut d, 1.0);
        thursday.floor(&mut d);
    }
    d
}

/// Formats a date with a d3 time format specifier such as `%Y-%m-%d`.
pub fn time_format(specifier: &str, date: Date) -> String {
    let mut out = String::new();
    let mut chars = specifier.chars();
    while let Some(c) = chars.next() {
        if c != '%' {
            out.push(c);
            continue;
        }
        let mut c = chars.next();
        let fill = match c {
            Some('-') => Some(""),
            Some('_') => Some(" "),
            Some('0') => Some("0"),
            _ => None,
        };
        let fill = match fill {
            Some(fill) => {
                c = chars.next();
                fill
            }
            None if c == Some('e') => " ",
            None => "0",
        };
        if let Some(c) = c {
            out += &directive(c, date, fill);
        }
    }
    out
}

fn directive(c: char, d: Date, p: &str) -> String {
    let short = |s: &str| s.get(..3).unwrap_or_default().to_string();
    match c {
        'a' => short(name(&WEEKDAYS, d.weekday())),
        'A' => name(&WEEKDAYS, d.weekday()).into(),
        'b' => short(name(&MONTHS, d.month())),
        'B' => name(&MONTHS, d.month()).into(),
        'c' => time_format("%x, %X", d),
        'd' | 'e' => pad(d.date(), p, 2),
        'f' => pad(d.milliseconds(), p, 3) + "000",
        'g' => pad(iso_thursday(d).year() % 100.0, p, 2),
        'G' => pad(iso_thursday(d).year() % 10000.0, p, 4),
        'H' => pad(d.hours(), p, 2),
        'I' => {
            let h = d.hours() % 12.0;
            pad(if h == 0.0 || h.is_nan() { 12.0 } else { h }, p, 2)
        }
        'j' => pad(1.0 + span(floored(d, TickUnit::Year), floored(d, TickUnit::Day), DAY), p, 3),
        'L' => pad(d.milliseconds(), p, 3),
        'm' => pad(d.month() + 1.0, p, 2),
        'M' => pad(d.minutes(), p, 2),
        'p' => (if d.hours() >= 12.0 { "PM" } else { "AM" }).into(),
        'q' => js::string(1.0 + (d.month() / 3.0).floor()),
        'Q' => js::string(d.0),
        's' => js::string((d.0 / 1000.0).floor()),
        'S' => pad(d.seconds(), p, 2),
        'u' => js::string(if d.weekday() == 0.0 || d.weekday().is_nan() { 7.0 } else { d.weekday() }),
        'U' => pad(week_of_year(d, 0.0), p, 2),
        'V' => {
            let thursday = iso_thursday(d);
            let year_start = floored(thursday, TickUnit::Year);
            let first = floored(year_start, TickUnit::Week(4.0));
            pad(span(first, thursday, WEEK) + if year_start.weekday() == 4.0 { 1.0 } else { 0.0 }, p, 2)
        }
        'w' => js::string(d.weekday()),
        'W' => pad(week_of_year(d, 1.0), p, 2),
        'x' => time_format("%-m/%-d/%Y", d),
        'X' => time_format("%-I:%M:%S %p", d),
        'y' => pad(d.year() % 100.0, p, 2),
        'Y' => pad(d.year() % 10000.0, p, 4),
        'Z' => {
            let z = d.timezone_offset();
            let abs = z.abs();
            text!("{}{}{}", if z > 0.0 { '-' } else { '+' }, pad((abs / 60.0).floor(), "0", 2), pad(abs % 60.0, "0", 2))
        }
        c => c.into(),
    }
}
