//! JavaScript's `Date` as V8 implements it: a time value in milliseconds, its fields in local
//! time, the setters with their overflow rules, and `new Date(string)`.

use crate::js;
use crate::types::ZoneOffset;
use crate::util::hash::HashMap;
use std::cell::RefCell;

pub const SECOND: f64 = 1000.0;
pub const MINUTE: f64 = 60.0 * SECOND;
pub const HOUR: f64 = 60.0 * MINUTE;
pub const DAY: f64 = 24.0 * HOUR;
const MAX_TIME: f64 = 8.64e15;
// V8 converts a local time to UTC only within ten days of the range of a time value.
const MAX_LOCAL: f64 = MAX_TIME + 864e6;

thread_local! {
    static ZONE: RefCell<Option<HostZone>> = const { RefCell::new(None) };
}

/// The host's time zone, and the offsets it gave: a chart asks for the same few many times.
struct HostZone {
    offset: ZoneOffset,
    known: HashMap<u64, f64>,
}

/// Reads and writes local times in the host's time zone while `run` draws.
pub fn in_zone<T>(zone: Option<ZoneOffset>, run: impl FnOnce() -> T) -> T {
    struct Restore(Option<HostZone>);
    impl Drop for Restore {
        fn drop(&mut self) {
            ZONE.set(self.0.take());
        }
    }
    let _restore = Restore(ZONE.replace(zone.map(|offset| HostZone { offset, known: HashMap::default() })));
    run()
}

fn zone_offset(utc: f64) -> f64 {
    let known = ZONE.with_borrow(|zone| zone.as_ref().map_or(Some(0.0), |zone| zone.known.get(&utc.to_bits()).copied()));
    known.unwrap_or_else(|| {
        // Not borrowed while the host runs.
        let offset = ZONE.with_borrow(|zone| zone.as_ref().map(|zone| zone.offset.clone())).map_or(0.0, |offset| offset(utc));
        ZONE.with_borrow_mut(|zone| zone.as_mut().map(|zone| zone.known.insert(utc.to_bits(), offset)));
        offset
    })
}

// A local time that a change of the clocks repeats is its first, and one that it skips is read
// with the offset from before the change.
fn to_utc(local: f64) -> f64 {
    let (before, after) = (zone_offset(local - DAY), zone_offset(local + DAY));
    if before == after || zone_offset(local - before) == before || zone_offset(local - after) != after {
        local - before
    } else {
        local - after
    }
}

/// The current time, for a host that gives none.
pub fn now() -> f64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0.0, |d| d.as_millis() as f64)
}

fn time_clip(t: f64) -> f64 {
    if t.is_finite() && t.abs() <= MAX_TIME { t.trunc() + 0.0 } else { f64::NAN }
}

fn integer(x: f64) -> f64 {
    if x.is_nan() { 0.0 } else { x.trunc() + 0.0 }
}

/// V8's `MakeDay`, with its limits on the year and the month.
fn make_day(year: f64, month: f64, date: f64) -> f64 {
    if !((-1e6..=1e6).contains(&year) && (-1e7..=1e7).contains(&month) && date.is_finite()) {
        return f64::NAN;
    }
    let mut y = year as i64;
    let mut m = month as i64;
    y += m / 12;
    m %= 12;
    if m < 0 {
        m += 12;
        y -= 1;
    }
    const DELTA: i64 = 399_999;
    let from = |y: i64| 365 * (y + DELTA) + (y + DELTA) / 4 - (y + DELTA) / 100 + (y + DELTA) / 400;
    let leap = !(y % 4 != 0 || (y % 100 == 0 && y % 400 != 0));
    const COMMON: [i64; 12] = [0, 31, 59, 90, 120, 151, 181, 212, 243, 273, 304, 334];
    const LEAP: [i64; 12] = [0, 31, 60, 91, 121, 152, 182, 213, 244, 274, 305, 335];
    let days = from(y) - from(1970) + if leap { LEAP[m as usize] } else { COMMON[m as usize] };
    (days - 1) as f64 + integer(date)
}

