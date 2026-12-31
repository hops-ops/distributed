//! Clock and timestamp validation. `wasm32-unknown-unknown` has no `SystemTime::now`.

use std::time::SystemTime;

pub(crate) fn now() -> SystemTime {
    #[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
    {
        SystemTime::UNIX_EPOCH + std::time::Duration::from_millis(js_sys::Date::now() as u64)
    }
    #[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
    {
        SystemTime::now()
    }
}

pub(crate) fn is_rfc3339_timestamp(value: &str) -> bool {
    let bytes = value.as_bytes();
    if bytes.len() < 20
        || bytes.get(4) != Some(&b'-')
        || bytes.get(7) != Some(&b'-')
        || !matches!(bytes.get(10), Some(b'T' | b't'))
        || bytes.get(13) != Some(&b':')
        || bytes.get(16) != Some(&b':')
    {
        return false;
    }
    let digits = |range: std::ops::Range<usize>| -> Option<u32> {
        std::str::from_utf8(bytes.get(range)?).ok()?.parse().ok()
    };
    let (Some(year), Some(month), Some(day), Some(hour), Some(minute), Some(second)) = (
        digits(0..4),
        digits(5..7),
        digits(8..10),
        digits(11..13),
        digits(14..16),
        digits(17..19),
    ) else {
        return false;
    };
    let leap = year % 4 == 0 && (year % 100 != 0 || year % 400 == 0);
    let max_day = match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if leap => 29,
        2 => 28,
        _ => return false,
    };
    if day == 0 || day > max_day || hour > 23 || minute > 59 || second > 60 {
        return false;
    }

    let mut cursor = 19;
    if bytes.get(cursor) == Some(&b'.') {
        cursor += 1;
        let fraction_start = cursor;
        while bytes.get(cursor).is_some_and(u8::is_ascii_digit) {
            cursor += 1;
        }
        if cursor == fraction_start {
            return false;
        }
    }
    match bytes.get(cursor) {
        Some(b'Z' | b'z') => cursor + 1 == bytes.len(),
        Some(b'+' | b'-') => {
            if cursor + 6 != bytes.len() || bytes.get(cursor + 3) != Some(&b':') {
                return false;
            }
            let hour = digits(cursor + 1..cursor + 3);
            let minute = digits(cursor + 4..cursor + 6);
            matches!((hour, minute), (Some(0..=23), Some(0..=59)))
        }
        _ => false,
    }
}

/// The instant a stored `timestamptz` is, in microseconds since the start of
/// Julian day 0 (UTC). `None` unless `text` is spelled as RFC 3339, or as
/// Postgres prints it (`2026-01-31 12:30:45.5+00`), in the years 1 to 9999
/// and with at most the six fraction digits that Postgres keeps.
///
/// Two spellings of one instant are equal here exactly when Postgres calls
/// them equal. `text` is a value that Postgres took, so its fields are in
/// range.
pub(crate) fn instant(text: &str) -> Option<i64> {
    let digits = |part: &str| -> Option<i64> {
        let digits = !part.is_empty() && part.bytes().all(|byte| byte.is_ascii_digit());
        digits.then(|| part.parse().ok())?
    };
    let field = |at: usize, separator: &str| -> Option<i64> {
        let separated = text.get(at..)?.starts_with(|c| separator.contains(c));
        separated.then(|| digits(text.get(at + 1..at + 3)?))?
    };
    let (mut year, mut month) = (digits(text.get(..4)?)?, field(4, "-")?);
    let (day, hour) = (field(7, "-")?, field(10, "T ")?);
    let (minute, second) = (field(13, ":")?, field(16, ":")?);

    let rest = text.get(19..)?;
    let (fraction, zone) = rest.split_at(rest.find(['Z', '+', '-'])?);
    let micros = match fraction.strip_prefix('.') {
        None if fraction.is_empty() => 0,
        Some(part) if part.len() <= 6 => digits(part)? * 10_i64.pow(6 - part.len() as u32),
        _ => return None,
    };
    let offset = match zone.split_at(1) {
        ("Z", "") => 0,
        (sign, offset) => {
            let (hours, minutes) = offset.split_once(':').unwrap_or((offset, "00"));
            if hours.len() != 2 || minutes.len() != 2 {
                return None;
            }
            let minutes = digits(hours)? * 60 + digits(minutes)?;
            match sign {
                "+" => minutes,
                "-" => -minutes,
                _ => return None,
            }
        }
    };

    // The Julian day of a Gregorian date, counting from March so that a leap
    // day ends its year.
    if month > 2 {
        (month, year) = (month + 1, year + 4800);
    } else {
        (month, year) = (month + 13, year + 4799);
    }
    let leap_days = year / 4 - year / 100 + year / 400;
    let julian_day = year * 365 + leap_days - 32_167 + 7_834 * month / 256 + day;
    let minutes = (julian_day * 24 + hour) * 60 + minute - offset;
    Some((minutes * 60 + second) * 1_000_000 + micros)
}

