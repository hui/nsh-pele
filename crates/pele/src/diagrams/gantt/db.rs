use super::dates::{Unit, WEEKDAYS, add, add_days, format, iso_date, parse_strict};
use super::time::{self, Date};
use crate::error::{PeleError, Result};
use crate::js;
use crate::svg::root::Accessible;
use crate::util::url::safe_url;
use crate::util::hash::{HashMap, HashSet};

// Scheduling walks tasks day by day and parses dates with a format the diagram supplies. This bounds the
// total, in rough character operations, so a hostile diagram fails instead of hanging.
const WORK_LIMIT: f64 = 4e8;
const DAY_STEP: f64 = 400.0;
const DATED_STEP: f64 = 200.0;
const FORMAT_STEP: f64 = 400.0;

/// The one place the current time is read.
pub fn clock(now: Option<f64>) -> f64 {
    now.filter(|t| t.is_finite()).unwrap_or_else(time::now)
}

fn parse_duration(s: &str) -> Option<(f64, Unit)> {
    let b = s.as_bytes();
    let mut end = b.iter().take_while(|c| c.is_ascii_digit()).count();
    if end == 0 {
        return None;
    }
    if b.get(end) == Some(&b'.') {
        let fraction = b[end + 1..].iter().take_while(|c| c.is_ascii_digit()).count();
        if fraction > 0 {
            end += 1 + fraction;
        }
    }
    let unit = match &s[end..] {
        "M" => Unit::Month,
        "d" => Unit::Day,
        "h" => Unit::Hour,
        "m" => Unit::Minute,
        "s" => Unit::Second,
        "w" => Unit::Week,
        "y" => Unit::Year,
        "ms" => Unit::Millisecond,
        _ => return None,
    };
    Some((js::parse_float(&s[..end]), unit))
}

fn merge_tokens(existing: &mut Vec<String>, txt: &str) {
    let lower = txt.to_lowercase();
    for token in lower.split(|c: char| c == ',' || js::is_space(c)) {
        if !token.is_empty() && !existing.iter().any(|t| t == token) {
            existing.push(token.into());
        }
    }
}

/// `^keyword\s+([\d\w- ]+)`: the ids a start or an end refers to.
fn reference<'a>(s: &'a str, keyword: &str) -> Option<&'a str> {
    let rest = s.strip_prefix(keyword)?;
    let first = rest.chars().next().filter(|&c| js::is_space(c))?;
    let space_end = rest.len() - js::trim_start(rest).len();
    let ids = &rest[space_end..];
    let length = ids.bytes().take_while(|&c| c.is_ascii_alphanumeric() || c == b'_' || c == b'-' || c == b' ').count();
    if length > 0 {
        return Some(&ids[..length]);
    }
    // Otherwise the whitespace gives back a space, if it has one after its first character.
    rest[first.len_utf8()..space_end].contains(' ').then_some(" ")
}

pub struct Task {
    pub id: String,
    // The task's label, under the name Mermaid gives it.
    pub task: String,
    pub section: String,
    pub active: bool,
    pub done: bool,
    pub crit: bool,
    pub milestone: bool,
    pub vert: bool,
    // Row index in source order; vertical markers take no row.
    pub order: usize,
    pub clickable: bool,
    prev_task_id: Option<String>,
    start: Option<String>,
    end: String,
}

#[derive(Default)]
pub struct Db {
    pub title: Option<String>,
    pub acc: Accessible,
    pub date_format: String,
    pub axis_format: String,
    pub tick_interval: Option<String>,
    pub today_marker: String,
    pub includes: Vec<String>,
    pub excludes: Vec<String>,
    pub inclusive_end_dates: bool,
    pub top_axis: bool,
    pub display_mode: String,
    // The day week-based ticks start on, when the chart names one. Mermaid's default is Sunday.
    pub weekday: Option<String>,
    pub weekend_friday: bool,
    pub links: HashMap<String, String>,
    pub tasks: Vec<Task>,
    pub current_section: String,
    by_id: HashMap<String, usize>,
    task_count: usize,
    last_order: usize,
    last_task_id: Option<String>,
}

