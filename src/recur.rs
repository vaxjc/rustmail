//! Recurring events: the subset of iCalendar `RRULE` (RFC 5545 §3.3.10) that calendars use in
//! practice, and expanding a series into its occurrences.
//!
//! Supported: `FREQ` daily, weekly, monthly and yearly; `INTERVAL`; `COUNT` or `UNTIL`; `BYDAY` (with
//! an ordinal in monthly and yearly rules: `2TU`, `-1FR`); `BYMONTHDAY` (negative counts from the end
//! of the month); `BYMONTH`; `BYSETPOS` (e.g. "last weekday of the month"); `WKST` is accepted and
//! ignored (weeks start on Monday). Hourly and smaller frequencies, `BYWEEKNO`, `BYYEARDAY` and
//! `BYHOUR`/`BYMINUTE`/`BYSECOND` are refused.
//!
//! Occurrences are computed in the event's time zone: a meeting at 10:00 in Madrid stays at 10:00
//! local time across daylight-saving changes (its UTC time moves). A local time that doesn't exist
//! (the hour skipped in spring) moves forward by the gap; one that happens twice takes the first.

use chrono::{DateTime, Datelike, Duration, Months, NaiveDate, NaiveDateTime, NaiveTime, TimeZone, Utc, Weekday};
use chrono_tz::Tz;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Freq {
    Daily,
    Weekly,
    Monthly,
    Yearly,
}

/// End of a series given by `UNTIL`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Until {
    /// `UNTIL=20261231T235959Z`: an instant (inclusive).
    Utc(i64),
    /// `UNTIL=20261231`: the whole day, in the event's time zone.
    Date(NaiveDate),
    /// `UNTIL=20261231T100000` (no `Z`, not valid but common): local time in the event's zone.
    Local(NaiveDateTime),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Rule {
    pub freq: Freq,
    pub interval: u32,
    pub count: Option<u32>,
    pub until: Option<Until>,
    /// `(ordinal, weekday)`; ordinal 0 = every such weekday of the period.
    pub by_day: Vec<(i8, Weekday)>,
    pub by_month_day: Vec<i8>,
    pub by_month: Vec<u8>,
    pub by_set_pos: Vec<i16>,
}

/// Most occurrences a `COUNT` may ask for.
pub const MAX_COUNT: u32 = 5000;
/// Periods (days, weeks, months, years) walked at most while expanding: a daily series that
/// started 100 years ago still ends.
const MAX_PERIODS: usize = 60_000;

const DAY_CODES: [(&str, Weekday); 7] = [
    ("MO", Weekday::Mon),
    ("TU", Weekday::Tue),
    ("WE", Weekday::Wed),
    ("TH", Weekday::Thu),
    ("FR", Weekday::Fri),
    ("SA", Weekday::Sat),
    ("SU", Weekday::Sun),
];

fn day_code(w: Weekday) -> &'static str {
    DAY_CODES[w.num_days_from_monday() as usize].0
}

/// Parses `YYYYMMDD`, `YYYYMMDDTHHMMSS` or `YYYYMMDDTHHMMSSZ`.
fn parse_until(v: &str) -> Option<Until> {
    let v = v.trim();
    if v.len() == 8 {
        return NaiveDate::parse_from_str(v, "%Y%m%d").ok().map(Until::Date);
    }
    if let Some(z) = v.strip_suffix('Z').or_else(|| v.strip_suffix('z')) {
        return NaiveDateTime::parse_from_str(z, "%Y%m%dT%H%M%S").ok().map(|d| Until::Utc(d.and_utc().timestamp()));
    }
    NaiveDateTime::parse_from_str(v, "%Y%m%dT%H%M%S").ok().map(Until::Local)
}

