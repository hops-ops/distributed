//! Map Zitadel Action / fixture payloads → the facts they carry: a user's
//! whole profile, a user grant, a grant's removal, or only a change to read.

use distributed::domain_event::ExternalEventSource;
use e2e_projections::{ZitadelUserGrant, ZitadelUserGrantRemoved, ZitadelUserProfile};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use serde_json::Value;

pub const HUMAN_CREATED: &str = "zitadel.user.human.created.v1";
pub const HUMAN_UPDATED: &str = "zitadel.user.human.updated.v1";
pub const HUMAN_DEACTIVATED: &str = "zitadel.user.human.deactivated.v1";
pub const HUMAN_REACTIVATED: &str = "zitadel.user.human.reactivated.v1";
pub const MACHINE_CREATED: &str = "zitadel.user.machine.created.v1";

/// Producer of every Zitadel fact, from either path.
pub const PRODUCER: &str = "zitadel";
/// Key of the user-profile fact within a user's stream.
pub const PROFILE_KEY: &str = "user_profile";
/// Key of the grant facts within a grant's stream.
pub const GRANT_KEY: &str = "user_grant";

/// The one stream a user's profile facts share, at `profile.source_position`.
///
/// A Zitadel user is one event-store aggregate, and every event on it takes
/// the next `sequence` of that aggregate (`eventstore.events2` keys events by
/// `(instance_id, aggregate_type, aggregate_id, sequence)`). Both paths read
/// that sequence: an Action event carries it, and a listed user carries the
/// sequence of the last event its projection reduced (`details.sequence`).
/// They observe different things at one sequence (the event, and the state
/// after it), so they take distinct positions on one scale: an event at
/// sequence `s` is `2s`, the listed state after it `2s + 1`. The state after
/// `s` then orders after event `s` and before event `s + 1`, and two paths
/// never publish two different facts at one position.
pub fn profile_source(profile: &ZitadelUserProfile) -> Result<ExternalEventSource, String> {
    source(&profile.user_id, profile.source_position, PROFILE_KEY)
}

/// The grant's own stream: a user grant is its own Zitadel aggregate
/// (`usergrant`, id the grant id) with its own sequence, on the same `2s` /
/// `2s + 1` scale as a user's.
pub fn grant_source(grant_id: &str, source_position: i64) -> Result<ExternalEventSource, String> {
    source(grant_id, source_position, GRANT_KEY)
}

fn source(stream: &str, source_position: i64, key: &str) -> Result<ExternalEventSource, String> {
    let position = u64::try_from(source_position)
        .ok()
        .filter(|position| *position > 0)
        .ok_or_else(|| format!("`{stream}` has no provider position ({source_position})"))?;
    Ok(ExternalEventSource {
        producer: PRODUCER.into(),
        stream: stream.to_string(),
        position,
        key: key.into(),
        variant: None,
    })
}

/// `source` for a fact a listing showed: one variant per content.
///
/// A listed position is the state after the last event Zitadel's projection
/// reduced, and some reducers change a user's state without moving its
/// sequence. One position can then list different content, so a listed
/// fact's identity also names its content and time: two listings of one
/// state are the same fact (the same bytes, a duplicate), and two different
/// states at one position are two facts at one version, of which a
/// projection keeps the first.
pub fn listed_source(
    mut source: ExternalEventSource,
    fact: &impl Serialize,
    occurred_at: SystemTime,
) -> Result<ExternalEventSource, String> {
    let body = serde_json::to_string(fact).map_err(|error| error.to_string())?;
    let millis = occurred_at
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis()
        .to_string();
    source.variant = Some(fingerprint(&[&body, &millis]));
    Ok(source)
}

/// FNV-1a 64 of `parts`: stable, and enough to tell one user's states apart.
pub(super) fn fingerprint(parts: &[&str]) -> String {
    let mut hash: u64 = 0xcbf29ce484222325;
    for part in parts {
        for byte in part.as_bytes() {
            hash ^= u64::from(*byte);
            hash = hash.wrapping_mul(0x100000001b3);
        }
        hash ^= 0xff;
        hash = hash.wrapping_mul(0x100000001b3);
    }
    format!("{hash:016x}")
}

