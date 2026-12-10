//! Map Zitadel Action / fixture payloads → the provider event they name and
//! the user profile they carry.

use distributed::domain_event::ExternalEventSource;
use e2e_projections::ZitadelUserProfile;
use serde::{Deserialize, Serialize};
use serde_json::Value;

pub const HUMAN_CREATED: &str = "zitadel.user.human.created.v1";
pub const HUMAN_UPDATED: &str = "zitadel.user.human.updated.v1";
pub const HUMAN_DEACTIVATED: &str = "zitadel.user.human.deactivated.v1";
pub const HUMAN_REACTIVATED: &str = "zitadel.user.human.reactivated.v1";
pub const MACHINE_CREATED: &str = "zitadel.user.machine.created.v1";

/// Producer of every user-profile fact, from either path.
pub const PRODUCER: &str = "zitadel";
/// Key of the user-profile fact within a user's stream.
pub const PROFILE_KEY: &str = "user_profile";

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
    let position = u64::try_from(profile.source_position)
        .ok()
        .filter(|position| *position > 0)
        .ok_or_else(|| {
            format!(
                "profile of `{}` has no provider position ({})",
                profile.user_id, profile.source_position
            )
        })?;
    Ok(ExternalEventSource {
        producer: PRODUCER.into(),
        stream: profile.user_id.clone(),
        position,
        key: PROFILE_KEY.into(),
    })
}

/// Position of the Action event at user-aggregate `sequence`.
pub fn event_position(sequence: u64) -> Option<i64> {
    sequence.checked_mul(2).and_then(|p| i64::try_from(p).ok())
}

/// Position of the listed user state after user-aggregate `sequence`.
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
#[derive(Debug, Clone, Serialize, Deserialize, distributed::command::CommandInput)]
pub struct ZitadelIngressInput {
    pub delivery_id: Option<String>,
    pub event_type: Option<String>,
    /// The event's `sequence` on the user's own aggregate. `None` when the
    /// body names none, or the event is on another aggregate (a user grant,
    /// an org): that aggregate's sequence is not the user's.
    pub sequence: Option<u64>,
    pub provider_subject: Option<String>,
    pub user_kind: Option<String>,
    pub email: Option<String>,
    pub emails: Option<Vec<ZitadelIngressEmail>>,
    pub display_name: Option<String>,
    pub approval_status: Option<String>,
    pub grants: Option<Vec<String>>,
    pub roles: Option<Vec<String>>,
}

#[derive(Debug, Clone, Serialize, Deserialize, distributed::command::CommandInput)]
pub struct ZitadelIngressEmail {
    pub address: String,
    /// Absent means not primary.
    pub primary: Option<bool>,
    /// Absent means verified.
    pub verified: Option<bool>,
}

/// One provider delivery: which Zitadel event it is, and the user's profile
/// after it.
#[derive(Debug, Clone)]
pub struct MappedDelivery {
    pub message_name: String,
    pub delivery_id: String,
    /// The profile; its `source_position` is `0` when the delivery has no
    /// position on the user's stream, and [`profile_source`] refuses it.
    pub profile: ZitadelUserProfile,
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
    approval_status: String,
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
        approval_status,
        status: status.into(),
        source_position,
        updated_at: now_ms(),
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
    let list = |name: &str| serde_json::from_value(raw.get(name)?.clone()).ok();
    ZitadelIngressInput {
        delivery_id: text(&["delivery_id", "event_id", "id"]),
        event_type: text(&["event_type", "action_event", "type"]),
        sequence: sequence_of(raw),
        provider_subject: text(&["provider_subject", "user_id", "userId"]),
        user_kind: text(&["user_kind", "kind"]),
        email: text(&["email"]),
        emails: raw
            .get("emails")
            .and_then(|emails| serde_json::from_value(emails.clone()).ok()),
        display_name: text(&["display_name", "displayName"]),
        approval_status: text(&["approval_status"]),
        grants: list("grants"),
        roles: list("roles"),
    }
}

