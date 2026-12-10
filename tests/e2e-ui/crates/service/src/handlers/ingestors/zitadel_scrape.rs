//! Command: `zitadel.scrape.v1` — reconcile from the Management API.
//!
//! Lists every user and publishes the profiles that are newer than, and
//! differ from, their `auth_users` row, in one commit with the command's
//! receipt; the
//! `auth_users` projection writes them. No aggregate. Requires
//! `ZITADEL_SERVICE_USER_TOKEN` + `ZITADEL_API_URL` / `OIDC_ISSUER` in env.

use std::future::Future;
use std::pin::Pin;

use axum::http::HeaderMap;
use distributed::command::{typed_command, PreparedCommand, Succeeded, TypedCommand};
use distributed::microsvc::{
    CausalCommandContext, CausalDispatchError, HandlerError, HttpCommandDispatch,
    PreparedCommandHandler, Service,
};
use distributed::read_model::ReadModelWorkspaceExt;
use distributed::table::{RowKey, RowValue};
use distributed::{ReadModelWritePlanStore, RelationalReadModelQueryStore};
use e2e_readmodels::AuthUsers;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use super::zitadel::scrape::{list_mapped_users, ZitadelScrapeConfig, API_URL_ENV, TOKEN_ENV};
use super::zitadel::{ingestor_principal, ingestor_session, verify_authenticity, INGESTOR_ROLE};
use super::zitadel::{profile_source, MappedDelivery};

pub const COMMAND: &str = "zitadel.scrape.v1";

#[derive(Debug, Deserialize, distributed::command::CommandInput)]
pub struct ZitadelScrapeInput {
    /// What asked for this scrape: `http`, `start` or `interval`.
    pub trigger: String,
}

#[derive(Debug, Serialize, distributed::command::CommandOutput)]
pub struct ZitadelScrapePayload {
    /// Users the Management API listed.
    pub listed: u32,
    /// Profiles published: one per user whose profile changed.
    pub published: u32,
    /// Listed users not published: unchanged, not newer than their row, or
    /// with no usable id or sequence.
    pub skipped: u32,
}

pub fn command() -> TypedCommand<ZitadelScrapeInput, Succeeded<ZitadelScrapePayload>> {
    typed_command(COMMAND).roles([INGESTOR_ROLE])
}

/// The `zitadel.scrape.v1` handler. It holds the read-model store because it
/// reads `auth_users` to tell which listed profiles changed.
pub struct Scrape<S>(pub S);

type Prepared = Result<PreparedCommand<Succeeded<ZitadelScrapePayload>>, HandlerError>;

impl<'a, S> PreparedCommandHandler<'a, (), ZitadelScrapeInput, Succeeded<ZitadelScrapePayload>>
    for Scrape<S>
where
    S: ReadModelWritePlanStore + RelationalReadModelQueryStore + Clone + Send + Sync + 'static,
{
    type Future = Pin<Box<dyn Future<Output = Prepared> + Send + 'a>>;

    fn call(
        &self,
        ctx: &'a CausalCommandContext<'a, ()>,
        _input: ZitadelScrapeInput,
    ) -> Self::Future {
        let read_models = self.0.clone();
        Box::pin(async move {
            let cfg = ZitadelScrapeConfig::from_env().ok_or_else(|| {
                HandlerError::Rejected(format!(
                    "scrape not configured: set {TOKEN_ENV} and {API_URL_ENV} (or OIDC_ISSUER)"
                ))
            })?;
            // Reading the provider is repeatable; a rerun of this attempt
            // lists again.
            let (listed, users) = list_mapped_users(&cfg)
                .await
                .map_err(|error| HandlerError::Other(error.into()))?;
            reconcile(ctx, &read_models, listed, &users).await
        })
    }
}