#[cfg(test)]
mod tests {
    #[test]
    fn rfc3339_timestamps_are_checked_field_by_field() {
        let cases = [
            ("utc", "2026-01-31T12:30:45Z", true),
            ("lower-case separators", "2026-01-31t12:30:45z", true),
            ("fraction and offset", "2026-01-31T12:30:45.123-08:00", true),
            ("leap day in a leap year", "2000-02-29T00:00:00Z", true),
            ("leap second", "2026-06-30T23:59:60Z", true),
            ("leap day in a century year", "1900-02-29T00:00:00Z", false),
            ("day 31 of a 30-day month", "2026-04-31T00:00:00Z", false),
            ("day zero", "2026-01-00T00:00:00Z", false),
            ("month 13", "2026-13-01T00:00:00Z", false),
            ("hour 24", "2026-01-01T24:00:00Z", false),
            ("minute 60", "2026-01-01T00:60:00Z", false),
            ("second 61", "2026-01-01T00:00:61Z", false),
            ("space separator", "2026-01-01 00:00:00Z", false),
            ("no zone", "2026-01-01T00:00:00", false),
            ("empty fraction", "2026-01-01T00:00:00.Z", false),
            ("trailing text", "2026-01-01T00:00:00Zx", false),
            ("offset without colon", "2026-01-01T00:00:00+0000", false),
            ("offset hour 24", "2026-01-01T00:00:00+24:00", false),
            ("offset minute 60", "2026-01-01T00:00:00+00:60", false),
            ("non-digit year", "2O26-01-01T00:00:00Z", false),
        ];
        for (name, value, expected) in cases {
            assert_eq!(
                super::is_rfc3339_timestamp(value),
                expected,
                "{name}: {value}"
            );
        }
    }

    #[test]
    fn an_instant_has_many_spellings_and_one_number() {
        use super::instant;
        let day = 86_400_000_000;
        // Julian day 2451545 began at noon; Postgres counts from midnight.
        assert_eq!(instant("2000-01-01T00:00:00Z"), Some(2_451_545 * day));
        let first = instant("2026-01-31T12:30:45.5Z");
        for spelling in [
            "2026-01-31 12:30:45.5+00",
            "2026-01-31T12:30:45.500000Z",
            "2026-01-31T14:30:45.5+02:00",
            "2026-02-01 00:00:45.50+11:30",
            "2026-01-30T23:30:45.5-13:00",
        ] {
            assert_eq!(instant(spelling), first, "{spelling}");
        }
        for (earlier, later) in [
            ("2026-01-31T12:30:45Z", "2026-01-31T12:30:45.000001Z"),
            ("2026-01-31T12:30:45.09Z", "2026-01-31T12:30:45.1Z"),
            ("0001-01-01T00:00:00Z", "9999-12-31T23:59:59.999999Z"),
        ] {
            assert!(instant(earlier) < instant(later), "{earlier} {later}");
        }
        for (before, after) in [
            ("2024-02-28", "2024-02-29"),
            ("2024-02-29", "2024-03-01"),
            ("2023-02-28", "2023-03-01"),
            ("1900-02-28", "1900-03-01"),
            ("2000-02-29", "2000-03-01"),
            ("2025-12-31", "2026-01-01"),
        ] {
            let at = |date: &str| instant(&format!("{date}T00:00:00Z")).unwrap();
            assert_eq!(at(before) + day, at(after), "{before} {after}");
        }
        for unread in [
            "",
            "infinity",
            "2026-01-31",
            "2026-01-31T12:30:45",
            "2026-01-31T12:30:45.Z",
            "2026-01-31T12:30:45.1234567Z",
            "2026-01-31T12:30:45+0000",
            "2026-01-31T12:30:45+00:00:10",
            "2026-01-31T12:30:45Zx",
            "2026-01-31 12:30:45+00 BC",
            "12026-01-31 12:30:45+00",
            "2026-01-31T12:3\u{e9}:45Z",
            "+026-01-31T12:30:45Z",
        ] {
            assert_eq!(instant(unread), None, "{unread}");
        }
    }
}
