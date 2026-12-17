use std::fmt;
use std::time::{Duration, SystemTime};

use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine as _;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::projection_protocol::{
    SameTransactionProjectionBatch, SameTransactionProjectionEvidence,
};
use crate::repository::CommitBatch;

use super::{
    ids::COMMAND_REPLAY_VERSION, state::validate_replay_state_without_projection_metadata,
    AttemptToken, CanonicalInputHash, CausationId, CommandContractFingerprint, CommandId,
    CommandLedgerError, CommandLedgerKey, CommandLedgerState, TerminalCommandState, SHA256_BYTES,
};

const EXTERNAL_BINDING_VERSION: u16 = 1;

/// Immutable logical route ownership for a command dispatched outside the
/// repository that owns its ledger row. Transport addresses and retry leases
/// are intentionally not part of this identity.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct ExternalDispatchBinding {
    version: u16,
    route_kind: String,
    shard: String,
}

impl ExternalDispatchBinding {
    pub(crate) fn new(
        route_kind: impl Into<String>,
        shard: impl Into<String>,
    ) -> Result<Self, CommandLedgerError> {
        let route_kind = route_kind.into();
        let shard = shard.into();
        validate_binding_part("external route kind", &route_kind)?;
        validate_binding_part("external shard", &shard)?;
        Ok(Self {
            version: EXTERNAL_BINDING_VERSION,
            route_kind,
            shard,
        })
    }

    pub(crate) fn route_kind(&self) -> &str {
        &self.route_kind
    }

    pub(crate) fn shard(&self) -> &str {
        &self.shard
    }

    /// Stable storage spelling. Parsing requires this exact canonical form so
    /// equivalent-looking bindings cannot bypass the immutable row value.
    pub(crate) fn to_storage(&self) -> Result<String, CommandLedgerError> {
        serde_json::to_string(self).map_err(|error| {
            CommandLedgerError::Invalid(format!(
                "external dispatch binding could not be serialized: {error}"
            ))
        })
    }

    pub(crate) fn from_storage(value: &str) -> Result<Self, CommandLedgerError> {
        let binding: Self = serde_json::from_str(value).map_err(|error| {
            CommandLedgerError::Corrupt(format!(
                "stored external dispatch binding is invalid: {error}"
            ))
        })?;
        if binding.version != EXTERNAL_BINDING_VERSION {
            return Err(CommandLedgerError::Corrupt(format!(
                "stored external dispatch binding version `{}` is unsupported",
                binding.version
            )));
        }
        validate_binding_part("external route kind", &binding.route_kind)
            .map_err(|error| CommandLedgerError::Corrupt(error.to_string()))?;
        validate_binding_part("external shard", &binding.shard)
            .map_err(|error| CommandLedgerError::Corrupt(error.to_string()))?;
        let canonical = binding.to_storage().map_err(|error| {
            CommandLedgerError::Corrupt(format!(
                "stored external dispatch binding cannot be canonicalized: {error}"
            ))
        })?;
        if canonical != value {
            return Err(CommandLedgerError::Corrupt(
                "stored external dispatch binding is not canonical JSON".into(),
            ));
        }
        Ok(binding)
    }
}

fn validate_binding_part(label: &str, value: &str) -> Result<(), CommandLedgerError> {
    if value.trim().is_empty() {
        return Err(CommandLedgerError::Invalid(format!(
            "{label} must not be empty"
        )));
    }
    if value.len() > 256 || value.chars().any(char::is_control) {
        return Err(CommandLedgerError::Invalid(format!(
            "{label} must be at most 256 bytes and contain no control characters"
        )));
    }
    Ok(())
}

