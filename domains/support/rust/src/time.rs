//! UTC civil time helpers used by the agenda parser.

use std::time::{Duration, SystemTime, UNIX_EPOCH};

use crate::error::{ToolkitError, ToolkitResult};

/// Milliseconds since Unix epoch.
pub fn unix_ms(time: SystemTime) -> ToolkitResult<i64> {
    let duration = time
        .duration_since(UNIX_EPOCH)
        .map_err(|_| ToolkitError::rejected("timestamp is before Unix epoch"))?;
    i64::try_from(duration.as_millis())
        .map_err(|_| ToolkitError::rejected("timestamp is out of range"))
}

/// SystemTime from Unix milliseconds.
pub fn from_unix_ms(ms: i64) -> ToolkitResult<SystemTime> {
    if ms < 0 {
        return Err(ToolkitError::rejected("timestamp is before Unix epoch"));
    }
    Ok(UNIX_EPOCH + Duration::from_millis(ms as u64))
}

/// UTC civil datetime.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Civil {
    pub year: i32,
    pub month: u32,
    pub day: u32,
    pub hour: u32,
    pub minute: u32,
    pub second: u32,
}

impl Civil {
    pub fn from_system_time(time: SystemTime) -> ToolkitResult<Self> {
        let ms = unix_ms(time)?;
        Ok(Self::from_unix_secs(ms / 1000))
    }

    pub fn from_unix_secs(secs: i64) -> Self {
        let days = secs.div_euclid(86_400);
        let tod = secs.rem_euclid(86_400) as u32;
        let (year, month, day) = civil_from_days(days);
        Self {
            year,
            month,
            day,
            hour: tod / 3600,
            minute: (tod % 3600) / 60,
            second: tod % 60,
        }
    }

    pub fn to_system_time(self) -> ToolkitResult<SystemTime> {
        let days = days_from_civil(self.year, self.month, self.day)?;
        let secs = days
            .checked_mul(86_400)
            .and_then(|d| {
                d.checked_add(i64::from(self.hour * 3600 + self.minute * 60 + self.second))
            })
            .ok_or_else(|| ToolkitError::rejected("civil time out of range"))?;
        from_unix_ms(secs * 1000)
    }

    pub fn add_days(self, days: i32) -> ToolkitResult<Self> {
        let time = self.to_system_time()? + Duration::from_secs((days as i64 * 86_400) as u64);
        Self::from_system_time(time)
    }
}

fn days_from_civil(year: i32, month: u32, day: u32) -> ToolkitResult<i64> {
    if !(1..=12).contains(&month) || day == 0 || day > 31 {
        return Err(ToolkitError::rejected("invalid civil date"));
    }
    let y = if month <= 2 { year - 1 } else { year };
    let era = y.div_euclid(400);
    let yoe = (y - era * 400) as u32;
    let mp = if month > 2 { month - 3 } else { month + 9 };
    let doy = (153 * mp + 2) / 5 + day - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    Ok(i64::from(era) * 146_097 + i64::from(doe) - 719_468)
}

fn civil_from_days(days: i64) -> (i32, u32, u32) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = (z - era * 146_097) as u32;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
    let y = yoe as i32 + era as i32 * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = if m <= 2 { y + 1 } else { y };
    (year, m, d)
}

/// Parse RFC 3339 / ISO-8601 timestamps (`Z` or numeric offset).
pub fn parse_rfc3339(value: &str) -> ToolkitResult<SystemTime> {
    let value = value.trim();
    let (datetime, offset_secs) = split_offset(value)?;
    let (date, time) = datetime
        .split_once('T')
        .or_else(|| datetime.split_once('t'))
        .ok_or_else(|| ToolkitError::rejected("timestamp must contain 'T'"))?;
    let mut date_parts = date.split('-');
    let year: i32 = parse_num(date_parts.next(), "year")?;
    let month: u32 = parse_num(date_parts.next(), "month")?;
    let day: u32 = parse_num(date_parts.next(), "day")?;
    if date_parts.next().is_some() {
        return Err(ToolkitError::rejected("invalid date"));
    }
    let time = time.split('.').next().unwrap_or(time);
    let mut time_parts = time.split(':');
    let hour: u32 = parse_num(time_parts.next(), "hour")?;
    let minute: u32 = parse_num(time_parts.next(), "minute")?;
    let second: u32 = parse_num(time_parts.next(), "second")?;
    if hour > 23 || minute > 59 || second > 60 {
        return Err(ToolkitError::rejected("invalid clock time"));
    }
    let civil = Civil {
        year,
        month,
        day,
        hour,
        minute,
        second: second.min(59),
    };
    let utc = civil.to_system_time()?;
    if offset_secs == 0 {
        Ok(utc)
    } else if offset_secs > 0 {
        utc.checked_sub(Duration::from_secs(offset_secs as u64))
            .ok_or_else(|| ToolkitError::rejected("timestamp offset underflow"))
    } else {
        utc.checked_add(Duration::from_secs((-offset_secs) as u64))
            .ok_or_else(|| ToolkitError::rejected("timestamp offset overflow"))
    }
}

fn split_offset(value: &str) -> ToolkitResult<(&str, i32)> {
    if let Some(stripped) = value.strip_suffix('Z').or_else(|| value.strip_suffix('z')) {
        return Ok((stripped, 0));
    }
    if let Some(idx) = value.rfind(['+', '-']) {
        if idx >= 19 {
            let (head, tail) = value.split_at(idx);
            return Ok((head, parse_offset(tail)?));
        }
    }
    Err(ToolkitError::rejected(
        "timestamp must end with Z or a numeric offset",
    ))
}

fn parse_offset(value: &str) -> ToolkitResult<i32> {
    let sign = if let Some(rest) = value.strip_prefix('+') {
        (1, rest)
    } else if let Some(rest) = value.strip_prefix('-') {
        (-1, rest)
    } else {
        return Err(ToolkitError::rejected("invalid timestamp offset"));
    };
    let (hours, minutes) = if let Some((h, m)) = sign.1.split_once(':') {
        (
            parse_num::<u32>(Some(h), "offset hour")?,
            parse_num::<u32>(Some(m), "offset minute")?,
        )
    } else if sign.1.len() == 4 {
        (
            parse_num(Some(&sign.1[..2]), "offset hour")?,
            parse_num::<u32>(Some(&sign.1[2..]), "offset minute")?,
        )
    } else {
        return Err(ToolkitError::rejected("invalid timestamp offset"));
    };
    Ok(sign.0 * (hours as i32 * 3600 + minutes as i32 * 60))
}

fn parse_num<T: std::str::FromStr>(value: Option<&str>, field: &str) -> ToolkitResult<T> {
    value
        .ok_or_else(|| ToolkitError::rejected(format!("missing {field}")))?
        .parse()
        .map_err(|_| ToolkitError::rejected(format!("invalid {field}")))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rfc3339_zulu_round_trip() {
        let parsed = parse_rfc3339("2026-12-19T12:00:00Z").unwrap();
        let civil = Civil::from_system_time(parsed).unwrap();
        assert_eq!(
            (civil.year, civil.month, civil.day, civil.hour, civil.minute),
            (2026, 12, 19, 12, 0)
        );
    }
}

#[cfg(test)]
mod contract_tests {
    use super::*;

    #[test]
    fn round_trip_timestamp() {
        for ms in [0, 1, 1_800_000_000_123] {
            assert_eq!(unix_ms(from_unix_ms(ms).unwrap()).unwrap(), ms);
        }
        assert!(from_unix_ms(-1).is_err());
        assert!(unix_ms(UNIX_EPOCH - Duration::from_millis(1)).is_err());
    }
}
