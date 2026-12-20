//! Per-player presence as a cell (feature `cell`): the durable "where is
//! this principal, and are they online?" record fed by the host's
//! [`lifecycle`](crate::lifecycle) facts.
//!
//! One `PlayerPresence` cell per principal (kind [`PRESENCE_KIND`], shard =
//! principal). A zone's fact sink routes `zone.*` lifecycle commands here
//! (`CommandFactSink::lifecycle_route`); the handler takes the principal
//! and [`FactStamp`](crate::FactStamp) from the trusted fact session, never
//! from the command body.
//!
//! Facts can settle out of order (retries, concurrent commits, a late
//! "left A" after "joined B"): a fact emitted before the one that set the
//! current entry ([`FactStamp::emission_order`](crate::FactStamp::emission_order))
//! is ignored.
//!
//! | Fact | Status |
//! |---|---|
//! | [`PLAYER_JOINED`](crate::lifecycle::PLAYER_JOINED) / [`PLAYER_RECONNECTED`](crate::lifecycle::PLAYER_RECONNECTED) | [`STATUS_ONLINE`] |
//! | [`CONNECTION_LOST`](crate::lifecycle::CONNECTION_LOST) | [`STATUS_AWAY`] |
//! | [`PLAYER_LEFT`](crate::lifecycle::PLAYER_LEFT) / [`PLAYER_DISCONNECTED`](crate::lifecycle::PLAYER_DISCONNECTED) | [`STATUS_OFFLINE`] |

use distributed::command::{typed_command, PreparedCommand, Succeeded};
use distributed::microsvc::cell_host::AggregateCell;
use distributed::microsvc::{
    CausalCommandContext, CausalRouteDependencies, HandlerError, PortableCommand, Routes,
};
use distributed::{sourced, Entity};
use serde::{Deserialize, Serialize};

use crate::cell::session_stamp;
use crate::lifecycle::{
    Lifecycle, CONNECTION_LOST, PLAYER_DISCONNECTED, PLAYER_JOINED, PLAYER_LEFT, PLAYER_RECONNECTED,
};
use crate::FactStamp;

/// Aggregate type (cell `PlayerPresence:{principal}`).
pub const PLAYER_PRESENCE: &str = "PlayerPresence";
/// Cell kind (URL segment / Durable Object routing) of presence cells.
pub const PRESENCE_KIND: &str = "presence";

/// Status: admitted, connected.
pub const STATUS_ONLINE: &str = "online";
/// Status: connection dropped; reconnect grace is running.
pub const STATUS_AWAY: &str = "away";
/// Status: the slot is gone.
pub const STATUS_OFFLINE: &str = "offline";

/// The ordering key of the fact that set a presence entry.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct StampKey {
    /// Zone that emitted the fact.
    pub zone_id: String,
    /// Activation epoch.
    pub activation: u64,
    /// Tick.
    pub tick: u64,
    /// Emission wall time.
    pub emitted_at_ms: u64,
    /// Emission sequence.
    pub seq: u64,
}

impl StampKey {
    /// The key of `stamp`.
    pub fn of(stamp: &FactStamp) -> Self {
        Self {
            zone_id: stamp.zone_id.clone(),
            activation: stamp.activation,
            tick: stamp.tick,
            emitted_at_ms: stamp.emitted_at_ms,
            seq: stamp.seq,
        }
    }

    /// Rebuild a stamp that compares with [`FactStamp::emission_order`].
    pub fn stamp(&self) -> FactStamp {
        FactStamp {
            zone_id: self.zone_id.clone(),
            activation: self.activation,
            tick: self.tick,
            emitted_at_ms: self.emitted_at_ms,
            seq: self.seq,
            ..FactStamp::default()
        }
    }
}

/// One presence transition.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PresenceChange {
    /// Zone of the transition.
    pub zone: String,
    /// [`STATUS_ONLINE`], [`STATUS_AWAY`] or [`STATUS_OFFLINE`].
    pub status: String,
    /// When the fact was emitted (Unix ms).
    pub since_ms: u64,
    /// Ordering key of that fact.
    pub stamp: StampKey,
}

/// One principal's presence.
#[derive(Clone, Default, Serialize, Deserialize, distributed::Snapshot)]
pub struct PlayerPresence {
    entity: Entity,
    current: Option<PresenceChange>,
}

#[sourced(
    entity,
    aggregate_type = "PlayerPresence",
    events = "PlayerPresenceEvent"
)]
impl PlayerPresence {
    #[event("presence.changed", version = 1)]
    fn changed(&mut self, principal: String, change: PresenceChange) {
        if self.entity.id().is_empty() {
            self.entity.set_id(principal);
        }
        self.current = Some(change);
    }
}

impl PlayerPresence {
    /// The latest applied transition, if any.
    pub fn current(&self) -> Option<&PresenceChange> {
        self.current.as_ref()
    }