/// One validated reservation request. Fresh candidate IDs lose a race safely:
/// only the inserted row keeps them; every retry reads the winner's causation.
pub(crate) struct CommandReservation {
    pub(super) key: CommandLedgerKey,
    pub(super) command_name: String,
    pub(super) contract_fingerprint: CommandContractFingerprint,
    pub(super) input_hash: CanonicalInputHash,
    pub(super) lease: Duration,
    pub(super) retention: Duration,
    pub(super) candidate_causation: CausationId,
    pub(super) candidate_attempt: AttemptToken,
    pub(super) external_binding: Option<ExternalDispatchBinding>,
}

impl CommandReservation {
    pub(crate) fn new(
        key: CommandLedgerKey,
        command_name: impl Into<String>,
        contract_fingerprint: CommandContractFingerprint,
        input_hash: CanonicalInputHash,
        lease: Duration,
        retention: Duration,
    ) -> Result<Self, CommandLedgerError> {
        let command_name = command_name.into();
        if command_name.trim().is_empty() {
            return Err(CommandLedgerError::Invalid(
                "command name must not be empty".into(),
            ));
        }
        validate_positive_duration("command attempt lease", lease)?;
        validate_positive_duration("command replay retention", retention)?;
        if retention <= lease {
            return Err(CommandLedgerError::Invalid(
                "command replay retention must be longer than the attempt lease".into(),
            ));
        }
        Ok(Self {
            key,
            command_name,
            contract_fingerprint,
            input_hash,
            lease,
            retention,
            candidate_causation: CausationId::new(),
            candidate_attempt: AttemptToken::new(),
            external_binding: None,
        })
    }

    /// Mark this reservation as owned by an external logical route. The
    /// binding is persisted with the reservation and cannot be changed by a
    /// reclaim or completion.
    pub(crate) fn with_external_binding(mut self, binding: ExternalDispatchBinding) -> Self {
        self.external_binding = Some(binding);
        self
    }

    /// Reuse the causation allocated by a trusted external gateway. The
    /// command ID and canonical input still fence the cell row; this field
    /// makes the remote receipt prove the same logical command attempt.
    pub(crate) fn with_causation_id(mut self, causation_id: CausationId) -> Self {
        self.candidate_causation = causation_id;
        self
    }

    pub(crate) fn key(&self) -> &CommandLedgerKey {
        &self.key
    }

    pub(crate) fn command_name(&self) -> &str {
        &self.command_name
    }

    pub(crate) fn contract_fingerprint_bytes(&self) -> &[u8; SHA256_BYTES] {
        self.contract_fingerprint.as_bytes()
    }

    pub(crate) fn input_hash_bytes(&self) -> &[u8; SHA256_BYTES] {
        self.input_hash.as_bytes()
    }

    pub(crate) fn lease(&self) -> Duration {
        self.lease
    }

    pub(crate) fn retention(&self) -> Duration {
        self.retention
    }

    pub(crate) fn candidate_causation(&self) -> &CausationId {
        &self.candidate_causation
    }

    pub(crate) fn candidate_attempt(&self) -> &AttemptToken {
        &self.candidate_attempt
    }

    pub(crate) fn external_binding(&self) -> Option<&ExternalDispatchBinding> {
        self.external_binding.as_ref()
    }

    pub(crate) fn acquired_candidate_attempt(&self) -> CommandAttempt {
        CommandAttempt {
            key: self.key.clone(),
            contract_fingerprint: self.contract_fingerprint,
            input_hash: self.input_hash,
            causation_id: self.candidate_causation.clone(),
            attempt_token: self.candidate_attempt.clone(),
            attempt_number: 1,
            external_binding: self.external_binding.clone(),
        }
    }
}

fn validate_positive_duration(label: &str, duration: Duration) -> Result<(), CommandLedgerError> {
    if duration.is_zero() || !duration.as_secs_f64().is_finite() {
        return Err(CommandLedgerError::Invalid(format!(
            "{label} must be a finite positive duration"
        )));
    }
    Ok(())
}

