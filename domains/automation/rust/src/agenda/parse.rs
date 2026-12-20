//! Human-readable and ISO-8601 schedule parsing, mirroring agenda.js.

use std::time::{Duration, SystemTime};

use super::cron::CronExpr;
use crate::error::{ToolkitError, ToolkitResult};
use crate::time::{parse_rfc3339, unix_ms, Civil};

/// Recurring interval: a fixed duration or a cron expression.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EverySpec {
    Interval(Duration),
    Cron(CronExpr),
}

impl EverySpec {
    pub fn next_after(&self, after: SystemTime) -> ToolkitResult<SystemTime> {
        match self {
            Self::Interval(interval) => after
                .checked_add(*interval)
                .ok_or_else(|| ToolkitError::rejected("interval overflow")),
            Self::Cron(cron) => cron.next_after(after),
        }
    }

    pub fn as_human(&self) -> String {
        match self {
            Self::Interval(interval) => format!("{} ms", interval.as_millis()),
            Self::Cron(cron) => cron.as_str().to_string(),
        }
    }
}

/// Parse `agenda.schedule` `when`: ISO-8601 or a human string.
pub fn parse_when(when: &str, now: SystemTime) -> ToolkitResult<SystemTime> {
    let raw = when.trim();
    if raw.is_empty() {
        return Err(ToolkitError::rejected("schedule time must not be empty"));
    }
    if looks_like_rfc3339(raw) {
        return parse_rfc3339(raw);
    }
    let lower = raw.to_ascii_lowercase();
    if lower == "now" {
        return Ok(now);
    }
    if let Some(rest) = lower.strip_prefix("in ") {
        let delay = parse_duration(rest)?;
        return now
            .checked_add(delay)
            .ok_or_else(|| ToolkitError::rejected("schedule time overflow"));
    }
    if let Some(rest) = lower.strip_prefix("tomorrow at ") {
        return at_day(now, 1, rest);
    }
    if let Some(rest) = lower.strip_prefix("today at ") {
        return at_day(now, 0, rest);
    }
    Err(ToolkitError::rejected(format!(
        "unrecognized schedule time '{when}'"
    )))
}

/// Parse `agenda.every` interval: `"5 minutes"`, `"1 hour"`, `"3 days"`, or cron.
pub fn parse_every(spec: &str) -> ToolkitResult<EverySpec> {
    let raw = spec.trim();
    if raw.is_empty() {
        return Err(ToolkitError::rejected("interval must not be empty"));
    }
    if raw.split_whitespace().count() == 5 && raw.chars().any(|c| c.is_ascii_digit() || c == '*') {
        return Ok(EverySpec::Cron(CronExpr::parse(raw)?));
    }
    Ok(EverySpec::Interval(parse_duration(
        &raw.to_ascii_lowercase(),
    )?))
}

fn looks_like_rfc3339(value: &str) -> bool {
    value.len() >= 20 && value.as_bytes().get(4) == Some(&b'-') && value.contains('T')
}

fn parse_duration(value: &str) -> ToolkitResult<Duration> {
    let value = value.trim();
    let mut parts = value.split_whitespace();
    let amount: u64 = parts
        .next()
        .ok_or_else(|| ToolkitError::rejected("missing duration amount"))?
        .parse()
        .map_err(|_| ToolkitError::rejected("duration amount must be a number"))?;
    if amount == 0 {
        return Err(ToolkitError::rejected("duration must be > 0"));
    }
    let unit = parts
        .next()
        .ok_or_else(|| ToolkitError::rejected("missing duration unit"))?;
    if parts.next().is_some() {
        return Err(ToolkitError::rejected("unexpected extra duration tokens"));
    }
    let seconds = match unit {
        "second" | "seconds" | "sec" | "secs" => amount,
        "minute" | "minutes" | "min" | "mins" => amount.saturating_mul(60),
        "hour" | "hours" | "hr" | "hrs" => amount.saturating_mul(3600),
        "day" | "days" => amount.saturating_mul(86_400),
        "week" | "weeks" => amount.saturating_mul(7 * 86_400),
        _ => {
            return Err(ToolkitError::rejected(format!(
                "unknown duration unit '{unit}'"
            )))
        }
    };
    Ok(Duration::from_secs(seconds))
}