/// When Zitadel says a fact happened: an Action event's `created_at`, a
/// listed row's change date (RFC 3339). A fact without one (a fixture body)
/// is dated the Unix epoch, never the host's clock, so every delivery of
/// one fact is the same bytes.
pub fn provider_time(text: Option<&str>) -> SystemTime {
    text.and_then(parse_rfc3339).unwrap_or(UNIX_EPOCH)
}

/// `YYYY-MM-DDTHH:MM:SS[.fraction](Z|±HH:MM)`, or `None`.
fn parse_rfc3339(text: &str) -> Option<SystemTime> {
    let text = text.trim();
    let (date, time) = text.split_once(['T', 't', ' '])?;
    let mut date = date.splitn(3, '-').map(|part| part.parse::<i64>().ok());
    let (year, month, day) = (date.next()??, date.next()??, date.next()??);
    if !(1..=12).contains(&month) || !(1..=31).contains(&day) {
        return None;
    }
    let (time, offset) = if let Some(time) = time.strip_suffix(['Z', 'z']) {
        (time, 0)
    } else {
        let at = time.rfind(['+', '-'])?;
        let (time, zone) = time.split_at(at);
        let sign = if zone.starts_with('-') { -1 } else { 1 };
        let (hours, minutes) = zone[1..].split_once(':')?;
        (
            time,
            sign * (hours.parse::<i64>().ok()? * 3600 + minutes.parse::<i64>().ok()? * 60),
        )
    };
    let (clock, fraction) = time.split_once('.').unwrap_or((time, ""));
    let mut clock = clock.splitn(3, ':').map(|part| part.parse::<i64>().ok());
    let (hour, minute, second) = (clock.next()??, clock.next()??, clock.next()??);
    if hour > 23 || minute > 59 || second > 60 {
        return None;
    }
    let nanos = if fraction.is_empty() {
        0
    } else if fraction.len() <= 9 && fraction.bytes().all(|b| b.is_ascii_digit()) {
        fraction.parse::<u32>().ok()? * 10u32.pow(9 - fraction.len() as u32)
    } else {
        return None;
    };
    // Days since 1970-01-01 of a proleptic Gregorian date.
    let y = if month <= 2 { year - 1 } else { year };
    let era = y.div_euclid(400);
    let year_of_era = y - era * 400;
    let day_of_year = (153 * ((month + 9) % 12) + 2) / 5 + day - 1;
    let day_of_era = year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year;
    let days = era * 146_097 + day_of_era - 719_468;
    let seconds = days * 86_400 + hour * 3600 + minute * 60 + second - offset;
    Some(UNIX_EPOCH + Duration::new(u64::try_from(seconds).ok()?, nanos))
}

/// Position of the Action event at aggregate `sequence`.
pub fn event_position(sequence: u64) -> Option<i64> {
    sequence.checked_mul(2).and_then(|p| i64::try_from(p).ok())
}

/// Position of the listed state after aggregate `sequence`.
pub fn listed_position(sequence: u64) -> Option<i64> {
    sequence
        .checked_mul(2)
        .and_then(|p| p.checked_add(1))
        .and_then(|p| i64::try_from(p).ok())
}

/// Input of `zitadel.ingress.v1`: one provider delivery, normalized by the
/// HTTP edge from a Zitadel Action event or a local fixture body.
///
/// It holds nothing that differs between two deliveries of one event, so a
/// redelivery is the same command.
#[derive(Debug, Clone, Default, Serialize, Deserialize, distributed::command::CommandInput)]
pub struct ZitadelIngressInput {
    pub delivery_id: Option<String>,
    pub event_type: Option<String>,
    /// The Action event's aggregate: `user`, `usergrant`, … `None` for a
    /// fixture body, which states a user's whole profile.
    pub aggregate_type: Option<String>,
    pub aggregate_id: Option<String>,
    /// The event's `sequence` on its own aggregate (a fixture: the user's).
    pub sequence: Option<u64>,
    /// When Zitadel recorded the event (an Action event's `created_at`; a
    /// fixture may send one): the fact's `occurred_at`, see [`provider_time`].
    pub created_at: Option<String>,
    pub provider_subject: Option<String>,
    pub user_kind: Option<String>,
    pub email: Option<String>,
    pub emails: Option<Vec<ZitadelIngressEmail>>,
    pub display_name: Option<String>,
    /// A grant event's project.
    pub project_id: Option<String>,
    /// A grant event's role keys.
    pub role_keys: Option<Vec<String>>,
}