/// Exclusive capability returned to the process that owns the current lease.
/// It is intentionally not `Clone`. A local completion borrows it for one
/// commit transaction: a transaction that rolled back left the ledger row
/// in progress under this same attempt, so its owner may complete it again.
/// The stored fence, not this value, decides whether a completion lands.
pub(crate) struct CommandAttempt {
    pub(super) key: CommandLedgerKey,
    pub(super) contract_fingerprint: CommandContractFingerprint,
    pub(super) input_hash: CanonicalInputHash,
    pub(super) causation_id: CausationId,
    pub(super) attempt_token: AttemptToken,
    pub(super) attempt_number: u64,
    pub(super) external_binding: Option<ExternalDispatchBinding>,
}

impl CommandAttempt {
    pub(crate) fn key(&self) -> &CommandLedgerKey {
        &self.key
    }

    pub(crate) fn causation_id(&self) -> &CausationId {
        &self.causation_id
    }

    pub(crate) fn external_binding(&self) -> Option<&ExternalDispatchBinding> {
        self.external_binding.as_ref()
    }

    #[cfg(test)]
    pub(crate) fn attempt_token(&self) -> &AttemptToken {
        &self.attempt_token
    }

    #[cfg(test)]
    pub(crate) fn attempt_number(&self) -> u64 {
        self.attempt_number
    }

    /// Cloneable, read-only generation fence retained across a consuming
    /// causal commit. If commit acknowledgement is ambiguous, the dispatcher
    /// can look up the command and mark only this exact still-live attempt as
    /// retryable-unknown; it never needs to reconstruct secret fence material
    /// from strings.
    pub(crate) fn fence(&self) -> AttemptFence {
        AttemptFence {
            key: self.key.clone(),
            contract_fingerprint: self.contract_fingerprint,
            input_hash: self.input_hash,
            causation_id: self.causation_id.clone(),
            attempt_token: self.attempt_token.clone(),
            attempt_number: self.attempt_number,
        }
    }

