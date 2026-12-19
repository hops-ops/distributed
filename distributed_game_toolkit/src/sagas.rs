//! Cross-cell sagas for friendship, mail delivery, and season rollover.
//!
//! Each definition is pure: hosts start them with [`distributed::saga::SagaRunner`].
//! Participant commands live on the aggregate cells.

#![allow(missing_docs)]

use std::time::Duration;

use distributed::saga::{SagaAction, SagaCommand, SagaDefinition, SagaError, SagaStep};
use serde::{Deserialize, Serialize};

use crate::leaderboard::board::{BoardIdInput, LeaderboardEntry, LeaderboardState};
use crate::leaderboard::season_rollover::CloseSeasonInput;
use crate::social::player_mail::DeliverMailInput;
use crate::social::relationship::RecordPeerInput;

const STEP_TIMEOUT: Duration = Duration::from_secs(10);

fn cell(kind: &str, id: &str) -> String {
    format!("{kind}:{id}")
}

fn command<T: Serialize>(
    destination: String,
    kind: &str,
    payload: &T,
) -> Result<SagaCommand, SagaError> {
    SagaCommand::json(destination, kind, payload)
}

/// Record the outgoing request on the sender, then the incoming request on
/// the target. Each compensation undoes the same cell that may have applied.
pub struct FriendRequest;

/// [`FriendRequest`] data.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct FriendRequestData {
    /// Sender.
    pub from_id: String,
    /// Target.
    pub to_id: String,
}

impl SagaDefinition for FriendRequest {
    const SAGA_TYPE: &'static str = "game.friend_request";
    const REPLY_TO: &'static str = "game-friend-request-saga";
    const TIMEOUT_COMMAND: &'static str = "game.friend_request.timeout";
    type Data = FriendRequestData;

    fn steps() -> &'static [SagaStep] {
        const STEPS: &[SagaStep] = &[
            SagaStep::new("record_outgoing", STEP_TIMEOUT),
            SagaStep::new("record_incoming", STEP_TIMEOUT),
        ];
        STEPS
    }

    fn action(step: &str, _saga_id: &str, data: &Self::Data) -> Result<SagaAction, SagaError> {
        match step {
            "record_outgoing" => command(
                cell("Relationship", &data.from_id),
                "relationship.record_outgoing",
                &RecordPeerInput {
                    player_id: data.from_id.clone(),
                    peer_id: data.to_id.clone(),
                },
            )
            .map(Into::into),
            "record_incoming" => command(
                cell("Relationship", &data.to_id),
                "relationship.record_incoming",
                &RecordPeerInput {
                    player_id: data.to_id.clone(),
                    peer_id: data.from_id.clone(),
                },
            )
            .map(Into::into),
            other => Err(SagaError::Definition(format!("unknown step {other}"))),
        }
    }

    fn compensation(
        step: &str,
        _member: usize,
        _saga_id: &str,
        data: &Self::Data,
    ) -> Result<Option<SagaCommand>, SagaError> {
        match step {
            "record_outgoing" => command(
                cell("Relationship", &data.from_id),
                "relationship.cancel_outgoing",
                &RecordPeerInput {
                    player_id: data.from_id.clone(),
                    peer_id: data.to_id.clone(),
                },
            )
            .map(Some),
            "record_incoming" => command(
                cell("Relationship", &data.to_id),
                "relationship.cancel_incoming",
                &RecordPeerInput {
                    player_id: data.to_id.clone(),
                    peer_id: data.from_id.clone(),
                },
            )
            .map(Some),
            other => Err(SagaError::Definition(format!("unknown step {other}"))),
        }
    }
}

/// After `relationship.accept_friend_request`, record the friendship on the
/// requester's cell.
pub struct FriendAccept;

/// [`FriendAccept`] data.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct FriendAcceptData {
    /// Player who accepted.
    pub accepter_id: String,
    /// Original requester.
    pub requester_id: String,
}

impl SagaDefinition for FriendAccept {
    const SAGA_TYPE: &'static str = "game.friend_accept";
    const REPLY_TO: &'static str = "game-friend-accept-saga";
    const TIMEOUT_COMMAND: &'static str = "game.friend_accept.timeout";
    type Data = FriendAcceptData;