#[derive(Debug, Clone, Serialize, Deserialize, distributed::command::CommandInput)]
pub struct ZitadelIngressEmail {
    pub address: String,
    /// Absent means not primary.
    pub primary: Option<bool>,
    /// Absent means verified.
    pub verified: Option<bool>,
}

/// One user's whole profile, and the Zitadel event it came from.
#[derive(Debug, Clone)]
pub struct MappedDelivery {
    pub message_name: String,
    pub delivery_id: String,
    /// The profile; its `source_position` is `0` when the delivery has no
    /// position on the user's stream, and [`profile_source`] refuses it.
    pub profile: ZitadelUserProfile,
    /// When Zitadel says the profile became this ([`provider_time`]).
    pub occurred_at: SystemTime,
}

/// What one delivery carries. A fact is published only when the delivery
/// holds the whole row.
#[derive(Debug, Clone)]
pub enum IngressFact {
    /// A user's whole profile: a fixture body, or a Zitadel user-added event.
    Profile(MappedDelivery),
    /// A grant's whole row: `user.grant.added`.
    Grant(ZitadelUserGrant),
    /// `user.grant.removed` / `user.grant.cascade.removed`.
    GrantRemoved(ZitadelUserGrantRemoved),
    /// Any other event on a user or grant (an email, a state, a grant's
    /// roles): it changed part of the row, and does not hold the rest.
    Partial,
}

/// The profile a provider event leaves a user with. A deactivation leaves
/// them `deactivated`, every other event `active`; an empty display name
/// falls back to the email, then the subject.
pub fn user_profile(
    message_name: &str,
    user_id: &str,
    source_position: i64,
    user_kind: String,
    email: String,
    display_name: Option<String>,
) -> ZitadelUserProfile {
    let display_name = display_name
        .filter(|name| !name.trim().is_empty())
        .unwrap_or_else(|| {
            if email.is_empty() {
                user_id.to_string()
            } else {
                email.clone()
            }
        });
    let status = if message_name == HUMAN_DEACTIVATED {
        "deactivated"
    } else {
        "active"
    };
    ZitadelUserProfile {
        user_id: user_id.to_string(),
        email,
        display_name,
        user_kind,
        status: status.into(),
        source_position,
    }
}

pub fn looks_like_action_event(raw: &Value) -> bool {
    raw.get("aggregateID").is_some()
        || raw.get("aggregateId").is_some()
        || (raw.get("aggregateType").is_some() && raw.get("sequence").is_some())
}

/// Normalize a webhook body into the command input. A fixture body may name
/// a field by any of the spellings listed here.
pub fn normalize_ingress_body(raw: &Value) -> ZitadelIngressInput {
    if looks_like_action_event(raw) {
        return action_event_to_delivery(raw);
    }
    let text = |names: &[&str]| {
        names
            .iter()
            .find_map(|name| raw.get(name)?.as_str())
            .map(str::to_string)
    };
    ZitadelIngressInput {
        delivery_id: text(&["delivery_id", "event_id", "id"]),
        event_type: text(&["event_type", "action_event", "type"]),
        sequence: sequence_of(raw),
        created_at: text(&["created_at", "createdAt"]),
        provider_subject: text(&["provider_subject", "user_id", "userId"]),
        user_kind: text(&["user_kind", "kind"]),
        email: text(&["email"]),
        emails: raw
            .get("emails")
            .and_then(|emails| serde_json::from_value(emails.clone()).ok()),
        display_name: text(&["display_name", "displayName"]),
        ..ZitadelIngressInput::default()
    }
}

