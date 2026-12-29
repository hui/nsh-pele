use super::db::Db;
use super::lexer::*;
use crate::error::{Result, syntax_error};
use crate::js;

const LINE: &str = "'EOF', 'SPACE', 'NL', 'weekday_monday', 'weekday_tuesday', 'weekday_wednesday', 'weekday_thursday', \
'weekday_friday', 'weekday_saturday', 'weekday_sunday', 'weekend_friday', 'weekend_saturday', 'dateFormat', \
'inclusiveEndDates', 'topAxis', 'axisFormat', 'tickInterval', 'excludes', 'includes', 'todayMarker', 'title', \
'acc_title', 'acc_descr', 'acc_descr_multiline_value', 'section', 'taskTxt', 'click'";

// Tokens that can start a line, which are also the only ones that can follow a complete statement.
fn starts_line(kind: usize) -> bool {
    matches!(
        kind,
        WEEKDAY_MONDAY..=WEEKEND_SATURDAY
            | EOF
            | NL
            | DATE_FORMAT
            | INCLUSIVE_END_DATES
            | TOP_AXIS
            | AXIS_FORMAT
            | TICK_INTERVAL
            | EXCLUDES
            | INCLUDES
            | TODAY_MARKER
            | TITLE
            | ACC_TITLE
            | ACC_DESCR
            | ACC_DESCR_MULTILINE_VALUE
            | SECTION
            | TASK_TXT
            | CLICK
    )
}

fn acc_descr(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        out.push(c);
        if c == '\n' {
            while chars.next_if(|&c| js::is_space(c)).is_some() {}
        }
    }
    out
}

pub fn parse_gantt(src: &str, db: &mut Db) -> Result<()> {
    let tokens = tokenize(src);
    let kind = |i: usize| tokens.types.get(i).copied().unwrap_or(END);
    let text = |i: usize| tokens.texts.get(i).copied().unwrap_or_default();
    let fail = |i: usize, expected: &str| {
        let got = match kind(i) {
            END => "1",
            t => TOKEN_NAMES[t],
        };
        let at = tokens.starts.get(i).copied().unwrap_or(src.len());
        syntax_error(src, at, &text!("Expecting {expected}, got '{got}'"))
    };
    // Mermaid's parser runs a statement's action only after seeing that the next token can follow it.
    let end = |i: usize, also: &str| if starts_line(kind(i)) { Ok(()) } else { Err(fail(i, &text!("{LINE}{also}"))) };

    let mut i = 0;
    if kind(i) != GANTT {
        return Err(fail(i, "'gantt'"));
    }
    i += 1;

    loop {
        let t = kind(i);
        let txt = text(i);
        if !starts_line(t) {
            return Err(fail(i, LINE));
        }
        i += 1;
        match t {
            EOF => {
                if kind(i) == END {
                    return Ok(());
                }
                end(i, "")?;
            }
            NL => {}
            DATE_FORMAT => {
                end(i, "")?;
                db.date_format = after_keyword(txt, 10).into();
            }
            INCLUSIVE_END_DATES => {
                end(i, "")?;
                db.inclusive_end_dates = true;
            }
            TOP_AXIS => {
                end(i, "")?;
                db.top_axis = true;
            }
            AXIS_FORMAT => {
                end(i, "")?;
                db.axis_format = after_keyword(txt, 10).into();
            }
            TICK_INTERVAL => {
                end(i, "")?;
                db.tick_interval = Some(after_keyword(txt, 12).into());
            }
            EXCLUDES => {
                end(i, "")?;
                db.set_excludes(after_keyword(txt, 8));
            }
            INCLUDES => {
                end(i, "")?;
                db.set_includes(after_keyword(txt, 8));
            }
            TODAY_MARKER => {
                end(i, "")?;
                db.today_marker = after_keyword(txt, 11).into();
            }
            WEEKEND_FRIDAY | WEEKEND_SATURDAY => {
                end(i, "")?;
                db.weekend_friday = t == WEEKEND_FRIDAY;
            }
            TITLE => {
                end(i, "")?;
                db.title = Some(after_keyword(txt, 5).into());
            }
            ACC_TITLE | ACC_DESCR => {
                let value = if t == ACC_TITLE { ACC_TITLE_VALUE } else { ACC_DESCR_VALUE };
                if kind(i) != value {
                    return Err(fail(i, &text!("'{}'", TOKEN_NAMES[value])));
                }
                let found = js::trim(text(i));
                i += 1;
                end(i, "")?;
                if t == ACC_TITLE {
                    db.acc.title = Some(found.into());
                } else {
                    db.acc.descr = Some(acc_descr(found));
                }
            }
            ACC_DESCR_MULTILINE_VALUE => {
                end(i, "")?;
                db.acc.descr = Some(acc_descr(js::trim(txt)));
            }
            SECTION => {
                end(i, "")?;
                db.current_section = after_keyword(txt, 7).into();
            }
            TASK_TXT => {
                if kind(i) != TASK_DATA {
                    return Err(fail(i, "'taskData'"));
                }
                let data = text(i);
                i += 1;
                end(i, "")?;
                db.add_task(txt, data)?;
            }
            CLICK => {
                let mut name = false;
                let mut href = None;
                if kind(i) == CALLBACKNAME {
                    name = true;
                    i += 1;
                    let args = kind(i) == CALLBACKARGS;
                    if args {
                        i += 1;
                    }
                    if kind(i) == HREF {
                        href = Some(text(i));
                        i += 1;
                        end(i, "")?;
                    } else {
                        end(i, if args { ", 'href'" } else { ", 'callbackargs', 'href'" })?;
                    }
                } else if kind(i) == HREF {
                    href = Some(text(i));
                    i += 1;
                    if kind(i) == CALLBACKNAME {
                        name = true;
                        i += 1;
                        if kind(i) == CALLBACKARGS {
                            i += 1;
                            end(i, "")?;
                        } else {
                            end(i, ", 'callbackargs'")?;
                        }
                    } else {
                        end(i, ", 'callbackname'")?;
                    }
                } else {
                    return Err(fail(i, "'callbackname', 'href'"));
                }
                // Callbacks are recognized and never run; the task is only marked clickable, as in Mermaid.
                if name {
                    db.set_clickable(txt);
                }
                if let Some(href) = href {
                    db.set_link(txt, href);
                }
            }
            _ => {
                end(i, "")?;
                db.weekday = Some(DAYS[t - WEEKDAY_MONDAY].into());
            }
        }
    }
}
