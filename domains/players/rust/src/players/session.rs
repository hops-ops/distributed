//! Login, heartbeat, and disconnect tracking.
//!
//! One [`PlaySession`] per `session_id`. Times come from the host clock
//! (`ctx.now()`), never from the caller. Distinct from zone
//! `PlayerPresence`, which tracks zone membership.

#![allow(missing_docs)]

use distributed::command::{typed_command, PreparedCommand, Succeeded};
use distributed::microsvc::cell_host::AggregateCell;
use distributed::microsvc::{
    CausalCommandContext, CausalRouteDependencies, HandlerError, PortableCommand, Routes,
};
use distributed::schedule::Capability;
use distributed::{sourced, Entity};
use serde::{Deserialize, Serialize};

use crate::clock::{now_ms, rejected};
use crate::error::require_id;
use crate::roles::PLAYER_ROLE;

/// Aggregate type (cell `PlaySession:{session_id}`).
pub const PLAY_SESSION: &str = "PlaySession";
/// Open a session.
pub const LOGIN: &str = "play_session.login";
/// Refresh last-seen.
pub const HEARTBEAT: &str = "play_session.heartbeat";
/// Close a session.
pub const DISCONNECT: &str = "play_session.disconnect";

/// Session is open.
pub const STATUS_CONNECTED: &str = "connected";
/// Session has ended.
pub const STATUS_DISCONNECTED: &str = "disconnected";

/// One play session.
#[derive(Clone, Debug, Default, Serialize, Deserialize, distributed::Snapshot)]
pub struct PlaySession {
    entity: Entity,
    session_id: String,
    player_id: String,
    status: String,
    started_at_ms: u64,
    last_heartbeat_ms: u64,
    ended_at_ms: u64,
}

/// Post-transition session: one `play_sessions` read-model row.
#[derive(
    Clone,
    Debug,
    Default,
    PartialEq,
    Eq,
    Serialize,
    Deserialize,
    distributed::domain_event::DomainState,
    distributed::command::CommandOutput,
)]
#[domain_state(version = 1)]
pub struct PlaySessionState {
    /// Session id.
    pub session_id: String,
    /// Player who owns the session.
    pub player_id: String,
    /// [`STATUS_CONNECTED`] or [`STATUS_DISCONNECTED`].
    pub status: String,
    /// Login time (host clock, Unix ms).
    pub started_at_ms: u64,
    /// Last heartbeat (host clock, Unix ms).
    pub last_heartbeat_ms: u64,
    /// Disconnect time, or 0 while connected.
    pub ended_at_ms: u64,
}

impl From<&PlaySession> for PlaySessionState {
    fn from(session: &PlaySession) -> Self {
        Self {
            session_id: session.session_id.clone(),
            player_id: session.player_id.clone(),
            status: session.status.clone(),
            started_at_ms: session.started_at_ms,
            last_heartbeat_ms: session.last_heartbeat_ms,
            ended_at_ms: session.ended_at_ms,
        }
    }
}

#[sourced(
    entity,
    aggregate_type = "PlaySession",
    events = "PlaySessionEvent",
    domain_state = PlaySessionState
)]
impl PlaySession {
    #[event("play_session.logged_in", version = 1, domain)]
    fn logged_in(&mut self, session_id: String, player_id: String, at_ms: u64) {
        self.entity.set_id(&session_id);
        self.session_id = session_id;
        self.player_id = player_id;
        self.status = STATUS_CONNECTED.to_string();
        self.started_at_ms = at_ms;
        self.last_heartbeat_ms = at_ms;
        self.ended_at_ms = 0;
    }

    #[event("play_session.heartbeat", version = 1, domain)]
    fn heartbeat_recorded(&mut self, at_ms: u64) {
        self.last_heartbeat_ms = at_ms;
    }

    #[event("play_session.disconnected", version = 1, domain)]
    fn disconnected(&mut self, at_ms: u64) {
        self.status = STATUS_DISCONNECTED.to_string();
        self.ended_at_ms = at_ms;
        self.last_heartbeat_ms = at_ms;
    }
}

impl PlaySession {
    /// Outward state.
    pub fn state(&self) -> PlaySessionState {
        PlaySessionState::from(self)
    }

    /// Open a session for `player_id` at trusted time `now_ms`.
    pub fn login(
        &mut self,
        player_id: &str,
        session_id: &str,
        now_ms: u64,
    ) -> Result<PlaySessionState, String> {
        let session_id = require_id("session_id", session_id)?;
        let player_id = require_id("player_id", player_id)?;
        if !self.session_id.is_empty() {
            if self.player_id != player_id {
                return Err("session belongs to another player".into());
            }
            if self.status == STATUS_CONNECTED {
                return Ok(self.state());
            }
            return Err("session already ended".into());
        }
        self.logged_in(session_id, player_id, now_ms)
            .map_err(|e| e.to_string())?;
        Ok(self.state())
    }

    /// Record a heartbeat at trusted time `now_ms`.
    pub fn heartbeat(
        &mut self,
        player_id: &str,
        session_id: &str,
        now_ms: u64,
    ) -> Result<PlaySessionState, String> {
        let session_id = require_id("session_id", session_id)?;
        if self.session_id.is_empty() || self.session_id != session_id {
            return Err("no session".into());
        }
        if self.player_id != player_id {
            return Err("not your session".into());
        }
        if self.status != STATUS_CONNECTED {
            return Err("session is disconnected".into());
        }
        self.heartbeat_recorded(now_ms).map_err(|e| e.to_string())?;
        Ok(self.state())
    }

