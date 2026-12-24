//! Channel names and the public / private / presence kinds.

use std::fmt;

use super::error::BroadcastError;

/// Longest accepted channel name.
pub const MAX_CHANNEL_NAME_LEN: usize = 256;

/// How a channel is classified from its name.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ChannelKind {
    /// `public:…` — anyone may subscribe, including an anonymous session.
    Public,
    /// `user:…`, `org:…`, `private:…` — the authorizer decides.
    Private,
    /// `presence:…` — private, plus join/leave membership events.
    Presence,
    /// Any other well-formed name; the authorizer decides, default deny.
    Custom,
}

/// A validated channel name.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ChannelName {
    raw: String,
    kind: ChannelKind,
}

impl ChannelName {
    /// Parse and classify `name`.
    pub fn parse(name: &str) -> Result<Self, BroadcastError> {
        let name = name.trim();
        if name.is_empty() {
            return Err(BroadcastError::InvalidChannel("name is empty".into()));
        }
        if name.len() > MAX_CHANNEL_NAME_LEN {
            return Err(BroadcastError::InvalidChannel(format!(
                "name exceeds {MAX_CHANNEL_NAME_LEN} bytes"
            )));
        }
        if !name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b':' | b'-' | b'_' | b'.' | b'/'))
        {
            return Err(BroadcastError::InvalidChannel(
                "name may contain only ASCII letters, digits, `:`, `-`, `_`, `.`, `/`".into(),
            ));
        }
        Ok(Self {
            kind: classify(name),
            raw: name.to_string(),
        })
    }

    /// The channel name as subscribed.
    pub fn as_str(&self) -> &str {
        &self.raw
    }

    /// Public, private, presence, or custom.
    pub fn kind(&self) -> ChannelKind {
        self.kind
    }

    /// The suffix after the first `:`, if any (`user:42` → `42`).
    pub fn qualifier(&self) -> Option<&str> {
        self.raw.split_once(':').map(|(_, rest)| rest)
    }
}

impl AsRef<str> for ChannelName {
    fn as_ref(&self) -> &str {
        self.as_str()
    }
}

impl fmt::Display for ChannelName {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

fn classify(name: &str) -> ChannelKind {
    if name == "public" || name.starts_with("public:") {
        ChannelKind::Public
    } else if name == "presence" || name.starts_with("presence:") {
        ChannelKind::Presence
    } else if name.starts_with("user:")
        || name.starts_with("org:")
        || name.starts_with("private:")
        || name == "private"
    {
        ChannelKind::Private
    } else {
        ChannelKind::Custom
    }
}

/// Interpolate `{field}` placeholders in `template` from a JSON object.
///
/// Returns `None` when a placeholder is missing or the value is not a
/// string or number, so a routing rule can skip a message it cannot address.
pub fn interpolate_channel(template: &str, payload: &serde_json::Value) -> Option<String> {
    if !template.contains('{') {
        return Some(template.to_string());
    }
    let mut out = String::with_capacity(template.len());
    let mut rest = template;
    while let Some(start) = rest.find('{') {
        out.push_str(&rest[..start]);
        let after = &rest[start + 1..];
        let end = after.find('}')?;
        let key = &after[..end];
        if key.is_empty() {
            return None;
        }
        let value = payload.get(key)?;
        match value {
            serde_json::Value::String(s) => out.push_str(s),
            serde_json::Value::Number(n) => out.push_str(&n.to_string()),
            serde_json::Value::Bool(b) => out.push_str(if *b { "true" } else { "false" }),
            _ => return None,
        }
        rest = &after[end + 1..];
    }
    out.push_str(rest);
    Some(out)
}