fn at_day(now: SystemTime, add_days: i32, clock: &str) -> ToolkitResult<SystemTime> {
    let (hour, minute) = parse_clock(clock)?;
    let mut civil = Civil::from_system_time(now)?;
    if add_days != 0 {
        civil = civil.add_days(add_days)?;
    }
    civil.hour = hour;
    civil.minute = minute;
    civil.second = 0;
    let at = civil.to_system_time()?;
    if add_days == 0 && unix_ms(at)? <= unix_ms(now)? {
        let tomorrow = civil.add_days(1)?;
        return tomorrow.to_system_time();
    }
    Ok(at)
}

fn parse_clock(value: &str) -> ToolkitResult<(u32, u32)> {
    let value = value.trim();
    if value == "noon" {
        return Ok((12, 0));
    }
    if value == "midnight" {
        return Ok((0, 0));
    }
    let (clock, meridiem) = if let Some(stripped) = value.strip_suffix("am") {
        (stripped.trim(), Some(false))
    } else if let Some(stripped) = value.strip_suffix("pm") {
        (stripped.trim(), Some(true))
    } else {
        (value, None)
    };
    let (hour_s, minute_s) = clock.split_once(':').unwrap_or((clock, "0"));
    let mut hour: u32 = hour_s
        .parse()
        .map_err(|_| ToolkitError::rejected("invalid hour"))?;
    let minute: u32 = minute_s
        .parse()
        .map_err(|_| ToolkitError::rejected("invalid minute"))?;
    if minute > 59 {
        return Err(ToolkitError::rejected("invalid minute"));
    }
    if let Some(pm) = meridiem {
        if hour == 0 || hour > 12 {
            return Err(ToolkitError::rejected("invalid 12-hour clock"));
        }
        if pm && hour != 12 {
            hour += 12;
        }
        if !pm && hour == 12 {
            hour = 0;
        }
    } else if hour > 23 {
        return Err(ToolkitError::rejected("invalid hour"));
    }
    Ok((hour, minute))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::time::parse_rfc3339;

    fn at(iso: &str) -> SystemTime {
        parse_rfc3339(iso).unwrap()
    }

    fn civil(time: SystemTime) -> Civil {
        Civil::from_system_time(time).unwrap()
    }

    #[test]
    fn parse_in_five_minutes() {
        let now = at("2026-12-19T12:00:00Z");
        let when = parse_when("in 5 minutes", now).unwrap();
        assert_eq!(when, now + Duration::from_secs(300));
    }

    #[test]
    fn parse_in_twenty_minutes() {
        let now = at("2026-12-19T12:00:00Z");
        let when = parse_when("in 20 minutes", now).unwrap();
        assert_eq!(when, now + Duration::from_secs(1200));
    }

    #[test]
    fn parse_tomorrow_at_noon() {
        let now = at("2026-12-19T08:15:00Z");
        let when = parse_when("tomorrow at noon", now).unwrap();
        let c = civil(when);
        assert_eq!(
            (c.year, c.month, c.day, c.hour, c.minute),
            (2026, 12, 20, 12, 0)
        );
    }

    #[test]
    fn parse_tomorrow_at_5pm() {
        let now = at("2026-12-19T08:15:00Z");
        let when = parse_when("tomorrow at 5pm", now).unwrap();
        let c = civil(when);
        assert_eq!((c.day, c.hour, c.minute), (20, 17, 0));
    }

    #[test]
    fn parse_iso_timestamp() {
        let now = at("2026-12-19T08:15:00Z");
        let when = parse_when("2026-12-21T09:30:00Z", now).unwrap();
        assert_eq!(when, at("2026-12-21T09:30:00Z"));
    }

    #[test]
    fn parse_every_fifteen_minutes_and_cron() {
        match parse_every("15 minutes").unwrap() {
            EverySpec::Interval(d) => assert_eq!(d, Duration::from_secs(900)),
            EverySpec::Cron(_) => panic!("expected interval"),
        }
        match parse_every("1 hour").unwrap() {
            EverySpec::Interval(d) => assert_eq!(d, Duration::from_secs(3600)),
            EverySpec::Cron(_) => panic!("expected interval"),
        }
        match parse_every("3 days").unwrap() {
            EverySpec::Interval(d) => assert_eq!(d, Duration::from_secs(3 * 86_400)),
            EverySpec::Cron(_) => panic!("expected interval"),
        }
        match parse_every("0 * * * *").unwrap() {
            EverySpec::Cron(cron) => assert_eq!(cron.as_str(), "0 * * * *"),
            EverySpec::Interval(_) => panic!("expected cron"),
        }
        match parse_every("5 minutes").unwrap() {
            EverySpec::Interval(d) => assert_eq!(d, Duration::from_secs(300)),
            EverySpec::Cron(_) => panic!("expected interval"),
        }
    }
}