impl Db {
    pub fn set_includes(&mut self, txt: &str) {
        merge_tokens(&mut self.includes, txt);
    }

    pub fn set_excludes(&mut self, txt: &str) {
        merge_tokens(&mut self.excludes, txt);
    }

    pub fn add_task(&mut self, descr: &str, data: &str) -> Result<()> {
        let mut data: Vec<&str> = data.strip_prefix(':').unwrap_or(data).split(',').collect();
        let mut task = Task {
            id: String::new(),
            task: descr.into(),
            section: self.current_section.clone(),
            active: false,
            done: false,
            crit: false,
            milestone: false,
            vert: false,
            order: 0,
            clickable: false,
            prev_task_id: self.last_task_id.clone(),
            start: None,
            end: String::new(),
        };
        while let Some(&first) = data.first() {
            let flag = match js::trim(first) {
                "active" => &mut task.active,
                "done" => &mut task.done,
                "crit" => &mut task.crit,
                "milestone" => &mut task.milestone,
                "vert" => &mut task.vert,
                _ => break,
            };
            *flag = true;
            data.remove(0);
        }
        // Mermaid fails with a TypeError on both of these.
        if data.is_empty() {
            return Err(PeleError::semantic(text!("Task \"{}\" needs a duration or an end date.", js::trim(descr))));
        }
        if data.len() > 3 {
            return Err(PeleError::semantic(text!(
                "Task \"{}\" has too many fields. A task takes an id, a start, and an end or duration.",
                js::trim(descr)
            )));
        }
        let data: Vec<&str> = data.into_iter().map(js::trim).collect();
        if data.len() == 3 {
            task.id = data[0].into();
        } else {
            self.task_count += 1;
            task.id = text!("task{}", self.task_count);
        }
        if data.len() > 1 {
            task.start = Some(data[data.len() - 2].into());
        }
        task.end = data[data.len() - 1].into();
        if !task.vert {
            task.order = self.last_order;
            self.last_order += 1;
        }
        self.last_task_id = Some(task.id.clone());
        self.by_id.insert(task.id.clone(), self.tasks.len());
        self.tasks.push(task);
        Ok(())
    }

    pub fn set_link(&mut self, ids: &str, link: &str) {
        let href = safe_url(link);
        for id in ids.split(',') {
            if self.by_id.contains_key(id) {
                self.links.insert(id.into(), href.clone());
            }
        }
        self.set_clickable(ids);
    }

    pub fn set_clickable(&mut self, ids: &str) {
        for id in ids.split(',') {
            if let Some(&i) = self.by_id.get(id) {
                self.tasks[i].clickable = true;
            }
        }
    }

    /// Resolves every task's start and end against the given time. A task may refer to tasks defined
    /// after it, so, like Mermaid, this makes up to eleven passes, each of which schedules every task again.
    pub fn schedule(&self, now: f64) -> Result<Schedule<'_>> {
        let weekend_start = if self.weekend_friday { 5 } else { 6 };
        let weekends = self.excludes.iter().any(|t| t == "weekends");
        let mut excluded_days = [false; 7];
        for (day, excluded) in excluded_days.iter_mut().enumerate() {
            let iso = if day == 0 { 7 } else { day };
            let name = WEEKDAYS[day].to_lowercase();
            *excluded = (weekends && (iso == weekend_start || iso == weekend_start + 1)) || self.excludes.contains(&name);
        }
        let template = js::trim(&self.date_format);
        let numeric = template.chars().all(|c| "YMDHhmsSZXx-/.:, T".contains(c));
        // A date written with only these tokens and separators can never read as a weekday name, so when
        // nothing else is excluded or included there is no need to format each day.
        let day_names: Vec<String> = WEEKDAYS.iter().map(|d| d.to_lowercase()).collect();
        let dated_tokens = !self.includes.is_empty()
            || !numeric
            || self.excludes.iter().any(|t| t != "weekends" && !day_names.contains(t));
        let mut schedule = Schedule {
            db: self,
            now,
            work: 0.0,
            template,
            includes: self.includes.iter().map(String::as_str).collect(),
            excludes: self.excludes.iter().map(String::as_str).collect(),
            excluded_days,
            dated_tokens,
            times: (0..self.tasks.len()).map(|_| Times::default()).collect(),
        };
        let mut all_processed = schedule.compile_tasks()?;
        for _ in 0..10 {
            if all_processed {
                break;
            }
            all_processed = schedule.compile_tasks()?;
        }
        Ok(schedule)
    }
}