impl Rule {
    /// Parses a rule (with or without the `RRULE:` prefix). Errors are for the user.
    pub fn parse(s: &str) -> Result<Rule, String> {
        let s = s.trim();
        let s = s.strip_prefix("RRULE:").or_else(|| s.strip_prefix("rrule:")).unwrap_or(s);
        let mut freq = None;
        let mut r = Rule {
            freq: Freq::Daily,
            interval: 1,
            count: None,
            until: None,
            by_day: vec![],
            by_month_day: vec![],
            by_month: vec![],
            by_set_pos: vec![],
        };
        for part in s.split(';').map(str::trim).filter(|p| !p.is_empty()) {
            let (k, v) = part.split_once('=').ok_or("Invalid repeat rule")?;
            let v = v.trim();
            match k.trim().to_ascii_uppercase().as_str() {
                "FREQ" => {
                    freq = Some(match v.to_ascii_uppercase().as_str() {
                        "DAILY" => Freq::Daily,
                        "WEEKLY" => Freq::Weekly,
                        "MONTHLY" => Freq::Monthly,
                        "YEARLY" => Freq::Yearly,
                        _ => return Err("Only daily, weekly, monthly and yearly repeats are supported".into()),
                    })
                }
                "INTERVAL" => {
                    r.interval = v.parse().ok().filter(|n| (1..=999).contains(n)).ok_or("The repeat interval must be between 1 and 999")?
                }
                "COUNT" => {
                    r.count = Some(
                        v.parse().ok().filter(|n| (1..=MAX_COUNT).contains(n)).ok_or("A series can have between 1 and 5000 occurrences")?,
                    )
                }
                "UNTIL" => r.until = Some(parse_until(v).ok_or("Invalid end date of the repeat")?),
                "BYDAY" => {
                    for d in v.split(',').map(str::trim) {
                        let d = d.to_ascii_uppercase();
                        if d.len() < 2 {
                            return Err("Invalid day in the repeat rule".into());
                        }
                        let (num, code) = d.split_at(d.len() - 2);
                        let wd = DAY_CODES.iter().find(|(c, _)| *c == code).map(|(_, w)| *w).ok_or("Invalid day in the repeat rule")?;
                        let ord: i8 = if num.is_empty() || num == "+" {
                            0
                        } else {
                            num.trim_start_matches('+')
                                .parse()
                                .ok()
                                .filter(|n: &i8| *n != 0 && (-53..=53).contains(n))
                                .ok_or("Invalid day in the repeat rule")?
                        };
                        if !r.by_day.contains(&(ord, wd)) {
                            r.by_day.push((ord, wd));
                        }
                    }
                }
                "BYMONTHDAY" => {
                    for d in v.split(',') {
                        let n: i8 =
                            d.trim().parse().ok().filter(|n: &i8| *n != 0 && (-31..=31).contains(n)).ok_or("Invalid day of the month")?;
                        if !r.by_month_day.contains(&n) {
                            r.by_month_day.push(n);
                        }
                    }
                }
                "BYMONTH" => {
                    for m in v.split(',') {
                        let n: u8 = m.trim().parse().ok().filter(|n| (1..=12).contains(n)).ok_or("Invalid month")?;
                        if !r.by_month.contains(&n) {
                            r.by_month.push(n);
                        }
                    }
                }
                "BYSETPOS" => {
                    for p in v.split(',') {
                        let n: i16 =
                            p.trim().parse().ok().filter(|n: &i16| *n != 0 && (-366..=366).contains(n)).ok_or("Invalid position")?;
                        if !r.by_set_pos.contains(&n) {
                            r.by_set_pos.push(n);
                        }
                    }
                }
                "WKST" => {}
                _ => return Err(format!("This repeat rule isn't supported ({})", k.trim().to_ascii_uppercase())),
            }
        }
        r.freq = freq.ok_or("The repeat rule needs a frequency")?;
        if r.count.is_some() && r.until.is_some() {
            return Err("A repeat ends either after a number of times or on a date, not both".into());
        }
        if matches!(r.freq, Freq::Daily | Freq::Weekly) && r.by_day.iter().any(|(o, _)| *o != 0) {
            return Err("Days with a position (like 2TU) only work in monthly and yearly repeats".into());
        }
        if !r.by_set_pos.is_empty() && r.by_day.is_empty() && r.by_month_day.is_empty() {
            return Err("BYSETPOS needs BYDAY or BYMONTHDAY".into());
        }
        r.by_month.sort_unstable();
        r.by_month_day.sort_unstable();
        r.by_set_pos.sort_unstable();
        Ok(r)
    }

