//! Per-player, per-ladder skill ratings.
//!
//! One [`SkillRating`] per `{player_id}:{ladder_id}`. Supports Elo and
//! Glicko-2 updates, placement matches, season soft-reset, and idempotent
//! [`ApplyMatchOutcome`] keyed by `match_id`.

#![allow(missing_docs)]

use distributed::microsvc::cell_host::AggregateCell;
use distributed::microsvc::{CausalRouteDependencies, Routes};
use distributed::{sourced, Entity};
use serde::{Deserialize, Serialize};

use crate::error::{rating_shard, require_id, validate_mmr, APPLIED_MATCHES_MAX};

/// Aggregate type (cell `SkillRating:{player_id}:{ladder_id}`).
pub const SKILL_RATING: &str = "SkillRating";
/// Create a rating for a player and ladder.
pub const INITIALIZE: &str = Initialize::COMMAND;
/// Apply a match settlement. Duplicate `match_id` is ignored.
pub const APPLY_MATCH_OUTCOME: &str = ApplyMatchOutcome::COMMAND;
/// Soft-reset the rating for a new season (admin).
pub const SEASON_SOFT_RESET: &str = SeasonSoftReset::COMMAND;

/// Elo updates.
pub const ALGORITHM_ELO: &str = "elo";
/// Glicko-2 updates (rating, RD, volatility).
pub const ALGORITHM_GLICKO2: &str = "glicko2";

/// Default displayed rating.
pub const DEFAULT_RATING: f64 = 1500.0;
/// Default Glicko-2 rating deviation.
pub const DEFAULT_RD: f64 = 350.0;
/// Default Glicko-2 volatility.
pub const DEFAULT_VOLATILITY: f64 = 0.06;
/// Default Elo K-factor after placement.
pub const DEFAULT_K: f64 = 32.0;
/// Elo K-factor during placement.
pub const PLACEMENT_K: f64 = 64.0;
/// Default placement length.
pub const DEFAULT_PLACEMENT_MATCHES: u32 = 5;
/// Glicko-2 system constant τ.
pub const GLICKO2_TAU: f64 = 0.5;
/// Glicko-2 scale from the Glicko-1 rating axis.
pub const GLICKO2_SCALE: f64 = 173.7178;

/// One opponent in a settlement receipt.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, distributed::command::CommandInput)]
#[serde(deny_unknown_fields)]
pub struct MatchOpponent {
    /// Opponent rating.
    pub rating: f64,
    /// Opponent RD (Glicko-2). Ignored by Elo.
    pub rd: f64,
}

/// Fields recorded when a rating is opened.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct RatingInit {
    /// Rating shard.
    pub rating_id: String,
    /// Player.
    pub player_id: String,
    /// Ladder.
    pub ladder_id: String,
    /// Algorithm.
    pub algorithm: String,
    /// Starting rating.
    pub rating: f64,
    /// Starting RD.
    pub rd: f64,
    /// Starting volatility.
    pub volatility: f64,
    /// Placement length.
    pub placement_required: u32,
    /// Season id.
    pub season_id: String,
}

/// One player's rating on one ladder.
#[derive(Clone, Debug, Default, Serialize, Deserialize, distributed::Snapshot)]
pub struct SkillRating {
    entity: Entity,
    rating_id: String,
    player_id: String,
    ladder_id: String,
    algorithm: String,
    rating: f64,
    rd: f64,
    volatility: f64,
    games_played: u32,
    placement_required: u32,
    placement_played: u32,
    season_id: String,
    applied_match_ids: Vec<String>,
}

/// Post-transition rating: one `skill_ratings` read-model row.
#[derive(
    Clone,
    Debug,
    Default,
    PartialEq,
    Serialize,
    Deserialize,
    distributed::domain_event::DomainState,
    distributed::command::CommandOutput,
)]
#[domain_state(version = 1)]
pub struct SkillRatingState {
    /// Rating shard (`{player_id}:{ladder_id}`).
    pub rating_id: String,
    /// Player.
    pub player_id: String,
    /// Ladder.
    pub ladder_id: String,
    /// [`ALGORITHM_ELO`] or [`ALGORITHM_GLICKO2`].
    pub algorithm: String,
    /// Displayed rating.
    pub rating: f64,
    /// Rating deviation (Glicko-2; Elo stores [`DEFAULT_RD`]).
    pub rd: f64,
    /// Volatility (Glicko-2).
    pub volatility: f64,
    /// Settled matches.
    pub games_played: u32,
    /// Placement matches required.
    pub placement_required: u32,
    /// Placement matches played.
    pub placement_played: u32,
    /// True while placement is incomplete.
    pub in_placement: bool,
    /// Current season.
    pub season_id: String,
}