    /// Apply one lifecycle fact if it was emitted after the current entry.
    ///
    /// Deterministic: the same `(principal, command, input, stamp)` always
    /// yields the same decision. Returns whether the entry changed. A fact
    /// emitted before the stored one is ignored (`Ok(false)`).
    pub fn apply_lifecycle(
        &mut self,
        principal: &str,
        command: &str,
        input: &LifecycleInput,
        stamp: &FactStamp,
    ) -> Result<bool, String> {
        let event = Lifecycle::decode(
            command,
            &serde_json::to_value(input).map_err(|error| error.to_string())?,
        )
        .ok_or_else(|| format!("malformed `{command}` input"))?;
        let newer = self.current.as_ref().is_none_or(|current| {
            current.stamp.stamp().emission_order(stamp) == std::cmp::Ordering::Less
        });
        if newer {
            self.changed(
                principal.to_string(),
                PresenceChange {
                    zone: event.zone().to_string(),
                    status: status_of(&event).to_string(),
                    since_ms: stamp.emitted_at_ms,
                    stamp: StampKey::of(stamp),
                },
            )
            .map_err(|error| error.to_string())?;
        }
        Ok(newer)
    }
}

/// Any lifecycle fact input (the union of [`crate::lifecycle`]'s inputs;
/// decoded per command with [`Lifecycle::decode`]).
#[derive(Debug, Serialize, Deserialize, distributed::command::CommandInput)]
pub struct LifecycleInput {
    /// Zone id.
    pub zone: String,
    /// Join path (`ticket` / `rejoin` / `handoff`).
    pub via: Option<String>,
    /// Source zone of a handoff.
    pub from_zone: Option<String>,
    /// Leave reason.
    pub reason: Option<String>,
    /// Reconnect grace (ms).
    pub grace_ms: Option<u64>,
    /// Connection-lost cause.
    pub cause: Option<String>,
}

/// A presence command's answer.
#[derive(Debug, Serialize, distributed::command::CommandOutput)]
pub struct PresenceApplied {
    /// False when a later-emitted fact already set the entry.
    pub applied: bool,
}

fn rejected(error: impl std::fmt::Display) -> HandlerError {
    HandlerError::Rejected(error.to_string())
}

fn status_of(event: &Lifecycle) -> &'static str {
    match event {
        Lifecycle::Joined(_) | Lifecycle::Reconnected(_) => STATUS_ONLINE,
        Lifecycle::ConnectionLost(_) => STATUS_AWAY,
        Lifecycle::Left(_) | Lifecycle::Disconnected(_) => STATUS_OFFLINE,
    }
}

/// One mount per lifecycle command (handlers are plain `async fn`s).
macro_rules! lifecycle_command {
    ($mount:ident, $handler:ident, $command:expr) => {
        struct $mount;
        impl<D> PortableCommand<D> for $mount
        where
            D: CausalRouteDependencies<Aggregate = PlayerPresence> + Send + Sync + 'static,
        {
            fn install(self, routes: Routes<D>) -> Routes<D> {
                routes
                    .typed_command(typed_command::<LifecycleInput, Succeeded<PresenceApplied>>(
                        $command,
                    ))
                    .handle($handler)
            }
        }

        async fn $handler(
            ctx: &CausalCommandContext<'_, PlayerPresence>,
            input: LifecycleInput,
        ) -> Result<PreparedCommand<Succeeded<PresenceApplied>>, HandlerError> {
            handle_lifecycle(ctx, $command, input).await
        }
    };
}

lifecycle_command!(Joined, handle_joined, PLAYER_JOINED);
lifecycle_command!(Lost, handle_lost, CONNECTION_LOST);
lifecycle_command!(Reconnected, handle_reconnected, PLAYER_RECONNECTED);
lifecycle_command!(Disconnected, handle_disconnected, PLAYER_DISCONNECTED);
lifecycle_command!(Left, handle_left, PLAYER_LEFT);

async fn handle_lifecycle(
    ctx: &CausalCommandContext<'_, PlayerPresence>,
    command: &'static str,
    input: LifecycleInput,
) -> Result<PreparedCommand<Succeeded<PresenceApplied>>, HandlerError> {
    let principal = ctx.user_id()?.to_string();
    let stamp = session_stamp(ctx.session())
        .ok_or_else(|| rejected("lifecycle facts need a fact stamp"))?;
    let repo = ctx.repo();
    let mut presence = match repo.get(&principal).await? {
        Some(presence) => presence,
        None => repo.create(),
    };
    let newer = presence
        .apply_lifecycle(&principal, command, &input, &stamp)
        .map_err(rejected)?;
    repo.commit(presence)?
        .succeeded(PresenceApplied { applied: newer })
}

/// Mount every lifecycle command on native [`Routes`]. Presence cells are
/// addressed by principal (`presence/{principal}`) through the fact sink's
/// [`lifecycle_route`](crate::command_sink::CommandFactSink::lifecycle_route),
/// not by a field of [`LifecycleInput`].
pub fn player_presence_routes<D>(routes: Routes<D>) -> Routes<D>
where
    D: CausalRouteDependencies<Aggregate = PlayerPresence> + Send + Sync + 'static,
{
    routes
        .mount(Joined)
        .mount(Lost)
        .mount(Reconnected)
        .mount(Disconnected)
        .mount(Left)
}

/// Mount every lifecycle command on a `PlayerPresence` cell.
pub fn mount_player_presence(cell: AggregateCell<PlayerPresence>) -> AggregateCell<PlayerPresence> {
    cell.mount(Joined)
        .mount(Lost)
        .mount(Reconnected)
        .mount(Disconnected)
        .mount(Left)
}