    /// The canonical text (without `RRULE:`), as stored and sent in iCalendar.
    pub fn to_rrule(&self) -> String {
        let mut out = vec![format!(
            "FREQ={}",
            match self.freq {
                Freq::Daily => "DAILY",
                Freq::Weekly => "WEEKLY",
                Freq::Monthly => "MONTHLY",
                Freq::Yearly => "YEARLY",
            }
        )];
        if self.interval > 1 {
            out.push(format!("INTERVAL={}", self.interval));
        }
        if !self.by_month.is_empty() {
            out.push(format!("BYMONTH={}", join(&self.by_month)));
        }
        if !self.by_month_day.is_empty() {
            out.push(format!("BYMONTHDAY={}", join(&self.by_month_day)));
        }
        if !self.by_day.is_empty() {
            let days: Vec<String> =
                self.by_day.iter().map(|(o, w)| if *o == 0 { day_code(*w).to_string() } else { format!("{o}{}", day_code(*w)) }).collect();
            out.push(format!("BYDAY={}", days.join(",")));
        }
        if !self.by_set_pos.is_empty() {
            out.push(format!("BYSETPOS={}", join(&self.by_set_pos)));
        }
        if let Some(c) = self.count {
            out.push(format!("COUNT={c}"));
        }
        match self.until {
            Some(Until::Utc(t)) => out.push(format!("UNTIL={}", fmt_utc(t))),
            Some(Until::Date(d)) => out.push(format!("UNTIL={}", d.format("%Y%m%d"))),
            Some(Until::Local(d)) => out.push(format!("UNTIL={}", d.format("%Y%m%dT%H%M%S"))),
            None => {}
        }
        out.join(";")
    }

    /// In words, for emails: "Every 2 weeks on Monday and Friday, 10 times".
    pub fn describe(&self) -> String {
        const NAMES: [&str; 7] = ["Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday", "Sunday"];
        let unit = match self.freq {
            Freq::Daily => "day",
            Freq::Weekly => "week",
            Freq::Monthly => "month",
            Freq::Yearly => "year",
        };
        let mut out = if self.interval > 1 { format!("Every {} {unit}s", self.interval) } else { format!("Every {unit}") };
        if !self.by_day.is_empty() {
            let ord = |o: i8| match o {
                1 => "first ",
                2 => "second ",
                3 => "third ",
                4 => "fourth ",
                -1 => "last ",
                _ => "",
            };
            let days: Vec<String> =
                self.by_day.iter().map(|(o, w)| format!("{}{}", ord(*o), NAMES[w.num_days_from_monday() as usize])).collect();
            let list = match days.len() {
                1 => days[0].clone(),
                n => format!("{} and {}", days[..n - 1].join(", "), days[n - 1]),
            };
            out.push_str(&format!(" on {list}"));
        } else if !self.by_month_day.is_empty() {
            out.push_str(&format!(" on day {}", join(&self.by_month_day)));
        }
        if let Some(c) = self.count {
            out.push_str(&format!(", {c} times"));
        }
        match self.until {
            Some(Until::Utc(t)) => {
                out.push_str(&format!(", until {}", DateTime::<Utc>::from_timestamp(t, 0).unwrap_or_default().format("%d %b %Y")))
            }
            Some(Until::Date(d)) => out.push_str(&format!(", until {}", d.format("%d %b %Y"))),
            Some(Until::Local(d)) => out.push_str(&format!(", until {}", d.format("%d %b %Y"))),
            None => {}
        }
        out
    }

    /// Makes `UNTIL` the form RFC 5545 asks for: a date for all-day events, a UTC instant otherwise.
    pub fn normalize(&mut self, tz: Tz, all_day: bool) {
        self.until = match (self.until, all_day) {
            (Some(Until::Utc(t)), true) => Some(Until::Date(local_date(tz, t))),
            (Some(Until::Local(d)), true) => Some(Until::Date(d.date())),
            (Some(Until::Date(d)), false) => {
                // The whole last day counts.
                Some(Until::Utc(resolve(tz, d.and_hms_opt(23, 59, 59).unwrap_or_default())))
            }
            (Some(Until::Local(d)), false) => Some(Until::Utc(resolve(tz, d))),
            (u, _) => u,
        };
    }