    /// Close a session at trusted time `now_ms`. Already closed is a no-op.
    pub fn disconnect(
        &mut self,
        player_id: &str,
        session_id: &str,
        now_ms: u64,
    ) -> Result<PlaySessionState, String> {
        let session_id = require_id("session_id", session_id)?;
        if self.session_id.is_empty() || self.session_id != session_id {
            return Err("no session".into());
        }
        if self.player_id != player_id {
            return Err("not your session".into());
        }
        if self.status == STATUS_DISCONNECTED {
            return Ok(self.state());
        }
        self.disconnected(now_ms).map_err(|e| e.to_string())?;
        Ok(self.state())
    }
}

/// [`LOGIN`] input.
#[derive(Debug, Clone, Serialize, Deserialize, distributed::command::CommandInput)]
#[serde(deny_unknown_fields)]
pub struct LoginInput {
    /// Session id (the cell shard).
    pub session_id: String,
}

/// [`HEARTBEAT`] / [`DISCONNECT`] input.
#[derive(Debug, Clone, Serialize, Deserialize, distributed::command::CommandInput)]
#[serde(deny_unknown_fields)]
pub struct SessionIdInput {
    /// Session id.
    pub session_id: String,
}

fn is_player(ctx: &CausalCommandContext<'_, PlaySession>) -> bool {
    ctx.session().has_role(PLAYER_ROLE)
}

async fn handle_login(
    ctx: &CausalCommandContext<'_, PlaySession>,
    input: LoginInput,
) -> Result<PreparedCommand<Succeeded<PlaySessionState>>, HandlerError> {
    let player_id = ctx.user_id()?.to_string();
    let now = now_ms(ctx)?;
    let repo = ctx.repo();
    let mut session = match repo.get(&input.session_id).await? {
        Some(session) => session,
        None => repo.create(),
    };
    let already_open = session.status == STATUS_CONNECTED;
    let state = session
        .login(&player_id, &input.session_id, now)
        .map_err(rejected)?;
    if already_open {
        repo.commit(session)?.succeeded(state)
    } else {
        repo.publish_events().commit(session)?.succeeded(state)
    }
}

async fn handle_heartbeat(
    ctx: &CausalCommandContext<'_, PlaySession>,
    input: SessionIdInput,
) -> Result<PreparedCommand<Succeeded<PlaySessionState>>, HandlerError> {
    let player_id = ctx.user_id()?.to_string();
    let now = now_ms(ctx)?;
    let repo = ctx.repo();
    let mut session = repo
        .get(&input.session_id)
        .await?
        .ok_or_else(|| rejected("no session"))?;
    let state = session
        .heartbeat(&player_id, &input.session_id, now)
        .map_err(rejected)?;
    repo.publish_events().commit(session)?.succeeded(state)
}

async fn handle_disconnect(
    ctx: &CausalCommandContext<'_, PlaySession>,
    input: SessionIdInput,
) -> Result<PreparedCommand<Succeeded<PlaySessionState>>, HandlerError> {
    let player_id = ctx.user_id()?.to_string();
    let now = now_ms(ctx)?;
    let repo = ctx.repo();
    let mut session = repo
        .get(&input.session_id)
        .await?
        .ok_or_else(|| rejected("no session"))?;
    let already_closed = session.status == STATUS_DISCONNECTED;
    let state = session
        .disconnect(&player_id, &input.session_id, now)
        .map_err(rejected)?;
    if already_closed {
        repo.commit(session)?.succeeded(state)
    } else {
        repo.publish_events().commit(session)?.succeeded(state)
    }
}

macro_rules! session_command {
    ($name:ident, $command:expr, $input:ty, $handler:expr) => {
        pub struct $name;
        impl<D> PortableCommand<D> for $name
        where
            D: CausalRouteDependencies<Aggregate = PlaySession> + Send + Sync + 'static,
        {
            fn install(self, routes: Routes<D>) -> Routes<D> {
                routes
                    .typed_command(typed_command::<$input, Succeeded<PlaySessionState>>(
                        $command,
                    ))
                    .shard_by(|input: &$input| input.session_id.clone())
                    .roles([PLAYER_ROLE])
                    .requires(Capability::Clock)
                    .guarded(is_player, $handler)
            }
        }
    };
}

session_command!(Login, LOGIN, LoginInput, handle_login);
session_command!(Heartbeat, HEARTBEAT, SessionIdInput, handle_heartbeat);
session_command!(Disconnect, DISCONNECT, SessionIdInput, handle_disconnect);

/// Install every play-session command on service routes.
pub fn install_play_session<D>(routes: Routes<D>) -> Routes<D>
where
    D: CausalRouteDependencies<Aggregate = PlaySession> + Send + Sync + 'static,
{
    routes.mount(Login).mount(Heartbeat).mount(Disconnect)
}

/// Mount every play-session command.
pub fn mount_play_session(cell: AggregateCell<PlaySession>) -> AggregateCell<PlaySession> {
    cell.mount(Login).mount(Heartbeat).mount(Disconnect)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn login_heartbeat_and_disconnect_are_domain_transitions() {
        let mut session = PlaySession::default();
        let opened = session.login("p1", "s1", 10).unwrap();
        assert_eq!(opened.status, STATUS_CONNECTED);
        assert_eq!(opened.started_at_ms, 10);
        let beat = session.heartbeat("p1", "s1", 20).unwrap();
        assert_eq!(beat.last_heartbeat_ms, 20);
        let closed = session.disconnect("p1", "s1", 30).unwrap();
        assert_eq!(closed.status, STATUS_DISCONNECTED);
        assert_eq!(
            session.disconnect("p1", "s1", 40).unwrap().status,
            STATUS_DISCONNECTED
        );
        assert_eq!(
            session.login("p1", "s1", 50).unwrap_err(),
            "session already ended"
        );
    }
}
