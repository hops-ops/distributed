//! Mob Pit's host for the shared game-toolkit cells.
//!
//! Zone rooms stay on celld. These cells are the platform services a guest
//! session uses before and after a room: profile, play session, party,
//! relationship policy, inventory, wallet, matchmaking, and content review.

use distributed::microsvc::cell_host::{AggregateCell, CellCommandIdentity, CellStreamStore};
use distributed::microsvc::{Session, ROLE_KEY, USER_ID_KEY};
use distributed::{Aggregate, StreamIdentity};
use distributed_game_toolkit::play_session::{mount_play_session, LoginInput, LOGIN};
use distributed_game_toolkit::player_profile::{
    mount_player_profile, RegisterProfileInput, REGISTER,
};
use serde_json::json;

/// Session roles for a signed-in Mob Pit guest.
pub fn player_session(player_id: &str) -> Session {
    let mut session = Session::new();
    session.set(USER_ID_KEY, player_id);
    session.set(ROLE_KEY, "player");
    session
}

/// Open one toolkit cell.
pub fn cell<A: Aggregate + Send + Sync + 'static>(kind: &str, shard: &str) -> AggregateCell<A> {
    let store = CellStreamStore::for_identity(StreamIdentity::new(kind, shard).unwrap());
    AggregateCell::from_store(store).unwrap()
}

/// Register the guest profile and open a play session.
pub async fn admit(player_id: &str, display_name: &str, session_id: &str) -> Result<(), String> {
    let profile = mount_player_profile(cell("PlayerProfile", player_id));
    let handle = player_id.replace('-', "_");
    let handle = handle.chars().take(24).collect::<String>();
    dispatch(
        &profile,
        REGISTER,
        json!(RegisterProfileInput {
            player_id: player_id.into(),
            display_name: display_name.into(),
            handle,
        }),
        player_session(player_id),
        "0190a000-0000-7000-8000-00000000a001",
    )
    .await?;
    let play = mount_play_session(cell("PlaySession", session_id));
    dispatch(
        &play,
        LOGIN,
        json!(LoginInput {
            session_id: session_id.into(),
        }),
        player_session(player_id),
        "0190a000-0000-7000-8000-00000000a002",
    )
    .await?;
    Ok(())
}

async fn dispatch<A: Aggregate + Send + Sync + 'static>(
    cell: &AggregateCell<A>,
    command: &str,
    input: serde_json::Value,
    session: Session,
    command_id: &str,
) -> Result<(), String> {
    let identity = CellCommandIdentity::new(
        "mobpit-platform",
        session.user_id().unwrap_or("anonymous"),
        command_id,
    )
    .map_err(|error| error.to_string())?;
    cell.dispatch_idempotent(command, &identity, input, session)
        .await
        .map(|_| ())
        .map_err(|error| error.to_string())
}