fn make_time(h: f64, m: f64, s: f64, ms: f64) -> f64 {
    if !(h.is_finite() && m.is_finite() && s.is_finite() && ms.is_finite()) {
        return f64::NAN;
    }
    integer(h) * HOUR + integer(m) * MINUTE + integer(s) * SECOND + integer(ms)
}

fn make_date(day: f64, time: f64) -> f64 {
    if day.is_finite() && time.is_finite() { time + day * DAY } else { f64::NAN }
}

fn full_year(year: f64) -> f64 {
    let y = integer(year);
    if !year.is_nan() && (0.0..=99.0).contains(&y) { 1900.0 + y } else { year }
}

/// A local time to a date, as the setters do.
fn from_local(local: f64) -> Date {
    Date(if (-MAX_LOCAL..=MAX_LOCAL).contains(&local) { time_clip(to_utc(local)) } else { f64::NAN })
}

struct Fields {
    year: i64,
    month: i64,
    date: i64,
    days: i64,
    in_day: i64,
}

/// A time value, NaN when the date is invalid.
#[derive(Debug, Clone, Copy, PartialEq, PartialOrd)]
pub struct Date(pub f64);

impl Date {
    /// `new Date(year, month, …)`, in local time.
    pub fn local(year: f64, month: f64, date: f64, h: f64, m: f64, s: f64, ms: f64) -> Date {
        from_local(make_date(make_day(full_year(year), month, date), make_time(h, m, s, ms)))
    }

    /// `new Date(Date.UTC(year, month, …))`.
    pub fn utc(year: f64, month: f64, date: f64, h: f64, m: f64, s: f64, ms: f64) -> Date {
        Date(time_clip(make_date(make_day(full_year(year), month, date), make_time(h, m, s, ms))))
    }

    /// `new Date(t)` for a number.
    pub fn at(t: f64) -> Date {
        Date(time_clip(t))
    }

    pub fn valid(self) -> bool {
        !self.0.is_nan()
    }

    fn fields(self) -> Option<Fields> {
        if !self.valid() {
            return None;
        }
        let local = self.0 + zone_offset(self.0);
        let days = (local / DAY).floor() as i64;
        let in_day = local as i64 - days * DAY as i64;
        let z = days + 719_468;
        let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
        let doe = z - era * 146_097;
        let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
        let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
        let mp = (5 * doy + 2) / 153;
        let date = doy - (153 * mp + 2) / 5 + 1;
        let month = if mp < 10 { mp + 2 } else { mp - 10 };
        let year = yoe + era * 400 + i64::from(month <= 1);
        Some(Fields { year, month, date, days, in_day })
    }

    fn field(self, get: impl Fn(&Fields) -> i64) -> f64 {
        self.fields().map_or(f64::NAN, |f| get(&f) as f64)
    }

    pub fn year(self) -> f64 {
        self.field(|f| f.year)
    }

    pub fn month(self) -> f64 {
        self.field(|f| f.month)
    }

    pub fn date(self) -> f64 {
        self.field(|f| f.date)
    }

    pub fn weekday(self) -> f64 {
        self.field(|f| (f.days + 4).rem_euclid(7))
    }

    pub fn hours(self) -> f64 {
        self.field(|f| f.in_day / 3_600_000)
    }

    pub fn minutes(self) -> f64 {
        self.field(|f| f.in_day / 60_000 % 60)
    }

    pub fn seconds(self) -> f64 {
        self.field(|f| f.in_day / 1000 % 60)
    }

    pub fn milliseconds(self) -> f64 {
        self.field(|f| f.in_day % 1000)
    }

    pub fn utc_seconds(self) -> f64 {
        if self.valid() { (self.0.rem_euclid(MINUTE) / SECOND).floor() } else { f64::NAN }
    }

    /// `getTimezoneOffset()`, in minutes.
    pub fn timezone_offset(self) -> f64 {
        if self.valid() { -zone_offset(self.0) / MINUTE + 0.0 } else { f64::NAN }
    }

    pub fn set_time(&mut self, t: f64) {
        self.0 = time_clip(t);
    }

