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
    UNIX_EPOCH
        .checked_add(Duration::from_millis(ms as u64))
        .ok_or_else(out_of_range)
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
            year: year.clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32,
            month,
            day,
            hour: tod / 3600,
            minute: (tod % 3600) / 60,
            second: tod % 60,
        }
    }

    fn seconds(self) -> ToolkitResult<i64> {
        if self.hour >= 24 || self.minute >= 60 || self.second >= 60 {
            return Err(ToolkitError::rejected("invalid civil clock"));
        }
        let days = days_from_civil(self.year, self.month, self.day)?;
        // An i32 year fits in i64 seconds, but may overflow milliseconds.
        Ok(days * 86_400 + i64::from(self.hour * 3600 + self.minute * 60 + self.second))
    }

    pub fn to_system_time(self) -> ToolkitResult<SystemTime> {
        from_unix_ms(self.seconds()?.checked_mul(1000).ok_or_else(out_of_range)?)
    }

    pub fn add_days(self, days: i32) -> ToolkitResult<Self> {
        let time = self.to_system_time()?;
        let delta = Duration::from_secs(u64::from(days.unsigned_abs()) * 86_400);
        let shifted = if days < 0 {
            time.checked_sub(delta)
        } else {
            time.checked_add(delta)
        };
        Self::from_system_time(shifted.ok_or_else(out_of_range)?)
    }
}

fn out_of_range() -> ToolkitError {
    ToolkitError::rejected("timestamp is out of range")
}

fn days_from_civil(year: i32, month: u32, day: u32) -> ToolkitResult<i64> {
    if !(1..=12).contains(&month) || day == 0 || day > 31 {
        return Err(ToolkitError::rejected("invalid civil date"));
    }
    let y = i64::from(year) - i64::from(month <= 2);
    let era = y.div_euclid(400);
    let yoe = (y - era * 400) as u32;
    let mp = if month > 2 { month - 3 } else { month + 9 };
    let doy = (153 * mp + 2) / 5 + day - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146_097 + i64::from(doe) - 719_468;
    if civil_from_days(days) != (i64::from(year), month, day) {
        return Err(ToolkitError::rejected("invalid civil date"));
    }
    Ok(days)
}

fn civil_from_days(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = (z - era * 146_097) as u32;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
    let y = i64::from(yoe) + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = if m <= 2 { y + 1 } else { y };
    (year, m, d)
}

/// Parse a timestamp with a UTC designator or numeric offset (±HH:MM or ±HHMM).
pub fn parse_rfc3339(value: &str) -> ToolkitResult<SystemTime> {
    use time::{format_description::well_known::Rfc3339, OffsetDateTime};

    let value = value.trim();
    let invalid = || ToolkitError::rejected("invalid RFC 3339 timestamp");
    if !value.is_ascii() || !matches!(value.as_bytes().get(10), Some(b'T' | b't')) {
        return Err(invalid());
    }
    // Normalize the compact ISO offset before delegating field validation,
    // leap days and fractional seconds to the RFC parser.
    let normalized;
    let value = if value.len() >= 24 && matches!(value.as_bytes()[value.len() - 5], b'+' | b'-') {
        let (head, minutes) = value.split_at(value.len() - 2);
        normalized = format!("{head}:{minutes}");
        &normalized
    } else {
        value
    };
    let utc = OffsetDateTime::parse(value, &Rfc3339).map_err(|_| invalid())?;
    let seconds = u64::try_from(utc.unix_timestamp()).map_err(|_| out_of_range())?;
    UNIX_EPOCH
        .checked_add(Duration::new(seconds, utc.nanosecond()))
        .ok_or_else(out_of_range)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn timestamp_validation_and_utc_boundaries() {
        for value in [
            "2026-02-30T12:00:00Z",
            "2025-02-29T00:00:00Z",
            "2026-12-19T12:00:00:99Z",
            "2026-12-19T12:00:00.Z",
            "2026-12-19T12:00:00.invalidZ",
            "2026-12-19T12:00:00+€a",
            "2026-12-19T12:00:00+00:60",
            "2026-12-19T12:00:00-2400",
            "1970-01-01T00:00:00+00:01",
        ] {
            assert!(parse_rfc3339(value).is_err(), "{value}");
        }
        assert_eq!(
            parse_rfc3339("1969-12-31T23:00:00-01:00").unwrap(),
            UNIX_EPOCH
        );
        assert_eq!(
            parse_rfc3339("1970-01-01T01:30:00.123456+0130").unwrap(),
            UNIX_EPOCH + Duration::from_micros(123456)
        );
        assert_eq!(
            unix_ms(parse_rfc3339("1970-01-01T00:00:00.123Z").unwrap()).unwrap(),
            123
        );
    }

    #[test]
    fn civil_bounds_and_signed_days() {
        let leap = Civil::from_system_time(parse_rfc3339("2024-02-29T12:00:00Z").unwrap()).unwrap();
        assert_eq!(leap.add_days(1).unwrap().add_days(-1).unwrap(), leap);
        assert!(Civil::from_unix_secs(0).add_days(-1).is_err());
        for invalid in [
            Civil { hour: 24, ..leap },
            Civil { minute: 60, ..leap },
            Civil {
                second: u32::MAX,
                ..leap
            },
            Civil { year: 2023, ..leap },
            Civil {
                year: i32::MAX,
                day: 1,
                ..leap
            },
            Civil {
                year: i32::MIN,
                day: 1,
                ..leap
            },
        ] {
            assert!(invalid.to_system_time().is_err());
        }
    }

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
