//! Command: `zitadel.scrape.v1` — reconcile from the Management API.
//!
//! Lists every user and user grant and publishes the profiles and grants that
//! are newer than, and differ from, their `auth_users` / `auth_user_grants`
//! row, in one commit with the command's receipt; the projections write
//! them. No aggregate. Requires
//! `ZITADEL_SERVICE_USER_TOKEN` + `ZITADEL_API_URL` / `OIDC_ISSUER` in env.

use std::future::Future;
use std::pin::Pin;
use std::time::SystemTime;

use axum::http::HeaderMap;
use distributed::command::{typed_command, PreparedCommand, Succeeded, TypedCommand};
use distributed::domain_event::ExternalEventSource;
use distributed::microsvc::{
    CausalCommandContext, CausalDispatchError, HandlerError, HttpCommandDispatch,
    PreparedCommandHandler, Service,
};
use distributed::read_model::ReadModelWorkspaceExt;
use distributed::table::{RowKey, RowValue};
use distributed::{ReadModelWritePlanStore, RelationalReadModelQueryStore};
use e2e_projections::{ZitadelUserGrant, ZitadelUserProfile};
use e2e_readmodels::{AuthUserGrants, AuthUsers};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use super::zitadel::scrape::{
    list_grants, list_mapped_users, ListedGrant, ZitadelScrapeConfig, API_URL_ENV, TOKEN_ENV,
};
use super::zitadel::{grant_source, listed_source, profile_source, MappedDelivery};
use super::zitadel::{ingestor_principal, ingestor_session, verify_authenticity, INGESTOR_ROLE};

pub const COMMAND: &str = "zitadel.scrape.v1";

#[derive(Debug, Deserialize, distributed::command::CommandInput)]
pub struct ZitadelScrapeInput {
    /// What asked for this scrape: `http`, `start` or `interval`.
    pub trigger: String,
}

#[derive(Debug, Serialize, distributed::command::CommandOutput)]
pub struct ZitadelScrapePayload {
    /// Users and user grants the Management API listed.
    pub listed: u32,
    /// Profiles and grants published: one per user or grant that changed.
    pub published: u32,
    /// Listed users and grants not published: unchanged, not newer than
    /// their row, or with no usable id or sequence.
    pub skipped: u32,
}

pub fn command() -> TypedCommand<ZitadelScrapeInput, Succeeded<ZitadelScrapePayload>> {
    typed_command(COMMAND).roles([INGESTOR_ROLE])
}

/// The `zitadel.scrape.v1` handler. It holds the read-model store because it
/// reads `auth_users` and `auth_user_grants` to tell which listed rows
/// changed.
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
            let read_failed = |error: String| HandlerError::Other(error.into());
            let (listed_users, users) = list_mapped_users(&cfg).await.map_err(read_failed)?;
            let (listed_grants, grants) = list_grants(&cfg, None).await.map_err(read_failed)?;
            reconcile(
                ctx,
                &read_models,
                listed_users + listed_grants,
                &users,
                &grants,
            )
            .await
        })
    }
}

/// One listed row to publish, and when Zitadel last changed it.
enum Changed {
    Profile(ExternalEventSource, SystemTime, ZitadelUserProfile),
    Grant(ExternalEventSource, SystemTime, ZitadelUserGrant),
}