fn action_event_to_delivery(raw: &Value) -> ZitadelIngressInput {
    let aggregate_id = raw
        .get("aggregateID")
        .or_else(|| raw.get("aggregateId"))
        .and_then(|v| v.as_str())
        .map(|s| s.to_string());
    let event_type = raw
        .get("type")
        .or_else(|| raw.get("eventType"))
        .or_else(|| raw.get("event_type"))
        .and_then(|v| v.as_str())
        .map(|s| s.to_string());
    let aggregate_type = raw
        .get("aggregateType")
        .and_then(|v| v.as_str())
        .map(str::to_string);
    let sequence = sequence_of(raw).map(|s| s.to_string());
    let delivery_id = match (&aggregate_id, &event_type, &sequence) {
        (Some(a), Some(t), Some(s)) => Some(format!("zitadel-action:{t}:{a}:{s}")),
        (Some(a), Some(t), None) => Some(format!("zitadel-action:{t}:{a}")),
        // A sequence alone does not name an event.
        _ => None,
    };

    let event_payload = raw
        .get("event_payload")
        .or_else(|| raw.get("eventPayload"))
        .or_else(|| raw.get("payload"))
        .cloned()
        .unwrap_or(Value::Null);

    let email = event_payload
        .get("emailAddress")
        .or_else(|| event_payload.get("email"))
        .or_else(|| event_payload.pointer("/email/email"))
        .and_then(|v| v.as_str())
        .map(|s| s.to_string());
    let display_name = event_payload
        .get("displayName")
        .or_else(|| event_payload.get("display_name"))
        .and_then(|v| v.as_str())
        .map(|s| s.to_string());
    let user_name = event_payload
        .get("userName")
        .or_else(|| event_payload.get("user_name"))
        .and_then(|v| v.as_str())
        .map(|s| s.to_string());

    let grants = event_payload
        .get("roleKeys")
        .or_else(|| event_payload.get("role_keys"))
        .and_then(|v| v.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|x| x.as_str().map(|s| s.to_string()))
                .collect::<Vec<_>>()
        })
        .filter(|v| !v.is_empty());

    let subject = event_payload
        .get("userId")
        .or_else(|| event_payload.get("userID"))
        .or_else(|| event_payload.get("user_id"))
        .and_then(|v| v.as_str())
        .map(|s| s.to_string())
        .or(aggregate_id.clone());
    // The sequence orders the user's facts only on the user's own aggregate.
    let user_sequence = sequence_of(raw).filter(|_| {
        aggregate_type.as_deref() == Some("user")
            && aggregate_id.is_some()
            && subject == aggregate_id
    });

    let kind = if event_type
        .as_deref()
        .unwrap_or("")
        .to_ascii_lowercase()
        .contains("machine")
    {
        Some("machine".into())
    } else {
        Some("human".into())
    };

    ZitadelIngressInput {
        delivery_id,
        event_type,
        sequence: user_sequence,
        provider_subject: subject,
        user_kind: kind,
        email: email.or(user_name),
        emails: None,
        display_name,
        approval_status: None,
        grants,
        roles: None,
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

pub fn map_action_delivery(input: &ZitadelIngressInput) -> Option<MappedDelivery> {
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

    let approval_status = derive_approval(input, &user_kind);
    let profile = user_profile(
        message_name,
        subject,
        input.sequence.and_then(event_position).unwrap_or(0),
        user_kind,
        primary_email(input),
        input.display_name.clone(),
        approval_status,
    );

    Some(MappedDelivery {
        message_name: message_name.to_string(),
        delivery_id,
        profile,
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
    if t.contains("human") && (t.contains("added") || t.contains("created")) {
        return Some(HUMAN_CREATED);
    }
    if t.contains("created")
        || t.contains("create")
        || (t.ends_with(".added") && !t.contains("grant"))
    {
        return if kind_machine {
            Some(MACHINE_CREATED)
        } else {
            Some(HUMAN_CREATED)
        };
    }
    if t.contains("updated")
        || t.contains("update")
        || t.contains("changed")
        || t.contains("grant")
        || t.contains("role")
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

fn derive_approval(input: &ZitadelIngressInput, user_kind: &str) -> String {
    if user_kind == "machine" {
        return "approved".into();
    }
    if let Some(status) = input
        .approval_status
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        return status.to_ascii_lowercase();
    }
    let has_approved = input
        .grants
        .iter()
        .flatten()
        .chain(input.roles.iter().flatten())
        .any(|g| g.eq_ignore_ascii_case("approved"));
    if has_approved {
        "approved".into()
    } else {
        "pending".into()
    }
}

/// Milliseconds since the epoch: a sortable timestamp without chrono.
fn now_ms() -> String {
    use std::time::{SystemTime, UNIX_EPOCH};
    let d = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default();
    format!("{}", d.as_millis())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn maps_human_created_with_waitlist_pending() {
        let input = ZitadelIngressInput {
            delivery_id: Some("d1".into()),
            event_type: Some("user.human.created".into()),
            sequence: Some(1),
            provider_subject: Some("sub-1".into()),
            user_kind: Some("human".into()),
            email: Some("ada@example.com".into()),
            emails: None,
            display_name: Some("Ada".into()),
            approval_status: None,
            grants: None,
            roles: None,
        };
        let m = map_action_delivery(&input).expect("mapped");
        assert_eq!(m.message_name, HUMAN_CREATED);
        assert_eq!(m.delivery_id, "d1");
        assert_eq!(m.profile.approval_status, "pending");
        assert_eq!(m.profile.user_kind, "human");
        assert_eq!(m.profile.email, "ada@example.com");
        assert_eq!(m.profile.display_name, "Ada");
        assert_eq!(m.profile.status, "active");
    }

    #[test]
    fn maps_updated_with_approved_grant() {
        let input = ZitadelIngressInput {
            delivery_id: Some("d2".into()),
            event_type: Some("user.human.updated".into()),
            sequence: Some(2),
            provider_subject: Some("sub-1".into()),
            user_kind: None,
            email: Some("ada@example.com".into()),
            emails: None,
            display_name: Some("Ada".into()),
            approval_status: None,
            grants: Some(vec!["approved".into()]),
            roles: None,
        };
        let m = map_action_delivery(&input).unwrap();
        assert_eq!(m.message_name, HUMAN_UPDATED);
        assert_eq!(m.profile.approval_status, "approved");
    }

    #[test]
    fn unmapped_type_returns_none() {
        let input = ZitadelIngressInput {
            delivery_id: Some("d3".into()),
            event_type: Some("org.metadata.set".into()),
            sequence: None,
            provider_subject: Some("sub-1".into()),
            user_kind: None,
            email: None,
            emails: None,
            display_name: None,
            approval_status: None,
            grants: None,
            roles: None,
        };
        assert!(map_action_delivery(&input).is_none());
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
        let m = map_action_delivery(&d).expect("mapped");
        assert_eq!(m.message_name, HUMAN_CREATED);
        assert_eq!(m.profile.user_id, "user-99");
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
    fn an_event_on_another_aggregate_has_no_position_on_the_users_stream() {
        // A user grant is its own aggregate: its sequence is not the user's.
        let raw = json!({
            "aggregateID": "grant-1",
            "aggregateType": "usergrant",
            "sequence": 3,
            "type": "user.grant.added",
            "event_payload": { "userId": "user-99", "roleKeys": ["approved"] }
        });
        let m = map_action_delivery(&normalize_ingress_body(&raw)).expect("mapped");
        assert_eq!(m.profile.user_id, "user-99");
        assert_eq!(m.profile.source_position, 0);
        assert!(profile_source(&m.profile).is_err());
    }

    #[test]
    fn a_fixture_without_a_sequence_has_no_position() {
        let raw = json!({ "event_type": "user.human.created", "user_id": "u1", "sequence": "0" });
        let m = map_action_delivery(&normalize_ingress_body(&raw)).unwrap();
        assert!(profile_source(&m.profile).is_err());
        let raw = json!({ "event_type": "user.human.created", "user_id": "u1", "sequence": "5" });
        let m = map_action_delivery(&normalize_ingress_body(&raw)).unwrap();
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
            delivery_id: Some("d4".into()),
            event_type: Some("user.human.deactivated".into()),
            sequence: Some(4),
            provider_subject: Some("sub-1".into()),
            user_kind: None,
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
            approval_status: None,
            grants: None,
            roles: None,
        };
        let m = map_action_delivery(&input).unwrap();
        assert_eq!(m.message_name, HUMAN_DEACTIVATED);
        assert_eq!(m.profile.status, "deactivated");
        assert_eq!(m.profile.email, "ada@example.com");
        assert_eq!(m.profile.display_name, "ada@example.com");

        let reactivated = map_action_delivery(&ZitadelIngressInput {
            event_type: Some("user.human.reactivated".into()),
            emails: None,
            ..input
        })
        .unwrap();
        assert_eq!(reactivated.profile.status, "active");
        assert_eq!(reactivated.profile.display_name, "sub-1");
    }
}