/// When a task runs. Unset until it is scheduled, and still unset when what it refers to never resolves.
#[derive(Default, Clone, Copy)]
pub struct Times {
    pub start: Option<Date>,
    pub end: Option<Date>,
    // Where the bar ends when excluded days pushed the task's end out.
    pub render_end: Option<Date>,
    processed: bool,
    manual_end: bool,
}

impl Times {
    pub fn scheduled(&self) -> bool {
        self.start.is_some_and(|d| d.valid()) && self.end.is_some_and(|d| d.valid())
    }
}

pub struct Schedule<'a> {
    db: &'a Db,
    now: f64,
    work: f64,
    template: &'a str,
    includes: HashSet<&'a str>,
    excludes: HashSet<&'a str>,
    excluded_days: [bool; 7],
    dated_tokens: bool,
    pub times: Vec<Times>,
}

fn time_value(date: Option<Date>) -> f64 {
    date.map_or(f64::NAN, |d| d.0)
}

fn invalid(s: &str) -> PeleError {
    PeleError::semantic(text!("Invalid date:{s}"))
}

impl Schedule<'_> {
    /// Whether a day is excluded. A day matches a token by its weekday name, by its date as YYYY-MM-DD,
    /// or by its date written in the chart's own format.
    pub fn is_invalid_date(&mut self, date: Date) -> Result<bool> {
        let day = date.weekday();
        let weekday = day >= 0.0 && self.excluded_days.get(day as usize).copied().unwrap_or(false);
        if !self.dated_tokens {
            return Ok(weekday);
        }
        let date_only = iso_date(date);
        let mut formatted = Some(date_only.clone());
        self.spend(DATED_STEP)?;
        if self.template != "YYYY-MM-DD" {
            self.spend(FORMAT_STEP + js::len16(self.template) as f64 * 8.0)?;
            formatted = format(date, self.template);
        }
        let listed = |set: &HashSet<&str>| set.contains(date_only.as_str()) || formatted.as_deref().is_some_and(|f| set.contains(f));
        if listed(&self.includes) {
            return Ok(false);
        }
        Ok(weekday || listed(&self.excludes))
    }

    fn spend(&mut self, units: f64) -> Result<()> {
        self.work += units;
        if self.work > WORK_LIMIT {
            return Err(PeleError::limit("The gantt chart takes too much work to schedule."));
        }
        Ok(())
    }

    fn parse(&mut self, s: &str, template: &str) -> Result<Option<Date>> {
        self.spend((js::len16(template) as f64 + 1.0) * (js::len16(s) as f64 + 1.0))?;
        Ok(parse_strict(s, template, Date::at(self.now)))
    }

    fn today(&self) -> Date {
        let mut today = Date::at(self.now);
        today.set_hours(0.0, 0.0, 0.0, 0.0);
        today
    }

    fn compile_tasks(&mut self) -> Result<bool> {
        let mut all_processed = true;
        for i in 0..self.db.tasks.len() {
            self.compile_task(i)?;
            all_processed = all_processed && self.times[i].processed;
        }
        Ok(all_processed)
    }

    fn compile_task(&mut self, i: usize) -> Result<()> {
        let db = self.db;
        let task = &db.tasks[i];
        match &task.start {
            None => {
                // Mermaid fails with a TypeError when the first task has no start. It starts today here.
                let previous = task.prev_task_id.as_ref().and_then(|id| db.by_id.get(id));
                self.times[i].start = match previous {
                    Some(&p) => self.times[p].end,
                    None => Some(self.today()),
                };
            }
            Some(start) => {
                if let Some(start) = self.start_date(start)? {
                    self.times[i].start = Some(start);
                }
            }
        }
        let Some(start) = self.times[i].start else { return Ok(()) };
        self.times[i].end = self.end_date(start, &task.end)?;
        if self.times[i].end.is_none() {
            return Ok(());
        }
        self.times[i].processed = true;
        self.times[i].manual_end = self.parse(&task.end, "YYYY-MM-DD")?.is_some();
        self.check_task_dates(i)
    }

    fn references(&self, list: &str) -> Vec<usize> {
        list.split(' ').filter(|id| !id.is_empty()).filter_map(|id| self.db.by_id.get(id).copied()).collect()
    }

    fn start_date(&mut self, raw: &str) -> Result<Option<Date>> {
        let s = js::trim(raw);
        let template = self.template;
        if (template == "x" || template == "X") && !s.is_empty() && s.bytes().all(|c| c.is_ascii_digit()) {
            let date = Date::at(js::number(s));
            return if date.valid() { Ok(Some(date)) } else { Err(invalid(s)) };
        }

        if let Some(list) = reference(s, "after") {
            let mut latest: Option<usize> = None;
            for task in self.references(list) {
                if latest.is_none_or(|l| time_value(self.times[task].end) > time_value(self.times[l].end)) {
                    latest = Some(task);
                }
            }
            return Ok(match latest {
                Some(task) => self.times[task].end,
                None => Some(self.today()),
            });
        }

        if let Some(parsed) = self.parse(s, template)? {
            return Ok(Some(parsed));
        }

        // What does not fit the format gets a second chance with the JavaScript date parser, as in Mermaid.
        let date = Date::parse(s);
        if !date.valid() || date.year() < -10000.0 || date.year() > 10000.0 {
            return Err(invalid(s));
        }
        Ok(Some(date))
    }

    fn end_date(&mut self, start: Date, raw: &str) -> Result<Option<Date>> {
        let s = js::trim(raw);

        if let Some(list) = reference(s, "until") {
            let mut earliest: Option<usize> = None;
            for task in self.references(list) {
                if earliest.is_none_or(|e| time_value(self.times[task].start) < time_value(self.times[e].start)) {
                    earliest = Some(task);
                }
            }
            return Ok(match earliest {
                Some(task) => self.times[task].start,
                None => Some(self.today()),
            });
        }

        if let Some(parsed) = self.parse(s, self.template)? {
            return Ok(Some(if self.db.inclusive_end_dates { add_days(parsed, 1.0) } else { parsed }));
        }

        let Some((value, unit)) = parse_duration(s) else { return Ok(Some(start)) };
        let end = add(start, value, unit);
        Ok(Some(if end.valid() { end } else { start }))
    }

    // Pushes the end of a task out by one day for every excluded day it covers.
    fn check_task_dates(&mut self, i: usize) -> Result<()> {
        let (Some(start), Some(mut end_time)) = (self.times[i].start, self.times[i].end) else { return Ok(()) };
        if self.db.excludes.is_empty() || self.times[i].manual_end {
            return Ok(());
        }
        let mut cursor = add_days(start, 1.0);
        let max_end_time = add_days(end_time, 10000.0).0;
        let mut invalid = false;
        let mut render_end = None;
        while cursor.0 <= end_time.0 {
            self.spend(DAY_STEP)?;
            if !invalid {
                render_end = Some(end_time);
            }
            invalid = self.is_invalid_date(cursor)?;
            if invalid {
                end_time.set_date(end_time.date() + 1.0);
                if end_time.0 > max_end_time {
                    return Err(PeleError::semantic(
                        "Failed to find a valid date that was not excluded by `excludes` after 10,000 iterations.",
                    ));
                }
            }
            cursor.set_date(cursor.date() + 1.0);
        }
        self.times[i].end = Some(end_time);
        self.times[i].render_end = render_end;
        Ok(())
    }
}
