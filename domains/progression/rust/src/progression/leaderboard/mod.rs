//! Authoritative leaderboard aggregate and season rollover.
//!
//! Distinct from the `distributed_leaderboard` crate, which is a rebuildable
//! sorted-set projection target. These cells own the write-side score log,
//! ranking rules, and the immutable season snapshot.

pub mod board;
pub mod season_rollover;

pub use board::{
    install_leaderboard, mount_leaderboard, AroundQuery, BoardIdInput, Leaderboard,
    LeaderboardEntry, LeaderboardState, OpenBoardInput, RankQuery, SubmitScoreInput, TopQuery,
    LEADERBOARD, POLICY_BEST, POLICY_CUMULATIVE, POLICY_REPLACE, SCOPE_FRIEND, SCOPE_GLOBAL,
    SCOPE_GUILD, SCOPE_REGIONAL, SORT_HIGHEST, SORT_LOWEST,
};
pub use season_rollover::{
    install_season_rollover, mount_season_rollover, CloseSeasonInput, RewardBracket, RewardIntent,
    SeasonRollover, SeasonRolloverState, SEASON_ROLLOVER,
};
