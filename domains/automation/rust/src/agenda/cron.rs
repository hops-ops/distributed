//! Five-field cron expressions (`minute hour day-of-month month day-of-week`).

use std::time::{Duration, SystemTime};

use crate::error::{ToolkitError, ToolkitResult};
use crate::time::Civil;

/// Parsed 5-field cron expression, evaluated in UTC.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CronExpr {
    minutes: Vec<u32>,
    hours: Vec<u32>,
    days: Vec<u32>,
    months: Vec<u32>,
    weekdays: Vec<u32>,
    raw: String,
}

impl CronExpr {
    pub fn parse(expr: &str) -> ToolkitResult<Self> {
        let raw = expr.trim().to_string();
        let fields: Vec<&str> = raw.split_whitespace().collect();
        if fields.len() != 5 {
            return Err(ToolkitError::rejected("cron expression must have 5 fields"));
        }
        Ok(Self {
            minutes: parse_field(fields[0], 0, 59)?,
            hours: parse_field(fields[1], 0, 23)?,
            days: parse_field(fields[2], 1, 31)?,
            months: parse_field(fields[3], 1, 12)?,
            weekdays: parse_weekday(fields[4])?,
            raw,
        })
    }

    pub fn as_str(&self) -> &str {
        &self.raw
    }

    /// Next fire strictly after `after`.
    pub fn next_after(&self, after: SystemTime) -> ToolkitResult<SystemTime> {
        let mut cursor = after + Duration::from_secs(60 - (unix_secs(after)? % 60) as u64);
        // Align to the next whole minute.
        let secs = unix_secs(cursor)?;
        cursor = crate::time::from_unix_ms((secs - (secs % 60)) * 1000)?;
        if cursor <= after {
            cursor += Duration::from_secs(60);
        }
        for _ in 0..(366 * 24 * 60) {
            let civil = Civil::from_system_time(cursor)?;
            if self.matches(&civil) {
                return Ok(cursor);
            }
            cursor += Duration::from_secs(60);
        }
        Err(ToolkitError::rejected(
            "cron expression has no fire time in the next year",
        ))
    }

    fn matches(&self, civil: &Civil) -> bool {
        self.minutes.contains(&civil.minute)
            && self.hours.contains(&civil.hour)
            && self.months.contains(&civil.month)
            && self.days.contains(&civil.day)
            && self.weekdays.contains(&weekday(civil))
    }
}

fn unix_secs(time: SystemTime) -> ToolkitResult<i64> {
    Ok(crate::time::unix_ms(time)? / 1000)
}

fn weekday(civil: &Civil) -> u32 {
    // 1970-01-01 was Thursday (4). Cron Sunday = 0.
    let days = crate::time::unix_ms(civil.to_system_time().unwrap_or(SystemTime::UNIX_EPOCH))
        .unwrap_or(0)
        / 1000
        / 86_400;
    ((days + 4).rem_euclid(7)) as u32
}

fn parse_weekday(field: &str) -> ToolkitResult<Vec<u32>> {
    let mut values = parse_field(field, 0, 7)?;
    for value in &mut values {
        if *value == 7 {
            *value = 0;
        }
    }
    values.sort_unstable();
    values.dedup();
    Ok(values)
}

fn parse_field(field: &str, min: u32, max: u32) -> ToolkitResult<Vec<u32>> {
    let mut values = Vec::new();
    for part in field.split(',') {
        values.extend(parse_part(part, min, max)?);
    }
    values.sort_unstable();
    values.dedup();
    if values.is_empty() {
        return Err(ToolkitError::rejected("empty cron field"));
    }
    Ok(values)
}

fn parse_part(part: &str, min: u32, max: u32) -> ToolkitResult<Vec<u32>> {
    let (range, step) = if let Some((range, step)) = part.split_once('/') {
        let step: u32 = step
            .parse()
            .map_err(|_| ToolkitError::rejected("invalid cron step"))?;
        if step == 0 {
            return Err(ToolkitError::rejected("cron step must be > 0"));
        }
        (range, step)
    } else {
        (part, 1)
    };
    let (start, end) = if range == "*" {
        (min, max)
    } else if let Some((a, b)) = range.split_once('-') {
        (parse_bound(a, min, max)?, parse_bound(b, min, max)?)
    } else {
        let value = parse_bound(range, min, max)?;
        (value, value)
    };
    if start > end {
        return Err(ToolkitError::rejected("cron range start > end"));
    }
    Ok((start..=end).step_by(step as usize).collect())
}

fn parse_bound(value: &str, min: u32, max: u32) -> ToolkitResult<u32> {
    let parsed: u32 = value
        .parse()
        .map_err(|_| ToolkitError::rejected(format!("invalid cron value '{value}'")))?;
    if parsed < min || parsed > max {
        return Err(ToolkitError::rejected(format!(
            "cron value {parsed} outside {min}-{max}"
        )));
    }
    Ok(parsed)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::time::parse_rfc3339;

    #[test]
    fn hourly_cron_next_after() {
        let cron = CronExpr::parse("0 * * * *").unwrap();
        let now = parse_rfc3339("2026-12-19T12:00:00Z").unwrap();
        let next = cron.next_after(now).unwrap();
        assert_eq!(
            Civil::from_system_time(next).unwrap(),
            Civil {
                year: 2026,
                month: 12,
                day: 19,
                hour: 13,
                minute: 0,
                second: 0,
            }
        );
    }
}