    pub fn set_date(&mut self, date: f64) {
        if let Some(f) = self.fields() {
            *self = from_local(make_date(make_day(f.year as f64, f.month as f64, date), f.in_day as f64));
        }
    }

    pub fn set_month(&mut self, month: f64, date: Option<f64>) {
        if let Some(f) = self.fields() {
            let date = date.unwrap_or(f.date as f64);
            *self = from_local(make_date(make_day(f.year as f64, month, date), f.in_day as f64));
        }
    }

    // Unlike the other setters, this one gives an invalid date a value: the year's first day.
    pub fn set_full_year(&mut self, year: f64) {
        let (month, date, in_day) = self.fields().map_or((0, 1, 0), |f| (f.month, f.date, f.in_day));
        *self = from_local(make_date(make_day(year, month as f64, date as f64), in_day as f64));
    }

    pub fn set_hours(&mut self, h: f64, m: f64, s: f64, ms: f64) {
        if let Some(f) = self.fields() {
            *self = from_local(make_date(f.days as f64, make_time(h, m, s, ms)));
        }
    }

    /// `new Date(string)`, with V8's parser: the ISO format, and then whatever the legacy parser
    /// makes of the rest.
    pub fn parse(text: &str) -> Date {
        let units: Vec<u16> = text.encode_utf16().collect();
        let Some(out) = parse_fields(&units) else { return Date(f64::NAN) };
        let date = make_date(make_day(out[0], out[1], out[2]), make_time(out[3], out[4], out[5], out[6]));
        Date(if out[7].is_nan() {
            if !(-MAX_LOCAL..=MAX_LOCAL).contains(&date) {
                return Date(f64::NAN);
            }
            time_clip(to_utc(date))
        } else {
            let date = date - out[7] * 1000.0;
            if !(-MAX_TIME..=MAX_TIME).contains(&date) {
                return Date(f64::NAN);
            }
            time_clip(date)
        })
    }
}

// What follows is V8's DateParser (src/date/dateparser*.h, dateparser.cc), which reads UTF-16 code units.

const NONE: i32 = i32::MAX;
const MAX_SIGNIFICANT_DIGITS: usize = 9;

fn between(x: i32, lo: i32, hi: i32) -> bool {
    lo <= x && x <= hi
}

fn white_space(c: u32) -> bool {
    char::from_u32(c).is_some_and(|c| js::is_space(c) && !matches!(c, '\n' | '\r' | '\u{2028}' | '\u{2029}'))
}

fn white_space_or_line_end(c: u32) -> bool {
    char::from_u32(c).is_some_and(js::is_space)
}

#[derive(Clone, Copy, PartialEq)]
enum Keyword {
    Invalid,
    MonthName,
    TimeZoneName,
    TimeSeparator,
    AmPm,
}

#[derive(Clone, Copy, PartialEq)]
enum Token {
    Invalid,
    Unknown,
    WhiteSpace,
    Number { value: i32, length: usize },
    Symbol(u8),
    End,
    Keyword { kind: Keyword, value: i32, length: usize },
}

impl Token {
    fn is_number(self) -> bool {
        matches!(self, Token::Number { .. })
    }

    fn number(self) -> i32 {
        if let Token::Number { value, .. } = self { value } else { 0 }
    }

    fn is_fixed_length_number(self, n: usize) -> bool {
        matches!(self, Token::Number { length, .. } if length == n)
    }

    fn is_symbol(self, c: u8) -> bool {
        self == Token::Symbol(c)
    }

    fn is_sign(self) -> bool {
        matches!(self, Token::Symbol(b'+' | b'-'))
    }

    fn sign(self) -> i32 {
        if self.is_symbol(b'-') { -1 } else { 1 }
    }

    fn is_keyword(self, kind: Keyword) -> bool {
        matches!(self, Token::Keyword { kind: k, .. } if k == kind)
    }

    fn is_z(self) -> bool {
        matches!(self, Token::Keyword { kind: Keyword::TimeZoneName, value: 0, length: 1 })
    }
}