fn action_event_to_delivery(raw: &Value) -> ZitadelIngressInput {
    let text = |value: &Value, names: &[&str]| {
        names
            .iter()
            .find_map(|name| value.get(name)?.as_str())
            .map(str::to_string)
    };
    let aggregate_id = text(raw, &["aggregateID", "aggregateId"]);
    let event_type = text(raw, &["type", "eventType", "event_type"]);
    let aggregate_type = text(raw, &["aggregateType"]);
    let sequence = sequence_of(raw);
    let delivery_id = match (&aggregate_id, &event_type, sequence) {
        (Some(a), Some(t), Some(s)) => Some(format!("zitadel-action:{t}:{a}:{s}")),
        (Some(a), Some(t), None) => Some(format!("zitadel-action:{t}:{a}")),
        // A sequence alone does not name an event.
        _ => None,
    };

    let payload = raw
        .get("event_payload")
        .or_else(|| raw.get("eventPayload"))
        .or_else(|| raw.get("payload"))
        .cloned()
        .unwrap_or(Value::Null);
    let machine = event_type
        .as_deref()
        .is_some_and(|t| t.to_ascii_lowercase().contains("machine"));
    let user_name = text(&payload, &["userName", "user_name"]);
    let role_keys = payload
        .get("roleKeys")
        .or_else(|| payload.get("role_keys"))
        .and_then(|keys| serde_json::from_value(keys.clone()).ok());
    // A user event is about its aggregate; a grant event names its user.
    let subject = text(&payload, &["userId", "userID", "user_id"]).or_else(|| {
        (aggregate_type.as_deref() == Some("user"))
            .then(|| aggregate_id.clone())
            .flatten()
    });

    ZitadelIngressInput {
        delivery_id,
        event_type,
        aggregate_type,
        aggregate_id,
        sequence,
        created_at: text(raw, &["created_at", "createdAt", "creationDate"]),
        provider_subject: subject,
        user_kind: Some(if machine { "machine" } else { "human" }.into()),
        email: text(&payload, &["emailAddress", "email"])
            .or_else(|| {
                payload
                    .pointer("/email/email")
                    .and_then(Value::as_str)
                    .map(str::to_string)
            })
            .or(user_name),
        emails: None,
        display_name: text(&payload, &["displayName", "display_name"])
            .or_else(|| machine.then(|| text(&payload, &["name"])).flatten()),
        project_id: text(&payload, &["projectId", "projectID", "project_id"]),
        role_keys,
    }
}

/// A body's `sequence`: a JSON number, or a decimal string (gRPC-gateway
/// renders `uint64` as a string). Zero is no sequence: Zitadel's first event
/// on an aggregate is sequence one.
fn sequence_of(raw: &Value) -> Option<u64> {
    match raw.get("sequence")? {
        Value::Number(n) => n.as_u64(),
        Value::String(s) => s.trim().parse().ok(),
        _ => None,
    }
    .filter(|sequence| *sequence > 0)
}

/// What `input` carries, or `None` when it is about nothing this ingestor
/// keeps (an org, a project, an unknown event).
pub fn ingress_fact(input: &ZitadelIngressInput) -> Option<IngressFact> {
    let event_type = input
        .event_type
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())?
        .to_ascii_lowercase();
    let aggregate_id = input
        .aggregate_id
        .as_deref()
        .map(str::trim)
        .filter(|id| !id.is_empty());
    let position = input.sequence.and_then(event_position).unwrap_or(0);
    match input.aggregate_type.as_deref() {
        // A fixture states the user's whole profile.
        None => map_profile(input).map(IngressFact::Profile),
        Some("user") => {
            aggregate_id?;
            // Only a user's creation carries every column of the row.
            let created = [".added", ".selfregistered", ".registered"]
                .iter()
                .any(|suffix| event_type.ends_with(suffix));
            if created {
                map_profile(input).map(IngressFact::Profile)
            } else {
                Some(IngressFact::Partial)
            }
        }
        Some("usergrant") => {
            let grant_id = aggregate_id?.to_string();
            if event_type.ends_with("grant.added") {
                Some(IngressFact::Grant(ZitadelUserGrant {
                    grant_id,
                    user_id: input.provider_subject.clone()?,
                    project_id: input.project_id.clone().unwrap_or_default(),
                    role_keys: input.role_keys.clone().unwrap_or_default(),
                    status: "active".into(),
                    source_position: position,
                }))
            } else if event_type.ends_with(".removed") {
                Some(IngressFact::GrantRemoved(ZitadelUserGrantRemoved {
                    grant_id,
                    source_position: position,
                }))
            } else {
                Some(IngressFact::Partial)
            }
        }
        Some(_) => None,
    }
}