impl From<&SkillRating> for SkillRatingState {
    fn from(rating: &SkillRating) -> Self {
        Self {
            rating_id: rating.rating_id.clone(),
            player_id: rating.player_id.clone(),
            ladder_id: rating.ladder_id.clone(),
            algorithm: rating.algorithm.clone(),
            rating: rating.rating,
            rd: rating.rd,
            volatility: rating.volatility,
            games_played: rating.games_played,
            placement_required: rating.placement_required,
            placement_played: rating.placement_played,
            in_placement: rating.placement_played < rating.placement_required,
            season_id: rating.season_id.clone(),
        }
    }
}

#[sourced(
    entity,
    aggregate_type = "SkillRating",
    events = "SkillRatingEvent",
    domain_state = SkillRatingState
)]
impl SkillRating {
    /// Open a rating. The session principal must be the rated player, unless
    /// an admin initializes it.
    #[command(
        "skill_rating.initialize",
        shard = rating_id,
        load = create,
        outcome = succeeded,
        roles = ["player", "admin"]
    )]
    pub fn initialize(
        &mut self,
        #[principal] actor: &str,
        input: InitializeRatingInput,
    ) -> Result<SkillRatingState, String> {
        if !self.rating_id.is_empty() {
            return Err("rating already exists".into());
        }
        let player_id = require_id("player_id", &input.player_id)?;
        let ladder_id = require_id("ladder_id", &input.ladder_id)?;
        let expected = rating_shard(&player_id, &ladder_id)?;
        if input.rating_id != expected {
            return Err("rating_id must be {player_id}:{ladder_id}".into());
        }
        let actor = require_id("actor", actor)?;
        if actor != player_id {
            return Err("players may only initialize their own rating".into());
        }
        let algorithm = parse_algorithm(&input.algorithm)?;
        if input.rating != 0.0 && (input.rating - DEFAULT_RATING).abs() > f64::EPSILON {
            return Err("starting rating is fixed by the ladder".into());
        }
        if input.placement_matches != 0 && input.placement_matches != DEFAULT_PLACEMENT_MATCHES {
            return Err("placement length is fixed by the ladder".into());
        }
        let rating = DEFAULT_RATING;
        let placement_required = DEFAULT_PLACEMENT_MATCHES;
        let season_id = if input.season_id.trim().is_empty() {
            "season-1".to_string()
        } else {
            require_id("season_id", &input.season_id)?
        };
        self.initialized(RatingInit {
            rating_id: expected,
            player_id,
            ladder_id,
            algorithm,
            rating,
            rd: DEFAULT_RD,
            volatility: DEFAULT_VOLATILITY,
            placement_required,
            season_id,
        })
        .map_err(|e| e.to_string())?;
        Ok(self.state())
    }

    /// Apply a match outcome. The same `match_id` is a no-op.
    #[command(
        "skill_rating.apply_match_outcome",
        shard = rating_id,
        load = required,
        outcome = succeeded,
        roles = ["admin"]
    )]
    pub fn apply_match_outcome(
        &mut self,
        #[principal] _admin: &str,
        input: ApplyMatchOutcomeInput,
    ) -> Result<SkillRatingState, String> {
        self.require_initialized()?;
        let match_id = require_id("match_id", &input.match_id)?;
        if self.applied_match_ids.iter().any(|id| id == &match_id) {
            return Ok(self.state());
        }
        if input.opponents.is_empty() {
            return Err("at least one opponent is required".into());
        }
        if !(0.0..=1.0).contains(&input.score) || !input.score.is_finite() {
            return Err("score must be between 0 and 1".into());
        }
        let mut opponents = Vec::new();
        for opponent in &input.opponents {
            opponents.push(MatchOpponent {
                rating: validate_mmr("opponent.rating", opponent.rating)?,
                rd: if opponent.rd == 0.0 {
                    DEFAULT_RD
                } else {
                    validate_mmr("opponent.rd", opponent.rd)?
                },
            });
        }
        let (rating, rd, volatility) = if self.algorithm == ALGORITHM_GLICKO2 {
            glicko2_update(
                self.rating,
                self.rd,
                self.volatility,
                input.score,
                &opponents,
            )
        } else {
            let k = if self.placement_played < self.placement_required {
                PLACEMENT_K
            } else {
                DEFAULT_K
            };
            (
                elo_update(self.rating, input.score, &opponents, k),
                self.rd,
                self.volatility,
            )
        };
        let rating = crate::error::canonical_f64(rating);
        let rd = crate::error::canonical_f64(rd);
        let volatility = crate::error::canonical_f64(volatility);
        self.outcome_applied(match_id, rating, rd, volatility)
            .map_err(|e| e.to_string())?;
        Ok(self.state())
    }

    /// Soft-reset toward the default rating and raise uncertainty.
    #[command(
        "skill_rating.season_soft_reset",
        shard = rating_id,
        load = required,
        outcome = succeeded,
        roles = ["admin"]
    )]
    pub fn season_soft_reset(
        &mut self,
        #[principal] _admin: &str,
        input: SeasonSoftResetInput,
    ) -> Result<SkillRatingState, String> {
        self.require_initialized()?;
        let season_id = require_id("season_id", &input.season_id)?;
        if self.season_id == season_id {
            return Ok(self.state());
        }
        let pull = if input.pull == 0.0 { 0.5 } else { input.pull };
        if !(0.0..=1.0).contains(&pull) || !pull.is_finite() {
            return Err("pull must be between 0 and 1".into());
        }
        let rating =
            crate::error::canonical_f64(self.rating + (DEFAULT_RATING - self.rating) * pull);
        let rd = crate::error::canonical_f64((self.rd + DEFAULT_RD) / 2.0);
        self.season_reset(season_id, rating, rd, DEFAULT_VOLATILITY)
            .map_err(|e| e.to_string())?;
        Ok(self.state())
    }

    #[event("skill_rating.initialized", version = 1, domain)]
    fn initialized(&mut self, init: RatingInit) {
        self.entity.set_id(&init.rating_id);
        self.rating_id = init.rating_id;
        self.player_id = init.player_id;
        self.ladder_id = init.ladder_id;
        self.algorithm = init.algorithm;
        self.rating = init.rating;
        self.rd = init.rd;
        self.volatility = init.volatility;
        self.games_played = 0;
        self.placement_required = init.placement_required;
        self.placement_played = 0;
        self.season_id = init.season_id;
        self.applied_match_ids.clear();
    }

    #[event("skill_rating.outcome_applied", version = 1, domain)]
    fn outcome_applied(&mut self, match_id: String, rating: f64, rd: f64, volatility: f64) {
        self.rating = rating;
        self.rd = rd;
        self.volatility = volatility;
        self.games_played = self.games_played.saturating_add(1);
        if self.placement_played < self.placement_required {
            self.placement_played = self.placement_played.saturating_add(1);
        }
        self.applied_match_ids.push(match_id);
        if self.applied_match_ids.len() > APPLIED_MATCHES_MAX {
            let extra = self.applied_match_ids.len() - APPLIED_MATCHES_MAX;
            self.applied_match_ids.drain(0..extra);
        }
    }

    #[event("skill_rating.season_reset", version = 1, domain)]
    fn season_reset(&mut self, season_id: String, rating: f64, rd: f64, volatility: f64) {
        self.season_id = season_id;
        self.rating = rating;
        self.rd = rd;
        self.volatility = volatility;
        self.placement_played = 0;
        self.applied_match_ids.clear();
    }
}

