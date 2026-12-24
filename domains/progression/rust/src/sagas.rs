//! Season rollover sagas.
//!
//! Each definition is pure: hosts start them with [`distributed::saga::SagaRunner`].
//! Participant commands live on the aggregate cells.

#![allow(missing_docs)]

use std::time::Duration;

use distributed::saga::{SagaAction, SagaCommand, SagaDefinition, SagaError, SagaStep};
use serde::{Deserialize, Serialize};

use crate::leaderboard::board::{BoardIdInput, LeaderboardEntry, LeaderboardState};
use crate::leaderboard::season_rollover::CloseSeasonInput;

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
