use super::{
    canonical_json, CoordinatorLimits, DeliveryError, FreshnessContext, OperationKey,
    OriginAdmission,
};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::sync::{Arc, OnceLock, Weak};

/// Authenticated live operation identity and initial replay requirements.
/// HTTP query documents can never construct this key.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct LiveKey {
    base: String,
    initial: String,
    fork: u64,
}
impl LiveKey {
    /// Construct only after fresh origin admission for this exact consumer.
    pub fn admitted(
        admission: &OriginAdmission,
        request: &serde_json::Value,
        freshness: Option<&FreshnessContext>,
        now: u64,
    ) -> Result<Self, DeliveryError> {
        admission.bind(request, now)?;
        if crate::gateway::graphql::operation_kind(
            request["query"].as_str().ok_or(DeliveryError::Ineligible)?,
            request["operationName"].as_str(),
        ) != Ok(crate::gateway::graphql::OperationKind::Subscription)
        {
            return Err(DeliveryError::Ineligible);
        }
        if let Some(freshness) = freshness {
            freshness.bind(&admission.identity)?;
        }
        let mut base = request.clone();
        if let Some(extensions) = base
            .get_mut("extensions")
            .and_then(serde_json::Value::as_object_mut)
        {
            if let Some(distributed) = extensions
                .get_mut("distributed")
                .and_then(serde_json::Value::as_object_mut)
            {
                distributed.remove("resume");
                distributed.remove("differences");
                if distributed.is_empty() {
                    extensions.remove("distributed");
                }
            }
        }
        let base = OperationKey::from_origin(&admission.identity, &base)?
            .as_str()
            .to_owned();
        let initial = canonical_json(&serde_json::json!([
            "live-join-v1",
            admission.key,
            admission.validator,
            freshness
        ]))?;
        Ok(Self {
            base,
            initial: format!("{:x}", Sha256::digest(initial)),
            fork: 0,
        })
    }
    /// Same exact operation/scope may hand off only after comparable cursor
    /// equality. Different resume requests are not automatically initial joins.
    pub fn same_operation(&self, other: &Self) -> bool {
        self.base == other.base
    }
    /// Independent replay generation while waiting for a safe handoff.
    pub fn fork(&self, nonce: u64) -> Self {
        Self {
            fork: nonce,
            ..self.clone()
        }
    }
    /// Exact initial request compatibility, ignoring runtime generation.
    pub fn same_initial(&self, other: &Self) -> bool {
        self.base == other.base && self.initial == other.initial
    }
}
/// Bounded per-coordinator and per-consumer live resources.
#[derive(Clone, Copy, Debug)]
pub struct LiveLimits {
    /// Maximum active upstream groups including independent replays.
    pub groups: usize,
    /// Maximum logical consumers sharing one group.
    pub consumers: usize,
    /// Maximum pending full frames for each consumer.
    pub queue_frames: usize,
    /// Maximum bytes in one full data/protocol frame.
    pub frame_bytes: usize,
    /// Maximum retained history frames for exact initial replay.
    pub history_frames: usize,
    /// Maximum upstream group lifetime; reconnect reauthenticates.
    pub lifetime_ms: u64,
}
impl Default for LiveLimits {
    fn default() -> Self {
        Self {
            groups: 256,
            consumers: 1024,
            queue_frames: 16,
            frame_bytes: 1024 * 1024,
            history_frames: 8,
            lifetime_ms: 3600000,
        }
    }
}
impl LiveLimits {
    /// Validate all bounds before mounting live coordination.
    pub fn validate(&self) -> Result<(), DeliveryError> {
        if self.groups == 0
            || self.groups > 4096
            || self.consumers == 0
            || self.consumers > 65536
            || self.queue_frames == 0
            || self.queue_frames > 1024
            || self.frame_bytes == 0
            || self.frame_bytes > 16 * 1024 * 1024
            || self.history_frames == 0
            || self.history_frames > self.queue_frames
            || self.lifetime_ms == 0
            || self.lifetime_ms > 3600000
        {
            Err(DeliveryError::InvalidContext)
        } else {
            Ok(())
        }
    }
}
impl TryFrom<LiveLimits> for CoordinatorLimits {
    type Error = DeliveryError;
    fn try_from(limits: LiveLimits) -> Result<Self, Self::Error> {
        limits.validate()?;
        Ok(Self {
            groups: limits.groups,
            consumers: limits.consumers,
            deadline_ms: limits.lifetime_ms,
        })
    }
}
/// Live refcounts/deadlines use the same coordinator as query flights.
pub type LiveRegistry = super::CoordinatorRegistry<LiveKey>;
/// One admitted live consumer's generation ticket.
pub type LiveTicket = super::CoordinatorTicket<LiveKey>;