    pub(crate) fn complete(
        &self,
        state: TerminalCommandState,
        outcome: Value,
        retention: Duration,
    ) -> Result<CommandCompletion<'_>, CommandLedgerError> {
        self.complete_with_replay_metadata(state, outcome, None, retention, None)
    }

    /// Complete an externally dispatched command without appending local
    /// events or outbox messages. The reservation binding is checked before a
    /// replay payload is constructed; the ledger repeats the check at its
    /// fenced write boundary.
    pub(crate) fn complete_external(
        self,
        binding: ExternalDispatchBinding,
        state: TerminalCommandState,
        outcome: Value,
        retention: Duration,
    ) -> Result<ExternalCommandCompletion, CommandLedgerError> {
        self.complete_external_with_replay_metadata(binding, state, outcome, None, retention, None)
    }

    /// Complete a remote command while retaining the exact sealed projection
    /// metadata and absolute deadline returned by the remote command host.
    /// Metadata is validated by the same versioned protocol checks used by a
    /// local causal completion; it is never inferred from the active projector
    /// registry.
    pub(crate) fn complete_external_with_projection_metadata_until(
        self,
        binding: ExternalDispatchBinding,
        state: TerminalCommandState,
        outcome: Value,
        projection_metadata: Vec<u8>,
        retention: Duration,
        retention_expires_at: SystemTime,
    ) -> Result<ExternalCommandCompletion, CommandLedgerError> {
        self.complete_external_with_replay_metadata(
            binding,
            state,
            outcome,
            Some(projection_metadata),
            retention,
            Some(retention_expires_at),
        )
    }

    fn complete_external_with_replay_metadata(
        self,
        binding: ExternalDispatchBinding,
        state: TerminalCommandState,
        outcome: Value,
        projection_metadata: Option<Vec<u8>>,
        retention: Duration,
        retention_expires_at: Option<SystemTime>,
    ) -> Result<ExternalCommandCompletion, CommandLedgerError> {
        if state == TerminalCommandState::Atomic {
            return Err(CommandLedgerError::Invalid(
                "external command completion cannot be atomic".into(),
            ));
        }
        if self.external_binding.as_ref() != Some(&binding) {
            return Err(CommandLedgerError::Invalid(
                "external command completion binding does not match its reservation".into(),
            ));
        }
        let CommandCompletion {
            state,
            replay,
            retention,
            retention_expires_at,
            ..
        } = self.complete_with_replay_metadata(
            state,
            outcome,
            projection_metadata,
            retention,
            retention_expires_at,
        )?;
        Ok(ExternalCommandCompletion {
            attempt: self,
            binding,
            state,
            replay,
            retention,
            retention_expires_at,
        })
    }

    /// Complete a command with exact already-canonical role-safe projection
    /// metadata.
    ///
    /// The ledger intentionally treats the bytes as opaque. GraphQL validates
    /// the versioned delta/obligation schema before calling this method; the
    /// ledger preserves those bytes exactly and applies only generic size and
    /// state invariants.
    #[cfg(test)]
    pub(crate) fn complete_with_projection_metadata(
        &self,
        state: TerminalCommandState,
        outcome: Value,
        projection_metadata: Vec<u8>,
        retention: Duration,
    ) -> Result<CommandCompletion<'_>, CommandLedgerError> {
        self.complete_with_replay_metadata(
            state,
            outcome,
            Some(projection_metadata),
            retention,
            None,
        )
    }

    /// Complete a modeled command with the exact absolute retention boundary
    /// sealed into its authenticated projection metadata.
    ///
    /// The repository persists this same deadline atomically with the replay
    /// bytes, preventing a retained ledger tail whose metadata has already
    /// expired.
    pub(crate) fn complete_with_projection_metadata_until(
        &self,
        state: TerminalCommandState,
        outcome: Value,
        projection_metadata: Vec<u8>,
        retention: Duration,
        retention_expires_at: SystemTime,
    ) -> Result<CommandCompletion<'_>, CommandLedgerError> {
        self.complete_with_replay_metadata(
            state,
            outcome,
            Some(projection_metadata),
            retention,
            Some(retention_expires_at),
        )
    }

    fn complete_with_replay_metadata(
        &self,
        state: TerminalCommandState,
        outcome: Value,
        projection_metadata: Option<Vec<u8>>,
        retention: Duration,
        retention_expires_at: Option<SystemTime>,
    ) -> Result<CommandCompletion<'_>, CommandLedgerError> {
        validate_positive_duration("command replay retention", retention)?;
        if projection_metadata.is_none() {
            validate_replay_state_without_projection_metadata(state.into())
                .map_err(CommandLedgerError::Invalid)?;
        }
        validate_projection_metadata_bytes(state.into(), projection_metadata.as_deref())?;
        let mut replay = serde_json::Map::from_iter([
            (
                "version".into(),
                Value::from(u64::from(COMMAND_REPLAY_VERSION)),
            ),
            ("outcome".into(), outcome),
        ]);
        if let Some(projection_metadata) = projection_metadata {
            replay.insert(
                "projection_metadata".into(),
                Value::String(URL_SAFE_NO_PAD.encode(projection_metadata)),
            );
        }
        let replay = serde_json::to_string(&Value::Object(replay)).map_err(|error| {
            CommandLedgerError::Invalid(format!(
                "command replay serialization failed before commit: {error}"
            ))
        })?;
        Ok(CommandCompletion {
            attempt: self,
            state,
            replay,
            direct_projection: None,
            retention,
            retention_expires_at,
        })
    }
}

/// Read-only snapshot of one attempt generation, safe to retain while the
/// owned [`CommandAttempt`] is consumed by completion.
#[derive(Clone, Debug)]
pub(crate) struct AttemptFence {
    pub(super) key: CommandLedgerKey,
    pub(super) contract_fingerprint: CommandContractFingerprint,
    pub(super) input_hash: CanonicalInputHash,
    pub(super) causation_id: CausationId,
    pub(super) attempt_token: AttemptToken,
    pub(super) attempt_number: u64,
}

