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
}