impl SkillRating {
    /// Outward state.
    pub fn state(&self) -> SkillRatingState {
        SkillRatingState::from(self)
    }

    /// Match ids already settled, oldest first.
    pub fn applied_match_ids(&self) -> &[String] {
        &self.applied_match_ids
    }

    fn require_initialized(&self) -> Result<(), String> {
        if self.rating_id.is_empty() {
            Err("rating is not initialized".into())
        } else {
            Ok(())
        }
    }
}

fn parse_algorithm(value: &str) -> Result<String, String> {
    match value.trim().to_ascii_lowercase().as_str() {
        "" | ALGORITHM_ELO => Ok(ALGORITHM_ELO.to_string()),
        ALGORITHM_GLICKO2 => Ok(ALGORITHM_GLICKO2.to_string()),
        other => Err(format!("unknown algorithm {other}")),
    }
}

/// Elo expected score against `opponent`.
pub fn elo_expected(rating: f64, opponent: f64) -> f64 {
    1.0 / (1.0 + 10f64.powf((opponent - rating) / 400.0))
}

/// One Elo update against the average opponent rating.
pub fn elo_update(rating: f64, score: f64, opponents: &[MatchOpponent], k: f64) -> f64 {
    let average = opponents
        .iter()
        .map(|opponent| opponent.rating)
        .sum::<f64>()
        / opponents.len() as f64;
    rating + k * (score - elo_expected(rating, average))
}

