//! Who may subscribe to a channel, given the request [`Session`].

use crate::microsvc::Session;

use super::channel::{ChannelKind, ChannelName};
use super::error::BroadcastError;

/// Session claim that names the caller's organization, for `org:{id}` channels.
pub const ORG_ID_KEY: &str = "x-org-id";

/// Decide whether `session` may subscribe to `channel`.
///
/// Called on every WebSocket `subscribe` and every SSE connect. The default
/// is [`DefaultChannelAuthorizer`]; replace it to encode application rules.
pub trait ChannelAuthorizer: Send + Sync {
    /// `Ok(())` admits the subscription; `Err` refuses it.
    fn authorize(&self, session: &Session, channel: &str) -> Result<(), BroadcastError>;
}

impl<F> ChannelAuthorizer for F
where
    F: Fn(&Session, &str) -> Result<(), BroadcastError> + Send + Sync,
{
    fn authorize(&self, session: &Session, channel: &str) -> Result<(), BroadcastError> {
        self(session, channel)
    }
}

/// True when the session carries a [`Session::user_id`].
pub fn is_authenticated(session: &Session) -> bool {
    session.user_id().is_some_and(|id| !id.is_empty())
}

/// True when `channel` is `user:{id}` and `session.user_id()` is that id.
pub fn is_own_user_channel(session: &Session, channel: &str) -> bool {
    let Ok(parsed) = ChannelName::parse(channel) else {
        return false;
    };
    parsed.as_str().starts_with("user:")
        && parsed
            .qualifier()
            .is_some_and(|id| session.user_id() == Some(id))
}

/// True when `channel` is `org:{id}` and the session claim [`ORG_ID_KEY`] is that id.
pub fn is_own_org_channel(session: &Session, channel: &str) -> bool {
    let Ok(parsed) = ChannelName::parse(channel) else {
        return false;
    };
    parsed.as_str().starts_with("org:")
        && parsed
            .qualifier()
            .is_some_and(|id| session.get(ORG_ID_KEY) == Some(id))
}

/// Fail unless [`is_authenticated`].
pub fn require_authenticated(session: &Session, channel: &str) -> Result<(), BroadcastError> {
    if is_authenticated(session) {
        Ok(())
    } else {
        Err(BroadcastError::Denied {
            channel: channel.to_string(),
            reason: "authentication required".into(),
        })
    }
}

/// Default rules:
///
/// - `public:…` — anyone, including anonymous
/// - `user:{id}` — [`Session::user_id`] must equal `{id}`
/// - `org:{id}` — session claim [`ORG_ID_KEY`] must equal `{id}`
/// - `private:…` and `presence:…` — any authenticated session
/// - every other name — denied (fail closed)
#[derive(Debug, Default, Clone, Copy)]
pub struct DefaultChannelAuthorizer;

impl ChannelAuthorizer for DefaultChannelAuthorizer {
    fn authorize(&self, session: &Session, channel: &str) -> Result<(), BroadcastError> {
        let parsed = ChannelName::parse(channel)?;
        match parsed.kind() {
            ChannelKind::Public => Ok(()),
            ChannelKind::Presence => require_authenticated(session, parsed.as_str()),
            ChannelKind::Private => authorize_private(session, &parsed),
            ChannelKind::Custom => Err(BroadcastError::Denied {
                channel: parsed.as_str().to_string(),
                reason: "no rule admits this channel".into(),
            }),
        }
    }
}

fn authorize_private(session: &Session, channel: &ChannelName) -> Result<(), BroadcastError> {
    let name = channel.as_str();
    if name.starts_with("user:") {
        if is_own_user_channel(session, name) {
            return Ok(());
        }
        return Err(BroadcastError::Denied {
            channel: name.to_string(),
            reason: "user channel is limited to that user".into(),
        });
    }
    if name.starts_with("org:") {
        if is_own_org_channel(session, name) {
            return Ok(());
        }
        return Err(BroadcastError::Denied {
            channel: name.to_string(),
            reason: "org channel is limited to that organization".into(),
        });
    }
    require_authenticated(session, name)
}