impl AttemptFence {
    pub(crate) fn key(&self) -> &CommandLedgerKey {
        &self.key
    }

    pub(crate) fn causation_id(&self) -> &CausationId {
        &self.causation_id
    }

    pub(crate) fn attempt_token(&self) -> &AttemptToken {
        &self.attempt_token
    }

    pub(crate) fn attempt_number(&self) -> u64 {
        self.attempt_number
    }

    pub(crate) fn contract_fingerprint_bytes(&self) -> &[u8; SHA256_BYTES] {
        self.contract_fingerprint.as_bytes()
    }

    pub(crate) fn input_hash_bytes(&self) -> &[u8; SHA256_BYTES] {
        self.input_hash.as_bytes()
    }
}

/// Authorization scope for a command-ledger lookup.
///
/// Public status reads are bound to a command route. Ambiguous commit
/// recovery instead presents the private attempt fence retained by the
/// dispatcher, so it can recover a terminal outcome without trusting a route
/// name supplied by the caller.
#[derive(Clone, Copy)]
pub(crate) enum CommandLookupScope<'a> {
    CommandName(&'a str),
    /// The row names its own route (command name, contract fingerprint) and
    /// the caller decides whether that route may see it. A row the caller
    /// declines is `Unknown`, exactly like an absent one.
    Route(&'a (dyn Fn(&str, &[u8; SHA256_BYTES]) -> bool + Send + Sync)),
    Attempt(&'a AttemptFence),
}

impl fmt::Debug for CommandAttempt {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("CommandAttempt")
            .field("key", &self.key)
            .field("causation_id", &self.causation_id)
            .field("attempt_token", &"[redacted]")
            .field("attempt_number", &self.attempt_number)
            .finish()
    }
}

/// A terminal command replay recovered without invoking application code.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct CommandReplay {
    pub(crate) command_id: CommandId,
    /// Trusted command contract identity retained from the durable ledger row.
    ///
    /// Projection response/status classification uses this value to bind even
    /// structurally empty modeled metadata to the command that produced it.
    pub(crate) command_name: String,
    pub(crate) state: CommandLedgerState,
    pub(crate) causation_id: CausationId,
    pub(crate) outcome: Value,
    /// Exact canonical role-safe delta and opaque obligation bytes.
    pub(crate) projection_metadata: Option<Vec<u8>>,
    /// Exact original direct-projection revision/change evidence.
    ///
    /// This is intentionally retained as the validated canonical replay value:
    /// clients replay the original command outcome, while framework recovery
    /// and diagnostics can prove which record version that transaction minted.
    pub(crate) direct_projection: Option<Value>,
}

pub(super) fn validate_projection_metadata_bytes(
    state: CommandLedgerState,
    projection_metadata: Option<&[u8]>,
) -> Result<(), CommandLedgerError> {
    let Some(bytes) = projection_metadata else {
        return Ok(());
    };
    if bytes.is_empty() || bytes.len() > crate::domain_event::MAX_DOMAIN_EVENT_BODY_BYTES {
        return Err(CommandLedgerError::Invalid(format!(
            "command projection metadata must contain 1..={} bytes",
            crate::domain_event::MAX_DOMAIN_EVENT_BODY_BYTES
        )));
    }
    if !matches!(
        state,
        CommandLedgerState::Succeeded
            | CommandLedgerState::SucceededPendingProjection
            | CommandLedgerState::ProjectionFailed
    ) {
        return Err(CommandLedgerError::Invalid(format!(
            "state `{}` cannot contain modeled projection metadata",
            state.as_str()
        )));
    }
    Ok(())
}