/// Everything of a complete frame up to its number, and of a difference. The
/// number is all that differs between the consumers of a shared read, which
/// each count the frames they were sent themselves.
const COMPLETE: &str = r#"{"extensions":{"distributed":{"live":{"#;
const DIFFERENCE: &str = r#"{"extensions":{"distributed":{"difference":{"#;

/// `object` as text from after the member that `path` leads to: every other
/// member on the way, each after a comma, and the ends of what the path opens.
fn rest(object: &serde_json::Value, path: &[&str]) -> String {
    let [key, path @ ..] = path else {
        return String::new();
    };
    let mut text = rest(&object[*key], path);
    let members = object.as_object().into_iter().flatten();
    for (name, value) in members.filter(|(name, _)| name != key) {
        text += &format!(",{}:{value}", serde_json::json!(name));
    }
    text + "}"
}

/// Full origin frame, including every causal observation and checkpoint.
#[derive(Clone, Debug)]
pub struct LiveFrame {
    payload: serde_json::Value,
    bytes: usize,
    /// The payload from after its number, encoded once for all who are sent
    /// all of it. Nobody may be, so it is not held before.
    text: OnceLock<String>,
    /// The frame before it in the shared read, and what changed since then.
    since: Option<(Weak<LiveFrame>, String)>,
    cursor: Option<Vec<u8>>,
    identity: super::OriginIdentity,
    operation: String,
    evidence: Vec<super::Minimum>,
}
impl LiveFrame {
    /// Validate exact origin authority and any supplied floors before fan-out.
    pub fn from_origin(
        admission: &OriginAdmission,
        payload: serde_json::Value,
        freshness: Option<&FreshnessContext>,
        max_bytes: usize,
    ) -> Result<Self, DeliveryError> {
        let bytes = payload.to_string().len();
        if bytes > max_bytes {
            return Err(DeliveryError::Unavailable);
        }
        let evidence = super::snapshot::evidence(&payload, admission, false, true)
            .ok_or(DeliveryError::Ineligible)?;
        let protocol = &payload["extensions"]["distributed"];
        if !protocol["live"].is_object() {
            return Err(DeliveryError::Ineligible);
        }
        let cursors = &protocol["live"]["cursors"];
        let cursor = if protocol["live"]["mode"] == "resumable"
            && protocol["snapshot"]["indexesComparable"] == true
            && cursors.as_array().is_some_and(|cursors| {
                !cursors.is_empty()
                    && cursors.len() <= 256
                    && cursors.iter().all(|cursor| {
                        cursor["projection"]
                            .as_str()
                            .is_some_and(|value| !value.is_empty() && value.len() <= 1024)
                            && cursor["position"].as_str().is_some_and(|value| {
                                !value.is_empty()
                                    && value.bytes().all(|byte| byte.is_ascii_digit())
                                    && value.parse::<u64>().is_ok()
                            })
                            && cursor["token"]
                                .as_str()
                                .is_some_and(|value| !value.is_empty() && value.len() <= 1024)
                    })
            }) {
            Some(canonical_json(cursors)?)
        } else {
            None
        };
        let frame = Self {
            payload,
            bytes,
            text: OnceLock::new(),
            since: None,
            cursor,
            identity: admission.identity.clone(),
            operation: admission.operation.clone(),
            evidence,
        };
        if !frame.satisfies(admission, freshness) {
            return Err(DeliveryError::Ineligible);
        }
        Ok(frame)
    }
    /// What `frame` of an upstream that was asked for differences says changed,
    /// for [`Self::follows`]. `None` when it is complete.
    pub fn changes(frame: &serde_json::Value) -> Option<String> {
        let path = ["extensions", "distributed", "difference", "frame"];
        frame["extensions"]["distributed"]
            .get("difference")
            .map(|_| rest(frame, &path))
    }
    /// This frame is `last`, the one before it in the shared read, with
    /// `changes`.
    pub fn follows(mut self, last: &Arc<LiveFrame>, changes: String) -> Self {
        self.since = Some((Arc::downgrade(last), changes));
        self
    }
    /// Check each consumer's independent authority and retained minima.
    pub fn satisfies(
        &self,
        admission: &OriginAdmission,
        freshness: Option<&FreshnessContext>,
    ) -> bool {
        self.identity == admission.identity
            && self.operation == admission.operation
            && freshness.is_none_or(|context| {
                context.bind(&admission.identity).is_ok() && context.satisfied_by(&self.evidence)
            })
    }
    /// Full payload to serialize under each consumer's own transport ID. Its
    /// `live.frame`, if it has one, is the upstream's own count.
    pub fn payload(&self) -> &serde_json::Value {
        &self.payload
    }
    /// The length of the payload as text.
    pub fn bytes(&self) -> usize {
        self.bytes
    }
    /// The full payload as text for one consumer: as its `number`th frame when
    /// it counts them, which one that asked for differences does.
    pub fn complete(&self, number: Option<u64>) -> String {
        let path = ["extensions", "distributed", "live", "frame"];
        let text = self.text.get_or_init(|| rest(&self.payload, &path));
        match number {
            Some(number) => format!("{COMPLETE}\"frame\":{number}{text}"),
            None => {
                let members = text.strip_prefix(',').unwrap_or(text);
                format!("{COMPLETE}{members}")
            }
        }
    }
    /// What changed since `last`, the frame its consumer was sent before, as
    /// the text of its `number`th. `None` when that is not known: `last` is of
    /// another group, or the upstream sent this frame complete.
    pub fn difference(&self, last: &Arc<LiveFrame>, number: u64) -> Option<String> {
        let (before, changes) = self.since.as_ref()?;
        std::ptr::eq(before.as_ptr(), Arc::as_ptr(last))
            .then(|| format!("{DIFFERENCE}\"frame\":{number}{changes}"))
    }
    /// Suppress only fully identical data plus protocol, never data alone. Of
    /// the protocol, the upstream's own count and the order of the records say
    /// nothing: an upstream that is opened again starts both anew.
    pub fn same_frame(&self, other: &Self) -> bool {
        let says = |frame: &Self| {
            let mut payload = frame.payload.clone();
            if let Some(protocol) = payload.pointer_mut("/extensions/distributed") {
                if let Some(live) = protocol["live"].as_object_mut() {
                    live.remove("frame");
                }
                let records = protocol.pointer_mut("/snapshot/records");
                if let Some(records) = records.and_then(serde_json::Value::as_array_mut) {
                    records.sort_by_cached_key(ToString::to_string);
                }
            }
            payload
        };
        self.payload["data"] == other.payload["data"] && says(self) == says(other)
    }
    /// Independent replay can hand off only at an exact proven cursor vector.
    /// Adapters must also compare LiveKey::same_operation and preserve queued
    /// frames before moving the consumer to the target's future stream.
    pub fn same_cursor(&self, other: &Self) -> bool {
        self.cursor.is_some()
            && self.cursor == other.cursor
            && self.payload["data"] == other.payload["data"]
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// What a coordinator retains of a frame is its payload, which is what
    /// `bytes` is for: a Worker, which sends that, has a budget of those.
    #[test]
    fn a_frame_is_held_as_text_only_once_somebody_is_sent_all_of_it() {
        let identity = super::super::OriginIdentity {
            application: "app".into(),
            endpoint: "origin".into(),
            schema_hash: "schema".into(),
            protocol_hash: "protocol".into(),
            authorization_generation: "policy".into(),
            cache_scope: "alice".into(),
        };
        let admission = OriginAdmission {
            key: OperationKey::from_origin(&identity, &json!({"query":"{ rows }"})).unwrap(),
            identity,
            operation: "operation".into(),
            validator: "v1".into(),
            validated_at: 0,
            expires_at: 1,
            policy: super::super::SnapshotPolicy::Current,
        };
        let payload = json!({"data":{"rows":[]},"extensions":{"distributed":{
            "protocolVersion":1,"schemaHash":"schema","authorizationGeneration":"policy",
            "cacheScope":"alice","operation":"operation","live":{"mode":"snapshot"},
        }}});
        let length = payload.to_string().len();
        let shared = |limit| LiveFrame::from_origin(&admission, payload.clone(), None, limit);
        assert_eq!(shared(length - 1).unwrap_err(), DeliveryError::Unavailable);
        let last = Arc::new(shared(length).unwrap());
        assert_eq!(last.bytes(), length);
        let frame = shared(length).unwrap().follows(&last, "}}}".into());
        assert!(frame.same_frame(&last));
        assert!(frame.difference(&last, 2).is_some());
        assert!(frame.text.get().is_none());
        assert_eq!(frame.complete(None).len(), length);
        assert!(frame.text.get().is_some());
    }
}
