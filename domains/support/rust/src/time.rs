//! Checked timestamps for persisted events.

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
        .ok_or_else(|| ToolkitError::rejected("timestamp is out of range"))
}

#[cfg(test)]
mod tests {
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