/// Publish the `users` and `grants` (of `listed`) that differ from their row
/// and sit later in their stream than it.
///
/// Each goes on its own stream (the user's, the grant's) at the position of
/// the listed state (see [`profile_source`], [`grant_source`]), as the
/// variant its content and change date name ([`listed_source`]). A row equal
/// to the listed one was already published and projected. A row at or past
/// the listed position came from that state or a later one (the provider's
/// listing can lag the events it delivered), so the listing has nothing
/// newer to say: a change Zitadel makes without moving the sequence is not
/// published until the sequence next moves. Two scrapes of one unchanged
/// state before the first is projected publish the same fact, the same
/// bytes: while the first is still in the outbox the second enqueues the
/// same message, which changes nothing, and once both reach the bus the
/// projector takes the second as a duplicate. Two different states at one
/// position, both listed before either is projected, are two facts at one
/// version: the projection keeps the first.
///
/// A grant removed while no Action reached the ingestor is not listed any
/// more, and a missing row has no position: its `auth_user_grants` row stays
/// until a removal event arrives.
async fn reconcile<S>(
    ctx: &CausalCommandContext<'_, ()>,
    read_models: &S,
    listed: usize,
    users: &[MappedDelivery],
    grants: &[ListedGrant],
) -> Prepared
where
    S: ReadModelWritePlanStore + RelationalReadModelQueryStore,
{
    let load_failed = |error| HandlerError::Other(Box::new(error));
    let mut changed = Vec::new();
    for user in users {
        let key = RowKey::new([("user_id", RowValue::String(user.profile.user_id.clone()))]);
        let stored = read_models
            .workspace()
            .load::<AuthUsers>(key)
            .one()
            .await
            .map_err(load_failed)?;
        let stored = stored.as_ref().map(|stored| &stored.data);
        let newer = stored.is_none_or(|row| user.profile.source_position > row.source_position);
        if newer && user.profile.differs_from(stored) {
            let source = profile_source(&user.profile)
                .and_then(|source| listed_source(source, &user.profile, user.occurred_at))
                .map_err(HandlerError::Rejected)?;
            changed.push(Changed::Profile(
                source,
                user.occurred_at,
                user.profile.clone(),
            ));
        }
    }
    for ListedGrant { grant, occurred_at } in grants {
        let key = RowKey::new([("grant_id", RowValue::String(grant.grant_id.clone()))]);
        let stored = read_models
            .workspace()
            .load::<AuthUserGrants>(key)
            .one()
            .await
            .map_err(load_failed)?;
        let stored = stored.as_ref().map(|stored| &stored.data);
        let newer = stored.is_none_or(|row| grant.source_position > row.source_position);
        if newer && grant.differs_from(stored) {
            let source = grant_source(&grant.grant_id, grant.source_position)
                .and_then(|source| listed_source(source, grant, *occurred_at))
                .map_err(HandlerError::Rejected)?;
            changed.push(Changed::Grant(source, *occurred_at, grant.clone()));
        }
    }
    let payload = ZitadelScrapePayload {
        listed: listed as u32,
        published: changed.len() as u32,
        skipped: listed.saturating_sub(changed.len()) as u32,
    };
    let mut changed = changed.into_iter();
    let unit = match changed.next() {
        None => {
            return PreparedCommand::prepare(payload)
                .map_err(|error| HandlerError::Other(Box::new(error)))
        }
        Some(Changed::Profile(source, at, profile)) => ctx.publish_external(source, at, profile),
        Some(Changed::Grant(source, at, grant)) => ctx.publish_external(source, at, grant),
    };
    changed
        .fold(unit, |unit, changed| match changed {
            Changed::Profile(source, at, profile) => unit.publish_external(source, at, profile),
            Changed::Grant(source, at, grant) => unit.publish_external(source, at, grant),
        })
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

    /// When the listings below say Zitadel last changed a row.
    fn changed_at(sequence: i64) -> SystemTime {
        std::time::UNIX_EPOCH + std::time::Duration::from_secs(1_767_225_600 + sequence as u64)
    }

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
            ),
            occurred_at: changed_at(sequence),
        }
    }

    /// [`Scrape`] with the listing given, not fetched from Zitadel.
    struct Listed<S>(S, Vec<MappedDelivery>, Vec<ListedGrant>);

    impl<'a, S> PreparedCommandHandler<'a, (), ZitadelScrapeInput, Succeeded<ZitadelScrapePayload>>
        for Listed<S>
    where
        S: ReadModelWritePlanStore + RelationalReadModelQueryStore + Clone + Send + Sync + 'static,
    {
        type Future = Pin<Box<dyn Future<Output = Prepared> + Send + 'a>>;

        fn call(
            &self,
            ctx: &'a CausalCommandContext<'a, ()>,
            _input: ZitadelScrapeInput,
        ) -> Self::Future {
            let (read_models, users, grants) = (self.0.clone(), self.1.clone(), self.2.clone());
            Box::pin(async move {
                let listed = users.len() + grants.len() + 1;
                reconcile(ctx, &read_models, listed, &users, &grants).await
            })
        }
    }

    #[tokio::test]
    async fn a_scrape_publishes_only_the_profiles_that_differ_from_their_rows() {
        let repo = InMemoryRepository::new();
        let service_listing = |users: Vec<MappedDelivery>| {
            Service::new().named("identity").routes(
                Routes::for_stores(repo.clone(), repo.clone())
                    .typed_command(command())
                    .handle(Listed(repo.clone(), users, Vec::new())),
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

    #[tokio::test]
    async fn a_scrape_publishes_a_listed_grant_until_its_row_holds_it() {
        use e2e_projections::AUTH_USER_GRANTS;
        let repo = InMemoryRepository::new();
        let grant = |sequence: i64, roles: &[&str]| ListedGrant {
            grant: ZitadelUserGrant {
                grant_id: "grant-1".into(),
                user_id: "ada".into(),
                project_id: "project-1".into(),
                role_keys: roles.iter().map(|role| role.to_string()).collect(),
                status: "active".into(),
                source_position: 2 * sequence + 1,
            },
            occurred_at: changed_at(sequence),
        };
        let scrape_listing = |grants: Vec<ListedGrant>| {
            let service = Service::new().named("identity").routes(
                Routes::for_stores(repo.clone(), repo.clone())
                    .typed_command(command())
                    .handle(Listed(repo.clone(), Vec::new(), grants)),
            );
            async move { scrape(&service, "interval").await.unwrap() }
        };
        let project = || async {
            for message in repo.outbox_store().pending(usize::MAX).await.unwrap() {
                let occurrence = message.domain_event_occurrence().unwrap();
                let source = occurrence.external_source().unwrap();
                assert_eq!(
                    (source.stream.as_str(), source.key.as_str()),
                    ("grant-1", "user_grant")
                );
                let lowered = AUTH_USER_GRANTS
                    .server_executor()
                    .unwrap()
                    .plan(&occurrence)
                    .unwrap();
                let mut rows = ReadModelWritePlanBuilder::new();
                for (_, record) in lowered.records() {
                    rows.upsert(&AuthUserGrants::from_row(record.values().clone()).unwrap())
                        .unwrap();
                }
                repo.commit_write_plan(rows.into_write_plan().unwrap())
                    .await
                    .unwrap();
            }
        };

        let first = scrape_listing(vec![grant(1, &["user"])]).await;
        assert_eq!(first, json!({ "listed": 2, "published": 1, "skipped": 1 }));
        project().await;
        let unchanged = scrape_listing(vec![grant(1, &["user"])]).await;
        assert_eq!(unchanged["published"], 0);
        // Approved in Zitadel with no Action reaching the ingestor.
        let approved = scrape_listing(vec![grant(2, &["user", "approved"])]).await;
        assert_eq!(approved["published"], 1);
        assert_eq!(
            repo.outbox_store().pending(usize::MAX).await.unwrap().len(),
            2
        );
    }

    /// The identity routes with `users` listed by [`Listed`], over SQLite,
    /// projecting `auth_users`. No bus: what a scrape publishes stays in the
    /// outbox until [`relayed`] takes it.
    fn identity_service(
        stores: &distributed::microsvc::SqliteStores,
        users: Vec<MappedDelivery>,
    ) -> Service {
        use distributed::microsvc::ServiceStores;
        Service::new().named(crate::E2E_UI_APPLICATION).routes(
            Routes::for_stores(stores.events().clone(), stores.read_models().clone())
                .typed_command(command())
                .handle(Listed(stores.read_models().clone(), users, Vec::new()))
                .consume_projection(
                    crate::modules::projections::projections().projector(AUTH_USERS),
                ),
        )
    }

    async fn identity_stores() -> distributed::microsvc::SqliteStores {
        use distributed::microsvc::SqlStores;
        let stores = distributed::microsvc::SqliteStores::connect("sqlite::memory:")
            .await
            .unwrap();
        stores
            .bootstrap_read_models(e2e_readmodels::read_models().catalog())
            .await
            .unwrap();
        stores
    }

    /// Scrape `users` once, and take what it published out of the outbox, as
    /// a relay does once the bus accepted it.
    async fn scrape_and_relay(
        stores: &distributed::microsvc::SqliteStores,
        users: Vec<MappedDelivery>,
    ) -> Vec<distributed::bus::Message> {
        use distributed::microsvc::{HasOutboxStore, ServiceStores};
        use distributed::outbox_worker::{ClaimOutboxMessages, OutboxClaimRef};
        let result = scrape(&identity_service(stores, users), "interval")
            .await
            .unwrap();
        let outbox = stores.events().outbox_store();
        let claimed = outbox
            .claim(ClaimOutboxMessages::new(
                "test-relay",
                100,
                std::time::Duration::from_secs(60),
            ))
            .await
            .unwrap();
        assert_eq!(result["published"], claimed.len());
        let mut relayed = Vec::new();
        for message in claimed {
            outbox
                .complete(&OutboxClaimRef::from_message(&message).unwrap())
                .await
                .unwrap();
            relayed.push(message.into());
        }
        relayed
    }

    /// Deliver each of `messages` to the `auth_users` projector, each on a
    /// bus of its own (a bus that does not drop a repeated id), and assert
    /// that no projection stopped.
    async fn project(
        stores: &distributed::microsvc::SqliteStores,
        messages: Vec<distributed::bus::Message>,
    ) {
        use distributed::bus::Bus;
        for message in messages {
            let bus = distributed::bus::InMemoryBus::new();
            bus.publish_message(message).await.unwrap();
            identity_service(stores, Vec::new())
                .with_bus(bus)
                .run(distributed::bus::RunOptions::until_idle())
                .await
                .unwrap();
        }
        let stopped = identity_service(stores, Vec::new())
            .stopped_projections()
            .await
            .unwrap();
        assert!(stopped.is_empty(), "{stopped:?}");
    }

    async fn auth_user(stores: &distributed::microsvc::SqliteStores, subject: &str) -> AuthUsers {
        stores
            .read_models
            .workspace()
            .load::<AuthUsers>(RowKey::new([("user_id", RowValue::String(subject.into()))]))
            .one()
            .await
            .unwrap()
            .expect("the projection wrote the profile")
            .data
    }

    /// Two scrapes of one unchanged user before the first is projected
    /// publish one fact twice, byte for byte. On a bus that delivers both,
    /// the projector applies one, takes the other as a duplicate, and keeps
    /// projecting.
    #[tokio::test]
    async fn two_scrapes_of_an_unchanged_user_before_projection_are_one_fact() {
        let stores = identity_stores().await;
        let ada = vec![listed_user("ada", 3, "Ada")];

        let first = scrape_and_relay(&stores, ada.clone()).await;
        let second = scrape_and_relay(&stores, ada).await;
        assert_eq!(first.len(), 1, "no row yet");
        assert_eq!(second.len(), 1, "still no row");
        assert_eq!(first[0].id(), second[0].id());
        assert_eq!(first[0].payload, second[0].payload, "the same bytes");
        assert_eq!(first[0].causation_id(), second[0].causation_id());
        project(&stores, [first, second].concat()).await;
        assert_eq!(auth_user(&stores, "ada").await.display_name, "Ada");

        // Still projecting: the user's next state reaches the row.
        let renamed = scrape_and_relay(&stores, vec![listed_user("ada", 4, "Ada L.")]).await;
        project(&stores, renamed).await;
        assert_eq!(auth_user(&stores, "ada").await.display_name, "Ada L.");
    }

    /// Zitadel can change a user's state without moving its sequence, so two
    /// scrapes can list two states at one position. They are two facts at
    /// one version, not one id reused: the projection keeps the first and
    /// keeps projecting. The state shows once the sequence moves.
    #[tokio::test]
    async fn two_states_listed_at_one_sequence_do_not_stop_the_projection() {
        let stores = identity_stores().await;
        let active = listed_user("ada", 3, "Ada");
        let mut deactivated = active.clone();
        deactivated.profile.status = "deactivated".into();

        let first = scrape_and_relay(&stores, vec![active]).await;
        let second = scrape_and_relay(&stores, vec![deactivated]).await;
        assert_ne!(first[0].id(), second[0].id());
        project(&stores, [first, second].concat()).await;
        assert_eq!(auth_user(&stores, "ada").await.status, "active");

        let mut later = listed_user("ada", 4, "Ada");
        later.profile.status = "deactivated".into();
        let later = scrape_and_relay(&stores, vec![later]).await;
        project(&stores, later).await;
        assert_eq!(auth_user(&stores, "ada").await.status, "deactivated");
    }
}