const KEYWORDS: [([u8; 3], Keyword, i32); 27] = [
    (*b"jan", Keyword::MonthName, 1),
    (*b"feb", Keyword::MonthName, 2),
    (*b"mar", Keyword::MonthName, 3),
    (*b"apr", Keyword::MonthName, 4),
    (*b"may", Keyword::MonthName, 5),
    (*b"jun", Keyword::MonthName, 6),
    (*b"jul", Keyword::MonthName, 7),
    (*b"aug", Keyword::MonthName, 8),
    (*b"sep", Keyword::MonthName, 9),
    (*b"oct", Keyword::MonthName, 10),
    (*b"nov", Keyword::MonthName, 11),
    (*b"dec", Keyword::MonthName, 12),
    (*b"am\0", Keyword::AmPm, 0),
    (*b"pm\0", Keyword::AmPm, 12),
    (*b"ut\0", Keyword::TimeZoneName, 0),
    (*b"utc", Keyword::TimeZoneName, 0),
    (*b"z\0\0", Keyword::TimeZoneName, 0),
    (*b"gmt", Keyword::TimeZoneName, 0),
    (*b"cdt", Keyword::TimeZoneName, -5),
    (*b"cst", Keyword::TimeZoneName, -6),
    (*b"edt", Keyword::TimeZoneName, -4),
    (*b"est", Keyword::TimeZoneName, -5),
    (*b"mdt", Keyword::TimeZoneName, -6),
    (*b"mst", Keyword::TimeZoneName, -7),
    (*b"pdt", Keyword::TimeZoneName, -7),
    (*b"pst", Keyword::TimeZoneName, -8),
    (*b"t\0\0", Keyword::TimeSeparator, 0),
];

fn lookup(prefix: [u32; 3], length: usize) -> (Keyword, i32) {
    KEYWORDS
        .iter()
        .find(|(word, kind, _)| word.iter().zip(prefix).all(|(&a, b)| u32::from(a) == b) && (length <= 3 || *kind == Keyword::MonthName))
        .map_or((Keyword::Invalid, 0), |&(_, kind, value)| (kind, value))
}

struct Scanner<'a> {
    units: &'a [u16],
    at: usize,
    next: Token,
}

impl<'a> Scanner<'a> {
    fn new(units: &'a [u16]) -> Self {
        let mut scanner = Scanner { units, at: 0, next: Token::End };
        scanner.next = scanner.scan();
        scanner
    }

    fn ch(&self) -> u32 {
        self.units.get(self.at).map_or(0, |&c| u32::from(c))
    }

    fn scan(&mut self) -> Token {
        let start = self.at;
        let c = self.ch();
        if c == 0 {
            return Token::End;
        }
        if (0x30..=0x39).contains(&c) {
            while self.ch() == 0x30 {
                self.at += 1;
            }
            let mut value = 0;
            let mut digits = 0;
            while (0x30..=0x39).contains(&self.ch()) {
                if digits < MAX_SIGNIFICANT_DIGITS {
                    value = value * 10 + (self.ch() - 0x30) as i32;
                }
                digits += 1;
                self.at += 1;
            }
            return Token::Number { value, length: self.at - start };
        }
        if let Some(&symbol) = b":-+.)".iter().find(|&&s| u32::from(s) == c) {
            self.at += 1;
            return Token::Symbol(symbol);
        }
        if c >= u32::from(b'A') && !white_space(c) {
            let mut prefix = [0; 3];
            let mut length = 0;
            while self.ch() >= u32::from(b'A') && !white_space(self.ch()) {
                if length < 3 {
                    prefix[length] = self.ch() | 0x20;
                }
                length += 1;
                self.at += 1;
            }
            let (kind, value) = lookup(prefix, length);
            return Token::Keyword { kind, value, length };
        }
        if white_space_or_line_end(c) {
            self.at += 1;
            return Token::WhiteSpace;
        }
        if c == u32::from(b'(') {
            let mut balance = 0;
            loop {
                match self.ch() {
                    0x29 => balance -= 1,
                    0x28 => balance += 1,
                    _ => {}
                }
                self.at += 1;
                if balance <= 0 || self.ch() == 0 {
                    break;
                }
            }
            return Token::Unknown;
        }
        self.at += 1;
        Token::Unknown
    }