    /// The last instant an occurrence may start at, if `UNTIL` is set.
    fn until_ts(&self, tz: Tz) -> Option<i64> {
        self.until.map(|u| match u {
            Until::Utc(t) => t,
            Until::Date(d) => resolve(tz, d.and_hms_opt(23, 59, 59).unwrap_or_default()),
            Until::Local(d) => resolve(tz, d),
        })
    }

    /// Ends the series just before `t` (for "this and following" changes).
    pub fn end_before(&mut self, tz: Tz, all_day: bool, t: i64) {
        self.count = None;
        self.until = Some(if all_day { Until::Date(local_date(tz, t).pred_opt().unwrap_or(NaiveDate::MIN)) } else { Until::Utc(t - 1) });
    }

    /// Candidate dates of the `k`-th period after the one containing `start`, sorted.
    fn period(&self, start: NaiveDate, k: i64) -> Vec<NaiveDate> {
        let interval = i64::from(self.interval);
        let mut days: Vec<NaiveDate> = match self.freq {
            Freq::Daily => {
                let Some(d) = start.checked_add_signed(Duration::days(k * interval)) else { return vec![] };
                let wd_ok = self.by_day.is_empty() || self.by_day.iter().any(|(_, w)| *w == d.weekday());
                let md_ok =
                    self.by_month_day.is_empty() || self.by_month_day.iter().any(|n| month_day(d.year(), d.month(), *n) == Some(d.day()));
                if wd_ok && md_ok { vec![d] } else { vec![] }
            }
            Freq::Weekly => {
                let Some(week) = (start - Duration::days(i64::from(start.weekday().num_days_from_monday())))
                    .checked_add_signed(Duration::days(7 * k * interval))
                else {
                    return vec![];
                };
                if self.by_day.is_empty() {
                    vec![week + Duration::days(i64::from(start.weekday().num_days_from_monday()))]
                } else {
                    self.by_day.iter().map(|(_, w)| week + Duration::days(i64::from(w.num_days_from_monday()))).collect()
                }
            }
            Freq::Monthly => {
                let Some(first) = NaiveDate::from_ymd_opt(start.year(), start.month(), 1)
                    .and_then(|f| f.checked_add_months(Months::new(u32::try_from(k * interval).unwrap_or(u32::MAX))))
                else {
                    return vec![];
                };
                self.month_days(first.year(), first.month(), start.day())
            }
            Freq::Yearly => {
                let Ok(y) = i32::try_from(i64::from(start.year()) + k * interval) else { return vec![] };
                let months: Vec<u32> =
                    if self.by_month.is_empty() { vec![start.month()] } else { self.by_month.iter().map(|m| u32::from(*m)).collect() };
                months.into_iter().flat_map(|m| self.month_days(y, m, start.day())).collect()
            }
        };
        if !self.by_month.is_empty() && self.freq != Freq::Yearly {
            days.retain(|d| self.by_month.contains(&(d.month() as u8)));
        }
        days.sort_unstable();
        days.dedup();
        if self.by_set_pos.is_empty() {
            return days;
        }
        let n = days.len() as i64;
        let mut picked: Vec<NaiveDate> = self
            .by_set_pos
            .iter()
            .filter_map(|p| {
                let i = if *p > 0 { i64::from(*p) - 1 } else { n + i64::from(*p) };
                (0..n).contains(&i).then(|| days[i as usize])
            })
            .collect();
        picked.sort_unstable();
        picked.dedup();
        picked
    }

    /// The days of month `m` of year `y` the rule picks (`default_day` when it says nothing).
    fn month_days(&self, y: i32, m: u32, default_day: u32) -> Vec<NaiveDate> {
        let by_md: Vec<u32> = self.by_month_day.iter().filter_map(|n| month_day(y, m, *n)).collect();
        let by_wd: Vec<u32> = self.by_day.iter().flat_map(|(o, w)| weekday_days(y, m, *o, *w)).collect();
        let days: Vec<u32> = match (self.by_month_day.is_empty(), self.by_day.is_empty()) {
            (true, true) => vec![default_day],
            (false, true) => by_md,
            (true, false) => by_wd,
            (false, false) => by_md.into_iter().filter(|d| by_wd.contains(d)).collect(),
        };
        days.into_iter().filter_map(|d| NaiveDate::from_ymd_opt(y, m, d)).collect()
    }
}