/// The whole profile a fixture body or a user-added event states.
fn map_profile(input: &ZitadelIngressInput) -> Option<MappedDelivery> {
    let subject = input
        .provider_subject
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())?;
    let event_type = input
        .event_type
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())?;

    let message_name = resolve_message_name(event_type, input.user_kind.as_deref())?;
    let user_kind = if message_name == MACHINE_CREATED {
        "machine".to_string()
    } else {
        match input.user_kind.as_deref().map(str::to_ascii_lowercase) {
            Some(k) if k == "machine" || k == "service" => "machine".into(),
            _ => "human".into(),
        }
    };

    let delivery_id = input
        .delivery_id
        .clone()
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| format!("zitadel:{message_name}:{subject}"));

    let profile = user_profile(
        message_name,
        subject,
        input.sequence.and_then(event_position).unwrap_or(0),
        user_kind,
        primary_email(input),
        input.display_name.clone(),
    );

    Some(MappedDelivery {
        message_name: message_name.to_string(),
        delivery_id,
        profile,
        occurred_at: provider_time(input.created_at.as_deref()),
    })
}

fn resolve_message_name(event_type: &str, user_kind: Option<&str>) -> Option<&'static str> {
    let t = event_type.to_ascii_lowercase().replace('_', ".");
    match t.as_str() {
        HUMAN_CREATED | "zitadel.user.human.created" => return Some(HUMAN_CREATED),
        HUMAN_UPDATED | "zitadel.user.human.updated" => return Some(HUMAN_UPDATED),
        HUMAN_DEACTIVATED | "zitadel.user.human.deactivated" => return Some(HUMAN_DEACTIVATED),
        HUMAN_REACTIVATED | "zitadel.user.human.reactivated" => return Some(HUMAN_REACTIVATED),
        MACHINE_CREATED | "zitadel.user.machine.created" => return Some(MACHINE_CREATED),
        _ => {}
    }

    let kind_machine = matches!(
        user_kind.map(str::to_ascii_lowercase).as_deref(),
        Some("machine") | Some("service")
    );

    if t.contains("machine") && (t.contains("created") || t.ends_with(".added")) {
        return Some(MACHINE_CREATED);
    }
    if t.contains("deactivat") || t.contains(".locked") || t.ends_with(".locked") {
        return Some(HUMAN_DEACTIVATED);
    }
    if t.contains("reactivat") || t.contains(".unlocked") || t.ends_with(".unlocked") {
        return Some(HUMAN_REACTIVATED);
    }
    if t.contains("human")
        && (t.contains("added") || t.contains("created") || t.contains("registered"))
    {
        return Some(HUMAN_CREATED);
    }
    if t.contains("created") || t.contains("create") || t.ends_with(".added") {
        return if kind_machine {
            Some(MACHINE_CREATED)
        } else {
            Some(HUMAN_CREATED)
        };
    }
    if t.contains("updated")
        || t.contains("update")
        || t.contains("changed")
        || t.contains("profile")
        || t.contains("email")
    {
        return Some(HUMAN_UPDATED);
    }
    None
}