/// Publish the `users` (of `listed`) whose profile differs from their
/// `auth_users` row and sits later in the user's stream than it.
///
/// Each profile goes on the user's own stream at the position of the listed
/// state (see [`profile_source`]). A row equal to the listed profile was
/// already published and projected. A row at or past the listed position
/// came from that state or a later one (the provider's listing can lag the
/// events it delivered), so the listing has nothing newer to say. Two
/// scrapes of one unchanged state before the first is projected would both
/// publish at one position; the scrape loop runs one at a time, and the
/// interval is far longer than the projection's lag.
async fn reconcile<S>(
    ctx: &CausalCommandContext<'_, ()>,
    read_models: &S,
    listed: usize,
    users: &[MappedDelivery],
) -> Prepared
where
    S: ReadModelWritePlanStore + RelationalReadModelQueryStore,
{
    let mut changed = Vec::new();
    for user in users {
        let key = RowKey::new([("user_id", RowValue::String(user.profile.user_id.clone()))]);
        let stored = read_models
            .workspace()
            .load::<AuthUsers>(key)
            .one()
            .await
            .map_err(|error| HandlerError::Other(Box::new(error)))?;
        let stored = stored.as_ref().map(|stored| &stored.data);
        let newer = stored.is_none_or(|row| user.profile.source_position > row.source_position);
        if newer && user.profile.differs_from(stored) {
            let source = profile_source(&user.profile).map_err(HandlerError::Rejected)?;
            changed.push((source, user.profile.clone()));
        }
    }
    let payload = ZitadelScrapePayload {
        listed: listed as u32,
        published: changed.len() as u32,
        skipped: listed.saturating_sub(changed.len()) as u32,
    };
    let mut changed = changed.into_iter();
    let Some((source, first)) = changed.next() else {
        return PreparedCommand::prepare(payload)
            .map_err(|error| HandlerError::Other(Box::new(error)));
    };
    changed
        .fold(
            ctx.publish_external(source, first),
            |unit, (source, profile)| unit.publish_external(source, profile),
        )
        .commit()?
        .succeeded(payload)
}

/// Dispatch one scrape as the ingestor. Two scrapes are never the same
/// command (each reads the provider as it is then), so each takes a fresh id.
pub async fn scrape(service: &Service, trigger: &str) -> Result<Value, CausalDispatchError> {
    service
        .dispatch_causal(
            COMMAND,
            &uuid::Uuid::now_v7().to_string(),
            json!({ "trigger": trigger }),
            ingestor_session(),
            ingestor_principal(),
        )
        .await
}

/// HTTP edge of [`COMMAND`] (`Service::with_http_command`): the shared
/// secret, then a scrape as the ingestor with a fresh id, like [`scrape`].
/// The body is ignored and no request header reaches the command.
pub fn http_edge(
    headers: &HeaderMap,
    _body: Value,
) -> Result<HttpCommandDispatch, CausalDispatchError> {
    verify_authenticity(headers, false).map_err(CausalDispatchError::Handler)?;
    Ok(HttpCommandDispatch {
        command_id: uuid::Uuid::now_v7().to_string(),
        input: json!({ "trigger": "http" }),
        session: ingestor_session(),
        principal: ingestor_principal(),
    })
}

#[cfg(test)]
mod tests {
    use super::super::zitadel::{user_profile, HUMAN_UPDATED, PRODUCER};
    use super::*;
    use distributed::microsvc::Routes;
    use distributed::outbox_worker::OutboxStore;
    use distributed::read_model::ReadModelWritePlanBuilder;
    use distributed::read_model::RelationalReadModel;
    use distributed::InMemoryRepository;
    use e2e_projections::{ZitadelUserProfile, AUTH_USERS};

    /// `subject` listed with the state after its event at `sequence`.
    fn listed_user(subject: &str, sequence: i64, display_name: &str) -> MappedDelivery {
        MappedDelivery {
            message_name: HUMAN_UPDATED.into(),
            delivery_id: format!("zitadel-scrape:{subject}"),
            profile: user_profile(
                HUMAN_UPDATED,
                subject,
                2 * sequence + 1,
                "human".into(),
                format!("{subject}@example.com"),
                Some(display_name.into()),
                "approved".into(),
            ),
        }
    }

    /// [`Scrape`] with the listing given, not fetched from Zitadel.
    struct Listed(InMemoryRepository, Vec<MappedDelivery>);

