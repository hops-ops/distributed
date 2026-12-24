//! Minimal RFC 3339 parsing for provider billing-period timestamps.

use crate::error::{CommerceError, CommerceResult};

/// Parse an RFC 3339 UTC timestamp into Unix milliseconds.
pub fn parse_rfc3339_ms(value: &str) -> CommerceResult<i64> {
    let value = value.trim();
    let (datetime, offset_ms) = split_offset(value)?;
    let (date, time) = datetime
        .split_once('T')
        .ok_or_else(|| CommerceError::rejected("timestamp missing 'T'"))?;
    let mut date_parts = date.split('-');
    let year: i32 = parse_part(date_parts.next(), "year")?;
    let month: u32 = parse_part(date_parts.next(), "month")?;
    let day: u32 = parse_part(date_parts.next(), "day")?;
    if date_parts.next().is_some() {
        return Err(CommerceError::rejected("invalid timestamp date"));
    }
    let time = time.trim_end_matches('Z');
    let (hms, frac_ms) = match time.split_once('.') {
        Some((hms, frac)) => (hms, parse_fraction_ms(frac)?),
        None => (time, 0),
    };
    let mut time_parts = hms.split(':');
    let hour: u32 = parse_part(time_parts.next(), "hour")?;
    let minute: u32 = parse_part(time_parts.next(), "minute")?;
    let second: u32 = parse_part(time_parts.next(), "second")?;
    if time_parts.next().is_some() || hour > 23 || minute > 59 || second > 60 {
        return Err(CommerceError::rejected("invalid timestamp time"));
    }
    let days = days_from_civil(year, month, day)?;
    let secs = days
        .checked_mul(86_400)
        .and_then(|value| value.checked_add(i64::from(hour) * 3600))
        .and_then(|value| value.checked_add(i64::from(minute) * 60))
        .and_then(|value| value.checked_add(i64::from(second)))
        .ok_or_else(|| CommerceError::rejected("timestamp is out of range"))?;
    secs.checked_mul(1000)
        .and_then(|value| value.checked_add(frac_ms))
        .and_then(|value| value.checked_sub(offset_ms))
        .ok_or_else(|| CommerceError::rejected("timestamp is out of range"))
}

fn split_offset(value: &str) -> CommerceResult<(&str, i64)> {
    if let Some(stripped) = value.strip_suffix('Z') {
        return Ok((stripped, 0));
    }
    if let Some(index) = value.rfind(['+', '-']) {
        if index > 10 {
            let (datetime, offset) = value.split_at(index);
            return Ok((datetime, parse_offset_ms(offset)?));
        }
    }
    Err(CommerceError::rejected("timestamp missing timezone"))
}

fn parse_offset_ms(offset: &str) -> CommerceResult<i64> {
    let sign = match offset.as_bytes().first() {
        Some(b'+') => 1,
        Some(b'-') => -1,
        _ => return Err(CommerceError::rejected("invalid timestamp offset")),
    };
    let rest = &offset[1..];
    let (hours, minutes) = rest
        .split_once(':')
        .ok_or_else(|| CommerceError::rejected("invalid timestamp offset"))?;
    let hours: i64 = hours
        .parse()
        .map_err(|_| CommerceError::rejected("invalid timestamp offset"))?;
    let minutes: i64 = minutes
        .parse()
        .map_err(|_| CommerceError::rejected("invalid timestamp offset"))?;
    Ok(sign * (hours * 3_600_000 + minutes * 60_000))
}

fn parse_fraction_ms(frac: &str) -> CommerceResult<i64> {
    let digits: String = frac.chars().take_while(|ch| ch.is_ascii_digit()).collect();
    if digits.is_empty() {
        return Err(CommerceError::rejected("invalid timestamp fraction"));
    }
    let mut millis = digits;
    while millis.len() < 3 {
        millis.push('0');
    }
    millis.truncate(3);
    millis
        .parse()
        .map_err(|_| CommerceError::rejected("invalid timestamp fraction"))
}

fn parse_part<T: std::str::FromStr>(value: Option<&str>, field: &str) -> CommerceResult<T> {
    value
        .ok_or_else(|| CommerceError::rejected(format!("timestamp missing {field}")))?
        .parse()
        .map_err(|_| CommerceError::rejected(format!("invalid timestamp {field}")))
}

fn days_from_civil(year: i32, month: u32, day: u32) -> CommerceResult<i64> {
    if !(1..=12).contains(&month) || day == 0 || day > 31 {
        return Err(CommerceError::rejected("invalid timestamp date"));
    }
    let year = i64::from(year);
    let month = i64::from(month);
    let day = i64::from(day);
    let year = if month <= 2 { year - 1 } else { year };
    let era = year.div_euclid(400);
    let yoe = year.rem_euclid(400);
    let mp = if month > 2 { month - 3 } else { month + 9 };
    let doy = (153 * mp + 2) / 5 + day - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    Ok(era * 146_097 + doe - 719_468)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_utc_rfc3339() {
        assert_eq!(parse_rfc3339_ms("1970-01-01T00:00:00Z").unwrap(), 0);
        assert_eq!(
            parse_rfc3339_ms("2026-12-19T12:00:00Z").unwrap(),
            1_797_681_600_000
        );
    }
}