/// Result of one short reservation transaction.
#[derive(Debug)]
pub(crate) enum ReservationOutcome {
    Acquired(CommandAttempt),
    InProgress {
        /// Retained for the public receipt/status envelope added by the causal
        /// protocol layer; private dispatch currently exposes only the state.
        #[allow(dead_code)]
        causation_id: CausationId,
    },
    Replay(CommandReplay),
    Conflict,
    Expired,
}

/// Authorized status lookup result. Grant checks occur above this private
/// storage layer; a raw command ID alone never reaches this API.
#[derive(Clone, Debug, PartialEq)]
#[allow(
    clippy::large_enum_variant,
    reason = "this private result is consumed immediately; boxing the replay hot path would add allocation and touch every adapter"
)]
pub(crate) enum CommandLookup {
    InProgress { causation_id: CausationId },
    RetryableUnknown { causation_id: CausationId },
    Replay(CommandReplay),
    Expired,
    Unknown,
}

/// Exactly one fenced ledger completion attached to a domain commit.
#[derive(Debug)]
pub(crate) struct CommandCompletion<'a> {
    pub(super) attempt: &'a CommandAttempt,
    pub(super) state: TerminalCommandState,
    pub(super) replay: String,
    direct_projection: Option<Value>,
    pub(super) retention: Duration,
    retention_expires_at: Option<SystemTime>,
}

/// Terminal receipt for a command whose domain effects were committed by a
/// different aggregate cell. It intentionally has no local domain batch
/// companion; storing the receipt never republishes the remote cell's events.
pub(crate) struct ExternalCommandCompletion {
    pub(super) attempt: CommandAttempt,
    pub(super) binding: ExternalDispatchBinding,
    pub(super) state: TerminalCommandState,
    pub(super) replay: String,
    pub(super) retention: Duration,
    retention_expires_at: Option<SystemTime>,
}

impl ExternalCommandCompletion {
    pub(crate) fn attempt(&self) -> &CommandAttempt {
        &self.attempt
    }

    pub(crate) fn binding(&self) -> &ExternalDispatchBinding {
        &self.binding
    }

    pub(crate) fn state(&self) -> TerminalCommandState {
        self.state
    }

    pub(crate) fn replay_json(&self) -> &str {
        &self.replay
    }

    pub(crate) fn retention(&self) -> Duration {
        self.retention
    }

    pub(crate) fn retention_expires_at(&self) -> Option<SystemTime> {
        self.retention_expires_at
    }

    pub(crate) fn attempt_fence(&self) -> AttemptFence {
        self.attempt.fence()
    }
}