    impl<'a> PreparedCommandHandler<'a, (), ZitadelScrapeInput, Succeeded<ZitadelScrapePayload>>
        for Listed
    {
        type Future = Pin<Box<dyn Future<Output = Prepared> + Send + 'a>>;

        fn call(
            &self,
            ctx: &'a CausalCommandContext<'a, ()>,
            _input: ZitadelScrapeInput,
        ) -> Self::Future {
            let (read_models, users) = (self.0.clone(), self.1.clone());
            Box::pin(async move { reconcile(ctx, &read_models, users.len() + 1, &users).await })
        }
    }

    #[tokio::test]
    async fn a_scrape_publishes_only_the_profiles_that_differ_from_their_rows() {
        let repo = InMemoryRepository::new();
        let service_listing = |users: Vec<MappedDelivery>| {
            Service::new().named("identity").routes(
                Routes::for_stores(repo.clone(), repo.clone())
                    .typed_command(command())
                    .handle(Listed(repo.clone(), users)),
            )
        };
        let published = || async {
            repo.outbox_store()
                .pending(usize::MAX)
                .await
                .unwrap()
                .iter()
                .map(|message| {
                    let occurrence = message.domain_event_occurrence().unwrap();
                    assert_eq!(message.id(), occurrence.id());
                    let source = occurrence.external_source().unwrap();
                    let profile = occurrence.decode_body::<ZitadelUserProfile>().unwrap();
                    // One stream per user, at the listed state's position.
                    assert_eq!(source.producer, PRODUCER);
                    assert_eq!(source.stream, profile.user_id);
                    assert_eq!(source.position as i64, profile.source_position);
                    (profile.user_id, profile.display_name)
                })
                .collect::<Vec<_>>()
        };
        // Run the `auth_users` projection over everything published, writing
        // each projected row as an upsert.
        let project = || async {
            for message in repo.outbox_store().pending(usize::MAX).await.unwrap() {
                let occurrence = message.domain_event_occurrence().unwrap();
                let lowered = AUTH_USERS
                    .server_executor()
                    .unwrap()
                    .plan(&occurrence)
                    .unwrap();
                let mut rows = ReadModelWritePlanBuilder::new();
                for (_, record) in lowered.records() {
                    rows.upsert(&AuthUsers::from_row(record.values().clone()).unwrap())
                        .unwrap();
                }
                repo.commit_write_plan(rows.into_write_plan().unwrap())
                    .await
                    .unwrap();
            }
        };
        let users = vec![
            listed_user("ada", 1, "Ada"),
            listed_user("grace", 1, "Grace"),
        ];

        // The listing also held one user with no usable id.
        let first = scrape(&service_listing(users.clone()), "start")
            .await
            .unwrap();
        assert_eq!(first, json!({ "listed": 3, "published": 2, "skipped": 1 }));
        assert_eq!(
            published().await,
            [
                ("ada".into(), "Ada".into()),
                ("grace".into(), "Grace".into())
            ]
        );
        project().await;

        let unchanged = scrape(&service_listing(users), "interval").await.unwrap();
        assert_eq!(
            unchanged,
            json!({ "listed": 3, "published": 0, "skipped": 3 })
        );
        assert_eq!(published().await.len(), 2);

        // A listing lagging the row says nothing newer, even if it differs.
        let lagging = scrape(
            &service_listing(vec![listed_user("grace", 0, "Grace (old)")]),
            "interval",
        )
        .await
        .unwrap();
        assert_eq!(
            lagging,
            json!({ "listed": 2, "published": 0, "skipped": 2 })
        );

        // One profile changed: that one alone is published.
        let changed = scrape(
            &service_listing(vec![
                listed_user("ada", 1, "Ada"),
                listed_user("grace", 2, "Grace H."),
            ]),
            "interval",
        )
        .await
        .unwrap();
        assert_eq!(
            changed,
            json!({ "listed": 3, "published": 1, "skipped": 2 })
        );
        assert_eq!(published().await[2], ("grace".into(), "Grace H.".into()));
    }
}