fn join<T: ToString>(v: &[T]) -> String {
    v.iter().map(ToString::to_string).collect::<Vec<_>>().join(",")
}

pub fn fmt_utc(t: i64) -> String {
    DateTime::<Utc>::from_timestamp(t, 0).unwrap_or_default().format("%Y%m%dT%H%M%SZ").to_string()
}

pub(crate) fn days_in_month(y: i32, m: u32) -> u32 {
    let next = if m == 12 { NaiveDate::from_ymd_opt(y + 1, 1, 1) } else { NaiveDate::from_ymd_opt(y, m + 1, 1) };
    next.and_then(|n| n.pred_opt()).map(|d| d.day()).unwrap_or(28)
}

/// `BYMONTHDAY=n` in a month: 1..31 or from the end (-1 = last day). `None` if the month is shorter.
fn month_day(y: i32, m: u32, n: i8) -> Option<u32> {
    let len = days_in_month(y, m) as i32;
    let d = if n > 0 { i32::from(n) } else { len + 1 + i32::from(n) };
    (1..=len).contains(&d).then_some(d as u32)
}

/// Days of month `m` that are weekday `w`: all of them (`ord` 0), the n-th, or the n-th from the end.
pub(crate) fn weekday_days(y: i32, m: u32, ord: i8, w: Weekday) -> Vec<u32> {
    let Some(first) = NaiveDate::from_ymd_opt(y, m, 1) else { return vec![] };
    let offset = (7 + w.num_days_from_monday() - first.weekday().num_days_from_monday()) % 7;
    let all: Vec<u32> = (1 + offset..=days_in_month(y, m)).step_by(7).collect();
    match ord {
        0 => all,
        o if o > 0 => all.get(o as usize - 1).copied().into_iter().collect(),
        o => all.len().checked_sub(o.unsigned_abs() as usize).and_then(|i| all.get(i)).copied().into_iter().collect(),
    }
}

/// The local date of an instant in `tz`.
pub fn local_date(tz: Tz, t: i64) -> NaiveDate {
    Utc.timestamp_opt(t, 0).single().map(|d| d.with_timezone(&tz).date_naive()).unwrap_or_default()
}

/// The local date and time of an instant in `tz`.
pub fn local(tz: Tz, t: i64) -> NaiveDateTime {
    Utc.timestamp_opt(t, 0).single().map(|d| d.with_timezone(&tz).naive_local()).unwrap_or_default()
}

/// A local time to an instant: in a daylight-saving gap, moved forward by the gap; when it happens
/// twice, the first one.
pub fn resolve(tz: Tz, t: NaiveDateTime) -> i64 {
    match tz.from_local_datetime(&t) {
        chrono::LocalResult::Single(x) => x.timestamp(),
        chrono::LocalResult::Ambiguous(a, _) => a.timestamp(),
        chrono::LocalResult::None => {
            // The offset before the gap applied to the wall time lands right where it would have been.
            let before = tz.offset_from_utc_datetime(&(t - Duration::hours(3)));
            use chrono::Offset;
            let off = i64::from(before.fix().local_minus_utc());
            t.and_utc().timestamp() - off
        }
    }
}

/// What the expansion needs to know about the first occurrence of a series.
#[derive(Debug, Clone, Copy)]
pub struct Series<'a> {
    pub rule: &'a Rule,
    pub tz: Tz,
    /// First occurrence (epoch seconds) and its end.
    pub start: i64,
    pub end: i64,
    pub all_day: bool,
}