    fn next(&mut self) -> Token {
        let token = self.next;
        self.next = self.scan();
        token
    }

    fn peek(&self) -> Token {
        self.next
    }

    fn skip_symbol(&mut self, c: u8) -> bool {
        let found = self.next.is_symbol(c);
        if found {
            self.next = self.scan();
        }
        found
    }
}

fn read_milliseconds(token: Token) -> i32 {
    let Token::Number { value, length } = token else { return 0 };
    match length {
        1 => value * 100,
        2 => value * 10,
        3 => value,
        _ => value / 10_i32.pow(length.min(MAX_SIGNIFICANT_DIGITS) as u32 - 3),
    }
}

struct Zone {
    sign: i32,
    hour: i32,
    minute: i32,
}

impl Zone {
    fn set(&mut self, hours: i32) {
        self.sign = if hours < 0 { -1 } else { 1 };
        self.hour = hours * self.sign;
        self.minute = 0;
    }

    fn set_sign(&mut self, sign: i32) {
        self.sign = if sign < 0 { -1 } else { 1 };
    }

    fn expecting(&self, n: i32) -> bool {
        self.hour != NONE && self.minute == NONE && between(n, 0, 59)
    }

    fn is_utc(&self) -> bool {
        self.hour == 0 && self.minute == 0
    }

    fn write(&self) -> f64 {
        if self.sign == NONE {
            return f64::NAN;
        }
        let hour = if self.hour == NONE { 0 } else { self.hour };
        let minute = if self.minute == NONE { 0 } else { self.minute };
        let seconds = f64::from(hour) * 3600.0 + f64::from(minute) * 60.0;
        if self.sign < 0 { -seconds } else { seconds }
    }
}

#[derive(Default)]
struct Time {
    comp: Vec<i32>,
    hour_offset: Option<i32>,
}

impl Time {
    fn add(&mut self, n: i32) -> bool {
        self.comp.len() < 4 && {
            self.comp.push(n);
            true
        }
    }

    fn add_final(&mut self, n: i32) -> bool {
        if !self.add(n) {
            return false;
        }
        self.comp.resize(4, 0);
        true
    }

    fn expecting(&self, n: i32) -> bool {
        match self.comp.len() {
            1 | 2 => between(n, 0, 59),
            3 => between(n, 0, 999),
            _ => false,
        }
    }

    fn write(&self) -> Option<[i32; 4]> {
        let mut c = [0; 4];
        c[..self.comp.len()].copy_from_slice(&self.comp);
        if let Some(offset) = self.hour_offset {
            if !between(c[0], 0, 12) {
                return None;
            }
            c[0] = c[0] % 12 + offset;
        }
        let [hour, minute, second, ms] = c;
        let fine = between(hour, 0, 23) && between(minute, 0, 59) && between(second, 0, 59) && between(ms, 0, 999);
        (fine || c == [24, 0, 0, 0]).then_some(c)
    }
}

#[derive(Default)]
struct Day {
    comp: Vec<i32>,
    named_month: Option<i32>,
    iso: bool,
}

impl Day {
    fn add(&mut self, n: i32) -> bool {
        self.comp.len() < 3 && {
            self.comp.push(n);
            true
        }
    }

    fn write(&self) -> Option<[i32; 3]> {
        if self.comp.is_empty() {
            return None;
        }
        // The missing parts default to 1, the year included, which is then read as 2001.
        let mut c = [1; 3];
        c[..self.comp.len()].copy_from_slice(&self.comp);
        let is_day = |x: i32| between(x, 1, 31);
        let (mut year, month, day) = match self.named_month {
            None if self.iso || !is_day(c[0]) => (c[0], c[1], c[2]),
            None => (c[2], c[0], c[1]),
            Some(month) if !is_day(c[0]) => (c[0], month, c[1]),
            Some(month) => (c[1], month, c[0]),
        };
        if !self.iso {
            if between(year, 0, 49) {
                year += 2000;
            } else if between(year, 50, 99) {
                year += 1900;
            }
        }
        (between(month, 1, 12) && is_day(day)).then_some([year, month - 1, day])
    }
}