/// Glicko-2 rating-period update. `score` is applied to every opponent.
pub fn glicko2_update(
    rating: f64,
    rd: f64,
    volatility: f64,
    score: f64,
    opponents: &[MatchOpponent],
) -> (f64, f64, f64) {
    let mu = (rating - DEFAULT_RATING) / GLICKO2_SCALE;
    let phi = rd / GLICKO2_SCALE;
    let mut v_inv = 0.0;
    let mut delta_sum = 0.0;
    for opponent in opponents {
        let mu_j = (opponent.rating - DEFAULT_RATING) / GLICKO2_SCALE;
        let phi_j = opponent.rd / GLICKO2_SCALE;
        let g = glicko2_g(phi_j);
        let e = glicko2_e(mu, mu_j, phi_j);
        v_inv += g * g * e * (1.0 - e);
        delta_sum += g * (score - e);
    }
    let v = 1.0 / v_inv;
    let delta = v * delta_sum;
    let volatility_prime = glicko2_volatility(phi, v, delta, volatility);
    let phi_star = (phi * phi + volatility_prime * volatility_prime).sqrt();
    let phi_prime = 1.0 / (1.0 / (phi_star * phi_star) + 1.0 / v).sqrt();
    let mu_prime = mu + phi_prime * phi_prime * delta_sum;
    (
        GLICKO2_SCALE * mu_prime + DEFAULT_RATING,
        GLICKO2_SCALE * phi_prime,
        volatility_prime,
    )
}

fn glicko2_g(phi: f64) -> f64 {
    1.0 / (1.0 + 3.0 * phi * phi / (std::f64::consts::PI * std::f64::consts::PI)).sqrt()
}

fn glicko2_e(mu: f64, mu_j: f64, phi_j: f64) -> f64 {
    1.0 / (1.0 + (-glicko2_g(phi_j) * (mu - mu_j)).exp())
}

fn glicko2_volatility(phi: f64, v: f64, delta: f64, sigma: f64) -> f64 {
    let tau = GLICKO2_TAU;
    let a = (sigma * sigma).ln();
    let f = |x: f64| {
        let ex = x.exp();
        let num = ex * (delta * delta - phi * phi - v - ex);
        let den = 2.0 * (phi * phi + v + ex).powi(2);
        num / den - (x - a) / (tau * tau)
    };
    let mut big_a = a;
    let mut big_b = if delta * delta > phi * phi + v {
        (delta * delta - phi * phi - v).ln()
    } else {
        let mut k = 1.0;
        while f(a - k * tau) < 0.0 {
            k += 1.0;
        }
        a - k * tau
    };
    let mut f_a = f(big_a);
    let mut f_b = f(big_b);
    while (big_b - big_a).abs() > 1e-6 {
        let big_c = big_a + (big_a - big_b) * f_a / (f_b - f_a);
        let f_c = f(big_c);
        if f_c * f_b < 0.0 {
            big_a = big_b;
            f_a = f_b;
        } else {
            f_a /= 2.0;
        }
        big_b = big_c;
        f_b = f_c;
    }
    (big_a / 2.0).exp()
}

