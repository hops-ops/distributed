//! JSON frames exchanged on the WebSocket and SSE transports.

use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::error::BroadcastError;

/// One delivered event: the unit both transports push.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BroadcastMessage {
    /// Channel the event was published on.
    pub channel: String,
    /// Event name (`todo.created`, `presence.join`, …).
    pub event: String,
    /// Event body.
    pub payload: Value,
    /// Hub-assigned id, used as SSE `id` / `Last-Event-ID`.
    /// This is the decimal form of [`Self::seq`].
    pub id: String,
    /// Hub sequence assigned under the history lock. Delivery and replay
    /// follow this order, including across channels.
    pub seq: u64,
    /// Stable domain occurrence or bus message id, when the event came from
    /// the bus. Clients use this to apply notifications idempotently.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub occurrence_id: Option<String>,
    /// RFC 3339 UTC timestamp of publication.
    pub timestamp: String,
}

/// Frame a client sends on the WebSocket.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ClientFrame {
    /// Start receiving `channel`.
    Subscribe {
        /// Channel name.
        channel: String,
        /// Stream cursor from the last delivered event, when reconnecting.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        last_event_id: Option<String>,
    },
    /// Stop receiving `channel`.
    Unsubscribe {
        /// Channel name.
        channel: String,
    },
    /// Application-level keepalive; the server answers [`ServerFrame::Pong`].
    Ping,
}

/// Frame the server sends on the WebSocket (and, for events, SSE `data`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ServerFrame {
    /// Subscribe succeeded.
    Subscribed {
        /// Channel name.
        channel: String,
    },
    /// Unsubscribe succeeded.
    Unsubscribed {
        /// Channel name.
        channel: String,
    },
    /// Subscribe or a client frame was refused.
    Error {
        /// Channel the error refers to, when there is one.
        #[serde(skip_serializing_if = "Option::is_none")]
        channel: Option<String>,
        /// Human-readable reason.
        message: String,
    },
    /// Reply to [`ClientFrame::Ping`].
    Pong,
    /// A published event.
    Event {
        /// Channel the event was published on.
        channel: String,
        /// Event name.
        event: String,
        /// Event body.
        payload: Value,
        /// Event id.
        id: String,
        /// Hub sequence. Delivery and `Last-Event-ID` follow this order.
        seq: u64,
        /// Stable domain occurrence or bus message id, when present.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        occurrence_id: Option<String>,
        /// RFC 3339 UTC timestamp.
        timestamp: String,
    },
    /// This subscriber fell behind; `skipped` events were dropped.
    Lagged {
        /// Channel the receiver lagged on.
        channel: String,
        /// How many events the receiver missed.
        skipped: u64,
    },
    /// The reconnect cursor is no longer in retained history.
    ///
    /// Refresh the view from authorized read models, then continue live.
    /// Broadcast history is not the system of record.
    HistoryGap {
        /// Cursor the client presented.
        last_event_id: String,
    },
}

impl ServerFrame {
    /// Wrap a delivered event.
    pub fn from_message(message: &BroadcastMessage) -> Self {
        Self::Event {
            channel: message.channel.clone(),
            event: message.event.clone(),
            payload: message.payload.clone(),
            id: message.id.clone(),
            seq: message.seq,
            occurrence_id: message.occurrence_id.clone(),
            timestamp: message.timestamp.clone(),
        }
    }
}

impl ClientFrame {
    /// Decode a WebSocket text payload.
    pub fn parse(text: &str) -> Result<Self, BroadcastError> {
        serde_json::from_str(text).map_err(|error| BroadcastError::InvalidFrame(error.to_string()))
    }
}

/// Format `now` as `YYYY-MM-DDTHH:MM:SS.mmmZ`.
pub fn rfc3339_utc(now: std::time::SystemTime) -> String {
    let duration = now
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default();
    let secs = duration.as_secs();
    let millis = duration.subsec_millis();
    let days = secs / 86_400;
    let tod = secs % 86_400;
    let hour = tod / 3_600;
    let minute = (tod % 3_600) / 60;
    let second = tod % 60;
    let (year, month, day) = civil_from_days(days as i64);
    format!("{year:04}-{month:02}-{day:02}T{hour:02}:{minute:02}:{second:02}.{millis:03}Z")
}

/// Howard Hinnant's civil-from-days: days since Unix epoch → (year, month, day).
fn civil_from_days(days: i64) -> (i32, u32, u32) {
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = if m <= 2 { y + 1 } else { y };
    (y as i32, m as u32, d as u32)
}