fn es5(scanner: &mut Scanner, day: &mut Day, time: &mut Time, tz: &mut Zone) -> Token {
    if scanner.peek().is_sign() {
        let sign_token = scanner.next();
        if !scanner.peek().is_fixed_length_number(6) {
            return sign_token;
        }
        let sign = sign_token.sign();
        let year = scanner.next().number();
        if sign < 0 && year == 0 {
            return sign_token;
        }
        day.add(sign * year);
    } else if scanner.peek().is_fixed_length_number(4) {
        day.add(scanner.next().number());
    } else {
        return scanner.next();
    }
    if scanner.skip_symbol(b'-') {
        if !scanner.peek().is_fixed_length_number(2) || !between(scanner.peek().number(), 1, 12) {
            return scanner.next();
        }
        day.add(scanner.next().number());
        if scanner.skip_symbol(b'-') {
            if !scanner.peek().is_fixed_length_number(2) || !between(scanner.peek().number(), 1, 31) {
                return scanner.next();
            }
            day.add(scanner.next().number());
        }
    }
    if !scanner.peek().is_keyword(Keyword::TimeSeparator) {
        if scanner.peek() != Token::End {
            return scanner.next();
        }
    } else {
        scanner.next();
        if !scanner.peek().is_fixed_length_number(2) || !between(scanner.peek().number(), 0, 24) {
            return Token::Invalid;
        }
        let hour_is_24 = scanner.peek().number() == 24;
        time.add(scanner.next().number());
        if !scanner.skip_symbol(b':') {
            return Token::Invalid;
        }
        let part = |scanner: &Scanner, max: i32| {
            scanner.peek().is_fixed_length_number(2) && between(scanner.peek().number(), 0, max) && !(hour_is_24 && scanner.peek().number() > 0)
        };
        if !part(scanner, 59) {
            return Token::Invalid;
        }
        time.add(scanner.next().number());
        if scanner.skip_symbol(b':') {
            if !part(scanner, 59) {
                return Token::Invalid;
            }
            time.add(scanner.next().number());
            if scanner.skip_symbol(b'.') {
                if !scanner.peek().is_number() || (hour_is_24 && scanner.peek().number() > 0) {
                    return Token::Invalid;
                }
                time.add(read_milliseconds(scanner.next()));
            }
        }
        if scanner.peek().is_z() {
            scanner.next();
            tz.set(0);
        } else if scanner.peek().is_sign() {
            tz.set_sign(scanner.next().sign());
            if scanner.peek().is_fixed_length_number(4) {
                let hourmin = scanner.next().number();
                let (hour, min) = (hourmin / 100, hourmin % 100);
                if !between(hour, 0, 23) || !between(min, 0, 59) {
                    return Token::Invalid;
                }
                tz.hour = hour;
                tz.minute = min;
            } else {
                if !scanner.peek().is_fixed_length_number(2) || !between(scanner.peek().number(), 0, 23) {
                    return Token::Invalid;
                }
                tz.hour = scanner.next().number();
                if !scanner.skip_symbol(b':') {
                    return Token::Invalid;
                }
                if !scanner.peek().is_fixed_length_number(2) || !between(scanner.peek().number(), 0, 59) {
                    return Token::Invalid;
                }
                tz.minute = scanner.next().number();
            }
        }
        if scanner.peek() != Token::End {
            return Token::Invalid;
        }
    }
    if tz.hour == NONE && time.comp.is_empty() {
        tz.set(0);
    }
    day.iso = true;
    Token::End
}