/// [`INITIALIZE`] input. `rating_id` is the cell shard.
#[derive(Debug, Clone, Serialize, Deserialize, distributed::command::CommandInput)]
#[serde(deny_unknown_fields)]
pub struct InitializeRatingInput {
    /// Rating shard (`{player_id}:{ladder_id}`).
    pub rating_id: String,
    /// Rated player.
    pub player_id: String,
    /// Ladder.
    pub ladder_id: String,
    /// [`ALGORITHM_ELO`] or [`ALGORITHM_GLICKO2`]. Empty means Elo.
    pub algorithm: String,
    /// Starting rating. `0` means [`DEFAULT_RATING`].
    pub rating: f64,
    /// Placement length. `0` means [`DEFAULT_PLACEMENT_MATCHES`].
    pub placement_matches: u32,
    /// Season id. Empty means `season-1`.
    pub season_id: String,
}

/// [`APPLY_MATCH_OUTCOME`] input.
#[derive(Debug, Clone, Serialize, Deserialize, distributed::command::CommandInput)]
#[serde(deny_unknown_fields)]
pub struct ApplyMatchOutcomeInput {
    /// Rating shard.
    pub rating_id: String,
    /// Settlement receipt id. Duplicates are ignored.
    pub match_id: String,
    /// Match score in `0.0..=1.0`.
    pub score: f64,
    /// Opponents faced in this match.
    pub opponents: Vec<MatchOpponent>,
}

/// [`SEASON_SOFT_RESET`] input.
#[derive(Debug, Clone, Serialize, Deserialize, distributed::command::CommandInput)]
#[serde(deny_unknown_fields)]
pub struct SeasonSoftResetInput {
    /// Rating shard.
    pub rating_id: String,
    /// New season id.
    pub season_id: String,
    /// Pull toward [`DEFAULT_RATING`]. `0` means `0.5`.
    pub pull: f64,
}

/// Install every skill-rating command on service routes.
pub fn install_skill_rating<D>(routes: Routes<D>) -> Routes<D>
where
    D: CausalRouteDependencies<Aggregate = SkillRating> + Send + Sync + 'static,
{
    routes
        .mount(Initialize)
        .mount(ApplyMatchOutcome)
        .mount(SeasonSoftReset)
}