    fn steps() -> &'static [SagaStep] {
        const STEPS: &[SagaStep] = &[
            SagaStep::new("record_accepter", STEP_TIMEOUT),
            SagaStep::new("record_requester", STEP_TIMEOUT),
        ];
        STEPS
    }

    fn action(step: &str, _saga_id: &str, data: &Self::Data) -> Result<SagaAction, SagaError> {
        match step {
            "record_accepter" => command(
                cell("Relationship", &data.accepter_id),
                "relationship.record_friend",
                &RecordPeerInput {
                    player_id: data.accepter_id.clone(),
                    peer_id: data.requester_id.clone(),
                },
            )
            .map(Into::into),
            "record_requester" => command(
                cell("Relationship", &data.requester_id),
                "relationship.record_friend",
                &RecordPeerInput {
                    player_id: data.requester_id.clone(),
                    peer_id: data.accepter_id.clone(),
                },
            )
            .map(Into::into),
            other => Err(SagaError::Definition(format!("unknown step {other}"))),
        }
    }

    fn compensation(
        step: &str,
        _member: usize,
        _saga_id: &str,
        data: &Self::Data,
    ) -> Result<Option<SagaCommand>, SagaError> {
        let (player_id, peer_id) = match step {
            "record_accepter" => (&data.accepter_id, &data.requester_id),
            "record_requester" => (&data.requester_id, &data.accepter_id),
            other => return Err(SagaError::Definition(format!("unknown step {other}"))),
        };
        command(
            cell("Relationship", player_id),
            "relationship.record_unfriend",
            &RecordPeerInput {
                player_id: player_id.clone(),
                peer_id: peer_id.clone(),
            },
        )
        .map(Some)
    }
}

/// After `relationship.remove_friend`, drop the friendship on the peer cell.
pub struct FriendRemove;

/// [`FriendRemove`] / [`FriendBlock`] data.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct FriendPeerData {
    /// Actor.
    pub player_id: String,
    /// Peer.
    pub peer_id: String,
}

impl SagaDefinition for FriendRemove {
    const SAGA_TYPE: &'static str = "game.friend_remove";
    const REPLY_TO: &'static str = "game-friend-remove-saga";
    const TIMEOUT_COMMAND: &'static str = "game.friend_remove.timeout";
    type Data = FriendPeerData;

    fn steps() -> &'static [SagaStep] {
        const STEPS: &[SagaStep] = &[SagaStep::new("record_unfriend", STEP_TIMEOUT)];
        STEPS
    }

    fn action(step: &str, _saga_id: &str, data: &Self::Data) -> Result<SagaAction, SagaError> {
        match step {
            "record_unfriend" => command(
                cell("Relationship", &data.peer_id),
                "relationship.record_unfriend",
                &RecordPeerInput {
                    player_id: data.peer_id.clone(),
                    peer_id: data.player_id.clone(),
                },
            )
            .map(Into::into),
            other => Err(SagaError::Definition(format!("unknown step {other}"))),
        }
    }
}

/// After `relationship.block`, clear friendship and requests on the peer cell.
pub struct FriendBlock;

impl SagaDefinition for FriendBlock {
    const SAGA_TYPE: &'static str = "game.friend_block";
    const REPLY_TO: &'static str = "game-friend-block-saga";
    const TIMEOUT_COMMAND: &'static str = "game.friend_block.timeout";
    type Data = FriendPeerData;

    fn steps() -> &'static [SagaStep] {
        const STEPS: &[SagaStep] = &[SagaStep::new("clear_peer", STEP_TIMEOUT)];
        STEPS
    }

    fn action(step: &str, _saga_id: &str, data: &Self::Data) -> Result<SagaAction, SagaError> {
        match step {
            "clear_peer" => command(
                cell("Relationship", &data.peer_id),
                "relationship.record_unfriend",
                &RecordPeerInput {
                    player_id: data.peer_id.clone(),
                    peer_id: data.player_id.clone(),
                },
            )
            .map(Into::into),
            other => Err(SagaError::Definition(format!("unknown step {other}"))),
        }
    }
}

/// Deliver mail into the recipient inbox.
pub struct MailDeliver;

impl SagaDefinition for MailDeliver {
    const SAGA_TYPE: &'static str = "game.mail_deliver";
    const REPLY_TO: &'static str = "game-mail-deliver-saga";
    const TIMEOUT_COMMAND: &'static str = "game.mail_deliver.timeout";
    type Data = DeliverMailInput;

    fn steps() -> &'static [SagaStep] {
        const STEPS: &[SagaStep] = &[SagaStep::new("deliver", STEP_TIMEOUT)];
        STEPS
    }

    fn action(step: &str, _saga_id: &str, data: &Self::Data) -> Result<SagaAction, SagaError> {
        match step {
            "deliver" => command(
                cell("PlayerMail", &data.player_id),
                "player_mail.deliver",
                data,
            )
            .map(Into::into),
            other => Err(SagaError::Definition(format!("unknown step {other}"))),
        }
    }
}

