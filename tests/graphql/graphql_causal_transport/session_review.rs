//! What the second review of the command queue (#666) asked of the precondition that a
//! request may carry (`extensions.distributed.cacheScope`).

use super::*;

/// What the handler finds in its session, which is what a command of a tenant goes by.
async fn for_organization(
    context: &CausalCommandContext<'_, TransportAggregate>,
    input: TransportCommandInput,
) -> Result<PreparedCommand<Succeeded<TransportCommandOutput>>, HandlerError> {
    let organization = context.session().get("x-org-id").unwrap_or("none");
    Ok(
        PreparedCommand::<Succeeded<TransportCommandOutput>>::prepare(TransportCommandOutput {
            id: format!("{} in {organization}", input.id),
        })
        .expect("the fixture output is JSON-serializable"),
    )
}

fn token_in(keys: &TestKeys, organization: &str) -> String {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("system clock")
        .as_secs();
    let claims = json!({
        "iss": ISSUER, "aud": AUDIENCE, "sub": "subject-a", "iat": now - 1, "nbf": now - 1,
        "exp": now + 3600, "roles": ["writer"], "org_id": organization
    });
    let mut header = Header::new(Algorithm::RS256);
    header.kid = Some(keys.kid.clone());
    encode(&header, &claims, &keys.encoding).expect("sign test access token")
}

/// The same user may be signed in for another organization by now. `org_id` is in every
/// session (`map_claims_to_session`), and a handler may go by it, but the scope has it
/// only if a read policy or a preset names it, or `principal_tenant_claims` does.
#[tokio::test]
#[ignore = "G6 of the second review of #666: the scope has no claim that only a command reads"]
async fn a_command_that_was_prepared_in_another_organization_is_refused() {
    let routes: Routes<AggregateRepository<InMemoryRepository, TransportAggregate>> = Routes::new()
        .with_repo(AggregateRepository::new(InMemoryRepository::new()))
        .typed_command(
            typed_command::<TransportCommandInput, Succeeded<TransportCommandOutput>>(
                "todo.create",
            )
            .roles(["writer"]),
        )
        .handle(for_organization);
    let service = Service::new().named(SERVICE_ID).routes(routes);
    let keys = TestKeys::new();
    let mut oidc = OidcConfig::new(ISSUER, AUDIENCE)
        .with_static_jwks(keys.jwks.clone())
        .engine_roles(&["writer"]);
    oidc.require_role = true;
    let pool = sqlx::sqlite::SqlitePoolOptions::new()
        .connect_lazy("sqlite::memory:")
        .expect("GraphQL SQLite pool");
    let engine = GraphqlEngine::builder(pool)
        .protocol_token_key(TEST_PROTOCOL_TOKEN_KEY)
        .roles(&["writer"])
        .identity(IdentityConfig::oidc_bearer(oidc))
        .service(&service)
        .build()
        .unwrap();
    let server = spawn_server(Arc::new(service.try_with_graphql(engine).unwrap())).await;
    let (one, other) = (token_in(&keys, "org-one"), token_in(&keys, "org-two"));
    let (status, _) = assert_http_ws_status_pair(&server, &one, TARGET_COMMAND_ID).await;
    let scope = distributed_envelope(&status)["cacheScope"].clone();
    let body = json!({
        "query": MUTATION,
        "variables": { "commandId": TARGET_COMMAND_ID },
        "extensions": { "distributed": { "cacheScope": scope } },
    });
    let answer: Value = reqwest::Client::new()
        .post(&server.http_url)
        .bearer_auth(&other)
        .json(&body)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(
        answer["errors"][0]["extensions"]["code"], "SESSION_CHANGED",
        "{answer}"
    );
}