/// Mount every skill-rating command.
pub fn mount_skill_rating(cell: AggregateCell<SkillRating>) -> AggregateCell<SkillRating> {
    cell.mount(Initialize)
        .mount(ApplyMatchOutcome)
        .mount(SeasonSoftReset)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn init_input(algorithm: &str) -> InitializeRatingInput {
        InitializeRatingInput {
            rating_id: "p1:ranked".into(),
            player_id: "p1".into(),
            ladder_id: "ranked".into(),
            algorithm: algorithm.into(),
            rating: 0.0,
            placement_matches: 0,
            season_id: "season-1".into(),
        }
    }

    fn outcome(match_id: &str, score: f64, opponent: f64) -> ApplyMatchOutcomeInput {
        ApplyMatchOutcomeInput {
            rating_id: "p1:ranked".into(),
            match_id: match_id.into(),
            score,
            opponents: vec![MatchOpponent {
                rating: opponent,
                rd: 30.0,
            }],
        }
    }

    #[test]
    fn elo_win_against_equal_rating_gains_half_k() {
        let mut rating = SkillRating::default();
        rating.initialize("p1", init_input(ALGORITHM_ELO)).unwrap();
        rating
            .apply_match_outcome("admin", outcome("m1", 1.0, 1500.0))
            .unwrap();
        // Placement K is 64, expected 0.5, so +32.
        assert!((rating.state().rating - 1532.0).abs() < 1e-9);
        assert!(rating.state().in_placement);
        for i in 2..=DEFAULT_PLACEMENT_MATCHES {
            rating
                .apply_match_outcome(
                    "admin",
                    outcome(&format!("m{i}"), 1.0, rating.state().rating),
                )
                .unwrap();
        }
        assert!(!rating.state().in_placement);
    }

    #[test]
    fn initialize_rejects_a_self_selected_rating_or_placement_count() {
        let mut rating = SkillRating::default();
        let mut input = init_input(ALGORITHM_ELO);
        input.rating = 2400.0;
        let err = rating.initialize("p1", input).unwrap_err();
        assert!(err.contains("starting rating"), "{err}");
        let mut input = init_input(ALGORITHM_ELO);
        input.placement_matches = 1;
        let err = rating.initialize("p1", input).unwrap_err();
        assert!(err.contains("placement length"), "{err}");
    }

    #[test]
    fn duplicate_match_id_does_not_change_the_rating() {
        let mut rating = SkillRating::default();
        rating.initialize("p1", init_input(ALGORITHM_ELO)).unwrap();
        rating
            .apply_match_outcome("admin", outcome("m1", 1.0, 1500.0))
            .unwrap();
        let after_first = rating.state().rating;
        rating
            .apply_match_outcome("admin", outcome("m1", 0.0, 1500.0))
            .unwrap();
        assert_eq!(rating.state().rating, after_first);
        assert_eq!(rating.state().games_played, 1);
    }

    #[test]
    fn glicko2_matches_the_published_example() {
        // Glickman, "Example of the Glicko-2 system":
        // r=1500, RD=200, σ=0.06 vs (1400,30,1), (1550,100,0), (1700,300,0)
        let (rating, rd, volatility) = glicko2_period(
            1500.0,
            200.0,
            0.06,
            &[
                (1400.0, 30.0, 1.0),
                (1550.0, 100.0, 0.0),
                (1700.0, 300.0, 0.0),
            ],
        );
        assert!((rating - 1464.06).abs() < 0.05, "{rating}");
        assert!((rd - 151.52).abs() < 0.05, "{rd}");
        assert!((volatility - 0.05999).abs() < 0.0001, "{volatility}");
    }

    #[test]
    fn glicko2_command_updates_rd_and_volatility() {
        let mut rating = SkillRating::default();
        rating
            .initialize("p1", init_input(ALGORITHM_GLICKO2))
            .unwrap();
        let before_rd = rating.state().rd;
        rating
            .apply_match_outcome("admin", outcome("m1", 1.0, 1400.0))
            .unwrap();
        assert!(rating.state().rating > 1500.0);
        assert!(rating.state().rd < before_rd);
        assert!(rating.state().volatility > 0.0);
    }

    #[test]
    fn season_soft_reset_pulls_toward_the_default_and_reopens_placement() {
        let mut rating = SkillRating::default();
        rating.initialize("p1", init_input(ALGORITHM_ELO)).unwrap();
        rating
            .apply_match_outcome("admin", outcome("m1", 1.0, 1500.0))
            .unwrap();
        rating
            .season_soft_reset(
                "admin",
                SeasonSoftResetInput {
                    rating_id: "p1:ranked".into(),
                    season_id: "season-2".into(),
                    pull: 0.5,
                },
            )
            .unwrap();
        let state = rating.state();
        assert_eq!(state.season_id, "season-2");
        assert!(state.rating < 1532.0 && state.rating > 1500.0);
        assert!(state.in_placement);
        rating
            .apply_match_outcome("admin", outcome("m1", 1.0, 1500.0))
            .unwrap();
        assert_eq!(rating.state().games_played, 2);
    }

    fn glicko2_period(
        rating: f64,
        rd: f64,
        volatility: f64,
        games: &[(f64, f64, f64)],
    ) -> (f64, f64, f64) {
        let mu = (rating - DEFAULT_RATING) / GLICKO2_SCALE;
        let phi = rd / GLICKO2_SCALE;
        let mut v_inv = 0.0;
        let mut delta_sum = 0.0;
        for (opp_rating, opp_rd, score) in games {
            let mu_j = (opp_rating - DEFAULT_RATING) / GLICKO2_SCALE;
            let phi_j = opp_rd / GLICKO2_SCALE;
            let g = glicko2_g(phi_j);
            let e = glicko2_e(mu, mu_j, phi_j);
            v_inv += g * g * e * (1.0 - e);
            delta_sum += g * (score - e);
        }
        let v = 1.0 / v_inv;
        let delta = v * delta_sum;
        let volatility_prime = glicko2_volatility(phi, v, delta, volatility);
        let phi_star = (phi * phi + volatility_prime * volatility_prime).sqrt();
        let phi_prime = 1.0 / (1.0 / (phi_star * phi_star) + 1.0 / v).sqrt();
        let mu_prime = mu + phi_prime * phi_prime * delta_sum;
        (
            GLICKO2_SCALE * mu_prime + DEFAULT_RATING,
            GLICKO2_SCALE * phi_prime,
            volatility_prime,
        )
    }
}
