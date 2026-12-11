//! Command: `zitadel.ingress.v1` — map one provider delivery and publish the
//! fact it carries. No aggregate: a user profile or user grant is an external
//! fact, committed with the command's ledger receipt and projected into
//! `auth_users` / `auth_user_grants`.

use axum::http::HeaderMap;
use distributed::command::{typed_command, PreparedCommand, Succeeded, TypedCommand};
use distributed::command_dispatch::deterministic_command_id;
use distributed::domain_event::DomainEvent;
use distributed::microsvc::{
    CausalCommandContext, CausalDispatchError, HandlerError, HttpCommandDispatch,
};
use e2e_projections::{ZitadelUserGrant, ZitadelUserGrantRemoved};
use serde::Serialize;
use serde_json::Value;

use super::auth::{ingestor_principal, ingestor_session, verify_authenticity, INGESTOR_ROLE};
use super::map::{
    grant_source, ingress_fact, looks_like_action_event, normalize_ingress_body, profile_source,
    provider_time, IngressFact, ZitadelIngressInput,
};

/// Command name, and the path of its HTTP edge (POST `/{COMMAND}`).
pub const COMMAND: &str = "zitadel.ingress.v1";

#[derive(Debug, Serialize, distributed::command::CommandOutput)]
pub struct ZitadelIngressPayload {
    /// The provider event a profile came from, or the grant fact published;
    /// `None` when nothing was published.
    pub published: Option<String>,
    /// Why nothing was published.
    pub skipped: Option<String>,
    pub event_type: Option<String>,
    pub event_id: Option<String>,
    pub provider_subject: Option<String>,
    pub user_kind: Option<String>,
}

pub fn command() -> TypedCommand<ZitadelIngressInput, Succeeded<ZitadelIngressPayload>> {
    typed_command(COMMAND).roles([INGESTOR_ROLE])
}

type Prepared = Result<PreparedCommand<Succeeded<ZitadelIngressPayload>>, HandlerError>;

/// Publish the fact one delivery carries, on its Zitadel aggregate's stream
/// at the event's position. A delivery with no sequence has no place in its
/// stream, and is refused rather than given an invented one. A redelivery is
/// this command again and replays its receipt.
///
/// An event that changed only part of a row (an email, a state, a grant's
/// roles) publishes nothing: the next scrape publishes the row as Zitadel
/// lists it then.
pub async fn handle(ctx: &CausalCommandContext<'_, ()>, input: ZitadelIngressInput) -> Prepared {
    let mut payload = ZitadelIngressPayload {
        published: None,
        skipped: None,
        event_type: input.event_type.clone(),
        event_id: input.delivery_id.clone(),
        provider_subject: input.provider_subject.clone(),
        user_kind: None,
    };
    let refused = |reason: String| {
        HandlerError::Rejected(format!(
            "{reason}: a Zitadel delivery needs the `sequence` of its event on its own aggregate"
        ))
    };
    let occurred_at = provider_time(input.created_at.as_deref());
    let skip = match ingress_fact(&input) {
        None => "unmapped_event_type",
        Some(IngressFact::Partial) => "partial_event",
        Some(IngressFact::Profile(mapped)) => {
            let source = profile_source(&mapped.profile).map_err(refused)?;
            payload.published = Some(mapped.message_name);
            payload.event_id = Some(mapped.delivery_id);
            payload.provider_subject = Some(mapped.profile.user_id.clone());
            payload.user_kind = Some(mapped.profile.user_kind.clone());
            return ctx
                .publish_external(source, mapped.occurred_at, mapped.profile)
                .commit()?
                .succeeded(payload);
        }
        Some(IngressFact::Grant(grant)) => {
            let source = grant_source(&grant.grant_id, grant.source_position).map_err(refused)?;
            payload.published = Some(ZitadelUserGrant::DESCRIPTOR.name.to_string());
            return ctx
                .publish_external(source, occurred_at, grant)
                .commit()?
                .succeeded(payload);
        }
        Some(IngressFact::GrantRemoved(removed)) => {
            let source =
                grant_source(&removed.grant_id, removed.source_position).map_err(refused)?;
            payload.published = Some(ZitadelUserGrantRemoved::DESCRIPTOR.name.to_string());
            return ctx
                .publish_external(source, occurred_at, removed)
                .commit()?
                .succeeded(payload);
        }
    };
    payload.skipped = Some(skip.into());
    PreparedCommand::prepare(payload).map_err(|error| HandlerError::Other(Box::new(error)))
}

/// The ledger command id of one delivery. Zitadel delivers an event again
/// with the same aggregate, event type and sequence (a fixture, with the same
/// `delivery_id`), so a redelivery is the same command and replays its
/// receipt. A body that names no delivery is identified by its content.
pub fn ingress_command_id(input: &ZitadelIngressInput) -> String {
    match input.delivery_id.as_deref().map(str::trim) {
        Some(delivery_id) if !delivery_id.is_empty() => {
            deterministic_command_id(&[COMMAND, "delivery", delivery_id])
        }
        _ => deterministic_command_id(&[
            COMMAND,
            "content",
            &serde_json::to_string(input).unwrap_or_default(),
        ]),
    }
}

