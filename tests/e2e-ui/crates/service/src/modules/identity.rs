//! Identity module: Zitadel ingress/scrape commands + the auth_users and
//! auth_user_grants projections.
//!
//! No aggregate: the commands publish user profiles and user grants as
//! external facts, which commit with their ledger receipts; the `AUTH_USERS`
//! and `AUTH_USER_GRANTS` projections write them.

use distributed::microsvc::{Routes, ServiceStores, StoreDependencies};
use distributed::projection::LocalProjectionMounts;
use e2e_projections::{AUTH_USERS, AUTH_USER_GRANTS};

use crate::handlers::ingestors::{zitadel, zitadel_scrape};

/// Mount the Zitadel ingress and scrape commands and the auth_users and
/// auth_user_grants projections.
pub fn routes<St: ServiceStores>(
    stores: &St,
    projections: &LocalProjectionMounts,
) -> Routes<StoreDependencies<St>> {
    let scrape = zitadel_scrape::Scrape(stores.read_models().clone());
    Routes::for_stores(stores.events().clone(), stores.read_models().clone())
        .typed_command(zitadel::command())
        .handle(zitadel::handle)
        .typed_command(zitadel_scrape::command())
        .handle(scrape)
        .consume_projection(projections.projector(AUTH_USERS))
        .consume_projection(projections.projector(AUTH_USER_GRANTS))
}

#[cfg(test)]
mod tests {
    use distributed::bus::{InMemoryBus, RunOptions};
    use distributed::microsvc::{SqlStores, SqliteStores};
    use distributed::read_model::ReadModelWorkspaceExt;
    use distributed::table::{RowKey, RowValue};
    use e2e_readmodels::{approval_status, AuthUserGrants, AuthUsers};
    use serde_json::json;

    use crate::handlers::ingestors::zitadel::{
        ingestor_principal, ingestor_session, ingress_command_id, normalize_ingress_body, COMMAND,
    };
    use crate::modules::compose::build_service;

    #[tokio::test]
    async fn an_ingested_profile_reaches_auth_users_through_the_projection() {
        let stores = SqliteStores::connect("sqlite::memory:").await.unwrap();
        stores
            .bootstrap_read_models(e2e_readmodels::read_models().catalog())
            .await
            .unwrap();
        let bus = InMemoryBus::new();
        let service = || build_service(&stores).with_bus(bus.clone());

        let ingest = |body: serde_json::Value| {
            let service = service();
            async move {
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
                    .unwrap();
                service.run(RunOptions::until_idle()).await.unwrap();
            }
        };
        let row = || async {
            stores
                .read_models
                .workspace()
                .load::<AuthUsers>(RowKey::new([("user_id", RowValue::String("sub-1".into()))]))
                .one()
                .await
                .unwrap()
                .expect("the projection wrote the profile")
                .data
        };

        ingest(json!({
            "event_id": "evt-2",
            "event_type": "user.human.deactivated",
            "sequence": 2,
            "user_id": "sub-1",
            "email": "ada@example.com",
        }))
        .await;
        let deactivated = row().await;
        assert_eq!(deactivated.email, "ada@example.com");
        assert_eq!(deactivated.display_name, "ada@example.com");
        assert_eq!(deactivated.status, "deactivated");
        assert_eq!(deactivated.source_position, 4);

        // The user's earlier event arrives late: the newer row stands.
        ingest(json!({
            "event_id": "evt-1",
            "event_type": "user.human.created",
            "sequence": 1,
            "user_id": "sub-1",
            "email": "ada@example.com",
            "display_name": "Ada",
        }))
        .await;
        assert_eq!(row().await, deactivated);
    }

    #[tokio::test]
    async fn approval_follows_the_users_grants_and_a_removed_grant_stays_removed() {
        let stores = SqliteStores::connect("sqlite::memory:").await.unwrap();
        stores
            .bootstrap_read_models(e2e_readmodels::read_models().catalog())
            .await
            .unwrap();
        let bus = InMemoryBus::new();
        let service = || build_service(&stores).with_bus(bus.clone());
        let ingest = |sequence: u64, event_type: &str, payload: serde_json::Value| {
            let service = service();
            let input = normalize_ingress_body(&json!({
                "aggregateID": "grant-1",
                "aggregateType": "usergrant",
                "sequence": sequence,
                "type": event_type,
                "event_payload": payload,
            }));
            async move {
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
                service.run(RunOptions::until_idle()).await.unwrap();
            }
        };
        let grants = || async {
            stores
                .read_models
                .workspace()
                .load::<AuthUserGrants>(RowKey::new([(
                    "grant_id",
                    RowValue::String("grant-1".into()),
                )]))
                .one()
                .await
                .unwrap()
                .map(|row| row.data)
                .into_iter()
                .collect::<Vec<_>>()
        };
        let added = json!({
            "userId": "sub-1",
            "projectId": "project-1",
            "grantId": "grant-1",
            "roleKeys": ["user", "approved"],
        });

        ingest(1, "user.grant.added", added.clone()).await;
        let granted = grants().await;
        assert_eq!(granted[0].user_id, "sub-1");
        assert_eq!(granted[0].role_keys, ["user", "approved"]);
        assert_eq!(approval_status("human", &granted), "approved");

        ingest(3, "user.grant.removed", json!({ "userId": "sub-1" })).await;
        assert!(grants().await.is_empty());
        assert_eq!(approval_status("human", &grants().await), "pending");

        // An older event on the grant, arriving after the removal, does not
        // bring the row back.
        ingest(2, "user.grant.added", added).await;
        assert!(grants().await.is_empty());
    }
}