impl CommandCompletion<'_> {
    pub(crate) fn attempt(&self) -> &CommandAttempt {
        self.attempt
    }

    /// The replay every later lookup of this completion returns once its
    /// transaction committed: decoded from the exact bytes the row stores.
    pub(crate) fn into_replay(
        self,
        command_name: &str,
    ) -> Result<CommandReplay, CommandLedgerError> {
        super::record::decode_replay(
            &self.attempt.key.command_id,
            command_name,
            self.state.into(),
            &self.attempt.causation_id,
            &self.replay,
        )
    }

    pub(crate) fn state(&self) -> TerminalCommandState {
        self.state
    }

    pub(crate) fn replay_json(&self) -> &str {
        &self.replay
    }

    pub(crate) fn retention(&self) -> Duration {
        self.retention
    }

    pub(crate) fn retention_expires_at(&self) -> Option<SystemTime> {
        self.retention_expires_at
    }

    pub(crate) fn attempt_fence(&self) -> AttemptFence {
        self.attempt.fence()
    }

    /// Attach adapter-allocated same-transaction projection evidence before
    /// the ledger row is completed in that same transaction.
    pub(crate) fn attach_direct_projection(
        &mut self,
        evidence: &SameTransactionProjectionEvidence,
    ) -> Result<(), CommandLedgerError> {
        if self.state != TerminalCommandState::Atomic {
            return Err(CommandLedgerError::Invalid(
                "direct projection evidence may only complete a projected command".into(),
            ));
        }
        if self.direct_projection.is_some() {
            return Err(CommandLedgerError::Invalid(
                "command completion already contains direct projection evidence".into(),
            ));
        }
        let direct_projection = evidence.replay_value();
        SameTransactionProjectionEvidence::validate_replay_value(&direct_projection)
            .map_err(CommandLedgerError::Invalid)?;

        let replay: Value = serde_json::from_str(&self.replay).map_err(|error| {
            CommandLedgerError::Invalid(format!(
                "command replay could not be extended with direct projection evidence: {error}"
            ))
        })?;
        let Value::Object(mut replay) = replay else {
            return Err(CommandLedgerError::Invalid(
                "command replay envelope is not an object".into(),
            ));
        };
        if replay
            .insert("direct_projection".into(), direct_projection.clone())
            .is_some()
        {
            return Err(CommandLedgerError::Invalid(
                "command replay already has a direct projection field".into(),
            ));
        }
        self.replay = serde_json::to_string(&replay).map_err(|error| {
            CommandLedgerError::Invalid(format!(
                "command replay serialization failed after direct projection: {error}"
            ))
        })?;
        self.direct_projection = Some(direct_projection);
        Ok(())
    }

    pub(super) fn validate_direct_projection(&self) -> Result<(), CommandLedgerError> {
        match (self.state, self.direct_projection.is_some()) {
            (TerminalCommandState::Atomic, true)
            | (
                TerminalCommandState::Succeeded
                | TerminalCommandState::SucceededPendingProjection
                | TerminalCommandState::Rejected,
                false,
            ) => Ok(()),
            (TerminalCommandState::Atomic, false) => Err(CommandLedgerError::Invalid(
                "projected command completion has no exact direct projection evidence".into(),
            )),
            (_, true) => Err(CommandLedgerError::Invalid(
                "non-projected command completion contains direct projection evidence".into(),
            )),
        }
    }
}

/// Existing public domain batch plus exactly one private ledger completion.
pub(crate) struct CausalCommitBatch<'a> {
    pub(crate) domain: CommitBatch<'a>,
    pub(crate) completion: CommandCompletion<'a>,
    pub(crate) direct_projection: Option<SameTransactionProjectionBatch>,
}

impl<'a> CausalCommitBatch<'a> {
    pub(crate) fn new(domain: CommitBatch<'a>, completion: CommandCompletion<'a>) -> Self {
        Self::build(domain, completion, None)
    }

    pub(crate) fn with_direct_projection(
        domain: CommitBatch<'a>,
        completion: CommandCompletion<'a>,
        direct_projection: SameTransactionProjectionBatch,
    ) -> Self {
        Self::build(domain, completion, Some(direct_projection))
    }

    fn build(
        mut domain: CommitBatch<'a>,
        completion: CommandCompletion<'a>,
        direct_projection: Option<SameTransactionProjectionBatch>,
    ) -> Self {
        // The attempt's stable causation is authoritative at the final boundary:
        // handler metadata cannot accidentally (or deliberately) split the
        // event/outbox effects from their durable command identity. An
        // external fact is the producer's, not the command's: its causation
        // is its own id, so every relay of it is the same bytes.
        let causation_id = completion.attempt().causation_id().as_str();
        for stream in &mut domain.streams {
            stream.entity.overwrite_new_event_causation_id(causation_id);
        }
        for message in &mut domain.outbox_messages {
            let external_fact = message
                .domain_event_occurrence()
                .is_ok_and(|occurrence| occurrence.external_source().is_some());
            if external_fact {
                let id = message.id().to_owned();
                message.overwrite_causation_id(&id);
            } else {
                message.overwrite_causation_id(causation_id);
            }
        }
        Self {
            domain,
            completion,
            direct_projection,
        }
    }
}