/// Freeze the board, then close the season with the frozen snapshot.
pub struct SeasonClose;

/// [`SeasonClose`] data.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct SeasonCloseData {
    /// Season id.
    pub season_id: String,
    /// Board id.
    pub board_id: String,
    /// Snapshot folded from the freeze reply.
    #[serde(default)]
    pub snapshot: Vec<LeaderboardEntry>,
}

impl SagaDefinition for SeasonClose {
    const SAGA_TYPE: &'static str = "game.season_close";
    const REPLY_TO: &'static str = "game-season-close-saga";
    const TIMEOUT_COMMAND: &'static str = "game.season_close.timeout";
    type Data = SeasonCloseData;

    fn steps() -> &'static [SagaStep] {
        const STEPS: &[SagaStep] = &[
            SagaStep::new("freeze", STEP_TIMEOUT),
            SagaStep::new("close", STEP_TIMEOUT),
        ];
        STEPS
    }

    fn action(step: &str, _saga_id: &str, data: &Self::Data) -> Result<SagaAction, SagaError> {
        match step {
            "freeze" => command(
                cell("Leaderboard", &data.board_id),
                "leaderboard.freeze",
                &BoardIdInput {
                    board_id: data.board_id.clone(),
                },
            )
            .map(Into::into),
            "close" => command(
                cell("SeasonRollover", &data.season_id),
                "season_rollover.close",
                &CloseSeasonInput {
                    season_id: data.season_id.clone(),
                    snapshot: data.snapshot.clone(),
                },
            )
            .map(Into::into),
            other => Err(SagaError::Definition(format!("unknown step {other}"))),
        }
    }

    fn compensation(
        step: &str,
        _member: usize,
        _saga_id: &str,
        _data: &Self::Data,
    ) -> Result<Option<SagaCommand>, SagaError> {
        match step {
            // Freeze is the durable snapshot handoff. Close is retried until
            // it succeeds; there is no thaw command.
            "freeze" | "close" => Ok(None),
            other => Err(SagaError::Definition(format!("unknown step {other}"))),
        }
    }

    fn on_step_succeeded(step: &str, _member: usize, data: &mut Self::Data, output: &[u8]) {
        if step != "freeze" {
            return;
        }
        if let Ok(state) = serde_json::from_slice::<LeaderboardState>(output) {
            if let Ok(entries) = serde_json::from_str::<Vec<LeaderboardEntry>>(&state.entries_json)
            {
                data.snapshot = entries;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use distributed::saga::SagaAction;

    #[test]
    fn friend_request_compensates_the_participant_that_may_have_applied() {
        let data = FriendRequestData {
            from_id: "p1".into(),
            to_id: "p2".into(),
        };
        assert_eq!(FriendRequest::steps().len(), 2);
        let SagaAction::Single(action) =
            FriendRequest::action("record_incoming", "s1", &data).unwrap()
        else {
            panic!("expected a single command");
        };
        assert_eq!(action.destination, "Relationship:p2");
        assert_eq!(action.command_type, "relationship.record_incoming");
        let compensation = FriendRequest::compensation("record_incoming", 0, "s1", &data)
            .unwrap()
            .unwrap();
        assert_eq!(compensation.destination, "Relationship:p2");
        assert_eq!(compensation.command_type, "relationship.cancel_incoming");
        let sender = FriendRequest::compensation("record_outgoing", 0, "s1", &data)
            .unwrap()
            .unwrap();
        assert_eq!(sender.destination, "Relationship:p1");
        assert_eq!(sender.command_type, "relationship.cancel_outgoing");
    }

    #[test]
    fn season_close_freezes_then_closes() {
        assert_eq!(SeasonClose::steps().len(), 2);
        let data = SeasonCloseData {
            season_id: "s1".into(),
            board_id: "b1".into(),
            snapshot: Vec::new(),
        };
        let SagaAction::Single(freeze) = SeasonClose::action("freeze", "x", &data).unwrap() else {
            panic!("expected freeze");
        };
        assert_eq!(freeze.destination, "Leaderboard:b1");
        let SagaAction::Single(close) = SeasonClose::action("close", "x", &data).unwrap() else {
            panic!("expected close");
        };
        assert_eq!(close.destination, "SeasonRollover:s1");
    }
}