impl Series<'_> {
    /// Occurrences `(start, end)` that overlap `[from, to)`, in order, at most `cap`. A zero-length
    /// occurrence counts when it starts inside the range.
    pub fn between(&self, from: i64, to: i64, cap: usize) -> Vec<(i64, i64)> {
        let mut out = Vec::new();
        self.walk(|s, e| {
            if s >= to {
                return false;
            }
            if e > from || (e == s && s >= from) {
                out.push((s, e));
            }
            out.len() < cap
        });
        out
    }

    /// The first occurrence that starts at or after `t`.
    pub fn first_from(&self, t: i64) -> Option<(i64, i64)> {
        let mut found = None;
        self.walk(|s, e| {
            if s >= t {
                found = Some((s, e));
                return false;
            }
            true
        });
        found
    }

    /// Whether some occurrence starts exactly at `t`.
    pub fn has(&self, t: i64) -> bool {
        self.first_from(t).is_some_and(|(s, _)| s == t)
    }

    /// End of the last occurrence, if the series ends (`COUNT` or `UNTIL`).
    pub fn last_end(&self) -> Option<i64> {
        self.rule.count.or(self.rule.until.map(|_| 0))?;
        let mut last = None;
        self.walk(|_, e| {
            last = Some(e);
            true
        });
        Some(last.unwrap_or(self.end))
    }

    /// Number of occurrences that start before `t`.
    pub fn count_before(&self, t: i64) -> u32 {
        let mut n = 0;
        self.walk(|s, _| {
            if s >= t {
                return false;
            }
            n += 1;
            true
        });
        n
    }

    /// Calls `f(start, end)` for each occurrence, in order, until it returns `false`, the series
    /// ends or the walk gets too long.
    fn walk(&self, mut f: impl FnMut(i64, i64) -> bool) {
        let tz = self.tz;
        let first = local(tz, self.start);
        let (start_date, time) = if self.all_day { (first.date(), NaiveTime::MIN) } else { (first.date(), first.time()) };
        let first_local = start_date.and_time(time);
        let days = ((self.end - self.start) as f64 / 86_400.0).round().max(1.0) as i64;
        let dur = (self.end - self.start).max(0);
        let until = self.rule.until_ts(tz);
        let mut count = 0u32;
        for k in 0..MAX_PERIODS as i64 {
            let dates = self.rule.period(start_date, k);
            for d in dates {
                let ldt = d.and_time(time);
                if ldt < first_local {
                    continue;
                }
                let s = resolve(tz, ldt);
                if until.is_some_and(|u| s > u) {
                    return;
                }
                count += 1;
                if self.rule.count.is_some_and(|c| count > c) {
                    return;
                }
                let e = if self.all_day { resolve(tz, (d + Duration::days(days)).and_time(NaiveTime::MIN)) } else { s + dur };
                if !f(s, e) {
                    return;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ts(s: &str) -> i64 {
        chrono::DateTime::parse_from_rfc3339(s).unwrap().timestamp()
    }

    fn madrid() -> Tz {
        "Europe/Madrid".parse().unwrap()
    }

    #[test]
    fn parses_and_formats() {
        let r = Rule::parse("RRULE:freq=weekly;interval=2;byday=MO,fr;wkst=SU;until=20270101T000000Z").unwrap();
        assert_eq!(r.freq, Freq::Weekly);
        assert_eq!(r.to_rrule(), "FREQ=WEEKLY;INTERVAL=2;BYDAY=MO,FR;UNTIL=20270101T000000Z");
        let r = Rule::parse("FREQ=MONTHLY;BYDAY=-1FR;COUNT=3").unwrap();
        assert_eq!(r.to_rrule(), "FREQ=MONTHLY;BYDAY=-1FR;COUNT=3");
        assert!(Rule::parse("FREQ=HOURLY").is_err());
        assert!(Rule::parse("FREQ=DAILY;BYHOUR=9").is_err());
        assert!(Rule::parse("FREQ=WEEKLY;BYDAY=2MO").is_err());
        assert!(Rule::parse("FREQ=DAILY;COUNT=2;UNTIL=20270101").is_err());
        assert!(Rule::parse("INTERVAL=2").is_err());
        assert!(Rule::parse("FREQ=DAILY;COUNT=0").is_err());
        assert_eq!(
            Rule::parse("FREQ=WEEKLY;INTERVAL=2;BYDAY=MO,WE,FR;COUNT=10").unwrap().describe(),
            "Every 2 weeks on Monday, Wednesday and Friday, 10 times"
        );
        assert_eq!(Rule::parse("FREQ=MONTHLY;BYDAY=-1FR").unwrap().describe(), "Every month on last Friday");
    }

    #[test]
    fn weekly_keeps_local_time_across_dst() {
        // Every Monday at 10:00 in Madrid from 16 March 2026: UTC+1 until 29 March, then UTC+2.
        let r = Rule::parse("FREQ=WEEKLY;COUNT=3").unwrap();
        let s = Series { rule: &r, tz: madrid(), start: ts("2026-03-16T09:00:00Z"), end: ts("2026-03-16T10:00:00Z"), all_day: false };
        let occ = s.between(0, i64::MAX, 100);
        assert_eq!(
            occ.iter().map(|o| o.0).collect::<Vec<_>>(),
            vec![ts("2026-03-16T09:00:00Z"), ts("2026-03-23T09:00:00Z"), ts("2026-03-30T08:00:00Z")]
        );
        // The duration is kept.
        assert!(occ.iter().all(|(a, b)| b - a == 3600));
        // Back to winter time in October.
        let r = Rule::parse("FREQ=DAILY;INTERVAL=1").unwrap();
        let s = Series { rule: &r, tz: madrid(), start: ts("2026-10-24T08:00:00Z"), end: ts("2026-10-24T08:30:00Z"), all_day: false };
        let occ = s.between(ts("2026-10-24T00:00:00Z"), ts("2026-10-27T00:00:00Z"), 10);
        assert_eq!(
            occ.iter().map(|o| o.0).collect::<Vec<_>>(),
            vec![ts("2026-10-24T08:00:00Z"), ts("2026-10-25T09:00:00Z"), ts("2026-10-26T09:00:00Z")]
        );
    }

    #[test]
    fn skipped_hour_moves_forward() {
        // 02:30 doesn't exist in Madrid on 29 March 2026: it becomes 03:30 local (01:30 UTC).
        let r = Rule::parse("FREQ=DAILY;COUNT=3").unwrap();
        let s = Series { rule: &r, tz: madrid(), start: ts("2026-03-28T01:30:00Z"), end: ts("2026-03-28T02:00:00Z"), all_day: false };
        let occ: Vec<i64> = s.between(0, i64::MAX, 10).iter().map(|o| o.0).collect();
        assert_eq!(occ, vec![ts("2026-03-28T01:30:00Z"), ts("2026-03-29T01:30:00Z"), ts("2026-03-30T00:30:00Z")]);
    }

    #[test]
    fn monthly_variants() {
        let tz: Tz = "UTC".parse().unwrap();
        // The 31st: months without it are skipped.
        let r = Rule::parse("FREQ=MONTHLY;COUNT=4").unwrap();
        let s = Series { rule: &r, tz, start: ts("2026-01-31T12:00:00Z"), end: ts("2026-01-31T13:00:00Z"), all_day: false };
        let d: Vec<i64> = s.between(0, i64::MAX, 10).iter().map(|o| o.0).collect();
        assert_eq!(d, vec![ts("2026-01-31T12:00:00Z"), ts("2026-03-31T12:00:00Z"), ts("2026-05-31T12:00:00Z"), ts("2026-07-31T12:00:00Z")]);
        // Second Tuesday.
        let r = Rule::parse("FREQ=MONTHLY;BYDAY=2TU;COUNT=3").unwrap();
        let s = Series { rule: &r, tz, start: ts("2026-12-08T09:00:00Z"), end: ts("2026-12-08T10:00:00Z"), all_day: false };
        let d: Vec<i64> = s.between(0, i64::MAX, 10).iter().map(|o| o.0).collect();
        assert_eq!(d, vec![ts("2026-12-08T09:00:00Z"), ts("2027-01-12T09:00:00Z"), ts("2027-02-09T09:00:00Z")]);
        // Last Friday, and the last working day (BYSETPOS).
        let r = Rule::parse("FREQ=MONTHLY;BYDAY=-1FR;COUNT=2").unwrap();
        let s = Series { rule: &r, tz, start: ts("2026-12-25T09:00:00Z"), end: ts("2026-12-25T10:00:00Z"), all_day: false };
        assert_eq!(s.between(0, i64::MAX, 10)[1].0, ts("2027-01-29T09:00:00Z"));
        let r = Rule::parse("FREQ=MONTHLY;BYDAY=MO,TU,WE,TH,FR;BYSETPOS=-1;COUNT=2").unwrap();
        let s = Series { rule: &r, tz, start: ts("2026-10-30T09:00:00Z"), end: ts("2026-10-30T10:00:00Z"), all_day: false };
        let d: Vec<i64> = s.between(0, i64::MAX, 10).iter().map(|o| o.0).collect();
        assert_eq!(d, vec![ts("2026-10-30T09:00:00Z"), ts("2026-11-30T09:00:00Z")]);
        // Day from the end.
        let r = Rule::parse("FREQ=MONTHLY;BYMONTHDAY=-1;COUNT=2").unwrap();
        let s = Series { rule: &r, tz, start: ts("2027-01-31T09:00:00Z"), end: ts("2027-01-31T10:00:00Z"), all_day: false };
        assert_eq!(s.between(0, i64::MAX, 10)[1].0, ts("2027-02-28T09:00:00Z"));
    }

    #[test]
    fn yearly_and_leap_days() {
        let tz: Tz = "UTC".parse().unwrap();
        let r = Rule::parse("FREQ=YEARLY;COUNT=2").unwrap();
        let s = Series { rule: &r, tz, start: ts("2028-02-29T00:00:00Z"), end: ts("2028-03-01T00:00:00Z"), all_day: true };
        let d: Vec<i64> = s.between(0, i64::MAX, 10).iter().map(|o| o.0).collect();
        assert_eq!(d, vec![ts("2028-02-29T00:00:00Z"), ts("2032-02-29T00:00:00Z")]);
        let r = Rule::parse("FREQ=YEARLY;BYMONTH=11;BYDAY=4TH").unwrap();
        let s = Series { rule: &r, tz, start: ts("2026-11-26T18:00:00Z"), end: ts("2026-11-26T22:00:00Z"), all_day: false };
        assert_eq!(s.first_from(ts("2027-01-01T00:00:00Z")).unwrap().0, ts("2027-11-25T18:00:00Z"));
    }

    #[test]
    fn until_count_and_helpers() {
        let tz = madrid();
        // UNTIL as a date includes the whole day.
        let mut r = Rule::parse("FREQ=DAILY;UNTIL=20261203").unwrap();
        r.normalize(tz, false);
        assert_eq!(r.to_rrule(), "FREQ=DAILY;UNTIL=20261203T225959Z");
        let s = Series { rule: &r, tz, start: ts("2026-12-01T09:00:00Z"), end: ts("2026-12-01T10:00:00Z"), all_day: false };
        assert_eq!(s.between(0, i64::MAX, 100).len(), 3);
        assert_eq!(s.last_end(), Some(ts("2026-12-03T10:00:00Z")));
        assert!(s.has(ts("2026-12-02T09:00:00Z")));
        assert!(!s.has(ts("2026-12-02T09:30:00Z")));
        assert_eq!(s.count_before(ts("2026-12-03T09:00:00Z")), 2);
        // A series without an end.
        let r = Rule::parse("FREQ=WEEKLY;BYDAY=TU,TH").unwrap();
        let s = Series { rule: &r, tz, start: ts("2026-12-01T09:00:00Z"), end: ts("2026-12-01T10:00:00Z"), all_day: false };
        assert_eq!(s.last_end(), None);
        assert_eq!(s.between(ts("2026-12-01T00:00:00Z"), ts("2026-12-15T00:00:00Z"), 100).len(), 4);
        // The cap.
        assert_eq!(s.between(0, i64::MAX, 7).len(), 7);
        // Ending it before a date.
        let mut r2 = r.clone();
        r2.end_before(tz, false, ts("2026-12-08T09:00:00Z"));
        let s = Series { rule: &r2, tz, start: ts("2026-12-01T09:00:00Z"), end: ts("2026-12-01T10:00:00Z"), all_day: false };
        assert_eq!(s.between(0, i64::MAX, 100).len(), 2);
    }

    #[test]
    fn all_day_series_in_a_zone() {
        // All-day every day in Madrid: each occurrence spans local midnight to midnight (23 h on the change).
        let tz = madrid();
        let r = Rule::parse("FREQ=DAILY;COUNT=2").unwrap();
        let s = Series { rule: &r, tz, start: ts("2026-03-28T23:00:00Z"), end: ts("2026-03-29T22:00:00Z"), all_day: true };
        let occ = s.between(0, i64::MAX, 10);
        assert_eq!(
            occ,
            vec![(ts("2026-03-28T23:00:00Z"), ts("2026-03-29T22:00:00Z")), (ts("2026-03-29T22:00:00Z"), ts("2026-03-30T22:00:00Z"))]
        );
    }
}