/// Year, month, day, hours, minutes, seconds, milliseconds, and the offset in seconds or NaN.
fn parse_fields(units: &[u16]) -> Option<[f64; 8]> {
    let mut scanner = Scanner::new(units);
    let mut tz = Zone { sign: NONE, hour: NONE, minute: NONE };
    let mut time = Time::default();
    let mut day = Day::default();
    let mut token = es5(&mut scanner, &mut day, &mut time, &mut tz);
    if token == Token::Invalid {
        return None;
    }
    let mut has_read_number = !day.comp.is_empty();
    while token != Token::End {
        match token {
            Token::Number { value: n, .. } => {
                has_read_number = true;
                if scanner.skip_symbol(b':') {
                    if scanner.skip_symbol(b':') {
                        if !time.comp.is_empty() {
                            return None;
                        }
                        time.add(n);
                        time.add(0);
                    } else {
                        if !time.add(n) {
                            return None;
                        }
                        if scanner.peek().is_symbol(b'.') {
                            scanner.next();
                        }
                    }
                } else if scanner.skip_symbol(b'.') && time.expecting(n) {
                    time.add(n);
                    if !scanner.peek().is_number() {
                        return None;
                    }
                    let ms = read_milliseconds(scanner.next());
                    if ms < 0 {
                        return None;
                    }
                    time.add_final(ms);
                } else if tz.expecting(n) {
                    tz.minute = n;
                } else if time.expecting(n) {
                    time.add_final(n);
                    let peek = scanner.peek();
                    if !(peek == Token::End || peek == Token::WhiteSpace || peek.is_z() || peek.is_sign()) {
                        return None;
                    }
                } else {
                    if !day.add(n) {
                        return None;
                    }
                    scanner.skip_symbol(b'-');
                }
            }
            Token::Keyword { kind, value, .. } => {
                if kind == Keyword::AmPm && !time.comp.is_empty() {
                    time.hour_offset = Some(value);
                } else if kind == Keyword::MonthName {
                    day.named_month = Some(value);
                    scanner.skip_symbol(b'-');
                } else if kind == Keyword::TimeZoneName && has_read_number {
                    tz.set(value);
                } else if has_read_number || scanner.peek().is_number() {
                    return None;
                }
            }
            _ if token.is_sign() && (tz.is_utc() || !time.comp.is_empty()) => {
                tz.set_sign(token.sign());
                let (mut n, mut length) = (0, 0);
                if let Token::Number { value, length: l } = scanner.peek() {
                    scanner.next();
                    n = value;
                    length = l;
                }
                has_read_number = true;
                if scanner.peek().is_symbol(b':') {
                    tz.hour = n;
                    tz.minute = NONE;
                } else if length == 1 || length == 2 {
                    tz.hour = n;
                    tz.minute = 0;
                } else if length == 3 || length == 4 {
                    tz.hour = n / 100;
                    tz.minute = n % 100;
                } else {
                    return None;
                }
            }
            _ if (token.is_sign() || token.is_symbol(b')')) && has_read_number => return None,
            _ => {}
        }
        token = scanner.next();
    }
    let [year, month, date] = day.write()?;
    let [h, m, s, ms] = time.write()?;
    let f = f64::from;
    Some([f(year), f(month), f(date), f(h), f(m), f(s), f(ms), tz.write()])
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::rc::Rc;

    #[test]
    fn local_times_at_a_change_of_the_clocks_read_as_in_javascript() {
        // New York in 2024: summer time from March 10, 07:00 UTC, to November 3, 06:00 UTC.
        let (spring, autumn) = (1_710_054_000_000.0, 1_730_613_600_000.0);
        let new_york = Rc::new(move |utc| if (spring..autumn).contains(&utc) { -4.0 * HOUR } else { -5.0 * HOUR });
        in_zone(Some(new_york), || {
            // 02:30 on March 10 does not exist and is read as 03:30.
            assert_eq!(to_utc(spring - 4.5 * HOUR), spring + 0.5 * HOUR);
            // 01:30 on November 3 comes twice, and the first is meant.
            assert_eq!(to_utc(autumn - 4.5 * HOUR), autumn - 0.5 * HOUR);
            assert_eq!(to_utc(autumn - 3.5 * HOUR), autumn + 1.5 * HOUR);
        });
        assert_eq!(to_utc(spring), spring);
    }
}