/// HTTP edge of [`COMMAND`] (`Service::with_http_command`): authenticate the
/// caller, then dispatch the delivery as the ingestor. No request header
/// reaches the command.
pub fn http_edge(
    headers: &HeaderMap,
    body: Value,
) -> Result<HttpCommandDispatch, CausalDispatchError> {
    verify_authenticity(headers, looks_like_action_event(&body))
        .map_err(CausalDispatchError::Handler)?;
    if body.is_null() {
        return Err(CausalDispatchError::BadRequest(
            "ingress body is empty".into(),
        ));
    }
    let input = normalize_ingress_body(&body);
    let command_id = ingress_command_id(&input);
    let input = serde_json::to_value(input)
        .map_err(|error| CausalDispatchError::Internal(error.to_string()))?;
    Ok(HttpCommandDispatch {
        command_id,
        input,
        session: ingestor_session(),
        principal: ingestor_principal(),
    })
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::super::auth::tests::IngestorEnv;
    use super::super::auth::SECRET_HEADER;
    use super::*;
    use distributed::microsvc::{self, Routes, Service};
    use distributed::outbox_worker::OutboxStore;
    use distributed::InMemoryRepository;
    use e2e_projections::ZitadelUserProfile;
    use serde_json::json;

    async fn dispatch(service: &Service, body: Value) -> Value {
        let input = normalize_ingress_body(&body);
        service
            .dispatch_causal(
                COMMAND,
                &ingress_command_id(&input),
                serde_json::to_value(&input).unwrap(),
                ingestor_session(),
                ingestor_principal(),
            )
            .await
            .unwrap()
    }

    fn action(
        aggregate_type: &str,
        aggregate_id: &str,
        sequence: u64,
        event_type: &str,
        payload: Value,
    ) -> Value {
        json!({
            "aggregateID": aggregate_id,
            "aggregateType": aggregate_type,
            "sequence": sequence,
            "type": event_type,
            "event_payload": payload,
        })
    }

    #[tokio::test]
    async fn a_partial_event_publishes_nothing() {
        let repo = InMemoryRepository::new();
        let service = Service::new().named("identity").routes(
            Routes::for_stores(repo.clone(), repo.clone())
                .typed_command(command())
                .handle(handle),
        );
        // `email.changed` has no display name, and `grant.changed` no
        // project: neither is its row, so neither overwrites one.
        for (aggregate_type, aggregate_id, event_type, payload) in [
            (
                "user",
                "user-99",
                "user.human.email.changed",
                json!({ "email": "new@example.com" }),
            ),
            ("user", "user-99", "user.deactivated", json!({})),
            (
                "usergrant",
                "grant-1",
                "user.grant.changed",
                json!({ "userId": "user-99", "roleKeys": ["approved"] }),
            ),
            ("usergrant", "grant-1", "user.grant.deactivated", json!({})),
        ] {
            let skipped = dispatch(
                &service,
                action(aggregate_type, aggregate_id, 8, event_type, payload),
            )
            .await;
            assert_eq!(skipped["skipped"], "partial_event", "{event_type}");
        }
        assert!(repo
            .outbox_store()
            .pending(usize::MAX)
            .await
            .unwrap()
            .is_empty());
    }

    #[tokio::test]
    async fn grant_events_publish_grants_on_the_grants_stream() {
        use e2e_projections::{ZitadelUserGrant, ZitadelUserGrantRemoved};
        let repo = InMemoryRepository::new();
        let service = Service::new().named("identity").routes(
            Routes::for_stores(repo.clone(), repo.clone())
                .typed_command(command())
                .handle(handle),
        );
        let added = dispatch(
            &service,
            action(
                "usergrant",
                "grant-1",
                1,
                "user.grant.added",
                json!({ "userId": "user-99", "projectId": "p-1", "grantId": "grant-1", "roleKeys": ["user"] }),
            ),
        )
        .await;
        assert_eq!(added["published"], "zitadel.user_grant");
        dispatch(
            &service,
            action(
                "usergrant",
                "grant-1",
                3,
                "user.grant.removed",
                json!({ "userId": "user-99" }),
            ),
        )
        .await;

        let grants: Vec<ZitadelUserGrant> =
            published(&repo, ZitadelUserGrant::DESCRIPTOR.name.as_ref()).await;
        assert_eq!(
            grants
                .iter()
                .map(|grant| (grant.source_position, grant.role_keys.clone()))
                .collect::<Vec<_>>(),
            [(2, vec!["user".to_string()])]
        );
        let removed: Vec<ZitadelUserGrantRemoved> =
            published(&repo, ZitadelUserGrantRemoved::DESCRIPTOR.name.as_ref()).await;
        assert_eq!(removed[0].source_position, 6);
        assert!(published_profiles(&repo).await.is_empty());
    }

    /// The `zitadel.user_profile` facts in the outbox.
    async fn published_profiles(repo: &InMemoryRepository) -> Vec<ZitadelUserProfile> {
        published(repo, ZitadelUserProfile::DESCRIPTOR.name.as_ref()).await
    }

    /// The facts named `name` in the outbox, in publication order.
    async fn published<T: serde::de::DeserializeOwned>(
        repo: &InMemoryRepository,
        name: &str,
    ) -> Vec<T> {
        repo.outbox_store()
            .pending(usize::MAX)
            .await
            .unwrap()
            .iter()
            .filter_map(|message| message.domain_event_occurrence().ok())
            .filter(|occurrence| occurrence.descriptor().name == name)
            .map(|occurrence| occurrence.decode_body().unwrap())
            .collect()
    }

    async fn post(base: &str, secret: &str, body: &Value) -> (u16, Value) {
        let response = reqwest::Client::new()
            .post(format!("{base}/{COMMAND}"))
            .header(SECRET_HEADER, secret)
            // A caller-chosen identity never reaches the command.
            .header("x-user-id", "attacker")
            .json(body)
            .send()
            .await
            .unwrap();
        (response.status().as_u16(), response.json().await.unwrap())
    }

    #[tokio::test]
    async fn a_redelivered_webhook_publishes_one_profile() {
        let _env = IngestorEnv::set(Some("s3cret"), false);
        let repo = InMemoryRepository::new();
        let service = Service::new()
            .named("identity")
            .routes(
                Routes::for_stores(repo.clone(), repo.clone())
                    .typed_command(command())
                    .handle(handle),
            )
            .with_http_command(COMMAND, http_edge);
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let app = microsvc::router(Arc::new(service));
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        let delivery = json!({
            "event_id": "evt-1",
            "event_type": "user.human.created",
            "sequence": 1,
            "user_id": "sub-1",
            "email": "ada@example.com",
            "display_name": "Ada",
        });

        // A caller without the secret runs no command.
        let (status, refused) = post(&base, "wrong", &delivery).await;
        assert_eq!(status, 401, "{refused}");
        assert!(published_profiles(&repo).await.is_empty());

        let (status, first) = post(&base, "s3cret", &delivery).await;
        assert_eq!(status, 200, "{first}");
        assert_eq!(first["payload"]["published"], super::super::HUMAN_CREATED);
        assert_eq!(first["payload"]["event_id"], "evt-1");
        let profiles = published_profiles(&repo).await;
        assert_eq!(profiles.len(), 1);
        assert_eq!(profiles[0].user_id, "sub-1");
        assert_eq!(profiles[0].display_name, "Ada");
        assert_eq!(profiles[0].status, "active");

        // The provider delivers the event again: the stored receipt answers.
        let (_, again) = post(&base, "s3cret", &delivery).await;
        assert_eq!(again, first);
        assert_eq!(published_profiles(&repo).await.len(), 1);

        // One delivery id for another event is refused, not published.
        let other = json!({
            "event_id": "evt-1",
            "event_type": "user.human.created",
            "sequence": 1,
            "user_id": "sub-2",
        });
        let (status, reused) = post(&base, "s3cret", &other).await;
        assert_eq!(status, 409, "{reused}");
        assert_eq!(published_profiles(&repo).await.len(), 1);

        // A delivery with no place in the user's stream is refused.
        let unordered = json!({
            "event_id": "evt-2",
            "event_type": "user.human.updated",
            "user_id": "sub-1",
        });
        let (status, refused) = post(&base, "s3cret", &unordered).await;
        assert!((400..500).contains(&status), "{status} {refused}");
        assert_eq!(published_profiles(&repo).await.len(), 1);
    }

    #[tokio::test]
    async fn a_users_events_share_one_stream_ordered_by_sequence() {
        let _env = IngestorEnv::set(Some("s3cret"), false);
        let repo = InMemoryRepository::new();
        let service = Service::new().named("identity").routes(
            Routes::for_stores(repo.clone(), repo.clone())
                .typed_command(command())
                .handle(handle),
        );
        for (event_id, event_type, sequence) in [
            ("evt-1", "user.human.created", 1),
            ("evt-3", "user.human.updated", 3),
        ] {
            let input = normalize_ingress_body(&json!({
                "event_id": event_id,
                "event_type": event_type,
                "sequence": sequence,
                "user_id": "sub-1",
            }));
            service
                .dispatch_causal(
                    COMMAND,
                    &ingress_command_id(&input),
                    serde_json::to_value(&input).unwrap(),
                    ingestor_session(),
                    ingestor_principal(),
                )
                .await
                .unwrap();
        }
        let sources = repo
            .outbox_store()
            .pending(usize::MAX)
            .await
            .unwrap()
            .iter()
            .map(|message| {
                let source = message
                    .domain_event_occurrence()
                    .unwrap()
                    .external_source()
                    .cloned()
                    .unwrap();
                (source.producer, source.stream, source.position, source.key)
            })
            .collect::<Vec<_>>();
        let on_stream = |position| {
            (
                super::super::map::PRODUCER.to_string(),
                "sub-1".to_string(),
                position,
                super::super::map::PROFILE_KEY.to_string(),
            )
        };
        assert_eq!(sources, [on_stream(2), on_stream(6)]);
    }
}