/// The delivery's primary email (the first listed when none is marked), or
/// its single `email`; empty when it has none.
fn primary_email(input: &ZitadelIngressInput) -> String {
    let listed = input.emails.iter().flatten();
    if let Some(email) = listed
        .clone()
        .find(|email| email.primary == Some(true))
        .or_else(|| listed.clone().next())
    {
        return email.address.clone();
    }
    input
        .email
        .clone()
        .filter(|email| !email.trim().is_empty())
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn fixture(event_type: &str, sequence: u64) -> ZitadelIngressInput {
        ZitadelIngressInput {
            delivery_id: Some("d1".into()),
            event_type: Some(event_type.into()),
            sequence: Some(sequence),
            provider_subject: Some("sub-1".into()),
            user_kind: Some("human".into()),
            email: Some("ada@example.com".into()),
            display_name: Some("Ada".into()),
            ..ZitadelIngressInput::default()
        }
    }

    fn profile(input: &ZitadelIngressInput) -> MappedDelivery {
        match ingress_fact(input) {
            Some(IngressFact::Profile(mapped)) => mapped,
            other => panic!("expected a whole profile, got {other:?}"),
        }
    }

    #[test]
    fn a_fixture_states_the_whole_profile() {
        let m = profile(&fixture("user.human.created", 1));
        assert_eq!(m.message_name, HUMAN_CREATED);
        assert_eq!(m.delivery_id, "d1");
        assert_eq!(m.profile.user_kind, "human");
        assert_eq!(m.profile.email, "ada@example.com");
        assert_eq!(m.profile.display_name, "Ada");
        assert_eq!(m.profile.status, "active");
        assert_eq!(m.profile.source_position, 2);
    }

    #[test]
    fn a_provider_time_is_its_rfc3339_instant_or_the_epoch() {
        let at = |text| {
            provider_time(Some(text))
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_millis()
        };
        assert_eq!(at("2026-01-01T00:00:00Z"), 1_767_225_600_000);
        assert_eq!(at("2026-01-01T01:00:00.5+01:00"), 1_767_225_600_500);
        assert_eq!(at("2025-12-31T19:00:00.123456789-05:00"), 1_767_225_600_123);
        assert_eq!(at("2024-02-29T12:00:00Z"), 1_709_208_000_000);
        for unusable in ["", "t1", "2026-13-01T00:00:00Z", "2026-01-01T00:00:00"] {
            assert_eq!(provider_time(Some(unusable)), UNIX_EPOCH, "{unusable}");
        }
        assert_eq!(provider_time(None), UNIX_EPOCH);
    }

    #[test]
    fn an_action_event_is_dated_by_its_created_at() {
        let raw = json!({
            "aggregateID": "user-99",
            "aggregateType": "user",
            "sequence": 7,
            "type": "user.human.added",
            "created_at": "2026-01-01T00:00:00Z",
            "event_payload": { "userName": "ada@example.com" }
        });
        let m = profile(&normalize_ingress_body(&raw));
        assert_eq!(
            m.occurred_at,
            UNIX_EPOCH + Duration::from_secs(1_767_225_600)
        );
        // A fixture without a time is dated the epoch, not the host's clock.
        assert_eq!(
            profile(&fixture("user.human.created", 1)).occurred_at,
            UNIX_EPOCH
        );
    }

    #[test]
    fn a_listed_fact_is_named_by_its_content_and_time_not_its_stream() {
        let ada = user_profile(HUMAN_UPDATED, "ada", 7, "human".into(), "a@x".into(), None);
        let deactivated = ZitadelUserProfile {
            status: "deactivated".into(),
            ..ada.clone()
        };
        let at = UNIX_EPOCH + Duration::from_secs(1_767_225_600);
        let listed = |profile: &ZitadelUserProfile, at| {
            listed_source(profile_source(profile).unwrap(), profile, at).unwrap()
        };
        assert_eq!(listed(&ada, at), listed(&ada, at), "a repeat is one fact");
        let other = listed(&deactivated, at);
        assert_ne!(other.variant, listed(&ada, at).variant);
        assert_ne!(listed(&ada, UNIX_EPOCH).variant, listed(&ada, at).variant);
        // The same stream and position: one version, two facts.
        assert_eq!(
            (other.stream.as_str(), other.key.as_str(), other.position),
            ("ada", PROFILE_KEY, 7)
        );
    }

    #[test]
    fn unmapped_type_returns_none() {
        assert!(ingress_fact(&fixture("org.metadata.set", 1)).is_none());
        let org = json!({
            "aggregateID": "org-1",
            "aggregateType": "org",
            "sequence": 3,
            "type": "org.added",
        });
        assert!(ingress_fact(&normalize_ingress_body(&org)).is_none());
    }

    #[test]
    fn maps_native_action_event_human_added() {
        let raw = json!({
            "aggregateID": "user-99",
            "aggregateType": "user",
            "sequence": 7,
            "type": "user.human.added",
            "event_payload": {
                "userName": "ada@example.com",
                "emailAddress": "ada@example.com",
                "displayName": "Ada"
            }
        });
        let d = normalize_ingress_body(&raw);
        assert_eq!(d.provider_subject.as_deref(), Some("user-99"));
        let m = profile(&d);
        assert_eq!(m.message_name, HUMAN_CREATED);
        assert_eq!(m.profile.user_id, "user-99");
        assert_eq!(m.profile.display_name, "Ada");
        assert_eq!(m.profile.source_position, 14, "event at sequence 7");
        let source = profile_source(&m.profile).unwrap();
        assert_eq!(
            (
                source.producer.as_str(),
                source.stream.as_str(),
                source.position,
                source.key.as_str()
            ),
            (PRODUCER, "user-99", 14, PROFILE_KEY)
        );
    }

    #[test]
    fn a_partial_user_event_is_not_a_profile() {
        // `email.changed` carries no display name: it is not the whole row.
        for event_type in [
            "user.human.email.changed",
            "user.human.profile.changed",
            "user.deactivated",
            "user.locked",
        ] {
            let raw = json!({
                "aggregateID": "user-99",
                "aggregateType": "user",
                "sequence": 9,
                "type": event_type,
                "event_payload": { "email": "new@example.com" }
            });
            let fact = ingress_fact(&normalize_ingress_body(&raw));
            assert!(
                matches!(fact, Some(IngressFact::Partial)),
                "{event_type}: {fact:?}"
            );
        }
    }

    #[test]
    fn grant_events_are_facts_on_the_grants_own_stream() {
        let event = |event_type: &str, sequence: u64, payload: Value| {
            ingress_fact(&normalize_ingress_body(&json!({
                "aggregateID": "grant-1",
                "aggregateType": "usergrant",
                "sequence": sequence,
                "type": event_type,
                "event_payload": payload,
            })))
        };
        let Some(IngressFact::Grant(added)) = event(
            "user.grant.added",
            1,
            json!({ "userId": "user-99", "projectId": "p-1", "grantId": "grant-1", "roleKeys": ["user", "approved"] }),
        ) else {
            panic!("a grant's creation is its whole row");
        };
        assert_eq!(
            added,
            ZitadelUserGrant {
                grant_id: "grant-1".into(),
                user_id: "user-99".into(),
                project_id: "p-1".into(),
                role_keys: vec!["user".into(), "approved".into()],
                status: "active".into(),
                source_position: 2,
            }
        );
        let source = grant_source(&added.grant_id, added.source_position).unwrap();
        assert_eq!(
            (source.stream.as_str(), source.position, source.key.as_str()),
            ("grant-1", 2, GRANT_KEY)
        );

        for removal in ["user.grant.removed", "user.grant.cascade.removed"] {
            let Some(IngressFact::GrantRemoved(removed)) = event(removal, 4, Value::Null) else {
                panic!("{removal} removes the grant");
            };
            assert_eq!(
                (removed.grant_id.as_str(), removed.source_position),
                ("grant-1", 8)
            );
        }

        // A change carries part of the row.
        for partial in [
            event(
                "user.grant.changed",
                2,
                json!({ "userId": "user-99", "roleKeys": ["approved"] }),
            ),
            event("user.grant.cascade.changed", 3, json!({ "roleKeys": [] })),
            event("user.grant.deactivated", 3, Value::Null),
            event("user.grant.reactivated", 3, Value::Null),
        ] {
            assert!(matches!(partial, Some(IngressFact::Partial)), "{partial:?}");
        }
    }

    #[test]
    fn a_fixture_without_a_sequence_has_no_position() {
        let raw = json!({ "event_type": "user.human.created", "user_id": "u1", "sequence": "0" });
        let m = profile(&normalize_ingress_body(&raw));
        assert!(profile_source(&m.profile).is_err());
        let raw = json!({ "event_type": "user.human.created", "user_id": "u1", "sequence": "5" });
        let m = profile(&normalize_ingress_body(&raw));
        assert_eq!(profile_source(&m.profile).unwrap().position, 10);
    }

    #[test]
    fn the_state_after_an_event_orders_between_it_and_the_next() {
        assert_eq!(event_position(7), Some(14));
        assert_eq!(listed_position(7), Some(15));
        assert_eq!(event_position(8), Some(16));
        assert_eq!(event_position(u64::MAX), None);
        assert_eq!(listed_position(u64::MAX / 2), None, "past i64");
    }

    #[test]
    fn a_deactivation_leaves_the_user_deactivated_and_names_fall_back() {
        let input = ZitadelIngressInput {
            email: None,
            emails: Some(vec![
                ZitadelIngressEmail {
                    address: "old@example.com".into(),
                    primary: None,
                    verified: None,
                },
                ZitadelIngressEmail {
                    address: "ada@example.com".into(),
                    primary: Some(true),
                    verified: None,
                },
            ]),
            display_name: Some(" ".into()),
            ..fixture("user.human.deactivated", 4)
        };
        let m = profile(&input);
        assert_eq!(m.message_name, HUMAN_DEACTIVATED);
        assert_eq!(m.profile.status, "deactivated");
        assert_eq!(m.profile.email, "ada@example.com");
        assert_eq!(m.profile.display_name, "ada@example.com");

        let reactivated = profile(&ZitadelIngressInput {
            event_type: Some("user.human.reactivated".into()),
            emails: None,
            ..input
        });
        assert_eq!(reactivated.profile.status, "active");
        assert_eq!(reactivated.profile.display_name, "sub-1");
    }
}
